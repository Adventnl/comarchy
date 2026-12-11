mod checkout;
mod workspace;

use super::{
    automation, commands, lifecycle, power, session_events::Running, terminal_launch, terminals,
};
use crate::{cli::Request, platform::background};
use serde::{de::DeserializeOwned, Serialize};
use serde_json::{json, Value};
use std::{path::Path, sync::atomic::Ordering};
use tauri::{AppHandle, Emitter, Manager};
use tauri_plugin_clipboard_manager::ClipboardExt;

pub(crate) async fn dispatch(app: &AppHandle, request: Request) -> Result<Value, String> {
    let command = request.command.as_str();
    crate::cli::validate(command, &request.params)?;
    let params = Params(request.params);
    let group = command.split_once(' ').map_or(command, |(group, _)| group);
    match group {
        "workspace" | "repo" | "settings" | "layout" => {
            workspace::dispatch(app, command, &params).await
        }
        "git" | "branch" | "worktree" | "files" | "clean" => {
            checkout::dispatch(app, command, &params).await
        }
        _ => dispatch_runtime(app, command, &params).await,
    }
}

pub(super) struct Params(Value);

impl Params {
    fn required<T: DeserializeOwned>(&self, key: &str) -> Result<T, String> {
        self.optional(key)?
            .ok_or_else(|| format!("Missing parameter {key}."))
    }

    fn optional<T: DeserializeOwned>(&self, key: &str) -> Result<Option<T>, String> {
        self.0
            .get(key)
            .map(|value| {
                serde_json::from_value(value.clone())
                    .map_err(|error| format!("Invalid {key}: {error}"))
            })
            .transpose()
    }

    fn flag(&self, key: &str) -> Result<bool, String> {
        Ok(self.optional(key)?.unwrap_or(false))
    }

    fn path(&self, key: &str) -> Result<String, String> {
        let path: String = self.required(key)?;
        if !Path::new(&path).is_absolute() {
            return Err(format!("{key} must be an absolute path."));
        }
        Ok(path)
    }

    fn parse<T: DeserializeOwned>(&self) -> Result<T, String> {
        serde_json::from_value(self.0.clone()).map_err(|error| error.to_string())
    }
}

fn ack(result: Result<(), String>) -> Result<Value, String> {
    result.map(|()| Value::Null)
}

fn value<T: Serialize>(result: T) -> Result<Value, String> {
    serde_json::to_value(result).map_err(|err| err.to_string())
}

