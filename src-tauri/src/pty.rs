use portable_pty::{
    native_pty_system, ChildKiller, CommandBuilder, ExitStatus, MasterPty, PtySize,
};
use std::{
    collections::HashMap,
    env,
    ffi::{OsStr, OsString},
    io::{self, Read, Write},
    path::{Path, PathBuf},
    sync::{
        atomic::{AtomicBool, Ordering},
        Arc, Condvar, Mutex, OnceLock,
    },
    thread,
    time::{Duration, Instant},
};
use tauri::ipc::{Channel, InvokeResponseBody};

pub struct Launch {
    pub program: PathBuf,
    pub args: Vec<OsString>,
    pub cwd: PathBuf,
    pub env: HashMap<OsString, OsString>,
    pub rows: u16,
    pub cols: u16,
}

#[derive(Default)]
pub struct PtyManager {
    sessions: Arc<Mutex<HashMap<String, Arc<Session>>>>,
    shutting_down: AtomicBool,
}

const STOP_GRACE: Duration = Duration::from_millis(250);
const STOP_TIMEOUT: Duration = Duration::from_secs(2);

struct Session {
    master: Mutex<Box<dyn MasterPty + Send>>,
    writer: Mutex<Box<dyn Write + Send>>,
    killer: Mutex<Box<dyn ChildKiller + Send + Sync>>,
    #[cfg(unix)]
    pid: Option<u32>,
    #[cfg(unix)]
    foreground: std::sync::atomic::AtomicI32,
    exited: AtomicBool,
    stopping: AtomicBool,
    closed: (Mutex<bool>, Condvar),
}

impl PtyManager {
    pub fn start(
        &self,
        id: String,
        launch: Launch,
        channel: Channel<InvokeResponseBody>,
        on_exit: impl FnOnce(ExitStatus) + Send + 'static,
    ) -> Result<(), String> {
        let mut sessions = self.sessions.lock().unwrap();
        if self.shutting_down.load(Ordering::Acquire) {
            return Err("The workspace is shutting down.".into());
        }
        if sessions.contains_key(&id) {
            return Err("This terminal is already running.".into());
        }
        let pair = native_pty_system()
            .openpty(pty_size(launch.rows, launch.cols))
            .map_err(|error| format!("Open terminal: {error}"))?;
        let reader = pair
            .master
            .try_clone_reader()
            .map_err(|error| format!("Read terminal: {error}"))?;
        let writer = pair
            .master
            .take_writer()
            .map_err(|error| format!("Write terminal: {error}"))?;
        let mut command = CommandBuilder::new(launch.program);
        command.args(launch.args);
        command.cwd(launch.cwd);
        command.env("TERM", "xterm-256color");
        command.env("COLORTERM", "truecolor");
        command.env("PATH", gui_path());
        for (name, value) in &gui_environment().editor {
            if env::var_os(name).is_none() {
                command.env(name, value);
            }
        }
        for (name, value) in launch.env {
            command.env(name, value);
        }
        let mut child = pair
            .slave
            .spawn_command(command)
            .map_err(|error| format!("Launch terminal: {error}"))?;
        drop(pair.slave);
        let session = Arc::new(Session {
            master: Mutex::new(pair.master),
            writer: Mutex::new(writer),
            killer: Mutex::new(child.clone_killer()),
            #[cfg(unix)]
            pid: child.process_id(),
            #[cfg(unix)]
            foreground: std::sync::atomic::AtomicI32::new(0),
            exited: AtomicBool::new(false),
            stopping: AtomicBool::new(false),
            closed: (Mutex::new(false), Condvar::new()),
        });
        sessions.insert(id.clone(), Arc::clone(&session));
        drop(sessions);

        let stream_session = Arc::clone(&session);
        let stream = thread::spawn(move || stream_output(reader, &stream_session, channel));
        let sessions = Arc::clone(&self.sessions);
        thread::spawn(move || {
            let status = child
                .wait()
                .unwrap_or_else(|_| ExitStatus::with_exit_code(1));
            session.exited.store(true, Ordering::Release);
            #[cfg(unix)]
            session.signal_foreground(libc::SIGKILL);
            let _ = stream.join();
            // Keep this ID reserved until the notification has finished.
            let notification = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                if !session.stopping.load(Ordering::Acquire) {
                    on_exit(status);
                }
            }));
            sessions.lock().unwrap().remove(&id);
            let (closed, ready) = &session.closed;
            *closed.lock().unwrap() = true;
            ready.notify_all();
            if let Err(error) = notification {
                std::panic::resume_unwind(error);
            }
        });
        Ok(())
    }

    pub fn write(&self, id: &str, data: &str) -> Result<(), String> {
        let session = self.session(id)?;
        let mut writer = session.writer.lock().unwrap();
        writer
            .write_all(data.as_bytes())
            .and_then(|()| writer.flush())
            .map_err(|error| format!("Write terminal: {error}"))
    }

    pub fn resize(&self, id: &str, rows: u16, cols: u16) -> Result<(), String> {
        let session = self.session(id)?;
        let master = session.master.lock().unwrap();
        master
            .resize(pty_size(rows, cols))
            .map_err(|error| format!("Resize terminal: {error}"))
    }

    pub fn stop(&self, id: &str) -> Result<(), String> {
        let target = self.sessions.lock().unwrap().get(id).cloned();
        let Some(session) = target else {
            return Ok(());
        };
        session.begin_stop();
        if session.wait_closed(STOP_GRACE) {
            return Ok(());
        }
        session.force_terminate();
        if !session.wait_closed(STOP_TIMEOUT) {
            return Err("The terminal is still closing. Try again shortly.".into());
        }
        Ok(())
    }

    pub fn contains(&self, id: &str) -> bool {
        self.sessions.lock().unwrap().contains_key(id)
    }

    pub fn shutdown(&self) {
        self.shutting_down.store(true, Ordering::Release);
        let sessions = self
            .sessions
            .lock()
            .unwrap()
            .values()
            .cloned()
            .collect::<Vec<_>>();
        for session in &sessions {
            session.begin_stop();
        }
        let grace = Instant::now() + STOP_GRACE;
        for session in &sessions {
            if !session.wait_closed(grace.saturating_duration_since(Instant::now())) {
                session.force_terminate();
            }
        }
        let deadline = Instant::now() + STOP_TIMEOUT;
        for session in sessions {
            session.wait_closed(deadline.saturating_duration_since(Instant::now()));
        }
    }

    fn session(&self, id: &str) -> Result<Arc<Session>, String> {
        self.sessions
            .lock()
            .unwrap()
            .get(id)
            .filter(|session| {
                !session.stopping.load(Ordering::Acquire) && !session.exited.load(Ordering::Acquire)
            })
            .cloned()
            .ok_or_else(|| "The terminal is disconnected.".into())
    }
}

