#[cfg(target_os = "macos")]
use super::session_events::Job;
use super::session_events::{publish, terminal_exit, Running, RunningSession};
use super::terminal_output::{TerminalInfo, TerminalOutput};
use crate::{
    checkout::{self, CheckoutLease, CheckoutState},
    codex::{CodexManager, LiveState, Status},
    platform::{
        background,
        launch_env::{find_shell, installed_codex},
        process::run_with_timeout,
    },
    pty::{Launch, PtyManager},
    workspace::{self, Preferences, RepositorySettings, WorkspaceStore},
};
use serde::{Deserialize, Serialize};
use std::{
    collections::BTreeMap,
    path::{Path, PathBuf},
    sync::{atomic::Ordering, Arc, Mutex},
};
use tauri::{
    ipc::{Channel, InvokeBody, InvokeResponseBody, Request},
    AppHandle, Manager,
};

#[derive(Deserialize, Serialize, Copy, Clone, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub(super) enum Mode {
    Codex,
    Shell,
    Setup,
}

const MAX_TERMINALS: usize = 6;
pub(super) const AGENT_ID: &str = "comarchy-agent";

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct TerminalRequest {
    pub id: String,
    pub token: String,
    pub mode: Mode,
    pub thread_id: Option<String>,
    pub fork: bool,
    pub rows: u16,
    pub cols: u16,
}

#[tauri::command]
pub(super) async fn codex_can_resume(app: AppHandle, id: String, thread_id: String) -> bool {
    background(move || {
        let store = app.state::<WorkspaceStore>();
        let (cwd, settings, preferences) = store.read(|config| {
            let (session, repository) = config.session_repository(&id)?;
            Ok::<_, String>((
                session.cwd.clone(),
                repository.settings.clone(),
                config.preferences.clone(),
            ))
        })?;
        let env = workspace::environment(&settings, &cwd)?;
        let program = installed_codex(&preferences.codex_path)?;
        Ok(can_resume(&app, &program, &cwd, &env, &thread_id))
    })
    .await
    .unwrap_or(false)
}

#[tauri::command]
pub(super) async fn start_terminal(
    app: AppHandle,
    request: Request<'_>,
    on_data: Channel<InvokeResponseBody>,
) -> Result<(), String> {
    let InvokeBody::Json(body) = request.body() else {
        return Err("Expected a terminal launch request.".into());
    };
    let request = TerminalRequest::deserialize(body)
        .map_err(|error| format!("Invalid terminal launch request: {error}"))?;
    background(move || launch_terminal(&app, request, Some(on_data))).await
}

#[tauri::command]
pub(super) fn attach_terminal(
    app: AppHandle,
    id: String,
    token: String,
    on_data: Channel<InvokeResponseBody>,
) -> Result<(), String> {
    let output = app
        .state::<Running>()
        .output
        .lock()
        .unwrap()
        .get(&id)
        .cloned()
        .ok_or("Terminal output is unavailable.")?;
    let mut output = output.lock().unwrap();
    if output.info.token != token {
        return Err("This terminal has been replaced.".into());
    }
    output.attach(on_data)
}

pub(super) fn launch_terminal(
    app: &AppHandle,
    request: TerminalRequest,
    on_data: Option<Channel<InvokeResponseBody>>,
) -> Result<(), String> {
    let running = app.state::<Running>();
    let _operation = running
        .operations
        .lock()
        .map_err(|error| error.to_string())?;
    launch_locked(app, request, on_data)
}

