use super::session::{pty_size, Session, STOP_GRACE, STOP_TIMEOUT};
use crate::platform::launch_env::{gui_editor, gui_path};
use portable_pty::{native_pty_system, CommandBuilder, ExitStatus};
use std::{
    collections::HashMap,
    ffi::OsString,
    path::PathBuf,
    sync::{
        atomic::{AtomicBool, Ordering},
        Arc, Condvar, Mutex,
    },
    thread,
    time::Instant,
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

impl Launch {
    fn into_command(self) -> CommandBuilder {
        let mut command = CommandBuilder::new(self.program);
        command.args(self.args);
        command.cwd(self.cwd);
        command.env("TERM", "xterm-256color");
        command.env("COLORTERM", "truecolor");
        command.env("PATH", gui_path());
        for (name, value) in gui_editor() {
            command.env(name, value);
        }
        #[cfg(target_os = "macos")]
        for (name, value) in crate::platform::proxy::environment(|name| {
            self.env.contains_key(std::ffi::OsStr::new(name))
        }) {
            command.env(name, value);
        }
        for (name, value) in self.env {
            command.env(name, value);
        }
        command
    }
}

#[derive(Default)]
pub struct PtyManager {
    sessions: Arc<Mutex<HashMap<String, Arc<Session>>>>,
    shutting_down: AtomicBool,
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
        #[cfg(unix)]
        let (exit_reader, exit_writer) = std::os::unix::net::UnixStream::pair()
            .map_err(|error| format!("Create terminal exit signal: {error}"))?;
        #[cfg(target_os = "macos")]
        let executable = launch.program.canonicalize().ok();
        let mut child = pair
            .slave
            .spawn_command(launch.into_command())
            .map_err(|error| format!("Launch terminal: {error}"))?;
        drop(pair.slave);
        let session = Arc::new(Session {
            master: Mutex::new(pair.master),
            writer: Mutex::new(writer),
            killer: Mutex::new(child.clone_killer()),
            #[cfg(unix)]
            pid: child.process_id(),
            #[cfg(target_os = "macos")]
            executable,
            #[cfg(unix)]
            foreground: std::sync::atomic::AtomicI32::new(0),
            exited: AtomicBool::new(false),
            stopping: AtomicBool::new(false),
            closed: (Mutex::new(false), Condvar::new()),
        });
        sessions.insert(id.clone(), Arc::clone(&session));
        drop(sessions);

        let stream_session = Arc::clone(&session);
        let stream = thread::spawn(move || {
            stream_session.stream_output(
                reader,
                channel,
                #[cfg(unix)]
                exit_reader,
            );
        });
        let sessions = Arc::clone(&self.sessions);
        thread::spawn(move || {
            let status = child
                .wait()
                .unwrap_or_else(|_| ExitStatus::with_exit_code(1));
            session.exited.store(true, Ordering::Release);
            #[cfg(unix)]
            session.signal_foreground(libc::SIGKILL);
            #[cfg(unix)]
            drop(exit_writer);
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

    pub fn write(&self, id: &str, data: &[u8]) -> Result<(), String> {
        let session = self.session(id)?;
        let mut writer = session.writer.lock().unwrap();
        writer
            .write_all(data)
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

    pub fn foreground_command(&self, id: &str) -> bool {
        #[cfg(unix)]
        {
            let Some(session) = self.session(id).ok() else {
                return false;
            };
            let foreground = session.master.lock().unwrap().process_group_leader();
            foreground.is_some_and(|group| group > 1 && Some(group as u32) != session.pid)
        }
        #[cfg(not(unix))]
        {
            let _ = id;
            false
        }
    }

    #[cfg(target_os = "macos")]
    pub fn shell_idle(&self, id: &str, processes: &[(libc::pid_t, libc::pid_t)]) -> Option<bool> {
        let session = self.session(id).ok()?;
        let pid = libc::pid_t::try_from(session.pid?).ok()?;
        let executable = session.executable.as_ref()?;
        let mut path = [0u8; libc::PROC_PIDPATHINFO_MAXSIZE as usize];
        if unsafe { libc::proc_pidpath(pid, path.as_mut_ptr().cast(), path.len() as u32) } <= 0 {
            return None;
        }
        let actual = std::ffi::CStr::from_bytes_until_nul(&path).ok()?;
        use std::os::unix::ffi::OsStrExt;
        if executable.as_os_str().as_bytes() != actual.to_bytes() {
            return Some(false);
        }
        let has_job = processes.iter().any(|&(child, parent)| {
            child != pid && (parent == pid || unsafe { libc::getsid(child) } == pid)
        });
        Some(!has_job)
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

#[cfg(all(test, unix))]
mod tests;
