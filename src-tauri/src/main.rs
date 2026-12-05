#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod checkout;
mod codex;
mod pty;
mod workspace;

use checkout::CheckoutState;
use codex::{CodexManager, HistoryPage, HistoryThread, LiveState, Status};
use pty::{find_codex, find_shell, Launch, PtyManager};
use serde::{Deserialize, Serialize};
use std::{
    collections::{HashMap, HashSet},
    ffi::OsString,
    path::PathBuf,
    sync::{
        atomic::{AtomicBool, Ordering},
        Arc, Mutex,
    },
};
use tauri::{
    ipc::{Channel, InvokeResponseBody},
    menu::Menu,
    AppHandle, Emitter, Manager, RunEvent, State, WindowEvent,
};
use tauri_plugin_dialog::{DialogExt, MessageDialogButtons, MessageDialogKind};
use tauri_plugin_notification::NotificationExt;
use workspace::{Config, Preferences, WorkspaceStore};

#[derive(Default)]
struct Running {
    operations: Mutex<()>,
    sessions: Mutex<HashMap<String, RunningSession>>,
    confirming_quit: AtomicBool,
    quit: AtomicBool,
}

struct RunningSession {
    token: String,
    state: LiveState,
    running: bool,
    closing: bool,
}

#[derive(Clone, Serialize)]
struct SessionEvent {
    id: String,
    state: LiveState,
    running: bool,
}

#[derive(Deserialize, Copy, Clone, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
enum Mode {
    Codex,
    Shell,
    Setup,
}

#[tauri::command]
fn workspace_load(store: State<'_, WorkspaceStore>) -> Config {
    store.get()
}

#[tauri::command]
async fn workspace_save(app: AppHandle, config: Config) -> Result<(), String> {
    blocking(move || app.state::<WorkspaceStore>().save(config)).await
}

async fn blocking<T: Send + 'static>(
    work: impl FnOnce() -> Result<T, String> + Send + 'static,
) -> Result<T, String> {
    tauri::async_runtime::spawn_blocking(work)
        .await
        .map_err(|error| error.to_string())?
}

fn installed_codex(preferences: &Preferences) -> Result<PathBuf, String> {
    let custom = preferences.codex_path.trim();
    find_codex((!custom.is_empty()).then_some(custom))
}

fn publish(app: &AppHandle, id: &str, token: &str, state: LiveState, running: bool) {
    let manager = app.state::<Running>();
    let mut sessions = manager.sessions.lock().unwrap();
    let Some(session) = sessions
        .get_mut(id)
        .filter(|session| session.token == token)
    else {
        return;
    };
    if !session.running || session.closing {
        return;
    }
    let prior = session.state.status;
    let prior_turn = session.state.turn_id.clone();
    if session.state == state && session.running == running {
        return;
    }
    if let Some(thread) = &state.thread_id {
        if let Err(error) = app.state::<WorkspaceStore>().set_thread(id, thread) {
            let _ = app.emit(
                "workspace-error",
                format!("Could not save the conversation ID: {error}"),
            );
        }
    }
    session.state = state.clone();
    session.running = running;
    let _ = app.emit(
        "session-state",
        SessionEvent {
            id: id.into(),
            state: state.clone(),
            running,
        },
    );
    if prior != state.status || prior_turn != state.turn_id {
        notify(app, id, state.status);
    }
}

fn notify(app: &AppHandle, id: &str, status: Status) {
    let config = app.state::<WorkspaceStore>().get();
    let preferences = &config.preferences;
    let body = match status {
        Status::NeedsApproval if preferences.notify_approval => "Needs approval",
        Status::NeedsInput if preferences.notify_input => "Needs input",
        Status::Finished if preferences.notify_finished => "Turn finished",
        Status::Error if preferences.notify_error => "Session error",
        Status::Disconnected if preferences.notify_disconnected => "Terminal disconnected",
        _ => return,
    };
    if let Some(session) = config.sessions.iter().find(|session| session.id == id) {
        let _ = app
            .notification()
            .builder()
            .title(&session.name)
            .body(body)
            .extra("sessionId", id)
            .show();
    }
}

