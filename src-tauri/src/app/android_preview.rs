mod device;
mod project;
mod runner;
mod video;

use super::{session_events::Running, terminal_launch::session_checkout};
use crate::{
    checkout::CheckoutState,
    platform::{background, launch_env::gui_path},
    workspace::{self, Config},
};
use device::Sdk;
use project::Project;
use runner::{Preview, Status};
use serde::Deserialize;
use std::{
    collections::HashMap,
    path::{Path, PathBuf},
    sync::{atomic::Ordering, Arc, Mutex},
};
use tauri::{
    ipc::{Channel, InvokeResponseBody},
    AppHandle, Manager, State,
};

#[derive(Default)]
pub(super) struct AndroidPreviews(Mutex<HashMap<String, Arc<Preview>>>, Mutex<Option<String>>);

impl AndroidPreviews {
    pub(super) fn retain_sessions(&self, config: &Config) {
        self.0.lock().unwrap().retain(|id, preview| {
            let keep = config
                .sessions
                .iter()
                .any(|session| session.id == *id && session.cwd == preview.checkout);
            if !keep {
                preview.stop();
            }
            keep || preview.active()
        });
    }

    pub(super) fn shutdown(&self) {
        let previews = std::mem::take(&mut *self.0.lock().unwrap());
        for preview in previews.values() {
            preview.stop();
        }
        for preview in previews.values() {
            preview.join();
        }
    }

    #[cfg(target_os = "macos")]
    pub(super) fn active(&self) -> usize {
        self.0
            .lock()
            .unwrap()
            .values()
            .filter(|preview| preview.active())
            .count()
    }

    fn get(&self, id: &str) -> Option<Arc<Preview>> {
        self.0.lock().unwrap().get(id).cloned()
    }
}

#[tauri::command]
pub(super) async fn android_projects(app: AppHandle, id: String) -> Result<Vec<Project>, String> {
    background(move || {
        let (checkout, _, _) = session_checkout(&app, &id)?;
        Ok(project::discover(&checkout))
    })
    .await
}

#[derive(Deserialize)]
pub(super) struct Launch {
    #[serde(flatten)]
    source: LaunchSource,
    live: bool,
    avd: String,
}

#[derive(Deserialize)]
#[serde(untagged)]
enum LaunchSource {
    Apk {
        apk: PathBuf,
    },
    Gradle {
        project: PathBuf,
        module: String,
        variant: String,
    },
}

enum Build {
    Gradle {
        module: String,
        variant: String,
    },
    Apk {
        path: PathBuf,
        script: Option<PathBuf>,
    },
}

struct Target {
    directory: PathBuf,
    build: Build,
    live: bool,
    avd: String,
}

impl LaunchSource {
    fn resolve(self, checkout: &Path) -> Result<(PathBuf, Build), String> {
        match self {
            Self::Apk { apk } => Ok((checkout.to_path_buf(), apk_build(apk, None)?)),
            Self::Gradle {
                project,
                module,
                variant,
            } => {
                validate_variant(&variant)?;
                let selected = project::discover(checkout)
                    .into_iter()
                    .find(|item| item.path == project && item.modules.contains(&module))
                    .ok_or("Android project or module changed. Reopen Android preview.")?;
                Ok((
                    checkout.join(selected.path),
                    Build::Gradle { module, variant },
                ))
            }
        }
    }
}

fn apk_build(path: PathBuf, script: Option<PathBuf>) -> Result<Build, String> {
    if !path.is_absolute()
        || path
            .extension()
            .is_none_or(|extension| !extension.eq_ignore_ascii_case("apk"))
    {
        return Err("Choose an APK file using its absolute path.".into());
    }
    if let Some(script) = &script {
        if !script.is_absolute() || !script.is_file() {
            return Err("Choose an existing build script using its absolute path.".into());
        }
    } else if !path.is_file() {
        return Err("The APK file could not be found.".into());
    }
    Ok(Build::Apk { path, script })
}

