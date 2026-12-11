use tauri::{AppHandle, WebviewWindow};

#[cfg(target_os = "macos")]
mod mac {
    use std::ffi::{c_char, c_void, CStr, CString};
    use tauri::WebviewWindow;
    use tokio::sync::oneshot;

    type Callback = unsafe extern "C" fn(*mut c_void, *const c_char, bool);
    pub(super) type Operation = unsafe extern "C" fn(*const c_char, Callback, *mut c_void);

    extern "C" {
        pub(super) fn comarchy_request_microphone(
            unused: *const c_char,
            result: Callback,
            context: *mut c_void,
        );
        pub(super) fn comarchy_start_dictation(
            token: *const c_char,
            result: Callback,
            context: *mut c_void,
        );
        pub(super) fn comarchy_stop_dictation(
            token: *const c_char,
            result: Callback,
            context: *mut c_void,
        );
        pub(super) fn comarchy_cancel_dictation(token: *const c_char);
        pub(super) fn comarchy_clipboard_has_image() -> bool;
    }

    type Reply = oneshot::Sender<Result<String, String>>;

    unsafe extern "C" fn complete(context: *mut c_void, text: *const c_char, success: bool) {
        let reply = Box::from_raw(context.cast::<Reply>());
        let text = if text.is_null() {
            String::new()
        } else {
            CStr::from_ptr(text).to_string_lossy().into_owned()
        };
        let _ = reply.send(if success { Ok(text) } else { Err(text) });
    }

    pub(super) async fn run(
        window: WebviewWindow,
        token: String,
        operation: Operation,
    ) -> Result<String, String> {
        let token = CString::new(token).map_err(|error| error.to_string())?;
        let (send, receive) = oneshot::channel();
        window
            .run_on_main_thread(move || {
                let context = Box::into_raw(Box::new(send));
                unsafe { operation(token.as_ptr(), complete, context.cast()) };
            })
            .map_err(|error| error.to_string())?;
        receive.await.map_err(|error| error.to_string())?
    }

    pub(super) fn cancel(window: WebviewWindow, token: String) -> Result<(), String> {
        let token = CString::new(token).map_err(|error| error.to_string())?;
        window
            .run_on_main_thread(move || unsafe { comarchy_cancel_dictation(token.as_ptr()) })
            .map_err(|error| error.to_string())
    }
}

#[cfg(target_os = "macos")]
#[tauri::command]
pub(super) async fn request_microphone(window: WebviewWindow) -> Result<(), String> {
    mac::run(window, String::new(), mac::comarchy_request_microphone)
        .await
        .map(|_| ())
}

#[cfg(target_os = "macos")]
#[tauri::command]
pub(super) async fn open_full_disk_access() -> Result<(), String> {
    crate::platform::background(|| {
        let status = std::process::Command::new("/usr/bin/open")
            .arg("x-apple.systempreferences:com.apple.preference.security?Privacy_AllFiles")
            .status()
            .map_err(|error| error.to_string())?;
        if status.success() {
            return Ok(());
        }
        Err("Open System Settings → Privacy & Security → Full Disk Access.".into())
    })
    .await
}

#[tauri::command]
pub(super) async fn start_dictation(window: WebviewWindow, token: String) -> Result<(), String> {
    #[cfg(target_os = "macos")]
    return mac::run(window, token, mac::comarchy_start_dictation)
        .await
        .map(|_| ());
    #[cfg(not(target_os = "macos"))]
    {
        let _ = (window, token);
        Err("Dictation is available on macOS.".into())
    }
}

#[tauri::command]
pub(super) async fn stop_dictation(window: WebviewWindow, token: String) -> Result<String, String> {
    #[cfg(target_os = "macos")]
    return mac::run(window, token, mac::comarchy_stop_dictation).await;
    #[cfg(not(target_os = "macos"))]
    {
        let _ = (window, token);
        Err("Dictation is available on macOS.".into())
    }
}

#[tauri::command]
pub(super) async fn cancel_dictation(window: WebviewWindow, token: String) -> Result<(), String> {
    #[cfg(target_os = "macos")]
    return mac::cancel(window, token);
    #[cfg(not(target_os = "macos"))]
    {
        let _ = (window, token);
        Ok(())
    }
}

#[tauri::command]
pub(super) async fn clipboard_has_image(app: AppHandle) -> Result<bool, String> {
    #[cfg(target_os = "macos")]
    {
        let (send, receive) = tokio::sync::oneshot::channel();
        app.run_on_main_thread(move || {
            let _ = send.send(unsafe { mac::comarchy_clipboard_has_image() });
        })
        .map_err(|error| error.to_string())?;
        receive.await.map_err(|error| error.to_string())
    }
    #[cfg(not(target_os = "macos"))]
    {
        let _ = app;
        Ok(false)
    }
}