fn terminal_exit(app: &AppHandle, id: &str, token: &str, status: portable_pty::ExitStatus) {
    let manager = app.state::<Running>();
    let (thread_id, turn_id) = {
        let sessions = manager.sessions.lock().unwrap();
        let Some(session) = sessions.get(id).filter(|session| session.token == token) else {
            return;
        };
        (
            session.state.thread_id.clone(),
            session.state.turn_id.clone(),
        )
    };
    let (state, message) = if status.success() {
        (Status::Idle, Some("Process exited.".into()))
    } else if status.signal().is_some() {
        (
            Status::Disconnected,
            Some(format!("Terminal exited: {status}")),
        )
    } else {
        (
            Status::Error,
            Some(format!("Process exited with code {}.", status.exit_code())),
        )
    };
    publish(
        app,
        id,
        token,
        LiveState {
            status: state,
            thread_id,
            turn_id,
            message,
            can_compose: false,
        },
        false,
    );
}

#[tauri::command]
#[allow(clippy::too_many_arguments)]
async fn start_terminal(
    app: AppHandle,
    id: String,
    token: String,
    mode: Mode,
    thread_id: Option<String>,
    fork: bool,
    rows: u16,
    cols: u16,
    on_data: Channel<InvokeResponseBody>,
) -> Result<(), String> {
    blocking(move || {
        let running = app.state::<Running>();
        let _operation = running.operations.lock().unwrap();
        if running.quit.load(Ordering::Acquire) {
            return Err("Comarchy is quitting.".into());
        }

        let config = app.state::<WorkspaceStore>().get();
        let session = config
            .sessions
            .iter()
            .find(|session| session.id == id)
            .ok_or("Session no longer exists.")?;
        let repository = config
            .workspaces
            .iter()
            .find(|item| item.id == session.workspace_id)
            .and_then(|item| {
                item.repositories
                    .iter()
                    .find(|repo| repo.id == session.repo_id)
            })
            .ok_or("Repository no longer exists.")?;
        let cwd = workspace::same_checkout_family(&repository.path, &session.cwd)?;
        let environment = workspace::environment(&repository.settings, &cwd)?;
        let ptys = app.state::<PtyManager>();
        if uuid::Uuid::parse_str(&token).is_err() {
            return Err("Invalid terminal launch ID.".into());
        }
        if running
            .sessions
            .lock()
            .unwrap()
            .get(&id)
            .is_some_and(|session| ptys.contains(&session.token))
        {
            return Err("This terminal is already running.".into());
        }
        if running
            .sessions
            .lock()
            .unwrap()
            .values()
            .filter(|entry| entry.running)
            .count()
            >= 6
        {
            return Err(
                "Stop a terminal before opening another. Six terminals can run at once.".into(),
            );
        }
        if thread_id
            .as_deref()
            .is_some_and(|thread| uuid::Uuid::parse_str(thread).is_err())
        {
            return Err("Invalid conversation ID.".into());
        }

        let (program, mut args): (PathBuf, Vec<OsString>) = match mode {
            Mode::Codex => {
                let command = thread_id
                    .as_ref()
                    .map(|_| if fork { "fork" } else { "resume" });
                (
                    installed_codex(&config.preferences)?,
                    command.into_iter().map(Into::into).collect(),
                )
            }
            Mode::Shell => (find_shell(), vec!["-l".into()]),
            Mode::Setup => {
                if repository.settings.setup_program.is_empty() {
                    return Err("Set the setup executable in repository settings.".into());
                }
                (
                    PathBuf::from(&repository.settings.setup_program),
                    repository
                        .settings
                        .setup_args
                        .iter()
                        .map(Into::into)
                        .collect(),
                )
            }
        };
        let checkout = app.state::<CheckoutState>();
        let lease = if mode == Mode::Codex {
            checkout.protect(&cwd)?
        } else {
            checkout.protect_shell(&cwd)?
        };
        running.sessions.lock().unwrap().insert(
            id.clone(),
            RunningSession {
                token: token.clone(),
                state: LiveState::default(),
                running: true,
                closing: false,
            },
        );
        let codex = app.state::<CodexManager>();
        if mode == Mode::Codex {
            // Without an explicit directory, a remote TUI uses the server's working directory.
            args.extend(["--cd".into(), cwd.as_os_str().to_owned()]);
            let route = if config.preferences.structured && environment.is_empty() {
                let app = app.clone();
                let event_id = id.clone();
                let token = token.clone();
                codex.open(
                    &program,
                    &id,
                    &cwd,
                    Arc::new(move |state| publish(&app, &event_id, &token, state, true)),
                )
            } else {
                Err(if environment.is_empty() {
                    "Structured session status is off.".into()
                } else {
                    "This checkout uses its own environment.".into()
                })
            };
            match route {
                Ok(endpoint) => args.extend(["--remote".into(), endpoint.into()]),
                Err(reason) => {
                    if supports_standalone(&program) {
                        args.push("--no-daemon".into());
                    }
                    publish(
                        &app,
                        &id,
                        &token,
                        LiveState {
                            status: Status::Unknown,
                            message: Some(reason),
                            ..LiveState::default()
                        },
                        true,
                    );
                }
            }
            if let Some(thread) = thread_id {
                args.push(thread.into());
            }
        }
        let launch = Launch {
            program,
            args,
            cwd,
            rows,
            cols,
            env: environment
                .into_iter()
                .map(|(key, value)| (key.into(), value.into()))
                .collect(),
        };
        let exit_app = app.clone();
        let exit_id = id.clone();
        let exit_token = token.clone();
        if let Err(error) = ptys.start(token.clone(), launch, on_data, move |status| {
            let matches = exit_app
                .state::<Running>()
                .sessions
                .lock()
                .unwrap()
                .get(&exit_id)
                .is_some_and(|session| session.token == exit_token && !session.closing);
            if matches {
                exit_app.state::<CodexManager>().close(&exit_id);
            }
            terminal_exit(&exit_app, &exit_id, &exit_token, status);
            drop(lease);
        }) {
            running.sessions.lock().unwrap().remove(&id);
            codex.close(&id);
            return Err(error);
        }
        Ok(())
    })
    .await
}

