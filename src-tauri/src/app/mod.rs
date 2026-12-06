mod commands;
mod lifecycle;
mod power;
mod session_events;
mod terminal_launch;
mod terminals;

use crate::{
    checkout::{self, CheckoutState},
    codex::{self, CodexManager},
    pty::PtyManager,
};
use lifecycle::{application_menu, request_quit};
use session_events::Running;

pub(crate) fn run() -> tauri::Result<()> {
    codex::run_supervisor_if_requested();
    let app = tauri::Builder::default()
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
        .manage(power::Shutdown::default())
        .manage(CheckoutState::default())
        .manage(checkout::watch::CheckoutWatches::default())
        .manage(PtyManager::default())
        .manage(CodexManager::default())
        .setup(lifecycle::setup)
        .on_window_event(lifecycle::on_window_event)
        .invoke_handler(tauri::generate_handler![
            commands::workspace_load,
            commands::workspace_save,
            power::set_shutdown_when_idle,
            power::shutdown_status,
            terminal_launch::start_terminal,
            terminals::write_terminal,
            terminals::resize_terminal,
            terminals::terminal_foreground,
            terminals::stop_terminal,
            commands::codex_send,
            commands::codex_history,
            terminal_launch::codex_can_resume,
            commands::codex_inspect,
            checkout::git::workspace_folder,
            checkout::git::workspace_clone,
            checkout::branches::checkout_branch,
            checkout::status::checkout_status,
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
            checkout::watch::checkout_watch,
            checkout::watch::checkout_unwatch,
        ])
        .build(tauri::generate_context!())?;

    app.run(lifecycle::on_run_event);
    Ok(())
}
