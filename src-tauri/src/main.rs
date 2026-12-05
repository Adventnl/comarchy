#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod app;
mod checkout;
mod codex;
mod platform;
mod pty;
mod workspace;

fn main() -> tauri::Result<()> {
    app::run()
}