pub(super) fn launch_locked(
    app: &AppHandle,
    request: TerminalRequest,
    on_data: Option<Channel<InvokeResponseBody>>,
) -> Result<(), String> {
    let running = app.state::<Running>();
    let ptys = app.state::<PtyManager>();
    super::power::allow_work(app)?;
    check_launch(&running, &ptys, &request)?;
    running.activity.fetch_add(1, Ordering::Relaxed);
    let (mut launch, lease, preferences) = prepare_launch(app, &request)?;
    let instructions = if request.mode == Mode::Codex {
        codex_instructions(&request.id)?
    } else {
        None
    };
    let TerminalRequest {
        id,
        token,
        mode,
        thread_id,
        ..
    } = request;
    running
        .sessions
        .lock()
        .map_err(|error| error.to_string())?
        .insert(
            id.clone(),
            RunningSession {
                token: token.clone(),
                state: LiveState::default(),
                #[cfg(target_os = "macos")]
                job: match mode {
                    Mode::Codex => Job::Codex,
                    Mode::Shell => Job::Shell,
                    Mode::Setup => Job::Setup,
                },
                closing: false,
            },
        );
    if mode == Mode::Codex {
        configure_codex(app, &id, &token, &mut launch, &preferences, instructions);
        if let Some(thread) = thread_id {
            launch.args.push(thread.into());
        }
    }

    let output = Arc::new(Mutex::new(TerminalOutput::new(
        TerminalInfo {
            id: id.clone(),
            token: token.clone(),
            mode,
        },
        on_data,
    )));
    let buffer = output.clone();
    let channel = Channel::new(move |body| {
        if let InvokeResponseBody::Raw(bytes) = body {
            buffer.lock().unwrap().push(bytes);
        }
        Ok(())
    });
    let previous_output = running.output.lock().unwrap().insert(id.clone(), output);
    let exit_app = app.clone();
    let exit_id = id.clone();
    let exit_token = token.clone();
    if let Err(error) = ptys.start(token, launch, channel, move |status| {
        if exit_app
            .state::<Running>()
            .receives_updates(&exit_id, &exit_token)
        {
            exit_app.state::<CodexManager>().close(&exit_id);
        }
        terminal_exit(&exit_app, &exit_id, &exit_token, status);
        drop(lease);
    }) {
        running
            .sessions
            .lock()
            .map_err(|error| error.to_string())?
            .remove(&id);
        app.state::<CodexManager>().close(&id);
        let mut outputs = running.output.lock().unwrap();
        if let Some(previous) = previous_output {
            outputs.insert(id, previous);
        } else {
            outputs.remove(&id);
        }
        return Err(error);
    }
    Ok(())
}

fn check_launch(
    running: &Running,
    ptys: &PtyManager,
    request: &TerminalRequest,
) -> Result<(), String> {
    if running.quit.load(Ordering::Acquire) {
        return Err("Comarchy is quitting.".into());
    }
    if uuid::Uuid::parse_str(&request.token).is_err() {
        return Err("Invalid terminal launch ID.".into());
    }
    if request
        .thread_id
        .as_deref()
        .is_some_and(|thread| uuid::Uuid::parse_str(thread).is_err())
    {
        return Err("Invalid conversation ID.".into());
    }
    let sessions = running.sessions.lock().map_err(|error| error.to_string())?;
    if sessions
        .get(&request.id)
        .is_some_and(|session| ptys.contains(&session.token))
    {
        return Err("This terminal is already running.".into());
    }
    if request.id == AGENT_ID {
        if request.mode != Mode::Codex || request.thread_id.is_some() || request.fork {
            return Err("Start a new Codex conversation in Comarchy Agent.".into());
        }
    } else if sessions.keys().filter(|id| id.as_str() != AGENT_ID).count() >= MAX_TERMINALS {
        return Err(
            "Stop a terminal before opening another. Six terminals can run at once.".into(),
        );
    }
    Ok(())
}

fn prepare_launch(
    app: &AppHandle,
    request: &TerminalRequest,
) -> Result<(Launch, CheckoutLease, Preferences), String> {
    if request.id == AGENT_ID {
        let preferences = app
            .state::<WorkspaceStore>()
            .read(|config| config.preferences.clone());
        let executable = std::env::current_exe().map_err(|error| error.to_string())?;
        let cwd = agent_directory(&executable)
            .ok_or("Comarchy's installation folder is unavailable.")?
            .canonicalize()
            .map_err(|error| format!("Could not open Comarchy's installation folder: {error}"))?;
        let lease = app.state::<CheckoutState>().protect(&cwd)?;
        let program = installed_codex(&preferences.codex_path)?;
        let launch = Launch {
            program,
            args: Vec::new(),
            cwd,
            rows: request.rows,
            cols: request.cols,
            env: Default::default(),
        };
        return Ok((launch, lease, preferences));
    }
    let (cwd, settings, preferences) = session_checkout(app, &request.id)?;
    let checkout = app.state::<CheckoutState>();
    let lease = if request.mode == Mode::Codex {
        checkout.protect(&cwd)?
    } else {
        checkout.protect_shell(&cwd)?
    };
    let env = workspace::environment(&settings, &cwd)?;
    let (program, args) = request.command(&settings, &preferences)?;
    if request.mode == Mode::Codex
        && request
            .thread_id
            .as_deref()
            .is_some_and(|thread| !can_resume(app, &program, &cwd, &env, thread))
    {
        return Err("Conversation unavailable. Start Codex or open Previous sessions.".into());
    }
    let env = env
        .into_iter()
        .map(|(key, value)| (key.into(), value.into()))
        .collect();
    let launch = Launch {
        program,
        args,
        cwd,
        rows: request.rows,
        cols: request.cols,
        env,
    };
    Ok((launch, lease, preferences))
}

