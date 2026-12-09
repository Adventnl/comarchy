use super::protocol::{connect_rpc, rpc, CONNECT_TIMEOUT};
use serde_json::json;
use std::{
    collections::HashMap,
    env,
    ffi::OsString,
    io,
    os::unix::process::CommandExt,
    path::{Path, PathBuf},
    process::{self, Child, Command, ExitStatus, Stdio},
    sync::mpsc,
    thread,
    time::{Duration, Instant},
};
use tempfile::TempDir;

const SUPERVISOR_MODE: &str = "--comarchy-internal-supervise-codex";
const SERVER_STOP_GRACE: Duration = Duration::from_millis(400);

enum SupervisorEvent {
    ParentClosed,
    ServerExited(io::Result<()>),
}

pub fn run_supervisor_if_requested() {
    let mut args = env::args_os().skip(1);
    if args.next().as_deref() != Some(SUPERVISOR_MODE.as_ref()) {
        return;
    }
    let (Some(executable), Some(socket), None) = (args.next(), args.next(), args.next()) else {
        process::exit(2);
    };
    let status = supervise_server(Path::new(&executable), Path::new(&socket));
    process::exit(status.ok().and_then(|status| status.code()).unwrap_or(1));
}

fn supervise_server(executable: &Path, socket: &Path) -> io::Result<ExitStatus> {
    let (events, notices) = mpsc::channel();
    let parent_events = events.clone();
    thread::Builder::new().spawn(move || {
        let _ = io::copy(&mut io::stdin().lock(), &mut io::sink());
        let _ = parent_events.send(SupervisorEvent::ParentClosed);
    })?;
    let mut child = Command::new(executable)
        .args([
            "--config",
            super::DEFAULT_MODE_QUESTIONS,
            "app-server",
            "--listen",
        ])
        .arg(format!("unix://{}", socket.display()))
        .stdin(Stdio::null())
        .process_group(0)
        .spawn()?;
    let pid = child.id() as libc::pid_t;
    let watcher = thread::Builder::new().spawn(move || {
        let _ = events.send(SupervisorEvent::ServerExited(wait_for_server_exit(pid)));
    });
    let result = watcher.and_then(|_| match notices.recv() {
        Ok(SupervisorEvent::ParentClosed) => {
            // The unreaped server remains the process-group leader until cleanup completes.
            unsafe { libc::kill(-pid, libc::SIGTERM) };
            let _ = notices.recv_timeout(SERVER_STOP_GRACE);
            Ok(())
        }
        Ok(SupervisorEvent::ServerExited(result)) => result,
        Err(_) => Err(io::Error::other("Codex App Server supervisor stopped")),
    });
    unsafe { libc::kill(-pid, libc::SIGKILL) };
    let status = child.wait();
    result.and(status)
}

fn wait_for_server_exit(pid: libc::pid_t) -> io::Result<()> {
    loop {
        let mut info = std::mem::MaybeUninit::<libc::siginfo_t>::uninit();
        // WNOWAIT leaves the child waitable so no other process can reuse its group ID.
        let result = unsafe {
            libc::waitid(
                libc::P_PID,
                pid as libc::id_t,
                info.as_mut_ptr(),
                libc::WEXITED | libc::WNOWAIT,
            )
        };
        if result == 0 {
            return Ok(());
        }
        let error = io::Error::last_os_error();
        if error.kind() != io::ErrorKind::Interrupted {
            return Err(error);
        }
    }
}

pub(super) struct Server {
    pub(super) executable: PathBuf,
    pub(super) path: PathBuf,
    pub(super) directory: TempDir,
    pub(super) child: Child,
}

impl Server {
    pub(super) fn start(
        executable: &Path,
        cwd: Option<&Path>,
        environment: &HashMap<OsString, OsString>,
    ) -> Result<Self, String> {
        // macOS sockaddr_un paths are limited to 103 bytes.
        let directory = tempfile::Builder::new()
            .prefix("comarchy-")
            .tempdir_in("/tmp")
            .map_err(|error| error.to_string())?;
        let path = directory.path().join("s");
        let current_executable = env::current_exe().map_err(|error| error.to_string())?;
        let mut command = Command::new(current_executable);
        if let Some(cwd) = cwd {
            command.current_dir(cwd);
        }
        #[cfg(target_os = "macos")]
        command.envs(crate::platform::proxy::environment(|name| {
            environment.contains_key(std::ffi::OsStr::new(name))
        }));
        let child = command
            .arg(SUPERVISOR_MODE)
            .arg(executable)
            .arg(&path)
            .env("PATH", crate::platform::launch_env::gui_path())
            .envs(environment)
            .stdin(Stdio::piped())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .process_group(0)
            .spawn()
            .map_err(|error| format!("Could not start Codex App Server: {error}"))?;
        let mut server = Self {
            executable: executable.to_owned(),
            path,
            directory,
            child,
        };
        let deadline = Instant::now() + CONNECT_TIMEOUT;
        while !server.path.exists() {
            if let Some(status) = server.child.try_wait().map_err(|error| error.to_string())? {
                return Err(format!("Codex App Server exited ({status})."));
            }
            if Instant::now() >= deadline {
                return Err("Codex App Server did not open its Unix socket.".into());
            }
            thread::sleep(Duration::from_millis(25));
        }
        tauri::async_runtime::block_on(async {
            let mut connection = connect_rpc(&server.path).await?;
            let probe = rpc(&mut connection, "thread/list", json!({ "limit": 1 })).await?;
            if !probe["data"].is_array() {
                return Err("Codex App Server returned an unsupported thread list.".to_owned());
            }
            Ok(())
        })?;
        Ok(server)
    }
}

impl Drop for Server {
    fn drop(&mut self) {
        drop(self.child.stdin.take());
        let _ = self.child.wait();
    }
}
