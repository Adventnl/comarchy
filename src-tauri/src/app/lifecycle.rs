use super::session_events::Running;
use crate::{
    checkout::watch::CheckoutWatches, codex::CodexManager, pty::PtyManager,
    workspace::WorkspaceStore,
};
use std::sync::atomic::Ordering;
use tauri::{menu::Menu, App, AppHandle, Emitter, Manager, RunEvent, Window, WindowEvent};
use tauri_plugin_dialog::{DialogExt, MessageDialogButtons, MessageDialogKind};
use tauri_plugin_notification::NotificationExt;

fn show_main(app: &AppHandle) {
    if let Some(window) = app.get_webview_window("main") {
        let _ = window.show();
        let _ = window.unminimize();
        let _ = window.set_focus();
    }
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

        // Leave Command-W to the workspace, which knows which terminal is selected.
        menu.remove_at(1)?;
        let close_window = MenuItem::with_id(
            app,
            "close-comarchy-window",
            "Close Window",
            true,
            Some("CmdOrCtrl+Shift+W"),
        )?;
        let file = SubmenuBuilder::new(app, "File")
            .item(&close_window)
            .build()?;
        menu.insert(&file, 1)?;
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

fn has_active_prompt(running: &Running) -> bool {
    running
        .sessions
        .lock()
        .unwrap()
        .values()
        .any(|session| !session.closing && session.state.status.has_active_prompt())
}

pub(super) fn request_quit(app: &AppHandle) {
    request_exit(app, "Quit Comarchy", "Quit");
}

pub(super) fn close_window(app: &AppHandle) {
    if let Some(window) = app.get_webview_window("main") {
        let _ = window.close();
    }
}

fn request_exit(app: &AppHandle, title: &'static str, action: &'static str) {
    let running = app.state::<Running>();
    if running.quit.load(Ordering::Acquire) || running.confirming_quit.swap(true, Ordering::AcqRel)
    {
        return;
    }
    if !has_active_prompt(&running) {
        running.quit.store(true, Ordering::Release);
        app.exit(0);
        return;
    }
    show_main(app);
    let app = app.clone();
    let mut confirmation = app
        .dialog()
        .message("A Codex prompt is still active. Closing will stop it.")
        .title(title)
        .kind(MessageDialogKind::Warning)
        .buttons(MessageDialogButtons::OkCancelCustom(
            action.into(),
            "Cancel".into(),
        ));
    if let Some(window) = app.get_webview_window("main") {
        confirmation = confirmation.parent(&window);
    }
    confirmation.show(move |quit| {
        let running = app.state::<Running>();
        if quit {
            running.quit.store(true, Ordering::Release);
            app.exit(0);
        } else {
            running.confirming_quit.store(false, Ordering::Release);
        }
    });
}

pub(super) fn setup(app: &mut App) -> Result<(), Box<dyn std::error::Error>> {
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
}

pub(super) fn on_window_event(window: &Window, event: &WindowEvent) {
    if let WindowEvent::CloseRequested { api, .. } = event {
        if !window.state::<Running>().quit.load(Ordering::Acquire) {
            api.prevent_close();
            request_exit(window.app_handle(), "Close Window", "Close Window");
        }
    }
}

pub(super) fn on_run_event(app: &AppHandle, event: RunEvent) {
    match event {
        #[cfg(target_os = "macos")]
        RunEvent::Reopen { .. } => show_main(app),
        RunEvent::ExitRequested { api, .. } => {
            let running = app.state::<Running>();
            if !running.quit.load(Ordering::Acquire) && has_active_prompt(&running) {
                api.prevent_exit();
                request_quit(app);
            }
        }
        RunEvent::Exit => {
            app.state::<Running>().quit.store(true, Ordering::Release);
            app.state::<CheckoutWatches>().shutdown();
            app.state::<CodexManager>().shutdown();
            app.state::<PtyManager>().shutdown();
        }
        _ => {}
    }
}