#[cfg(unix)]
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct CliLaunch {
    apk: Option<PathBuf>,
    build_script: Option<PathBuf>,
    module: Option<String>,
    variant: Option<String>,
    avd: Option<String>,
    #[serde(default)]
    no_live: bool,
}

fn validate_variant(variant: &str) -> Result<(), String> {
    if variant.len() > 80
        || !variant
            .as_bytes()
            .first()
            .is_some_and(u8::is_ascii_alphabetic)
        || !variant
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || byte == b'_')
    {
        return Err("Enter a Gradle variant such as debug or demoDebug.".into());
    }
    Ok(())
}

#[tauri::command]
pub(super) async fn start_android_preview(
    app: AppHandle,
    id: String,
    launch: Launch,
) -> Result<(), String> {
    background(move || {
        let (checkout, _, _) = session_checkout(&app, &id)?;
        let (directory, build) = launch.source.resolve(&checkout)?;
        start_preview(
            &app,
            id,
            Target {
                directory,
                build,
                avd: launch.avd,
                live: launch.live,
            },
        )
    })
    .await
}

fn start_preview(app: &AppHandle, id: String, target: Target) -> Result<(), String> {
    let running = app.state::<Running>();
    let _operation = running.operations.lock().unwrap();
    super::power::allow_work(app)?;
    if running.quit.load(Ordering::Acquire) {
        return Err("Comarchy is quitting.".into());
    }
    let (checkout, settings, _) = session_checkout(app, &id)?;
    if !target.directory.starts_with(&checkout) {
        return Err("The session checkout changed. Reopen Android preview.".into());
    }

    let previews = app.state::<AndroidPreviews>();
    let mut previews = previews.0.lock().unwrap();
    if running.quit.load(Ordering::Acquire) {
        return Err("Comarchy is quitting.".into());
    }
    if previews.get(&id).is_some_and(|preview| preview.active()) {
        return Err("Stop this preview before starting another.".into());
    }
    if previews
        .values()
        .any(|preview| preview.directory == target.directory && preview.active())
    {
        return Err("This project is already running in another session.".into());
    }
    if previews
        .values()
        .any(|preview| preview.avd == target.avd && preview.active())
    {
        return Err(
            "This virtual device is in use. Choose another device or stop its current session."
                .into(),
        );
    }
    let sdk = android_sdk(&checkout, &target.directory, &settings)?;
    if !sdk.avds()?.contains(&target.avd) {
        return Err("Choose an installed Android virtual device.".into());
    }
    let jar = runner::server_jar(app)?;
    let lease = app.state::<CheckoutState>().protect(&checkout)?;
    let preview = Preview::start(checkout, target, sdk, jar, lease)?;
    previews.insert(id, preview);
    running.activity.fetch_add(1, Ordering::Relaxed);
    Ok(())
}

fn android_sdk(
    checkout: &std::path::Path,
    directory: &std::path::Path,
    settings: &workspace::RepositorySettings,
) -> Result<Sdk, String> {
    let mut environment = workspace::environment(settings, checkout)?;
    environment
        .entry("PATH".into())
        .or_insert_with(|| gui_path().to_string_lossy().into_owned());
    Sdk::find(directory, environment)
}

#[tauri::command]
pub(super) async fn android_devices(
    app: AppHandle,
    id: String,
    project: Option<PathBuf>,
) -> Result<Vec<String>, String> {
    background(move || {
        let (checkout, settings, _) = session_checkout(&app, &id)?;
        let directory = match project {
            Some(project)
                if project::discover(&checkout)
                    .iter()
                    .any(|item| item.path == project) =>
            {
                checkout.join(project)
            }
            Some(_) => return Err("Android project changed. Reopen the preview.".into()),
            None => checkout.clone(),
        };
        android_sdk(&checkout, &directory, &settings)?.avds()
    })
    .await
}

#[tauri::command]
pub(super) fn read_android_preview(
    previews: State<'_, AndroidPreviews>,
    id: String,
) -> Option<Status> {
    Some(previews.get(&id)?.status())
}