impl Session {
    fn begin_stop(&self) {
        if !self.stopping.swap(true, Ordering::AcqRel) {
            self.terminate();
        }
    }

    fn wait_closed(&self, timeout: Duration) -> bool {
        let (closed, ready) = &self.closed;
        let (closed, _) = ready
            .wait_timeout_while(closed.lock().unwrap(), timeout, |closed| !*closed)
            .unwrap();
        *closed
    }

    fn terminate(&self) {
        if self.exited.load(Ordering::Acquire) {
            return;
        }
        #[cfg(unix)]
        {
            let foreground = self.master.lock().unwrap().process_group_leader();
            if let Some(group) =
                foreground.filter(|group| *group > 1 && Some(*group) != self.leader())
            {
                self.foreground.store(group, Ordering::Release);
                self.signal_foreground(libc::SIGHUP);
            }
            if self.signal_process_group(libc::SIGHUP) {
                return;
            }
        }
        let _ = self.killer.lock().unwrap().kill();
    }

    fn force_terminate(&self) {
        #[cfg(unix)]
        self.signal_foreground(libc::SIGKILL);
        if self.exited.load(Ordering::Acquire) {
            return;
        }
        #[cfg(unix)]
        if self.signal_process_group(libc::SIGKILL) {
            return;
        }
        let _ = self.killer.lock().unwrap().kill();
    }

    #[cfg(unix)]
    fn leader(&self) -> Option<libc::pid_t> {
        self.pid
            .and_then(|pid| libc::pid_t::try_from(pid).ok())
            .filter(|pid| *pid > 1)
    }

    #[cfg(unix)]
    fn signal_foreground(&self, signal: libc::c_int) {
        let group = self.foreground.load(Ordering::Acquire);
        if let Some(leader) = self.leader().filter(|_| group > 1) {
            unsafe {
                if libc::getsid(group) == leader {
                    libc::kill(-group, signal);
                }
            }
        }
    }

