use crate::{
    codex::{LiveState, Status},
    workspace::{Config, WorkspaceStore},
};
use serde::Serialize;
use std::{
    collections::HashMap,
    sync::{
        atomic::{AtomicBool, AtomicU64, Ordering},
        Mutex, RwLock,
    },
};
use tauri::{AppHandle, Emitter, Manager};
use tauri_plugin_notification::NotificationExt;

#[derive(Default)]
pub(super) struct Running {
    pub(super) operations: Mutex<()>,
    pub(super) input: RwLock<()>,
    pub(super) activity: AtomicU64,
    pub(super) sessions: Mutex<HashMap<String, RunningSession>>,
    pub(super) output:
        Mutex<HashMap<String, std::sync::Arc<Mutex<super::terminal_output::TerminalOutput>>>>,
    pub(super) presentation: Mutex<Presentation>,
    pub(super) quit_when_idle: AtomicBool,
    pub(super) quit: AtomicBool,
}

#[derive(Clone, Default, Serialize)]
pub(super) struct Presentation {
    pub revision: u64,
    pub focused: Option<String>,
    pub maximized: Option<String>,
    pub views: HashMap<String, String>,
}

impl Running {
    pub(super) fn set_exit(&self, id: &str, token: &str, state: &LiveState) {
        if let Some(output) = self.output.lock().unwrap().get(id) {
            let mut output = output.lock().unwrap();
            if output.info.token == token {
                output.final_state = Some(state.clone());
            }
        }
    }

    pub(super) fn retain_sessions(&self, app: &AppHandle, config: &Config) {
        app.state::<super::android_preview::AndroidPreviews>()
            .retain_sessions(config);
        app.state::<super::program_output::Programs>()
            .retain_sessions(config);
        self.output.lock().unwrap().retain(|id, _| {
            id == super::terminal_launch::AGENT_ID
                || config.sessions.iter().any(|session| &session.id == id)
        });
        let mut presentation = self.presentation.lock().unwrap();
        let contains = |id: &str| config.sessions.iter().any(|session| session.id == id);
        presentation.views.retain(|id, _| contains(id));
        if presentation
            .focused
            .as_deref()
            .is_some_and(|id| !contains(id))
        {
            presentation.focused = None;
        }
        if presentation
            .maximized
            .as_deref()
            .is_some_and(|id| !contains(id))
        {
            presentation.maximized = None;
        }
    }

    pub(super) fn receives_updates(&self, id: &str, token: &str) -> bool {
        self.sessions.lock().is_ok_and(|sessions| {
            sessions
                .get(id)
                .is_some_and(|session| session.token == token && !session.closing)
        })
    }
}

#[cfg(target_os = "macos")]
#[derive(Clone, Copy)]
pub(super) enum Job {
    Codex,
    Shell,
    Setup,
}

pub(super) struct RunningSession {
    #[cfg(target_os = "macos")]
    pub(super) job: Job,
    pub(super) token: String,
    pub(super) state: LiveState,
    pub(super) closing: bool,
}

#[derive(Clone, Serialize)]
pub(super) struct SessionEvent {
    pub id: String,
    pub token: String,
    pub state: LiveState,
    pub running: bool,
}

pub(super) fn publish(app: &AppHandle, id: &str, token: &str, state: LiveState, running: bool) {
    let manager = app.state::<Running>();
    let mut sessions = manager.sessions.lock().unwrap();
    let Some(session) = sessions
        .get_mut(id)
        .filter(|session| session.token == token)
    else {
        return;
    };
    if session.closing {
        return;
    }
    if session.state == state && running {
        return;
    }
    if state.thread_id.is_some() {
        app.state::<WorkspaceStore>()
            .set_thread(id, state.saved_thread_id.as_deref());
    }
    let changed = session.state.status != state.status || session.state.turn_id != state.turn_id;
    let status = state.status;
    let prompt_ended =
        session.state.status.has_active_prompt() && (!running || !status.has_active_prompt());
    if changed || !running {
        manager.activity.fetch_add(1, Ordering::Relaxed);
    }
    session.state = state.clone();
    if !running {
        manager.set_exit(id, token, &state);
    }
    let _ = app.emit(
        "session-state",
        SessionEvent {
            id: id.into(),
            token: token.into(),
            state,
            running,
        },
    );
    if changed {
        notify(app, id, status);
    }
    if !running {
        sessions.remove(id);
    }
    drop(sessions);
    if prompt_ended {
        super::lifecycle::check_background_exit(app);
    }
}

fn notify(app: &AppHandle, id: &str, status: Status) {
    let notification = app.state::<WorkspaceStore>().read(|config| {
        let preferences = &config.preferences;
        let body = match status {
            #[cfg(unix)]
            Status::NeedsApproval if preferences.notify_approval => "Needs approval",
            #[cfg(unix)]
            Status::NeedsInput if preferences.notify_input => "Needs input",
            #[cfg(unix)]
            Status::Finished if preferences.notify_finished => "Turn finished",
            Status::Error if preferences.notify_error => "Session error",
            Status::Disconnected if preferences.notify_disconnected => "Terminal disconnected",
            _ => return None,
        };
        let session = config.sessions.iter().find(|session| session.id == id)?;
        Some((session.name.clone(), body))
    });
    if let Some((name, body)) = notification {
        let _ = app
            .notification()
            .builder()
            .title(name)
            .body(body)
            .extra("sessionId", id)
            .show();
    }
}

pub(super) fn terminal_exit(
    app: &AppHandle,
    id: &str,
    token: &str,
    status: portable_pty::ExitStatus,
) {
    let manager = app.state::<Running>();
    let (thread_id, saved_thread_id, turn_id) = {
        let sessions = manager.sessions.lock().unwrap();
        let Some(session) = sessions.get(id).filter(|session| session.token == token) else {
            return;
        };
        (
            session.state.thread_id.clone(),
            session.state.saved_thread_id.clone(),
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
            saved_thread_id,
            turn_id,
            message,
            can_compose: false,
            question_requests: Vec::new(),
        },
        false,
    );
}
