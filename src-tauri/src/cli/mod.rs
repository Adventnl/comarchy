mod arguments;
mod attach;
mod socket;

use base64::{engine::general_purpose::STANDARD, Engine};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::io::{self, Write};
use std::{os::unix::process::CommandExt, process::Command};

const PROTOCOL: u32 = 1;

#[derive(Deserialize, Serialize)]
pub(crate) struct Request {
    version: u32,
    pub command: String,
    pub params: Value,
}

#[derive(Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
struct Response {
    version: u32,
    #[serde(flatten)]
    result: Reply,
}

#[derive(Deserialize, Serialize)]
#[serde(tag = "status", rename_all = "camelCase")]
enum Reply {
    Ok { result: Value },
    Error { error: String },
}

pub(crate) use arguments::validate;
pub(crate) use socket::Listener;

pub(crate) fn run(args: Vec<String>) -> Result<(), String> {
    let action = arguments::parse(args)?;
    let arguments::Action::Call {
        command,
        mut params,
        raw,
        follow,
    } = action
    else {
        if let arguments::Action::Print(message) = action {
            println!("{message}");
        }
        return Ok(());
    };
    if command == "android start" && params.get("cwd").is_none() {
        params["cwd"] =
            serde_json::json!(std::env::current_dir().map_err(|error| error.to_string())?);
    }
    if let Some(login_args) = match command.as_str() {
        "codex login" if params["deviceAuth"] == true => Some(&["login", "--device-auth"][..]),
        "codex login" => Some(&["login"][..]),
        "codex login-status" => Some(&["login", "status"][..]),
        _ => None,
    } {
        let codex = crate::platform::launch_env::installed_codex("")?;
        return Err(Command::new(codex)
            .args(login_args)
            .env("PATH", crate::platform::launch_env::gui_path())
            .exec()
            .to_string());
    }
    let request = Request {
        version: PROTOCOL,
        command,
        params,
    };
    if request.command == "terminal attach" {
        return attach::run(request);
    }
    if follow {
        return follow_output(request);
    }
    let result = socket::call(&request, request.command != "app quit")?;
    if raw {
        return write_bytes(&result);
    }
    println!(
        "{}",
        serde_json::to_string(&result).map_err(|error| error.to_string())?
    );
    if matches!(request.command.as_str(), "repo add" | "repo clone") && result["ok"] == false {
        return Err("One or more folders could not be opened. See the JSON results.".into());
    }
    Ok(())
}

fn write_bytes(result: &Value) -> Result<(), String> {
    let bytes: Vec<u8> = if let Some(encoded) = result["base64"].as_str() {
        STANDARD
            .decode(encoded)
            .map_err(|error| error.to_string())?
    } else {
        serde_json::from_value(result["bytes"].clone()).map_err(|error| error.to_string())?
    };
    let mut stdout = io::stdout().lock();
    stdout
        .write_all(&bytes)
        .and_then(|()| stdout.flush())
        .map_err(|error| error.to_string())
}

fn follow_output(mut request: Request) -> Result<(), String> {
    let mut warned = false;
    loop {
        let result = socket::call(&request, false)?;
        if result["truncated"] == true && !warned {
            eprintln!("Earlier terminal output has expired.");
            warned = true;
        }
        write_bytes(&result)?;
        let has_bytes = result["bytes"]
            .as_array()
            .is_some_and(|bytes| !bytes.is_empty());
        if result["running"] != true && !has_bytes {
            return Ok(());
        }
        request.params["cursor"] = result["next"].clone();
        request.params["generation"] = result["token"].clone();
        if !has_bytes {
            std::thread::sleep(std::time::Duration::from_millis(125));
        }
    }
}

#[cfg(target_os = "macos")]
pub(crate) fn desktop_after_update() -> Result<(), String> {
    // The old process still owns the profile while Tauri shuts down its sessions.
    for _ in 0..150 {
        if let Some(listener) = socket::Endpoint::open()?.bind()? {
            return crate::app::run(true, listener).map_err(|error| error.to_string());
        }
        std::thread::sleep(std::time::Duration::from_millis(100));
    }
    desktop(true)
}

pub(crate) fn desktop(show: bool) -> Result<(), String> {
    let endpoint = socket::Endpoint::open()?;
    match endpoint.bind()? {
        Some(listener) => crate::app::run(show, listener).map_err(|error| error.to_string()),
        None if show => socket::call(
            &Request {
                version: PROTOCOL,
                command: "app show".into(),
                params: serde_json::json!({}),
            },
            false,
        )
        .map(|_| ()),
        None => Ok(()),
    }
}