    #[cfg(unix)]
    fn signal_process_group(&self, signal: libc::c_int) -> bool {
        // portable-pty makes the child a session leader before exec.
        let Some(pid) = self.leader() else {
            return false;
        };
        unsafe { libc::getpgid(pid) == pid && libc::kill(-pid, signal) == 0 }
    }
}

fn pty_size(rows: u16, cols: u16) -> PtySize {
    PtySize {
        rows: rows.clamp(2, 500),
        cols: cols.clamp(2, 500),
        pixel_height: 0,
        pixel_width: 0,
    }
}

fn stream_output(
    mut reader: Box<dyn Read + Send>,
    session: &Session,
    channel: Channel<InvokeResponseBody>,
) {
    #[cfg(unix)]
    let descriptor = session.master.lock().unwrap().as_raw_fd();
    let mut buffer = [0u8; 32 * 1024];
    let mut closing_bytes = 0;
    loop {
        let exited = session.exited.load(Ordering::Acquire);
        if exited && closing_bytes >= 1024 * 1024 {
            break;
        }
        #[cfg(unix)]
        if let Some(fd) = descriptor {
            let mut poll = libc::pollfd {
                fd,
                events: libc::POLLIN,
                revents: 0,
            };
            let timeout = if exited { 0 } else { 250 };
            match unsafe { libc::poll(&mut poll, 1, timeout) } {
                0 if session.exited.load(Ordering::Acquire) => break,
                0 => continue,
                -1 if io::Error::last_os_error().kind() == io::ErrorKind::Interrupted => continue,
                -1 => break,
                _ => {}
            }
        }
        match reader.read(&mut buffer) {
            Ok(0) => break,
            Ok(count) => {
                if exited {
                    closing_bytes += count;
                }
                if channel
                    .send(InvokeResponseBody::Raw(buffer[..count].to_vec()))
                    .is_err()
                {
                    break;
                }
            }
            Err(error) if error.kind() == io::ErrorKind::Interrupted => continue,
            Err(_) => break,
        }
    }
}

struct GuiEnvironment {
    path: OsString,
    editor: Vec<(&'static str, OsString)>,
}

static GUI_ENVIRONMENT: OnceLock<GuiEnvironment> = OnceLock::new();

fn gui_environment() -> &'static GuiEnvironment {
    GUI_ENVIRONMENT.get_or_init(|| {
        let (login_path, editor) = login_environment();
        let mut paths = Vec::new();
        for path in env::var_os("PATH")
            .iter()
            .chain(login_path.iter())
            .flat_map(env::split_paths)
        {
            if path.is_absolute() && !paths.contains(&path) {
                paths.push(path);
            }
        }
        #[cfg(unix)]
        {
            if let Some(home) = env::var_os("HOME").map(PathBuf::from) {
                for bin in [
                    ".local/bin",
                    ".npm-global/bin",
                    ".cargo/bin",
                    ".volta/bin",
                    "bin",
                ] {
                    paths.push(home.join(bin));
                }
            }
            paths.extend(
                [
                    "/opt/homebrew/bin",
                    "/usr/local/bin",
                    "/usr/bin",
                    "/bin",
                    "/usr/sbin",
                    "/sbin",
                ]
                .into_iter()
                .map(PathBuf::from),
            );
        }
        GuiEnvironment {
            path: env::join_paths(paths)
                .unwrap_or_else(|_| env::var_os("PATH").unwrap_or_default()),
            editor,
        }
    })
}

pub fn gui_path() -> OsString {
    gui_environment().path.clone()
}

pub fn find_shell() -> PathBuf {
    #[cfg(unix)]
    let (variable, default) = (
        "SHELL",
        if cfg!(target_os = "macos") {
            "/bin/zsh"
        } else {
            "/bin/sh"
        },
    );
    #[cfg(windows)]
    let (variable, default) = ("COMSPEC", r"C:\Windows\System32\cmd.exe");
    env::var_os(variable)
        .map(PathBuf::from)
        .filter(|path| path.is_absolute() && executable(path))
        .unwrap_or_else(|| PathBuf::from(default))
}

