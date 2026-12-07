use super::{
    device::{output, spawn_logged, stop_child, Device, Sdk},
    video::{Input, Subscriber, Video},
    Build, Target,
};
use crate::checkout::CheckoutLease;
use notify::{RecursiveMode, Watcher};
use serde::{Deserialize, Serialize};
use std::{
    env, fs,
    io::{Read, Seek, SeekFrom},
    num::NonZeroU32,
    path::{Path, PathBuf},
    process::Command,
    sync::{
        atomic::{AtomicBool, Ordering},
        Arc, Mutex,
    },
    thread::{self, JoinHandle},
    time::{Duration, Instant},
};
use tauri::ipc::{Channel, InvokeResponseBody};

const TICK: Duration = Duration::from_millis(50);
const MAX_LOG: u64 = 32 * 1024;

#[derive(Clone, Copy, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
enum Phase {
    Starting,
    Building,
    Running,
    Reloading,
    BuildFailed,
    Stopping,
    Stopped,
    Failed,
}

impl Phase {
    fn active(self) -> bool {
        !matches!(self, Self::Stopped | Self::Failed)
    }
}

#[derive(Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub(in crate::app) struct Status {
    token: String,
    phase: Phase,
    message: Option<String>,
    avd: String,
    display: bool,
}

pub(super) struct Preview {
    pub(super) checkout: PathBuf,
    pub(super) directory: PathBuf,
    pub(super) avd: String,
    status: Mutex<Status>,
    log: tempfile::NamedTempFile,
    device: Mutex<Option<CommandTarget>>,
    video: Mutex<Option<Video>>,
    feed: Arc<Mutex<Option<Subscriber>>>,
    reload: AtomicBool,
    stop: AtomicBool,
    worker: Mutex<Option<JoinHandle<()>>>,
}

struct CommandTarget {
    adb: Command,
    pid: Option<String>,
}

impl Preview {
    pub(super) fn start(
        checkout: PathBuf,
        target: Target,
        sdk: Sdk,
        jar: PathBuf,
        lease: CheckoutLease,
    ) -> Result<Arc<Self>, String> {
        let preview = Arc::new(Self {
            checkout,
            directory: target.directory.clone(),
            avd: target.avd.clone(),
            status: Mutex::new(Status {
                token: uuid::Uuid::new_v4().to_string(),
                phase: Phase::Starting,
                message: None,
                avd: target.avd.clone(),
                display: false,
            }),
            log: tempfile::NamedTempFile::new().map_err(|error| error.to_string())?,
            device: Mutex::default(),
            video: Mutex::default(),
            feed: Arc::default(),
            reload: AtomicBool::default(),
            stop: AtomicBool::default(),
            worker: Mutex::default(),
        });
        let session = preview.clone();
        *preview.worker.lock().unwrap() = Some(thread::spawn(move || {
            let result = session.run(&target, &sdk, &jar);
            drop(lease);
            let mut status = session.status.lock().unwrap();
            status.display = false;
            if session.stopping() {
                status.phase = Phase::Stopped;
                status.message = None;
            } else if let Err(error) = result {
                status.phase = Phase::Failed;
                status.message = Some(error);
            }
        }));
        Ok(preview)
    }

    pub(super) fn status(&self) -> Status {
        self.status.lock().unwrap().clone()
    }

    pub(super) fn active(&self) -> bool {
        self.status.lock().unwrap().phase.active()
    }

    fn phase(&self, phase: Phase, message: Option<String>) {
        let mut status = self.status.lock().unwrap();
        if status.phase != Phase::Stopping {
            status.phase = phase;
            status.message = message;
        }
    }

    pub(super) fn stop(&self) {
        let mut status = self.status.lock().unwrap();
        if status.phase.active() {
            status.phase = Phase::Stopping;
            self.stop.store(true, Ordering::Release);
        }
    }

    fn stopping(&self) -> bool {
        self.stop.load(Ordering::Acquire)
    }

    pub(super) fn join(&self) {
        if let Some(worker) = self.worker.lock().unwrap().take() {
            let _ = worker.join();
        }
    }

    fn check_token(&self, token: &str) -> Result<(), String> {
        if self.status.lock().unwrap().token == token && !self.stopping() {
            Ok(())
        } else {
            Err("The Android device changed. Reopen Devices.".into())
        }
    }

    pub(super) fn subscribe(
        &self,
        token: &str,
        id: String,
        channel: Channel<InvokeResponseBody>,
    ) -> Result<(), String> {
        self.check_token(token)?;
        let mut video = self.video.lock().unwrap();
        let video = video.as_mut().ok_or("Wait for the Android display.")?;
        *self.feed.lock().unwrap() = Some(Subscriber {
            id,
            channel,
            sent: 0,
            ack: 0,
            need_key: true,
        });
        video.reset()
    }