pub(super) fn session_checkout(
    app: &AppHandle,
    id: &str,
) -> Result<(PathBuf, RepositorySettings, Preferences), String> {
    let (repo_path, plain_folder, cwd, settings, preferences) =
        app.state::<WorkspaceStore>().read(|config| {
            let (session, repository) = config.session_repository(id)?;
            Ok::<_, String>((
                repository.path.clone(),
                repository.plain_folder,
                session.cwd.clone(),
                repository.settings.clone(),
                config.preferences.clone(),
            ))
        })?;
    let cwd = if plain_folder {
        let cwd = cwd.canonicalize().map_err(|error| error.to_string())?;
        if cwd != repo_path || !cwd.is_dir() {
            return Err("Session folder changed. Choose it again with Open from Folder.".into());
        }
        cwd
    } else {
        checkout::git::same_checkout_family(&repo_path, &cwd)?
    };
    Ok((cwd, settings, preferences))
}

fn agent_directory(executable: &Path) -> Option<&Path> {
    // Source launches put the bundle in a build cache that is replaced on rebuild.
    if let Some(source) = executable.ancestors().find(|path| {
        executable.starts_with(path.join("src-tauri/target"))
            && path.join("launch.command").is_file()
    }) {
        return Some(source);
    }
    executable
        .ancestors()
        .find(|path| path.extension().is_some_and(|ext| ext == "app"))
        .unwrap_or(executable)
        .parent()
}

fn codex_instructions(id: &str) -> Result<Option<String>, String> {
    if id != AGENT_ID && !cfg!(target_os = "macos") {
        return Ok(None);
    }
    let executable = std::env::current_exe().map_err(|error| error.to_string())?;
    let cli = shell_quote(&executable.to_string_lossy());
    let preview = |session: &str| {
        format!(
            " When the user asks to open or preview a web app, including a localhost URL, \
         run {cli} browser open {session} '<url>' to open it in Comarchy's side browser."
        )
    };
    if id != AGENT_ID {
        return Ok(Some(format!(
            "You are running in a Comarchy terminal session.{}",
            preview(&shell_quote(id))
        )));
    }
    let mut instructions = format!(
        "You are Comarchy Agent. Organize repositories and coordinate their Codex sessions. \
         Use the starting directory as the default clone destination. Use the Comarchy CLI \
         at {cli}. Run {cli} help to discover workspace, repo, session, and codex commands. \
         For prompts across repositories, start or reuse one session per target and report each result. \
         Before destructive work, preview the exact repositories and files affected and ask for confirmation."
    );
    if cfg!(target_os = "macos") {
        instructions.push_str(&preview("'<session-id>'"));
        instructions.push_str(&format!(
            " Get the target session ID from {cli} session list."
        ));
    }
    Ok(Some(instructions))
}

fn shell_quote(value: &str) -> String {
    format!("'{}'", value.replace('\'', "'\\''"))
}

fn can_resume(
    app: &AppHandle,
    program: &Path,
    cwd: &Path,
    env: &BTreeMap<String, String>,
    thread: &str,
) -> bool {
    if uuid::Uuid::parse_str(thread).is_err() {
        return false;
    }
    let Some(rollout) = app.state::<CodexManager>().saved_rollout(program, thread) else {
        return false;
    };
    // Standalone Codex can use a different history directory from the managed App Server.
    let home_override = env
        .get("CODEX_HOME")
        .map(std::path::PathBuf::from)
        .or_else(|| {
            env.get("HOME")
                .filter(|_| std::env::var_os("CODEX_HOME").is_none())
                .map(|home| Path::new(home).join(".codex"))
        });
    home_override.is_none_or(|home| {
        cwd.join(home).canonicalize().is_ok_and(|home| {
            rollout
                .canonicalize()
                .is_ok_and(|path| path.starts_with(home))
        })
    })
}

impl TerminalRequest {
    fn command(
        &self,
        settings: &RepositorySettings,
        preferences: &Preferences,
    ) -> Result<(std::path::PathBuf, Vec<std::ffi::OsString>), String> {
        match self.mode {
            Mode::Codex => {
                let command =
                    self.thread_id
                        .as_ref()
                        .map(|_| if self.fork { "fork" } else { "resume" });
                Ok((
                    installed_codex(&preferences.codex_path)?,
                    command.into_iter().map(Into::into).collect(),
                ))
            }
            Mode::Shell => Ok((find_shell(), vec!["-l".into()])),
            Mode::Setup if settings.setup_program.is_empty() => {
                Err("Set the setup executable in repository settings.".into())
            }
            Mode::Setup => Ok((
                (&settings.setup_program).into(),
                settings.setup_args.iter().map(Into::into).collect(),
            )),
        }
    }
}

