use super::session_events::Running;
use crate::{
    checkout::watch::CheckoutWatches, codex::CodexManager, pty::PtyManager,
    workspace::WorkspaceStore,
};
use std::sync::atomic::Ordering;
use tauri::{
    menu::Menu, App, AppHandle, Emitter, Manager, RunEvent, WebviewWindowBuilder, Window,
    WindowEvent,
};
use tauri_plugin_notification::NotificationExt;

pub(super) fn show_main(app: &AppHandle) -> tauri::Result<()> {
    let window = match app.get_webview_window("main") {
        Some(window) => window,
        None => {
            let config = app
                .config()
                .app
                .windows
                .iter()
                .find(|window| window.label == "main")
                .ok_or(tauri::Error::WindowNotFound)?;
            WebviewWindowBuilder::from_config(app, config)?.build()?
        }
    };
    window.show()?;
    app.state::<Running>()
        .quit_when_idle
        .store(false, Ordering::Release);
    let _ = window.unminimize();
    let _ = window.set_focus();
    Ok(())
}

pub(super) fn application_menu(app: &AppHandle) -> tauri::Result<Menu<tauri::Wry>> {
    let menu = Menu::default(app)?;
    #[cfg(target_os = "macos")]
    {
        use tauri::menu::{MenuItem, SubmenuBuilder, WINDOW_SUBMENU_ID};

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

        // The workspace handles terminal closing.
        menu.remove_at(1)?;
        if let Some(window) = menu
            .get(WINDOW_SUBMENU_ID)
            .and_then(|item| item.as_submenu().cloned())
        {
            if let Some(close) = window.items()?.last() {
                window.remove(close)?;
            }
        }
    }
    Ok(menu)
}

pub(super) fn has_active_prompt(running: &Running) -> bool {
    running
        .sessions
        .lock()
        .unwrap()
        .values()
        .any(|session| !session.closing && session.state.status.has_active_prompt())
}

pub(super) fn request_quit(app: &AppHandle) {
    if !app.state::<Running>().quit.swap(true, Ordering::AcqRel) {
        app.exit(0);
    }
}

pub(super) fn check_background_exit(app: &AppHandle) {
    if !app
        .state::<Running>()
        .quit_when_idle
        .load(Ordering::Acquire)
    {
        return;
    }
    let handle = app.clone();
    let _ = app.run_on_main_thread(move || {
        let running = handle.state::<Running>();
        if running.quit_when_idle.load(Ordering::Acquire) && !has_active_prompt(&running) {
            request_quit(&handle);
        }
    });
}

pub(super) fn setup(
    app: &mut App,
    config: Option<std::path::PathBuf>,
    show: bool,
) -> Result<(), Box<dyn std::error::Error>> {
    let config = match config {
        Some(path) => path,
        None => app.path().app_config_dir()?.join("workspace.json"),
    };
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
                let _ = show_main(&app);
                let _ = app.emit("focus-session", id);
            });
        }
    })?;
    if show {
        show_main(app.handle())?;
    }
    Ok(())
}

pub(super) fn on_window_event(window: &Window, event: &WindowEvent) {
    super::keep_awake::window_event(window, event);
    #[cfg(target_os = "macos")]
    if window.label() == "main" && matches!(event, WindowEvent::Destroyed) {
        super::browser::close();
    }
    let WindowEvent::CloseRequested { api, .. } = event else {
        return;
    };
    let running = window.state::<Running>();
    if window.label() != "main" || running.quit.load(Ordering::Acquire) {
        return;
    }
    api.prevent_close();
    running.quit_when_idle.store(true, Ordering::Release);
    if !has_active_prompt(&running) {
        request_quit(window.app_handle());
    } else if window.hide().is_err() {
        running.quit_when_idle.store(false, Ordering::Release);
    }
}

pub(super) fn on_run_event(app: &AppHandle, event: RunEvent) {
    match event {
        #[cfg(target_os = "macos")]
        RunEvent::Reopen { .. } => {
            let _ = show_main(app);
        }
        RunEvent::Exit => {
            app.state::<Running>().quit.store(true, Ordering::Release);
            app.state::<super::android_preview::AndroidPreviews>()
                .shutdown();
            app.state::<super::program_output::Programs>().shutdown();
            app.state::<CheckoutWatches>().shutdown();
            app.state::<CodexManager>().shutdown();
            app.state::<PtyManager>().shutdown();
        }
        _ => {}
    }
}
