use std::sync::Mutex;
use tauri::{Emitter, Manager, Window, WindowEvent};

#[derive(Default)]
pub(super) struct KeepAwake(Mutex<State>);

#[derive(Default)]
struct State {
    enabled: bool,
    active: Option<Assertion>,
}

impl State {
    fn update(&mut self, focused: bool) -> Result<(), String> {
        if self.enabled && focused {
            if self.active.is_none() {
                self.active = Some(Assertion::start()?);
            }
        } else {
            self.active = None;
        }
        Ok(())
    }
}

#[tauri::command]
pub(super) async fn set_keep_awake(window: Window, enabled: bool) -> Result<(), String> {
    let (send, receive) = std::sync::mpsc::sync_channel(1);
    let handle = window.clone();
    window
        .run_on_main_thread(move || {
            let result = (|| {
                let focused = handle.is_focused().map_err(|err| err.to_string())?;
                let state = handle.state::<KeepAwake>();
                let mut state = state.0.lock().map_err(|err| err.to_string())?;
                state.enabled = enabled;
                let result = state.update(focused);
                if result.is_err() {
                    state.enabled = false;
                }
                result
            })();
            let _ = send.send(result);
        })
        .map_err(|err| err.to_string())?;
    crate::platform::background(move || receive.recv().map_err(|err| err.to_string())?).await
}

pub(super) fn window_event(window: &Window, event: &WindowEvent) {
    if window.label() != "main" {
        return;
    }
    let focused = match event {
        WindowEvent::Focused(focused) => *focused,
        WindowEvent::Destroyed => false,
        _ => return,
    };
    let state = window.state::<KeepAwake>();
    let mut state = state.0.lock().unwrap();
    if let Err(err) = state.update(focused) {
        state.enabled = false;
        let _ = window.emit("keep-awake-error", err);
    }
}

#[cfg(target_os = "macos")]
struct Assertion(std::process::Child);

#[cfg(not(target_os = "macos"))]
struct Assertion;

impl Assertion {
    fn start() -> Result<Self, String> {
        #[cfg(target_os = "macos")]
        {
            use std::process::{Command, Stdio};
            Command::new("/usr/bin/caffeinate")
                .args(["-d", "-i", "-w", &std::process::id().to_string()])
                .stdin(Stdio::null())
                .stdout(Stdio::null())
                .stderr(Stdio::null())
                .spawn()
                .map(Self)
                .map_err(|err| format!("Couldn’t keep the screen awake. {err}"))
        }
        #[cfg(target_os = "windows")]
        {
            if unsafe {
                SetThreadExecutionState(ES_CONTINUOUS | ES_SYSTEM_REQUIRED | ES_DISPLAY_REQUIRED)
            } == 0
            {
                return Err(format!(
                    "Couldn’t keep the screen awake. {}",
                    std::io::Error::last_os_error()
                ));
            }
            Ok(Self)
        }
        #[cfg(not(any(target_os = "macos", target_os = "windows")))]
        Err("Keep Awake is unavailable on this platform.".into())
    }
}

impl Drop for Assertion {
    fn drop(&mut self) {
        #[cfg(target_os = "macos")]
        {
            let _ = self.0.kill();
            let _ = self.0.wait();
        }
        #[cfg(target_os = "windows")]
        unsafe {
            SetThreadExecutionState(ES_CONTINUOUS);
        }
    }
}

#[cfg(target_os = "windows")]
const ES_CONTINUOUS: u32 = 0x80000000;
#[cfg(target_os = "windows")]
const ES_SYSTEM_REQUIRED: u32 = 1;
#[cfg(target_os = "windows")]
const ES_DISPLAY_REQUIRED: u32 = 2;

#[cfg(target_os = "windows")]
#[link(name = "kernel32")]
extern "system" {
    fn SetThreadExecutionState(flags: u32) -> u32;
}