fn supports_standalone(program: &std::path::Path) -> bool {
    std::process::Command::new(program)
        .arg("--help")
        .env("PATH", pty::gui_path())
        .output()
        .is_ok_and(|output| {
            output.status.success()
                && String::from_utf8_lossy(&output.stdout).contains("--no-daemon")
        })
}

#[tauri::command]
async fn write_terminal(app: AppHandle, token: String, data: String) -> Result<(), String> {
    blocking(move || app.state::<PtyManager>().write(&token, &data)).await
}

#[tauri::command]
async fn resize_terminal(
    app: AppHandle,
    token: String,
    rows: u16,
    cols: u16,
) -> Result<(), String> {
    blocking(move || app.state::<PtyManager>().resize(&token, rows, cols)).await
}

#[tauri::command]
async fn stop_terminal(app: AppHandle, id: String) -> Result<(), String> {
    blocking(move || {
        let running = app.state::<Running>();
        let _operation = running.operations.lock().unwrap();
        let token = running
            .sessions
            .lock()
            .unwrap()
            .get_mut(&id)
            .map(|session| {
                session.closing = true;
                session.token.clone()
            });
        app.state::<CodexManager>().close(&id);
        let result = token.map_or(Ok(()), |token| app.state::<PtyManager>().stop(&token));
        let mut sessions = running.sessions.lock().unwrap();
        if result.is_ok() {
            sessions.remove(&id);
        } else if let Some(session) = sessions.get_mut(&id) {
            session.closing = false;
        }
        result
    })
    .await
}

#[tauri::command]
async fn codex_send(
    app: AppHandle,
    id: String,
    text: String,
    expected_thread_id: String,
) -> Result<(), String> {
    blocking(move || {
        app.state::<CodexManager>()
            .send(&id, &text, &expected_thread_id)
    })
    .await
}

#[tauri::command]
async fn codex_history(
    app: AppHandle,
    cwds: Vec<String>,
    search: Option<String>,
    cursor: Option<String>,
) -> Result<HistoryPage, String> {
    blocking(move || {
        let preferences = app.state::<WorkspaceStore>().get().preferences;
        let paths: HashSet<_> = cwds.into_iter().filter(|cwd| !cwd.is_empty()).collect();
        app.state::<CodexManager>().history(
            &installed_codex(&preferences)?,
            &paths.into_iter().collect::<Vec<_>>(),
            search.as_deref(),
            cursor.as_deref(),
        )
    })
    .await
}

#[tauri::command]
async fn codex_inspect(app: AppHandle, thread_id: String) -> Result<HistoryThread, String> {
    blocking(move || {
        let preferences = app.state::<WorkspaceStore>().get().preferences;
        app.state::<CodexManager>()
            .inspect(&installed_codex(&preferences)?, &thread_id)
    })
    .await
}

fn show_main(app: &AppHandle) {
    if let Some(window) = app.get_webview_window("main") {
        let _ = window.show();
        let _ = window.unminimize();
        let _ = window.set_focus();
    }
}

