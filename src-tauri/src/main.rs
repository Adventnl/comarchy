#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod app;
mod checkout;
#[cfg(unix)]
mod cli;
mod codex;
mod platform;
mod pty;
mod workspace;

fn main() {
    codex::run_supervisor_if_requested();
    #[cfg(unix)]
    let result = {
        std::env::args_os()
            .skip(1)
            .map(|arg| {
                arg.into_string()
                    .map_err(|_| "Command arguments must be valid Unicode.".to_owned())
            })
            .collect::<Result<Vec<_>, _>>()
            .and_then(|args| match args.as_slice() {
                [flag] if flag == "--serve" => cli::desktop(false),
                [flag] if flag == "--desktop" => cli::desktop(true),
                #[cfg(target_os = "macos")]
                [flag] if flag == "--after-update" => cli::desktop_after_update(),
                [] => cli::desktop(true),
                _ => cli::run(args),
            })
    };
    #[cfg(not(unix))]
    let result = app::run(true).map_err(|error| error.to_string());
    if let Err(error) = result {
        eprintln!("comarchy: {error}");
        std::process::exit(1);
    }
}