async fn dispatch_runtime(app: &AppHandle, command: &str, p: &Params) -> Result<Value, String> {
    let id = || p.required::<String>("id");
    let generation = p.optional::<String>("generation")?;
    let token = || automation::token(app, &id()?, generation.as_deref());
    let force = || p.flag("force");
    match command {
        "app status" => value(json!({
            "version": env!("CARGO_PKG_VERSION"),
            "pid": std::process::id(),
            "visible": app.get_webview_window("main").is_some_and(|window| window.is_visible().unwrap_or(false)),
        })),
        "app show" => {
            let handle = app.clone();
            let (send, receive) = std::sync::mpsc::sync_channel(1);
            app.run_on_main_thread(move || {
                let _ = send.send(lifecycle::show_main(&handle).map_err(|error| error.to_string()));
            })
            .map_err(|err| err.to_string())?;
            ack(receive
                .recv_timeout(std::time::Duration::from_secs(10))
                .map_err(|err| err.to_string())?)
        }
        "app hide" => {
            if let Some(window) = app.get_webview_window("main") {
                window.hide().map_err(|err| err.to_string())?;
            }
            Ok(Value::Null)
        }
        "app quit" => {
            let running = app.state::<Running>();
            let _operation = running.operations.lock().unwrap();
            if !force()? && lifecycle::has_active_prompt(&running) {
                return Err("A Codex prompt is active. Pass --force to quit.".into());
            }
            running.quit.store(true, Ordering::Release);
            value(())
        }
        "agent start" => value(
            automation::start(app.clone(), terminal_launch::AGENT_ID.into(), p.parse()?).await?,
        ),
        "agent status" => {
            let terminal = automation::workspace_terminals(app.clone())
                .into_iter()
                .find(|snapshot| snapshot.terminal.id == terminal_launch::AGENT_ID);
            value(terminal)
        }
        "session list" => {
            let config = automation::config(app);
            let workspace: Option<String> = p.optional("workspace")?;
            if let Some(id) = &workspace {
                automation::workspace(&config, Some(id))?;
            }
            value(
                config
                    .sessions
                    .into_iter()
                    .filter(|session| {
                        workspace
                            .as_ref()
                            .is_none_or(|id| session.workspace_id == *id)
                    })
                    .collect::<Vec<_>>(),
            )
        }
        "session status" => {
            let id = id()?;
            let config = automation::config(app);
            let (session, _) = config.session_repository(&id)?;
            let terminal = automation::workspace_terminals(app.clone())
                .into_iter()
                .find(|snapshot| snapshot.terminal.id == id);
            value(json!({ "session": session, "terminal": terminal }))
        }
        "session new" => value(automation::new_session(app.clone(), p.parse()?).await?),
        "session close" => {
            let ids: Vec<String> = p.optional("ids")?.unwrap_or_default();
            if p.flag("all")? != ids.is_empty() {
                return Err("Pass session IDs or --all.".into());
            }
            let workspace: Option<String> = p.optional("workspace")?;
            let app = app.clone();
            let force = force()?;
            value(
                background(move || {
                    automation::close_sessions(&app, &ids, workspace.as_deref(), force)
                })
                .await?,
            )
        }
        "session move" => {
            let (id, cwd, force, app) = (id()?, p.path("cwd")?, force()?, app.clone());
            value(
                background(move || automation::move_session(&app, &id, Path::new(&cwd), force))
                    .await?,
            )
        }
        "session reorder" => value(automation::reorder(
            app,
            &id()?,
            &p.required::<String>("target")?,
        )?),
        "session select" | "session maximize" | "session restore" | "session view" => {
            let id = id()?;
            let config = automation::config(app);
            let (session, repo) = config.session_repository(&id)?;
            let mut tab: Option<String> = None;
            if command == "session view" {
                let view: String = p.required("tab")?;
                let title = match view.as_str() {
                    "terminal" => "Terminal",
                    "output" => "Output",
                    "explorer" => "Explorer",
                    "source-control" if !repo.plain_folder => "Source Control",
                    "branches" if !repo.plain_folder => "Branches",
                    _ => return Err("That view is unavailable for this session.".into()),
                };
                tab = Some(title.into());
            }
            if config.active_workspace != session.workspace_id {
                automation::edit(app, |config| {
                    config.active_workspace.clone_from(&session.workspace_id);
                    Ok(())
                })?;
            }
            let running = app.state::<Running>();
            let mut presentation = running.presentation.lock().unwrap();
            presentation.revision += 1;
            if command == "session restore" {
                presentation.maximized = None;
            } else {
                presentation.focused = Some(id.clone());
                if presentation
                    .maximized
                    .as_ref()
                    .is_some_and(|current| current != &id)
                {
                    presentation.maximized = None;
                }
                if command == "session maximize" {
                    presentation.maximized = Some(id.clone());
                }
            }
            if let Some(tab) = &tab {
                presentation.views.insert(id.clone(), tab.clone());
            }
            app.emit(
                "session-presentation",
                json!({"id": id, "action": command, "tab": tab, "revision": presentation.revision}),
            )
            .map_err(|err| err.to_string())?;
            value(())
        }
        #[cfg(target_os = "macos")]
        "browser open" => {
            let id = id()?;
            automation::config(app).session_repository(&id)?;
            let url = super::browser::web_url(&p.required::<String>("url")?)?;
            let selection = Params(json!({"id": id}));
            Box::pin(dispatch_runtime(app, "session select", &selection)).await?;
            Box::pin(dispatch_runtime(app, "app show", &Params(json!({})))).await?;
            ack(super::browser::open_from_cli(app, id, url).await)
        }
        #[cfg(not(target_os = "macos"))]
        "browser open" => Err("The workspace browser is available on macOS.".into()),
        "android start" => {
            let cwd = Path::new(&p.path("cwd")?)
                .canonicalize()
                .map_err(|error| error.to_string())?;
            let config = automation::config(app);
            let session = config
                .sessions
                .iter()
                .filter(|session| cwd.starts_with(&session.cwd))
                .max_by_key(|session| {
                    (
                        session.cwd.components().count(),
                        session.workspace_id == config.active_workspace,
                    )
                })
                .ok_or("Open this checkout in a Comarchy session first.")?;
            super::android_preview::start_from_cli(
                app.clone(),
                session.id.clone(),
                cwd,
                p.parse()?,
            )
            .await?;
            let selection = Params(json!({"id": session.id}));
            Box::pin(dispatch_runtime(app, "session select", &selection)).await?;
            Box::pin(dispatch_runtime(app, "app show", &Params(json!({})))).await?;
            value(json!({"session": session.id}))
        }
        "terminal list" => value(automation::workspace_terminals(app.clone())),
        "terminal start" => value(automation::start(app.clone(), id()?, p.parse()?).await?),
        "agent stop" | "terminal stop" => {
            let id = if command == "agent stop" {
                terminal_launch::AGENT_ID.into()
            } else {
                let id = id()?;
                automation::config(app).session_repository(&id)?;
                id
            };
            if !terminals::stop_terminal(app.clone(), id, !force()?, None).await? {
                return Err("A Codex prompt is active. Pass --force to stop it.".into());
            }
            Ok(Value::Null)
        }
        "terminal write" | "codex editor" => {
            if let Some(bytes) = p.optional::<Vec<u8>>("bytes")? {
                if p.0.get("text").is_some() {
                    return Err("Pass text or bytes.".into());
                }
                return ack(terminals::write_bytes(app.clone(), token()?, bytes).await);
            }
            let text = if command == "codex editor" {
                "\x07".into()
            } else {
                p.required("text")?
            };
            value(terminals::write_terminal(app.clone(), token()?, text).await?)
        }
        "terminal resize" => value(
            terminals::resize(
                app.clone(),
                token()?,
                p.required("rows")?,
                p.required("cols")?,
            )
            .await?,
        ),
        "terminal read" => value(automation::output(
            app,
            &id()?,
            p.optional("cursor")?,
            generation.as_deref(),
        )?),
        "terminal attach" => value(automation::output(
            app,
            &id()?,
            None,
            generation.as_deref(),
        )?),
        "terminal foreground" => {
            value(terminals::terminal_foreground(app.clone(), token()?).await?)
        }
        "codex send" => {
            let id = id()?;
            let thread = match p.optional("thread")? {
                Some(thread) => thread,
                None => automation::thread(app, &id)?,
            };
            value(commands::codex_send(app.clone(), id, p.required("text")?, thread).await?)
        }
        "codex history" => {
            let cwds: Vec<String> = p.optional("cwd")?.unwrap_or_default();
            if cwds.iter().any(|cwd| !Path::new(cwd).is_absolute()) {
                return Err("Conversation folders must be absolute paths.".into());
            }
            let cwds = if cwds.is_empty() {
                automation::config(app)
                    .workspaces
                    .into_iter()
                    .flat_map(|workspace| workspace.repositories)
                    .flat_map(|repo| std::iter::once(repo.path).chain(repo.history_paths))
                    .filter_map(|path| path.into_os_string().into_string().ok())
                    .collect()
            } else {
                cwds
            };
            value(
                commands::codex_history(
                    app.clone(),
                    cwds,
                    p.optional("query")?,
                    p.optional("cursor")?,
                )
                .await?,
            )
        }
        "codex inspect" => {
            value(commands::codex_inspect(app.clone(), p.required("thread")?).await?)
        }
        "codex can-resume" => value(
            terminal_launch::codex_can_resume(app.clone(), id()?, p.required("thread")?).await,
        ),
        "shutdown status" => value(power::shutdown_status(app.clone())),
        "shutdown on" | "shutdown off" => {
            power::set_shutdown_when_idle(app.clone(), command == "shutdown on")?;
            value(power::shutdown_status(app.clone()))
        }
        "clipboard read" => value(
            app.clipboard()
                .read_text()
                .map_err(|error| error.to_string())?,
        ),
        "clipboard write" => value(
            app.clipboard()
                .write_text(p.required::<String>("text")?)
                .map_err(|error| error.to_string())?,
        ),
        _ => Err(format!("Unknown command {command:?}.")),
    }
}
