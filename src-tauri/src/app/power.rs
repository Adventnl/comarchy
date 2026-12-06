use crate::codex::CodexManager;
use serde::Serialize;
use std::sync::Mutex;
use tauri::{AppHandle, Emitter, Manager};

#[derive(Clone, Default, Eq, PartialEq, Serialize)]
#[serde(tag = "phase", rename_all = "camelCase")]
pub(super) enum ShutdownStatus {
    #[default]
    Off,
    #[cfg(target_os = "macos")]
    Preparing,
    #[cfg(target_os = "macos")]
    Waiting { active: usize },
    #[cfg(target_os = "macos")]
    Blocked,
    #[cfg(target_os = "macos")]
    Countdown { seconds: u64 },
    #[cfg(target_os = "macos")]
    Requested,
    #[cfg(target_os = "macos")]
    Failed { message: String },
}

#[derive(Default)]
pub(super) struct Shutdown {
    state: Mutex<ShutdownState>,
}

#[derive(Default)]
struct ShutdownState {
    status: ShutdownStatus,
    #[cfg(target_os = "macos")]
    generation: u64,
}

impl Shutdown {
    pub(super) fn requested(&self) -> bool {
        #[cfg(target_os = "macos")]
        {
            self.state.lock().unwrap().status == ShutdownStatus::Requested
        }
        #[cfg(not(target_os = "macos"))]
        false
    }
}

impl ShutdownState {
    fn publish(&mut self, app: &AppHandle, status: ShutdownStatus) {
        if self.status != status {
            self.status = status;
            let _ = app.emit("shutdown-status", &self.status);
        }
    }
}

pub(super) fn allow_work(app: &AppHandle) -> Result<(), String> {
    if app.state::<Shutdown>().requested() {
        return Err("macOS is shutting down.".into());
    }
    Ok(())
}

#[tauri::command]
pub(super) fn shutdown_status(app: AppHandle) -> ShutdownStatus {
    app.state::<Shutdown>().state.lock().unwrap().status.clone()
}

#[tauri::command]
pub(super) fn set_shutdown_when_idle(app: AppHandle, enabled: bool) -> Result<(), String> {
    let shutdown = app.state::<Shutdown>();
    let mut state = shutdown.state.lock().unwrap();
    #[cfg(target_os = "macos")]
    {
        use ShutdownStatus::*;
        if state.status == Requested {
            return Err("macOS is already shutting down.".into());
        }
        if enabled && matches!(state.status, Off | Failed { .. }) {
            state.generation += 1;
            let generation = state.generation;
            state.publish(&app, Preparing);
            app.state::<CodexManager>().set_unattended(true);
            let handle = app.clone();
            std::thread::spawn(move || mac::monitor(handle, generation));
            return Ok(());
        }
    }
    if enabled {
        #[cfg(target_os = "macos")]
        return Ok(());
        #[cfg(not(target_os = "macos"))]
        return Err("Automatic shutdown is available on macOS.".into());
    }
    #[cfg(target_os = "macos")]
    {
        state.generation += 1;
    }
    app.state::<CodexManager>().set_unattended(false);
    state.publish(&app, ShutdownStatus::Off);
    Ok(())
}

#[cfg(target_os = "macos")]
mod mac;