    pub(super) fn unsubscribe(&self, id: &str) {
        let mut feed = self.feed.lock().unwrap();
        if feed.as_ref().is_some_and(|feed| feed.id == id) {
            *feed = None;
        }
    }

    pub(super) fn acknowledge(&self, id: &str, sequence: u32) {
        let mut feed = self.feed.lock().unwrap();
        if let Some(feed) = feed.as_mut().filter(|feed| feed.id == id) {
            feed.ack = feed.ack.max(sequence.min(feed.sent));
        }
    }

    pub(super) fn input(&self, token: &str, input: Input) -> Result<(), String> {
        self.check_token(token)?;
        if matches!(input, Input::Reload) {
            self.reload.store(true, Ordering::Release);
            return Ok(());
        }
        self.video
            .lock()
            .unwrap()
            .as_mut()
            .ok_or("Wait for the Android display.")?
            .control(&input.encode()?)
    }

    pub(super) fn log(&self, device_log: bool) -> Result<String, String> {
        if device_log {
            let target = self.device.lock().unwrap();
            let Some(target) = target.as_ref() else {
                return Ok(String::new());
            };
            let Some(pid) = &target.pid else {
                return Ok(String::new());
            };
            let mut adb = Command::new(target.adb.get_program());
            adb.args(target.adb.get_args()).envs(
                target
                    .adb
                    .get_envs()
                    .filter_map(|(key, value)| value.map(|value| (key, value))),
            );
            return output(adb.args(["logcat", "-d", "-t", "400", "--pid", pid]));
        }
        let mut file = self.log.reopen().map_err(|error| error.to_string())?;
        let length = file.metadata().map_err(|error| error.to_string())?.len();
        file.seek(SeekFrom::Start(length.saturating_sub(MAX_LOG)))
            .map_err(|error| error.to_string())?;
        let mut bytes = Vec::new();
        file.take(MAX_LOG)
            .read_to_end(&mut bytes)
            .map_err(|error| error.to_string())?;
        Ok(String::from_utf8_lossy(&bytes).into_owned())
    }

    fn run(&self, target: &Target, sdk: &Sdk, jar: &Path) -> Result<(), String> {
        let watcher = target
            .live
            .then(|| match &target.build {
                Build::Gradle { .. } => SourceWatcher::new(&self.directory, None, None),
                Build::Apk {
                    path,
                    script: Some(_),
                } => SourceWatcher::new(&self.checkout, None, Some(path)),
                Build::Apk { path, script: None } => {
                    let parent = path
                        .parent()
                        .ok_or("The APK must have a parent directory.")?;
                    SourceWatcher::new(parent, Some(path), None)
                }
            })
            .transpose()?;
        let mut device = sdk.open(&target.avd, self.log.path())?;
        let result = self.run_device(&target.build, sdk, jar, &mut device, watcher.as_ref());
        self.feed.lock().unwrap().take();
        self.video.lock().unwrap().take();
        drop(device);
        result
    }

    fn run_device(
        &self,
        build: &Build,
        sdk: &Sdk,
        jar: &Path,
        device: &mut Device,
        watcher: Option<&SourceWatcher>,
    ) -> Result<(), String> {
        let mut display = None;
        self.phase(Phase::Building, None);
        loop {
            let result = self.prepare_apk(build, sdk);
            if self.stopping() {
                return Ok(());
            }
            let result = match result {
                Ok(apk) => {
                    let display = match display {
                        Some(display) => display,
                        None => {
                            self.phase(Phase::Starting, None);
                            self.wait_for_boot(device)?;
                            if self.stopping() {
                                return Ok(());
                            }
                            let video = Video::open(
                                device,
                                jar,
                                self.log.path(),
                                self.feed.clone(),
                                &self.stop,
                            )?;
                            display = Some(video.display);
                            let id = video.display;
                            *self.video.lock().unwrap() = Some(video);
                            id
                        }
                    };
                    self.install(device, display, &apk)
                }
                Err(error) => Err(error),
            };
            if self.stopping() {
                return Ok(());
            }
            match result {
                Ok(()) => {
                    self.status.lock().unwrap().display = true;
                    self.phase(Phase::Running, None);
                }
                Err(error) => self.phase(Phase::BuildFailed, Some(error)),
            }
            loop {
                if self.stopping() {
                    return Ok(());
                }
                device.check()?;
                if self
                    .video
                    .lock()
                    .unwrap()
                    .as_ref()
                    .is_some_and(|video| video.closed.load(Ordering::Acquire))
                {
                    return Err(
                        "Android display disconnected. See Build output, then run again.".into(),
                    );
                }
                if self.reload.swap(false, Ordering::AcqRel)
                    || watcher.is_some_and(SourceWatcher::ready)
                {
                    self.phase(Phase::Reloading, None);
                    break;
                }
                thread::sleep(TICK);
            }
        }
    }

