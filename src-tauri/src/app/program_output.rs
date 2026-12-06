use super::{session_events::Running, terminal_launch::session_checkout};
use crate::{
    checkout::{CheckoutLease, CheckoutState},
    platform::{background, launch_env::find_shell, process::spawn_piped},
    workspace::{self, Config},
};
use serde::Serialize;
use std::{
    collections::{HashMap, VecDeque},
    io::{self, Read},
    path::PathBuf,
    process::{Child, Command, Stdio},
    sync::{
        atomic::{AtomicBool, Ordering},
        Arc, Condvar, Mutex,
    },
    thread,
    time::{Duration, Instant},
};
use tauri::{AppHandle, Manager};

const POLL_INTERVAL: Duration = Duration::from_millis(50);
const MAX_LOG_BYTES: usize = 128 * 1024;
const MAX_LOG_CHUNKS: usize = 512;

#[derive(Default)]
pub(super) struct Programs(Mutex<HashMap<String, Arc<Program>>>);

struct Program {
    cwd: PathBuf,
    data: Mutex<ProgramData>,
    changed: Condvar,
    stop: AtomicBool,
    draining: AtomicBool,
}

struct ProgramData {
    snapshot: Snapshot,
    bytes: usize,
}

#[derive(Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct Snapshot {
    token: String,
    revision: u64,
    command: String,
    running: bool,
    result: Option<String>,
    failed: bool,
    truncated: bool,
    log: VecDeque<LogChunk>,
}

#[derive(Clone, Serialize)]
struct LogChunk {
    stderr: bool,
    text: String,
}

impl Program {
    fn new(cwd: PathBuf, command: String) -> Self {
        Self {
            cwd,
            data: Mutex::new(ProgramData {
                bytes: 0,
                snapshot: Snapshot {
                    token: uuid::Uuid::new_v4().to_string(),
                    revision: 0,
                    command,
                    running: true,
                    result: None,
                    failed: false,
                    truncated: false,
                    log: VecDeque::new(),
                },
            }),
            changed: Condvar::new(),
            stop: AtomicBool::new(false),
            draining: AtomicBool::new(false),
        }
    }

    fn push(&self, stderr: bool, text: String) {
        if text.is_empty() {
            return;
        }
        let mut data = self.data.lock().unwrap();
        data.bytes += text.len();
        let log = &mut data.snapshot.log;
        match log.back_mut() {
            Some(last) if last.stderr == stderr && last.text.len() + text.len() <= 8192 => {
                last.text.push_str(&text);
            }
            _ => log.push_back(LogChunk { stderr, text }),
        }
        while data.bytes > MAX_LOG_BYTES || data.snapshot.log.len() > MAX_LOG_CHUNKS {
            data.bytes -= data.snapshot.log.pop_front().unwrap().text.len();
            data.snapshot.truncated = true;
        }
        data.snapshot.revision += 1;
    }

    fn wait_stopped(&self) -> Result<(), String> {
        let (data, _) = self
            .changed
            .wait_timeout_while(self.data.lock().unwrap(), Duration::from_secs(3), |data| {
                data.snapshot.running
            })
            .unwrap();
        if data.snapshot.running {
            return Err("The program is still stopping. Try again shortly.".into());
        }
        Ok(())
    }
}

impl Programs {
    pub(super) fn stop(&self, id: &str) -> Result<(), String> {
        let program = self.0.lock().unwrap().get(id).cloned();
        if let Some(program) = program {
            program.stop.store(true, Ordering::Release);
            program.wait_stopped()?;
        }
        Ok(())
    }

    pub(super) fn retain_sessions(&self, config: &Config) {
        self.0.lock().unwrap().retain(|id, program| {
            let keep = config
                .sessions
                .iter()
                .any(|session| session.id == *id && session.cwd == program.cwd);
            if !keep {
                program.stop.store(true, Ordering::Release);
            }
            keep
        });
    }

    #[cfg(target_os = "macos")]
    pub(super) fn active(&self) -> usize {
        self.0
            .lock()
            .unwrap()
            .values()
            .filter(|program| program.data.lock().unwrap().snapshot.running)
            .count()
    }

    pub(super) fn shutdown(&self) {
        let mut programs = self.0.lock().unwrap();
        for program in programs.values() {
            program.stop.store(true, Ordering::Release);
        }
        for program in programs.values() {
            let _ = program.wait_stopped();
        }
        programs.clear();
    }
}