fn application_menu(app: &AppHandle) -> tauri::Result<Menu<tauri::Wry>> {
    let menu = Menu::default(app)?;
    #[cfg(target_os = "macos")]
    {
        use tauri::menu::{MenuItem, SubmenuBuilder};

        let quit = MenuItem::with_id(
            app,
            "quit-comarchy",
            "Quit Comarchy",
            true,
            Some("CmdOrCtrl+Q"),
        )?;
        let application = SubmenuBuilder::new(app, "Comarchy")
            .about(None)
            .separator()
            .services()
            .separator()
            .hide()
            .hide_others()
            .separator()
            .item(&quit)
            .build()?;
        if let Some(default_application) = menu.items()?.first() {
            menu.remove(default_application)?;
        }
        menu.insert(&application, 0)?;
    }
    Ok(menu)
}

fn has_running_terminals(running: &Running) -> bool {
    running
        .sessions
        .lock()
        .unwrap()
        .values()
        .any(|session| session.running)
}

fn request_quit(app: &AppHandle) {
    let running = app.state::<Running>();
    if !has_running_terminals(&running) {
        running.quit.store(true, Ordering::Release);
        app.exit(0);
        return;
    }
    if running.confirming_quit.swap(true, Ordering::AcqRel) {
        return;
    }
    show_main(app);
    let app = app.clone();
    let mut confirmation = app
        .dialog()
        .message("Quit Comarchy and stop the running terminals?")
        .title("Quit Comarchy")
        .kind(MessageDialogKind::Warning)
        .buttons(MessageDialogButtons::OkCancelCustom(
            "Quit".into(),
            "Cancel".into(),
        ));
    if let Some(window) = app.get_webview_window("main") {
        confirmation = confirmation.parent(&window);
    }
    confirmation.show(move |quit| {
        let running = app.state::<Running>();
        running.confirming_quit.store(false, Ordering::Release);
        if quit {
            running.quit.store(true, Ordering::Release);
            app.exit(0);
        }
    });
}

fn main() {
    codex::run_supervisor_if_requested();
    let app = tauri::Builder::default()
        .menu(application_menu)
        .on_menu_event(|app, event| {
            if event.id() == "quit-comarchy" {
                request_quit(app);
            }
        })
        .plugin(tauri_plugin_dialog::init())
        .plugin(tauri_plugin_clipboard_manager::init())
        .plugin(tauri_plugin_notification::init())
        .manage(Running::default())
        .manage(CheckoutState::default())
        .manage(PtyManager::default())
        .manage(CodexManager::default())
        .setup(|app| {
            let config = app.path().app_config_dir()?.join("workspace.json");
            let store = WorkspaceStore::open(config).map_err(std::io::Error::other)?;
            app.manage(store);
            let handle = app.handle().clone();
            app.notification().on_action(move |event| {
                if let Some(id) = event
                    .notification()
                    .and_then(|notification| notification.extra().get("sessionId"))
                    .and_then(|id| id.as_str())
                {
                    let app = handle.clone();
                    let id = id.to_owned();
                    let _ = handle.run_on_main_thread(move || {
                        show_main(&app);
                        let _ = app.emit("focus-session", id);
                    });
                }
            })?;
            Ok(())
        })
        .on_window_event(|window, event| {
            if let WindowEvent::CloseRequested { api, .. } = event {
                if !window.state::<Running>().quit.load(Ordering::Acquire) {
                    api.prevent_close();
                    let _ = window.hide();
                }
            }
        })
        .invoke_handler(tauri::generate_handler![
            workspace_load,
            workspace_save,
            start_terminal,
            write_terminal,
            resize_terminal,
            stop_terminal,
            codex_send,
            codex_history,
            codex_inspect,
            checkout::repository_root,
            checkout::checkout_branch,
            checkout::checkout_status,
            checkout::checkout_git,
            checkout::checkout_worktrees,
            checkout::checkout_worktree_create,
            checkout::checkout_worktree_remove,
            checkout::checkout_tree,
            checkout::checkout_search,
            checkout::checkout_preview,
            checkout::checkout_reveal,
            checkout::checkout_watch,
            checkout::checkout_unwatch,
        ])
        .build(tauri::generate_context!())
        .expect("failed to start Comarchy");

    app.run(|app, event| match event {
        #[cfg(target_os = "macos")]
        RunEvent::Reopen { .. } => show_main(app),
        RunEvent::ExitRequested { api, .. } => {
            let running = app.state::<Running>();
            if !running.quit.load(Ordering::Acquire) && has_running_terminals(&running) {
                api.prevent_exit();
                request_quit(app);
            }
        }
        RunEvent::Exit => {
            app.state::<Running>().quit.store(true, Ordering::Release);
            app.state::<CodexManager>().shutdown();
            app.state::<PtyManager>().shutdown();
        }
        _ => {}
    });
}
