use super::launch_env::gui_path;
use std::{
    cell::RefCell,
    io::{self, BufRead, BufReader, Read},
    process::{Child, ChildStderr, ChildStdout, Command, Stdio},
    sync::Arc,
    thread,
    time::{Duration, Instant},
};

type Output = Arc<dyn Fn(String) + Send + Sync>;

thread_local! {
    static COMMAND_OUTPUT: RefCell<Option<Output>> = const { RefCell::new(None) };
}

pub(crate) fn with_command_output<T>(
    output: impl Fn(String) + Send + Sync + 'static,
    run: impl FnOnce() -> T,
) -> T {
    struct Restore(Option<Output>);
    impl Drop for Restore {
        fn drop(&mut self) {
            COMMAND_OUTPUT.replace(self.0.take());
        }
    }
    // A checkout action and its nested commands share one blocking worker.
    let _restore = Restore(COMMAND_OUTPUT.replace(Some(Arc::new(output))));
    run()
}

pub(crate) fn command_output() -> Option<Output> {
    COMMAND_OUTPUT.with(|output| output.borrow().clone())
}

pub(crate) fn spawn_piped(
    command: &mut Command,
    tool: &str,
) -> Result<(Child, ChildStdout, ChildStderr), String> {
    if let Some(output) = command_output() {
        let program = std::path::Path::new(command.get_program());
        let mut line = format!(
            "$ {}",
            program
                .file_name()
                .unwrap_or(command.get_program())
                .to_string_lossy()
        );
        for arg in command.get_args() {
            let arg = arg.to_string_lossy();
            line.push(' ');
            if arg
                .chars()
                .any(|character| character.is_whitespace() || character.is_control())
            {
                line.push_str(&format!("{arg:?}"));
            } else {
                line.push_str(&arg);
            }
        }
        output(line);
    }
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
    let output = command_output();
    let stderr = thread::spawn(move || match output {
        Some(output) => capture_lines(stderr, |line| output(line)).map(|bytes| (bytes, false)),
        None => capture(stderr, 16 * 1024),
    });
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

pub(crate) fn capture_lines(
    reader: impl Read,
    mut report: impl FnMut(String),
) -> io::Result<Vec<u8>> {
    let mut tail = Vec::new();
    let mut line = Vec::new();
    let mut reader = BufReader::new(reader);
    loop {
        let chunk = reader.fill_buf()?;
        if chunk.is_empty() {
            break;
        }
        let mut parts = chunk.split_inclusive(|byte| matches!(byte, b'\r' | b'\n'));
        for part in &mut parts {
            let terminated = part.ends_with(b"\r") || part.ends_with(b"\n");
            let content = &part[..part.len() - usize::from(terminated)];
            line.extend_from_slice(&content[..content.len().min(4096 - line.len())]);
            if terminated {
                report_line(&mut line, &mut tail, &mut report);
            }
        }
        let consumed = chunk.len();
        reader.consume(consumed);
    }
    report_line(&mut line, &mut tail, &mut report);
    Ok(tail)
}

fn report_line(line: &mut Vec<u8>, tail: &mut Vec<u8>, report: &mut impl FnMut(String)) {
    let text = String::from_utf8_lossy(line);
    let text = text.trim();
    if !text.is_empty() {
        let remove = (tail.len() + text.len() + 1).saturating_sub(16 * 1024);
        if remove > 0 {
            tail.drain(..remove);
        }
        tail.extend_from_slice(text.as_bytes());
        tail.push(b'\n');
        report(text.to_owned());
    }
    line.clear();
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
