use super::session_events::{Running, SessionEvent};
use crate::{codex::CodexManager, platform::background, pty::PtyManager};
use std::sync::atomic::Ordering;
use tauri::{AppHandle, Emitter, Manager};

#[tauri::command]
pub(super) async fn write_terminal(
    app: AppHandle,
    token: String,
    data: String,
) -> Result<(), String> {
    write_bytes(app, token, data.into_bytes()).await
}

pub(super) async fn write_bytes(
    app: AppHandle,
    token: String,
    data: Vec<u8>,
) -> Result<(), String> {
    background(move || {
        let running = app.state::<Running>();
        let _input = running.input.read().unwrap();
        super::power::allow_work(&app)?;
        app.state::<PtyManager>().write(&token, &data)?;
        running.activity.fetch_add(1, Ordering::Relaxed);
        Ok(())
    })
    .await
}

#[tauri::command]
pub(super) async fn resize_terminal(
    app: AppHandle,
    token: String,
    rows: u16,
    cols: u16,
) -> Result<(), String> {
    if !app
        .get_webview_window("main")
        .is_some_and(|window| window.is_visible().unwrap_or(false))
    {
        return Ok(());
    }
    resize(app, token, rows, cols).await
}

pub(super) async fn resize(
    app: AppHandle,
    token: String,
    rows: u16,
    cols: u16,
) -> Result<(), String> {
    background(move || app.state::<PtyManager>().resize(&token, rows, cols)).await
}

#[tauri::command]
pub(super) async fn terminal_foreground(app: AppHandle, token: String) -> Result<bool, String> {
    background(move || Ok(app.state::<PtyManager>().foreground_command(&token))).await
}

#[tauri::command]
pub(super) async fn stop_terminal(
    app: AppHandle,
    id: String,
    protect_prompt: bool,
    stop_program: Option<bool>,
) -> Result<bool, String> {
    background(move || {
        let running = app.state::<Running>();
        let _operation = running.operations.lock().unwrap();
        stop_locked(&app, &id, protect_prompt, stop_program.unwrap_or(false))
    })
    .await
}

pub(super) fn stop_locked(
    app: &AppHandle,
    id: &str,
    protect_prompt: bool,
    stop_program: bool,
) -> Result<bool, String> {
    let running = app.state::<Running>();
    if stop_program
        && protect_prompt
        && running
            .sessions
            .lock()
            .unwrap()
            .get(id)
            .is_some_and(|session| session.state.status.has_active_prompt())
    {
        return Ok(false);
    }
    if stop_program {
        app.state::<super::program_output::Programs>().stop(id)?;
    }
    let (token, mut state) = {
        let mut sessions = running.sessions.lock().unwrap();
        let Some(session) = sessions.get_mut(id) else {
            return Ok(true);
        };
        if protect_prompt && session.state.status.has_active_prompt() {
            return Ok(false);
        }
        session.closing = true;
        running.activity.fetch_add(1, Ordering::Relaxed);
        (session.token.clone(), session.state.clone())
    };
    app.state::<CodexManager>().close(id);
    let result = app.state::<PtyManager>().stop(&token);
    let mut sessions = running.sessions.lock().unwrap();
    if result.is_ok() {
        sessions.remove(id);
        state.status = crate::codex::Status::Idle;
        state.can_compose = false;
        state.message = None;
        running.set_exit(id, &token, &state);
        let _ = app.emit(
            "session-state",
            SessionEvent {
                id: id.into(),
                token,
                state,
                running: false,
            },
        );
    } else if let Some(session) = sessions.get_mut(id) {
        session.closing = false;
    }
    drop(sessions);
    result.map(|()| {
        super::lifecycle::check_background_exit(app);
        true
    })
}
