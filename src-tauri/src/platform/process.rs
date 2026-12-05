use super::launch_env::gui_path;
use std::{
    io::{self, Read},
    process::{Child, ChildStderr, ChildStdout, Command, Stdio},
    thread,
    time::{Duration, Instant},
};

pub(crate) fn spawn_piped(
    command: &mut Command,
    tool: &str,
) -> Result<(Child, ChildStdout, ChildStderr), String> {
    let mut child = command
        .env("PATH", gui_path())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|error| format!("Could not start {tool}: {error}"))?;
    let (Some(stdout), Some(stderr)) = (child.stdout.take(), child.stderr.take()) else {
        let _ = child.kill();
        let _ = child.wait();
        return Err(format!("Could not capture {tool} output."));
    };
    Ok((child, stdout, stderr))
}

pub(crate) fn run_with_timeout(
    command: &mut Command,
    tool: &str,
    timeout: Duration,
) -> Result<String, String> {
    let (mut child, stdout, stderr) = spawn_piped(command, tool)?;
    let stdout = thread::spawn(move || capture(stdout, 256 * 1024));
    let stderr = thread::spawn(move || capture(stderr, 16 * 1024));
    let deadline = Instant::now() + timeout;
    let status = loop {
        if let Some(status) = child.try_wait().map_err(|error| error.to_string())? {
            break status;
        }
        if Instant::now() >= deadline {
            let _ = child.kill();
            let _ = child.wait();
            return Err(format!("{tool} timed out. Try again."));
        }
        thread::sleep(Duration::from_millis(50));
    };
    let read = |reader: thread::JoinHandle<_>| {
        reader
            .join()
            .map_err(|_| format!("Could not read {tool} output."))
            .and_then(|result: std::io::Result<_>| result.map_err(|error| error.to_string()))
    };
    let (stdout, truncated) = read(stdout)?;
    let (stderr, _) = read(stderr)?;
    if !status.success() {
        let message = String::from_utf8_lossy(&stderr);
        let message = message.trim();
        return Err(if message.is_empty() {
            format!("{tool} exited with {status}.")
        } else {
            message.to_owned()
        });
    }
    if truncated {
        return Err(format!("{tool} returned too much data."));
    }
    Ok(String::from_utf8_lossy(&stdout).trim().to_owned())
}

pub(crate) fn capture(mut reader: impl Read, limit: usize) -> io::Result<(Vec<u8>, bool)> {
    let mut result = Vec::new();
    let mut chunk = [0u8; 8192];
    let mut truncated = false;
    loop {
        let count = match reader.read(&mut chunk) {
            Err(error) if error.kind() == io::ErrorKind::Interrupted => continue,
            result => result?,
        };
        if count == 0 {
            break;
        }
        let remaining = limit.saturating_sub(result.len());
        result.extend_from_slice(&chunk[..count.min(remaining)]);
        truncated |= count > remaining;
    }
    Ok((result, truncated))
}