#[tauri::command]
pub(super) async fn start_program(
    app: AppHandle,
    id: String,
    command: String,
) -> Result<Snapshot, String> {
    background(move || {
        let running = app.state::<Running>();
        let _operation = running.operations.lock().unwrap();
        super::power::allow_work(&app)?;
        if command.trim().is_empty() || command.len() > 16 * 1024 || command.contains('\0') {
            return Err("Enter a command under 16 KB.".into());
        }
        let mut programs = app.state::<Programs>().inner().0.lock().unwrap();
        if running.quit.load(Ordering::Acquire) {
            return Err("Comarchy is quitting.".into());
        }
        if programs
            .get(&id)
            .is_some_and(|program| program.data.lock().unwrap().snapshot.running)
        {
            return Err("Stop the current program before running another command.".into());
        }
        let (cwd, settings, _) = session_checkout(&app, &id)?;
        let lease = app.state::<CheckoutState>().protect(&cwd)?;
        let env = workspace::environment(&settings, &cwd)?;
        let mut process = Command::new(find_shell());
        #[cfg(unix)]
        process.arg("-c");
        #[cfg(windows)]
        process.arg("/C");
        process
            .arg(&command)
            .current_dir(&cwd)
            .env("TERM", "dumb")
            .env("NO_COLOR", "1")
            .envs(env)
            .stdin(Stdio::null());
        let program = Arc::new(Program::new(cwd, command));
        let snapshot = program.data.lock().unwrap().snapshot.clone();
        launch(program.clone(), lease, process)?;
        programs.insert(id, program);
        running.activity.fetch_add(1, Ordering::Relaxed);
        Ok(snapshot)
    })
    .await
}

fn launch(program: Arc<Program>, lease: CheckoutLease, mut process: Command) -> Result<(), String> {
    #[cfg(unix)]
    {
        use std::os::unix::process::CommandExt;
        process.process_group(0);
    }
    let (child, stdout, stderr) = spawn_piped(&mut process, "program")?;
    let out = capture(program.clone(), stdout, false);
    let err = capture(program.clone(), stderr, true);
    thread::spawn(move || monitor(program, lease, child, [out, err]));
    Ok(())
}

#[tauri::command]
pub(super) fn read_program(
    programs: tauri::State<'_, Programs>,
    id: String,
    token: Option<String>,
    revision: Option<u64>,
) -> Option<Snapshot> {
    let program = programs.0.lock().unwrap().get(&id).cloned()?;
    let data = program.data.lock().unwrap();
    let snapshot = &data.snapshot;
    if token.as_ref() == Some(&snapshot.token) && revision == Some(snapshot.revision) {
        return None;
    }
    Some(snapshot.clone())
}

#[tauri::command]
pub(super) async fn stop_program(app: AppHandle, id: String) -> Result<(), String> {
    background(move || {
        let running = app.state::<Running>();
        let _operation = running.operations.lock().unwrap();
        app.state::<Programs>().stop(&id)
    })
    .await
}

fn monitor(
    program: Arc<Program>,
    lease: CheckoutLease,
    mut child: Child,
    readers: [thread::JoinHandle<()>; 2],
) {
    let (result, failed) = loop {
        if program.stop.load(Ordering::Acquire) {
            terminate(&mut child);
            break match child.wait() {
                Ok(_) => ("Stopped".into(), false),
                Err(error) => (format!("Could not stop the program. {error}"), true),
            };
        }
        match child.try_wait() {
            Ok(Some(status)) => {
                terminate(&mut child);
                let result = match status.code() {
                    Some(0) => "Exited successfully".into(),
                    Some(code) => format!("Exited with code {code}"),
                    None => format!("Program ended with {status}"),
                };
                break (result, !status.success());
            }
            Ok(None) => thread::sleep(POLL_INTERVAL),
            Err(error) => {
                terminate(&mut child);
                let _ = child.wait();
                break (format!("Could not read program status. {error}"), true);
            }
        }
    };
    program.draining.store(true, Ordering::Release);
    for reader in readers {
        let _ = reader.join();
    }
    drop(lease);
    let mut data = program.data.lock().unwrap();
    data.snapshot.running = false;
    data.snapshot.result = Some(result);
    data.snapshot.failed = failed;
    data.snapshot.revision += 1;
    program.changed.notify_all();
}

fn terminate(child: &mut Child) {
    #[cfg(unix)]
    {
        // The command and its children share a dedicated process group.
        let _ = unsafe { libc::kill(-(child.id() as libc::pid_t), libc::SIGKILL) };
    }
    let _ = child.kill();
}

#[cfg(unix)]
trait OutputPipe: Read + Send + std::os::fd::AsRawFd + 'static {}
#[cfg(unix)]
impl<T: Read + Send + std::os::fd::AsRawFd + 'static> OutputPipe for T {}
#[cfg(not(unix))]
trait OutputPipe: Read + Send + 'static {}
#[cfg(not(unix))]
impl<T: Read + Send + 'static> OutputPipe for T {}

