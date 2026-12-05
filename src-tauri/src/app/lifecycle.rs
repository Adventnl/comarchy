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
        use tauri::menu::{MenuItem, SubmenuBuilder};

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
    }
    Ok(menu)
}

fn has_running_terminals(running: &Running) -> bool {
    !running.sessions.lock().unwrap().is_empty()
}

pub(super) fn request_quit(app: &AppHandle) {
    let running = app.state::<Running>();
    if !has_running_terminals(&running) {
        running.quit.store(true, Ordering::Release);
        app.exit(0);
        return;
    }
    if running.confirming_quit.swap(true, Ordering::AcqRel) {
        return;
    }
    show_main(app);
    let app = app.clone();
    let mut confirmation = app
        .dialog()
        .message("Quit Comarchy and stop the running terminals?")
        .title("Quit Comarchy")
        .kind(MessageDialogKind::Warning)
        .buttons(MessageDialogButtons::OkCancelCustom(
            "Quit".into(),
            "Cancel".into(),
        ));
    if let Some(window) = app.get_webview_window("main") {
        confirmation = confirmation.parent(&window);
    }
    confirmation.show(move |quit| {
        let running = app.state::<Running>();
        running.confirming_quit.store(false, Ordering::Release);
        if quit {
            running.quit.store(true, Ordering::Release);
            app.exit(0);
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
            let _ = window.hide();
        }
    }
}

pub(super) fn on_run_event(app: &AppHandle, event: RunEvent) {
    match event {
        #[cfg(target_os = "macos")]
        RunEvent::Reopen { .. } => show_main(app),
        RunEvent::ExitRequested { api, .. } => {
            let running = app.state::<Running>();
            if !running.quit.load(Ordering::Acquire) && has_running_terminals(&running) {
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
