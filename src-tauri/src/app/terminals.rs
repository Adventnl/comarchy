use super::session_events::Running;
use crate::{codex::CodexManager, platform::background, pty::PtyManager};
use std::sync::atomic::Ordering;
use tauri::{AppHandle, Manager};

#[tauri::command]
pub(super) async fn write_terminal(
    app: AppHandle,
    token: String,
    data: String,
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
) -> Result<bool, String> {
    background(move || {
        let running = app.state::<Running>();
        let _operation = running.operations.lock().unwrap();
        let token = {
            let mut sessions = running.sessions.lock().unwrap();
            let Some(session) = sessions.get_mut(&id) else {
                return Ok(true);
            };
            if protect_prompt && session.state.status.has_active_prompt() {
                return Ok(false);
            }
            session.closing = true;
            running.activity.fetch_add(1, Ordering::Relaxed);
            session.token.clone()
        };
        app.state::<CodexManager>().close(&id);
        let result = app.state::<PtyManager>().stop(&token);
        let mut sessions = running.sessions.lock().unwrap();
        if result.is_ok() {
            sessions.remove(&id);
        } else if let Some(session) = sessions.get_mut(&id) {
            session.closing = false;
        }
        result.map(|()| true)
    })
    .await
}