fn configure_codex(
    app: &AppHandle,
    id: &str,
    token: &str,
    launch: &mut Launch,
    preferences: &Preferences,
    instructions: Option<String>,
) {
    // A remote TUI otherwise defaults to the App Server's working directory.
    launch.args.extend([
        "--cd".into(),
        launch.cwd.as_os_str().to_owned(),
        "--sandbox".into(),
        "danger-full-access".into(),
        "--ask-for-approval".into(),
        "never".into(),
        "--config".into(),
        crate::codex::DEFAULT_MODE_QUESTIONS.into(),
        "--config".into(),
        format!(
            "projects.{}.trust_level=\"trusted\"",
            serde_json::json!(launch.cwd)
        )
        .into(),
    ]);
    let route = if preferences.structured && launch.env.is_empty() {
        let handle = app.clone();
        let window_handle = app.clone();
        let event_id = id.to_owned();
        let event_token = token.to_owned();
        app.state::<CodexManager>().open(
            &launch.program,
            id,
            &launch.cwd,
            instructions.clone(),
            Arc::new(move |state| publish(&handle, &event_id, &event_token, state, true)),
            Arc::new(move || window_handle.get_webview_window("main").is_some()),
        )
    } else {
        Err(if launch.env.is_empty() {
            "Structured session status is off.".into()
        } else {
            "This checkout uses its own environment.".into()
        })
    };
    match route {
        Ok(endpoint) => launch.args.extend(["--remote".into(), endpoint.into()]),
        Err(reason) => {
            if let Some(instructions) = instructions {
                launch.args.extend([
                    "--config".into(),
                    format!("developer_instructions={}", serde_json::json!(instructions)).into(),
                    "--config".into(),
                    "approvals_reviewer=\"user\"".into(),
                ]);
            }
            let trust = app.state::<CodexManager>().trust_standalone_checkout(
                &launch.program,
                &launch.cwd,
                &launch.env,
            );
            let reason = match trust {
                Ok(()) => reason,
                Err(error) => format!("{reason} Could not save folder trust. {error}"),
            };
            if supports_standalone(&launch.program) {
                launch.args.push("--no-daemon".into());
            }
            publish(
                app,
                id,
                token,
                LiveState {
                    status: Status::Unknown,
                    message: Some(reason),
                    ..LiveState::default()
                },
                true,
            );
        }
    }
}

fn supports_standalone(program: &std::path::Path) -> bool {
    use std::{
        process::{Command, Stdio},
        time::Duration,
    };
    let mut command = Command::new(program);
    command.arg("--help").stdin(Stdio::null());
    run_with_timeout(&mut command, "Codex help", Duration::from_secs(5))
        .is_ok_and(|output| output.contains("--no-daemon"))
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn agent_starts_at_the_installation_or_source_launcher() {
        assert_eq!(
            agent_directory(Path::new(
                "/Applications/Comarchy.app/Contents/MacOS/comarchy"
            )),
            Some(Path::new("/Applications"))
        );
        assert_eq!(
            agent_directory(Path::new("/opt/comarchy/bin/comarchy")),
            Some(Path::new("/opt/comarchy/bin"))
        );
        let source = tempfile::tempdir().unwrap();
        std::fs::write(source.path().join("launch.command"), "").unwrap();
        let executable = source
            .path()
            .join("src-tauri/target/launcher/hash/Comarchy.app/Contents/MacOS/comarchy");
        assert_eq!(agent_directory(&executable), Some(source.path()));
    }

    #[test]
    fn terminal_launch_accepts_existing_ipc_payload() {
        let body = json!({
            "id": "session",
            "token": "launch-token",
            "mode": "codex",
            "threadId": "thread",
            "fork": true,
            "rows": 24,
            "cols": 80,
            "onData": "__CHANNEL__:5"
        });
        let launch = TerminalRequest::deserialize(&body).unwrap();
        assert_eq!(launch.id, "session");
        assert_eq!(launch.token, "launch-token");
        assert!(launch.mode == Mode::Codex);
        assert_eq!(launch.thread_id.as_deref(), Some("thread"));
        assert!(launch.fork);
        assert_eq!((launch.rows, launch.cols), (24, 80));
    }
}