fn capture(
    program: Arc<Program>,
    mut pipe: impl OutputPipe,
    stderr: bool,
) -> thread::JoinHandle<()> {
    thread::spawn(move || {
        let mut buffer = [0; 4096];
        let mut pending = Vec::new();
        let mut deadline = None;
        loop {
            if program.draining.load(Ordering::Acquire)
                && Instant::now()
                    >= *deadline.get_or_insert_with(|| Instant::now() + Duration::from_secs(1))
            {
                break;
            }
            #[cfg(unix)]
            {
                let mut fd = libc::pollfd {
                    fd: pipe.as_raw_fd(),
                    events: libc::POLLIN,
                    revents: 0,
                };
                let ready = unsafe { libc::poll(&mut fd, 1, POLL_INTERVAL.as_millis() as i32) };
                if ready == 0
                    || (ready < 0
                        && io::Error::last_os_error().kind() == io::ErrorKind::Interrupted)
                {
                    continue;
                }
                if ready < 0 {
                    program.push(
                        true,
                        format!(
                            "Could not read program output. {}\n",
                            io::Error::last_os_error()
                        ),
                    );
                    break;
                }
            }
            match pipe.read(&mut buffer) {
                Ok(0) => break,
                Ok(count) => {
                    pending.extend_from_slice(&buffer[..count]);
                    let split = pending.utf8_chunks().last().map_or(pending.len(), |tail| {
                        let invalid = tail.invalid();
                        if std::str::from_utf8(invalid)
                            .is_err_and(|error| error.error_len().is_none())
                        {
                            pending.len() - invalid.len()
                        } else {
                            pending.len()
                        }
                    });
                    program.push(
                        stderr,
                        String::from_utf8_lossy(&pending[..split]).into_owned(),
                    );
                    pending.drain(..split);
                }
                Err(error) if error.kind() == io::ErrorKind::Interrupted => continue,
                Err(error) => {
                    program.push(true, format!("Could not read program output. {error}\n"));
                    break;
                }
            }
        }
        program.push(stderr, String::from_utf8_lossy(&pending).into_owned());
    })
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;

    fn run(cwd: &std::path::Path, script: &str) -> Arc<Program> {
        let state = CheckoutState::default();
        let program = Arc::new(Program::new(cwd.to_owned(), script.into()));
        let mut command = Command::new("/bin/sh");
        command
            .args(["-c", script])
            .current_dir(cwd)
            .stdin(Stdio::null());
        launch(program.clone(), state.protect(cwd).unwrap(), command).unwrap();
        program
    }

    #[test]
    fn captures_live_stdout_and_stderr_then_reports_failure() {
        let directory = tempfile::tempdir().unwrap();
        let program = run(
            directory.path(),
            "pwd -P; sleep 0.1; printf '\\342'; sleep 0.1; printf '\\230\\203\\n'; printf 'build failed\\n' >&2; exit 7",
        );
        program.wait_stopped().unwrap();
        let data = program.data.lock().unwrap();
        let snapshot = &data.snapshot;
        let text = |stderr| {
            snapshot
                .log
                .iter()
                .filter(|chunk| chunk.stderr == stderr)
                .map(|chunk| chunk.text.as_str())
                .collect::<String>()
        };
        assert_eq!(
            text(false),
            format!(
                "{}\n☃\n",
                directory.path().canonicalize().unwrap().display()
            )
        );
        assert_eq!(text(true), "build failed\n");
        assert_eq!(snapshot.result.as_deref(), Some("Exited with code 7"));
        assert!(snapshot.failed);
    }

    #[test]
    fn stopping_the_program_stops_children_without_affecting_another_session() {
        let directory = tempfile::tempdir().unwrap();
        let program = run(directory.path(), "sleep 30 & echo READY; wait");
        let other = run(directory.path(), "sleep 30");
        let programs = Programs::default();
        programs.0.lock().unwrap().extend([
            ("one".into(), program.clone()),
            ("two".into(), other.clone()),
        ]);
        let deadline = Instant::now() + Duration::from_secs(2);
        loop {
            if !program.data.lock().unwrap().snapshot.log.is_empty() {
                break;
            }
            assert!(Instant::now() < deadline, "Program did not start.");
            thread::sleep(POLL_INTERVAL);
        }
        programs.stop("one").unwrap();
        assert_eq!(
            program.data.lock().unwrap().snapshot.result.as_deref(),
            Some("Stopped")
        );
        assert!(other.data.lock().unwrap().snapshot.running);
        programs.shutdown();
        assert!(!other.data.lock().unwrap().snapshot.running);
    }
}
