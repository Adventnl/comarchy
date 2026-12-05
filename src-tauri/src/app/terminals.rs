use super::session_events::Running;
use crate::{codex::CodexManager, platform::background, pty::PtyManager};
use tauri::{AppHandle, Manager};

#[tauri::command]
pub(super) async fn write_terminal(
    app: AppHandle,
    token: String,
    data: String,
) -> Result<(), String> {
    background(move || app.state::<PtyManager>().write(&token, &data)).await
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
pub(super) async fn stop_terminal(app: AppHandle, id: String) -> Result<(), String> {
    background(move || {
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