    fn wait_for_boot(&self, device: &mut Device) -> Result<(), String> {
        let deadline = Instant::now() + Duration::from_secs(180);
        loop {
            if self.stopping() {
                return Ok(());
            }
            device.check()?;
            if output(
                device
                    .adb()
                    .args(["shell", "getprop", "sys.boot_completed"]),
            )
            .is_ok_and(|value| value == "1")
            {
                break;
            }
            if Instant::now() >= deadline {
                return Err("Android took too long to boot. See Build output.".into());
            }
            thread::sleep(Duration::from_millis(500));
        }
        Ok(())
    }

    fn prepare_apk(&self, build: &Build, sdk: &Sdk) -> Result<Apk, String> {
        match build {
            Build::Gradle { module, variant } => self.build_gradle(sdk, module, variant),
            Build::Apk { path, script } => {
                if let Some(script) = script {
                    self.run_build(
                        sdk.command(script).current_dir(&self.directory),
                        "APK build script",
                    )?;
                }
                if !path.is_file() {
                    return Err(format!("APK file is missing at {}.", path.display()));
                }
                Ok(Apk {
                    application: sdk.apk_application(path)?,
                    path: path.clone(),
                })
            }
        }
    }

    fn build_gradle(&self, sdk: &Sdk, module: &str, variant: &str) -> Result<Apk, String> {
        let wrapper = self.directory.join(if cfg!(windows) {
            "gradlew.bat"
        } else {
            "gradlew"
        });
        if !wrapper.is_file() {
            return Err("Add a Gradle wrapper to run this Android project.".into());
        }
        let mut task_variant = variant.to_owned();
        task_variant[..1].make_ascii_uppercase();
        let module = module.trim_matches(':');
        let mut command = sdk.command(&wrapper);
        command
            .current_dir(&self.directory)
            .arg(format!(
                ":{}assemble{task_variant}",
                if module.is_empty() {
                    String::new()
                } else {
                    format!("{module}:")
                }
            ))
            .arg("--console=plain");
        self.run_build(&mut command, "Gradle build")?;
        let module_dir = module
            .split(':')
            .fold(self.directory.clone(), |path, part| path.join(part));
        find_apk(&module_dir.join("build/outputs/apk"), variant)
    }

    fn run_build(&self, command: &mut Command, label: &str) -> Result<(), String> {
        let mut child = spawn_logged(command, self.log.path())?;
        let deadline = Instant::now() + Duration::from_secs(600);
        loop {
            if self.stopping() || Instant::now() >= deadline {
                let _ = stop_child(&mut child);
                return Err("Android build was interrupted. See Build output.".into());
            }
            if let Some(status) = child.try_wait().map_err(|error| error.to_string())? {
                if !status.success() {
                    return Err(format!("{label} failed. See Build output."));
                }
                return Ok(());
            }
            thread::sleep(TICK);
        }
    }

    fn install(&self, device: &Device, display: NonZeroU32, apk: &Apk) -> Result<(), String> {
        if apk.application.is_empty()
            || !apk
                .application
                .bytes()
                .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'.' | b'_'))
        {
            return Err("The APK has an invalid application ID.".into());
        }
        output(device.adb().args(["install", "-r"]).arg(&apk.path))
            .map_err(|error| format!("Could not install the app. {error}"))?;
        self.device.lock().unwrap().take();
        let activity = output(device.adb().args([
            "shell",
            "cmd",
            "package",
            "resolve-activity",
            "--brief",
            "-a",
            "android.intent.action.MAIN",
            "-c",
            "android.intent.category.LAUNCHER",
            "-p",
            &apk.application,
        ]))?;
        let component = activity
            .lines()
            .last()
            .and_then(|line| line.split_once('/'))
            .filter(|(application, class)| {
                *application == apk.application
                    && !class.is_empty()
                    && class.bytes().all(|byte| {
                        byte.is_ascii_alphanumeric() || matches!(byte, b'.' | b'_' | b'$')
                    })
            })
            .map(|(application, class)| format!("'{application}/{class}'"))
            .ok_or("The APK has no launchable activity.")?;
        output(
            device
                .adb()
                .args(["shell", "am", "force-stop", &apk.application]),
        )?;
        let started = output(device.adb().args([
            "shell",
            "am",
            "start",
            "-W",
            "--display",
            &display.to_string(),
            "-n",
            &component,
        ]))?;
        if !started.lines().any(|line| line.trim() == "Status: ok") {
            return Err(format!("The app could not launch. {started}"));
        }
        let pid = output(device.adb().args(["shell", "pidof", &apk.application]))
            .ok()
            .and_then(|pids| pids.split_whitespace().next().map(str::to_owned));
        *self.device.lock().unwrap() = Some(CommandTarget {
            adb: device.adb(),
            pid,
        });
        Ok(())
    }
}