#[tauri::command]
pub(super) async fn android_preview_log(
    app: AppHandle,
    id: String,
    device_log: bool,
) -> Result<String, String> {
    background(move || {
        app.state::<AndroidPreviews>()
            .get(&id)
            .map_or(Ok(String::new()), |preview| preview.log(device_log))
    })
    .await
}

#[tauri::command]
pub(super) async fn android_preview_input(
    app: AppHandle,
    id: String,
    token: String,
    input: video::Input,
) -> Result<(), String> {
    background(move || {
        let preview = app
            .state::<AndroidPreviews>()
            .get(&id)
            .ok_or("Start an Android device first.")?;
        preview.input(&token, input)
    })
    .await
}

#[tauri::command]
pub(super) async fn subscribe_android_video(
    app: AppHandle,
    id: String,
    token: String,
    subscription: String,
    channel: Channel<InvokeResponseBody>,
) -> Result<(), String> {
    background(move || {
        let preview = app
            .state::<AndroidPreviews>()
            .get(&id)
            .ok_or("Start an Android device first.")?;
        preview.subscribe(&token, subscription, channel)
    })
    .await
}

#[tauri::command]
pub(super) fn unsubscribe_android_video(
    previews: State<'_, AndroidPreviews>,
    id: String,
    subscription: String,
) {
    if let Some(preview) = previews.get(&id) {
        preview.unsubscribe(&subscription);
    }
}

#[tauri::command]
pub(super) fn acknowledge_android_video(
    previews: State<'_, AndroidPreviews>,
    id: String,
    subscription: String,
    sequence: u32,
) {
    if let Some(preview) = previews.get(&id) {
        preview.acknowledge(&subscription, sequence);
    }
}

#[tauri::command]
pub(super) fn stop_android_preview(previews: State<'_, AndroidPreviews>, id: String) {
    if let Some(preview) = previews.get(&id) {
        preview.stop();
    }
}

#[cfg(unix)]
pub(super) async fn start_from_cli(
    app: AppHandle,
    id: String,
    cwd: PathBuf,
    options: CliLaunch,
) -> Result<(), String> {
    use tauri::Emitter;

    background(move || {
        let (checkout, settings, _) = session_checkout(&app, &id)?;
        let (directory, build) = if let Some(apk) = options.apk {
            if options.module.is_some() || options.variant.is_some() {
                return Err("Use --module and --variant for Gradle projects.".into());
            }
            if !cwd.is_dir() {
                return Err("Run this command in a directory inside the session checkout.".into());
            }
            (cwd, apk_build(apk, options.build_script)?)
        } else {
            if options.build_script.is_some() {
                return Err("Pass --apk with the build script's output file.".into());
            }
            let relative = cwd.strip_prefix(&checkout).unwrap_or(Path::new(""));
            let projects = project::discover(&checkout);
            let selected = projects
                .iter()
                .filter(|project| relative.starts_with(&project.path))
                .max_by_key(|project| project.path.components().count())
                .or_else(|| (projects.len() == 1).then(|| &projects[0]))
                .ok_or("Run this command in an Android Gradle project or pass --apk.")?;
            LaunchSource::Gradle {
                project: selected.path.clone(),
                module: options
                    .module
                    .unwrap_or_else(|| selected.modules[0].clone()),
                variant: options.variant.unwrap_or_else(|| "debug".into()),
            }
            .resolve(&checkout)?
        };
        let avd = match options.avd {
            Some(avd) => avd,
            None => android_sdk(&checkout, &directory, &settings)?
                .avds()?
                .into_iter()
                .next()
                .ok_or("Create an Android virtual device in Android Studio’s Device Manager.")?,
        };
        start_preview(
            &app,
            id.clone(),
            Target {
                directory,
                build,
                avd,
                live: !options.no_live,
            },
        )?;
        *app.state::<AndroidPreviews>().1.lock().unwrap() = Some(id);
        app.emit("android-preview-requested", ())
            .map_err(|error| error.to_string())
    })
    .await
}

#[tauri::command]
pub(super) fn take_android_request(previews: State<'_, AndroidPreviews>) -> Option<String> {
    previews.1.lock().unwrap().take()
}