pub fn find_codex(configured: Option<&str>) -> Result<PathBuf, String> {
    if let Some(path) = configured.map(str::trim).filter(|path| !path.is_empty()) {
        let path = PathBuf::from(path);
        if path.is_absolute() && executable(&path) {
            return Ok(path);
        }
        return Err("Set the Codex executable to an absolute path to a runnable file.".into());
    }
    let program = if cfg!(windows) { "codex.exe" } else { "codex" };
    let path = gui_path();
    let candidates = env::split_paths(&path).map(|path| path.join(program));
    if let Some(path) = candidates.into_iter().find(|path| executable(path)) {
        return Ok(path);
    }
    #[cfg(target_os = "macos")]
    {
        let bundled = PathBuf::from("/Applications/Codex.app/Contents/Resources/codex");
        if executable(&bundled) {
            return Ok(bundled);
        }
    }
    Err("Codex CLI was not found. Install it or set its executable path in Settings.".into())
}

fn executable(path: &Path) -> bool {
    let Ok(metadata) = path.metadata() else {
        return false;
    };
    if !metadata.is_file() {
        return false;
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        metadata.permissions().mode() & 0o111 != 0
    }
    #[cfg(not(unix))]
    true
}

#[cfg(not(target_os = "macos"))]
fn login_environment() -> (Option<OsString>, Vec<(&'static str, OsString)>) {
    (None, Vec::new())
}

#[cfg(target_os = "macos")]
fn login_environment() -> (Option<OsString>, Vec<(&'static str, OsString)>) {
    use std::{
        os::unix::ffi::OsStringExt,
        process::{Command, Stdio},
        sync::mpsc,
        time::{Duration, Instant},
    };
    let mut command = Command::new(find_shell());
    command.args([
        "-l",
        "-i",
        "-c",
        r#"printf '\036%s\037%s\037%s\036' "$PATH" "$VISUAL" "$EDITOR""#,
    ]);
    command
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null());
    let Ok(mut child) = command.spawn() else {
        return (None, Vec::new());
    };
    let stdout = child.stdout.take().unwrap();
    let (tx, rx) = mpsc::sync_channel(1);
    thread::spawn(move || {
        let mut output = Vec::new();
        let _ = stdout.take(64 * 1024).read_to_end(&mut output);
        let _ = tx.send(output);
    });
    let deadline = Instant::now() + Duration::from_secs(2);
    let output = rx.recv_timeout(deadline.saturating_duration_since(Instant::now()));
    while matches!(child.try_wait(), Ok(None)) && Instant::now() < deadline {
        thread::sleep(Duration::from_millis(15));
    }
    if matches!(child.try_wait(), Ok(None)) {
        let _ = child.kill();
        let _ = child.wait();
    }
    let Ok(output) = output else {
        return (None, Vec::new());
    };
    let Some(payload) = output.split(|byte| *byte == 0x1e).nth(1) else {
        return (None, Vec::new());
    };
    let mut values = payload.split(|byte| *byte == 0x1f);
    let path = values
        .next()
        .map(|bytes| OsString::from_vec(bytes.to_vec()));
    let editor = ["VISUAL", "EDITOR"]
        .into_iter()
        .zip(values)
        .filter(|(_, bytes)| !bytes.is_empty())
        .map(|(key, bytes)| (key, OsString::from_vec(bytes.to_vec())))
        .collect();
    (path.filter(|value| value != OsStr::new("")), editor)
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;
    use std::sync::mpsc;

    const TEST_TIMEOUT: Duration = Duration::from_secs(5);

    fn shell(cwd: &Path, script: &str) -> Launch {
        Launch {
            program: PathBuf::from("/bin/sh"),
            args: vec!["-c".into(), script.into()],
            cwd: cwd.to_owned(),
            env: HashMap::new(),
            rows: 24,
            cols: 80,
        }
    }

    fn capture() -> (Channel<InvokeResponseBody>, mpsc::Receiver<Vec<u8>>) {
        let (tx, rx) = mpsc::channel();
        let channel = Channel::new(move |body| {
            if let InvokeResponseBody::Raw(bytes) = body {
                let _ = tx.send(bytes);
            }
            Ok(())
        });
        (channel, rx)
    }

    fn await_text(output: &mpsc::Receiver<Vec<u8>>, expected: &str) {
        let deadline = Instant::now() + TEST_TIMEOUT;
        let mut buffered = Vec::new();
        loop {
            buffered.extend(
                output
                    .recv_timeout(deadline.saturating_duration_since(Instant::now()))
                    .unwrap_or_else(|error| {
                        panic!(
                            "Waiting for {expected:?}: {error}; received {:?}",
                            String::from_utf8_lossy(&buffered)
                        )
                    }),
            );
            if buffered
                .windows(expected.len())
                .any(|bytes| bytes == expected.as_bytes())
            {
                return;
            }
        }
    }

    #[test]
    fn six_terminals_keep_input_output_and_exit_isolated() {
        let manager = PtyManager::default();
        let directory = tempfile::tempdir().unwrap();
        let root = directory.path().canonicalize().unwrap();
        let (exit, exits) = mpsc::channel();
        let mut output = Vec::new();
        let script = r#"
            stty -echo
            printf 'ready\n'
            IFS= read -r first
            IFS= read -r second
            printf 'checkout=%s size=%s [%s] [%s]\n' "$PWD" "$(stty size)" "$first" "$second"
            exit 7
        "#;
        for slot in 0..6 {
            let id = format!("pane-{slot}");
            let cwd = root.join(&id);
            std::fs::create_dir(&cwd).unwrap();
            let (channel, rx) = capture();
            let exit = exit.clone();
            manager
                .start(id.clone(), shell(&cwd, script), channel, move |status| {
                    exit.send((slot, status.exit_code())).unwrap();
                })
                .unwrap();
            output.push((id, cwd, rx));
        }

        for (slot, (id, _, rx)) in output.iter().enumerate() {
            await_text(rx, "ready");
            manager
                .resize(id, 30 + slot as u16, 75 + slot as u16)
                .unwrap();
            manager
                .write(id, &format!("中文-{slot}\r🌱-{slot}\r"))
                .unwrap();
        }
        for (slot, (_, cwd, rx)) in output.iter().enumerate() {
            await_text(
                rx,
                &format!(
                    "checkout={} size={} {} [中文-{slot}] [🌱-{slot}]",
                    cwd.display(),
                    30 + slot,
                    75 + slot,
                ),
            );
        }
        let mut received = (0..6)
            .map(|_| exits.recv_timeout(TEST_TIMEOUT).unwrap())
            .collect::<Vec<_>>();
        received.sort_unstable();
        assert_eq!(received, (0..6).map(|slot| (slot, 7)).collect::<Vec<_>>());
        manager.shutdown();
        assert!(output.iter().all(|(id, _, _)| !manager.contains(id)));
    }

    #[test]
    fn stop_waits_for_an_uncooperative_child() {
        let manager = PtyManager::default();
        let directory = tempfile::tempdir().unwrap();
        let (channel, output) = capture();
        let (exit, exits) = mpsc::channel();
        let script = "trap '' HUP; printf 'ready\\n'; exec /bin/cat >/dev/null";
        manager
            .start(
                "terminal".into(),
                shell(directory.path(), script),
                channel,
                move |status| {
                    let _ = exit.send(status);
                },
            )
            .unwrap();
        await_text(&output, "ready");
        let pid = manager.session("terminal").unwrap().pid.unwrap() as libc::pid_t;
        manager.stop("terminal").unwrap();

        assert!(!manager.contains("terminal"));
        assert!(exits.try_recv().is_err());
        assert_eq!(unsafe { libc::kill(pid, 0) }, -1);
        assert_eq!(io::Error::last_os_error().raw_os_error(), Some(libc::ESRCH));
    }

    #[test]
    fn a_replacement_waits_for_the_prior_exit_callback() {
        let manager = PtyManager::default();
        let directory = tempfile::tempdir().unwrap();
        let (channel, _output) = capture();
        let (exiting, entered) = mpsc::channel();
        let (finish, released) = mpsc::channel();
        manager
            .start(
                "terminal".into(),
                shell(directory.path(), "exit 0"),
                channel,
                move |_| {
                    exiting.send(()).unwrap();
                    released.recv_timeout(TEST_TIMEOUT).unwrap();
                },
            )
            .unwrap();
        entered.recv_timeout(TEST_TIMEOUT).unwrap();

        assert!(manager.contains("terminal"));
        let (replacement, _output) = capture();
        assert_eq!(
            manager.start(
                "terminal".into(),
                shell(directory.path(), "exit 0"),
                replacement,
                |_| {}
            ),
            Err("This terminal is already running.".into()),
        );
        finish.send(()).unwrap();
        manager.stop("terminal").unwrap();
        assert!(!manager.contains("terminal"));
    }
}
