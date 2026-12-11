pub(crate) mod android_preview;
mod automation;
#[cfg(target_os = "macos")]
mod browser;
mod commands;
#[cfg(unix)]
mod dispatch;
mod keep_awake;
mod lifecycle;
mod power;
mod program_output;
mod session_events;
mod terminal_input;
mod terminal_launch;
mod terminal_output;
mod terminals;
#[cfg(target_os = "macos")]
mod update;

use crate::{
    checkout::{self, CheckoutState},
    codex::CodexManager,
    pty::PtyManager,
};
use lifecycle::{application_menu, request_quit};
use session_events::Running;

#[cfg(unix)]
pub(crate) use dispatch::dispatch;

pub(crate) fn run(show: bool, #[cfg(unix)] listener: crate::cli::Listener) -> tauri::Result<()> {
    let builder = tauri::Builder::default();
    #[cfg(target_os = "macos")]
    let builder = builder
        .manage(browser::BrowserRequests::default())
        .manage(update::Installing::default());
    let app = builder
        .menu(application_menu)
        .on_menu_event(|app, event| {
            if event.id() == "quit-comarchy" {
                request_quit(app);
            }
        })
        .plugin(tauri_plugin_dialog::init())
        .plugin(tauri_plugin_clipboard_manager::init())
        .plugin(tauri_plugin_notification::init())
        .manage(Running::default())
        .manage(android_preview::AndroidPreviews::default())
        .manage(program_output::Programs::default())
        .manage(power::Shutdown::default())
        .manage(keep_awake::KeepAwake::default())
        .manage(std::sync::Arc::new(
            checkout::explorer::mutations::FileClipboard::default(),
        ))
        .manage(CheckoutState::default())
        .manage(checkout::watch::CheckoutWatches::default())
        .manage(PtyManager::default())
        .manage(CodexManager::default())
        .setup(move |app| {
            #[cfg(unix)]
            lifecycle::setup(app, listener.config(), show)?;
            #[cfg(not(unix))]
            lifecycle::setup(app, None, show)?;
            #[cfg(unix)]
            listener.start(app.handle().clone());
            Ok(())
        })
        .on_window_event(lifecycle::on_window_event)
        .invoke_handler(tauri::generate_handler![
            #[cfg(target_os = "macos")]
            browser::browser_viewport,
            #[cfg(target_os = "macos")]
            browser::browser_action,
            #[cfg(target_os = "macos")]
            browser::take_browser_requests,
            #[cfg(target_os = "macos")]
            update::check_app_update,
            #[cfg(target_os = "macos")]
            update::install_app_update,
            commands::workspace_load,
            commands::workspace_save,
            commands::workspace_clean_repositories,
            automation::workspace_terminals,
            automation::workspace_presentation,
            power::set_shutdown_when_idle,
            power::shutdown_status,
            keep_awake::set_keep_awake,
            terminal_launch::start_terminal,
            terminal_launch::attach_terminal,
            terminals::write_terminal,
            terminals::resize_terminal,
            terminals::terminal_foreground,
            terminals::stop_terminal,
            program_output::start_program,
            program_output::read_program,
            program_output::stop_program,
            android_preview::android_projects,
            android_preview::start_android_preview,
            android_preview::read_android_preview,
            android_preview::android_devices,
            android_preview::android_preview_log,
            android_preview::subscribe_android_video,
            android_preview::unsubscribe_android_video,
            android_preview::acknowledge_android_video,
            android_preview::take_android_request,
            android_preview::android_preview_input,
            android_preview::stop_android_preview,
            #[cfg(target_os = "macos")]
            terminal_input::request_microphone,
            #[cfg(target_os = "macos")]
            terminal_input::open_full_disk_access,
            terminal_input::start_dictation,
            terminal_input::stop_dictation,
            terminal_input::cancel_dictation,
            terminal_input::clipboard_has_image,
            commands::codex_send,
            commands::codex_answer,
            commands::codex_history,
            terminal_launch::codex_can_resume,
            commands::codex_inspect,
            checkout::git::workspace_folder,
            checkout::git::workspace_clone,
            checkout::branches::checkout_branch,
            checkout::status::checkout_status,
            checkout::status::checkout_explorer_status,
            checkout::branches::listing::checkout_branches,
            checkout::branches::checkout_fetch_branches,
            checkout::branches::checkout_switch_branch,
            commands::checkout_pr_merge,
            checkout::actions::checkout_git,
            checkout::worktrees::checkout_worktrees,
            checkout::worktrees::checkout_worktree_create,
            checkout::worktrees::checkout_worktree_remove,
            checkout::explorer::checkout_tree,
            checkout::explorer::search::checkout_search,
            checkout::explorer::files::checkout_preview,
            checkout::explorer::files::checkout_preview_media,
            checkout::explorer::files::checkout_reveal,
            checkout::explorer::mutations::checkout_create_entry,
            checkout::explorer::mutations::checkout_save_file,
            checkout::explorer::mutations::checkout_copy_entry,
            checkout::explorer::mutations::checkout_import_entries,
            checkout::watch::checkout_watch,
            checkout::watch::checkout_unwatch,
        ])
        .build(tauri::generate_context!())?;

    app.run(lifecycle::on_run_event);
    Ok(())
}