struct SourceWatcher {
    _watcher: notify::RecommendedWatcher,
    changed: Arc<Mutex<Option<Instant>>>,
}

impl SourceWatcher {
    fn new(directory: &Path, file: Option<&Path>, output: Option<&Path>) -> Result<Self, String> {
        let changed = Arc::new(Mutex::new(None));
        let pending = changed.clone();
        let root = directory
            .canonicalize()
            .map_err(|error| error.to_string())?;
        let file = file.and_then(Path::file_name).map(|name| root.join(name));
        let mode = if file.is_some() {
            RecursiveMode::NonRecursive
        } else {
            RecursiveMode::Recursive
        };
        let output = output.map(Path::to_path_buf);
        let watched = root.clone();
        let mut watcher =
            notify::recommended_watcher(move |event: notify::Result<notify::Event>| {
                let Ok(event) = event else { return };
                if (event.kind.is_create() || event.kind.is_modify() || event.kind.is_remove())
                    && event.paths.iter().any(|path| {
                        if let Some(file) = &file {
                            return path == file;
                        }
                        if output.as_ref() == Some(path) {
                            return false;
                        }
                        let Ok(relative) = path.strip_prefix(&root) else {
                            return false;
                        };
                        !relative.iter().any(|part| {
                            matches!(part.to_str(), Some("build" | "target" | "node_modules"))
                                || part.to_string_lossy().starts_with('.')
                        }) && path.extension().and_then(|part| part.to_str()).is_some()
                    })
                {
                    *pending.lock().unwrap() = Some(Instant::now());
                }
            })
            .map_err(|error| format!("Could not watch Android sources. {error}"))?;
        watcher
            .watch(&watched, mode)
            .map_err(|error| error.to_string())?;
        Ok(Self {
            _watcher: watcher,
            changed,
        })
    }

    fn ready(&self) -> bool {
        let mut changed = self.changed.lock().unwrap();
        if changed.is_some_and(|time| time.elapsed() >= Duration::from_millis(600)) {
            changed.take();
            true
        } else {
            false
        }
    }
}

struct Apk {
    application: String,
    path: PathBuf,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct ApkMetadata {
    application_id: String,
    variant_name: String,
    elements: Vec<ApkElement>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct ApkElement {
    output_file: PathBuf,
    filters: Vec<serde_json::Value>,
}

fn find_apk(directory: &Path, variant: &str) -> Result<Apk, String> {
    let mut pending = vec![directory.to_path_buf()];
    while let Some(directory) = pending.pop() {
        let metadata = directory.join("output-metadata.json");
        if let Some(info) = fs::read(metadata)
            .ok()
            .and_then(|bytes| serde_json::from_slice::<ApkMetadata>(&bytes).ok())
            .filter(|info| info.variant_name == variant)
        {
            let element = info
                .elements
                .iter()
                .find(|element| element.filters.is_empty())
                .or_else(|| (info.elements.len() == 1).then(|| &info.elements[0]))
                .ok_or("Build a universal APK for this variant to run it in the emulator.")?;
            let path = directory.join(&element.output_file);
            if path.is_file() {
                return Ok(Apk {
                    application: info.application_id,
                    path,
                });
            }
        }
        pending.extend(
            fs::read_dir(&directory)
                .into_iter()
                .flatten()
                .flatten()
                .filter(|entry| entry.file_type().is_ok_and(|kind| kind.is_dir()))
                .map(|entry| entry.path()),
        );
    }
    Err(format!(
        "Gradle did not produce an APK for {variant} in build/outputs/apk."
    ))
}

pub(super) fn server_jar(app: &tauri::AppHandle) -> Result<PathBuf, String> {
    use tauri::Manager;
    app.path()
        .resource_dir()
        .ok()
        .map(|dir| dir.join("android-runtime/scrcpy-server"))
        .filter(|path| path.is_file())
        .or_else(|| {
            let executable = env::current_exe().ok()?;
            executable
                .ancestors()
                .map(|path| path.join("android-assets/scrcpy-server"))
                .find(|path| path.is_file())
        })
        .ok_or_else(|| {
            "Rebuild or reinstall Comarchy to restore its Android display runtime.".into()
        })
}
