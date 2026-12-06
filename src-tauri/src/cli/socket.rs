use super::{Reply, Request, Response, PROTOCOL};
use serde_json::Value;
use std::{
    fs::{self, File, OpenOptions},
    hash::{DefaultHasher, Hash, Hasher},
    io::{self, BufRead, BufReader, Read, Write},
    os::unix::process::CommandExt,
    os::{
        fd::AsRawFd,
        unix::{
            fs::{DirBuilderExt, MetadataExt, OpenOptionsExt},
            net::{UnixListener, UnixStream},
        },
    },
    path::{Path, PathBuf},
    process::{Command, Stdio},
    sync::{
        atomic::{AtomicUsize, Ordering},
        Arc,
    },
    thread,
    time::{Duration, Instant},
};
use tauri::AppHandle;

const MAX_REQUEST: u64 = 1024 * 1024;
const MAX_CLIENTS: usize = 24;
const STARTUP_TIMEOUT: Duration = Duration::from_secs(15);

pub(super) struct Endpoint {
    socket: PathBuf,
    directory: PathBuf,
    config: Option<PathBuf>,
    uid: u32,
}

impl Endpoint {
    pub fn open() -> Result<Self, String> {
        let uid = unsafe { libc::geteuid() };
        let directory = PathBuf::from(format!("/tmp/comarchy-{uid}"));
        match fs::DirBuilder::new().mode(0o700).create(&directory) {
            Ok(()) => {}
            Err(error) if error.kind() == io::ErrorKind::AlreadyExists => {}
            Err(error) => return Err(error.to_string()),
        }
        let metadata = fs::symlink_metadata(&directory).map_err(|err| err.to_string())?;
        if !metadata.is_dir() || metadata.uid() != uid || metadata.mode() & 0o777 != 0o700 {
            return Err(format!(
                "Comarchy needs a private directory owned by you at {}.",
                directory.display()
            ));
        }
        let config = std::env::var_os("COMARCHY_PROFILE_DIR").map(PathBuf::from);
        let label = if let Some(path) = &config {
            if !path.is_absolute() {
                return Err("COMARCHY_PROFILE_DIR must be an absolute directory.".into());
            }
            let mut hasher = DefaultHasher::new();
            path.hash(&mut hasher);
            format!("{:016x}", hasher.finish())
        } else {
            "default".into()
        };
        Ok(Self {
            socket: directory.join(format!("{label}.sock")),
            directory,
            config,
            uid,
        })
    }

    fn file(&self, path: &Path) -> io::Result<File> {
        let file = OpenOptions::new()
            .read(true)
            .append(true)
            .create(true)
            .mode(0o600)
            .custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK)
            .open(path)?;
        let metadata = file.metadata()?;
        if !metadata.is_file() || metadata.uid() != self.uid || metadata.mode() & 0o777 != 0o600 {
            return Err(io::Error::other(
                "Comarchy lock and log files must be private.",
            ));
        }
        Ok(file)
    }

    pub fn bind(self) -> Result<Option<Listener>, String> {
        let lock = self
            .file(&self.socket.with_extension("lock"))
            .map_err(|err| err.to_string())?;
        if unsafe { libc::flock(lock.as_raw_fd(), libc::LOCK_EX | libc::LOCK_NB) } != 0 {
            let err = io::Error::last_os_error();
            return if err.kind() == io::ErrorKind::WouldBlock {
                Ok(None)
            } else {
                Err(err.to_string())
            };
        }
        match fs::remove_file(&self.socket) {
            Ok(()) => {}
            Err(error) if error.kind() == io::ErrorKind::NotFound => {}
            Err(error) => return Err(error.to_string()),
        }
        let socket = UnixListener::bind(&self.socket).map_err(|err| err.to_string())?;
        Ok(Some(Listener {
            socket,
            endpoint: self,
            _lock: lock,
        }))
    }

    fn connect(&self, start: bool) -> Result<UnixStream, String> {
        match UnixStream::connect(&self.socket) {
            Ok(stream) => return Ok(stream),
            Err(error)
                if matches!(
                    error.kind(),
                    io::ErrorKind::ConnectionRefused | io::ErrorKind::NotFound
                ) => {}
            Err(error) => return Err(error.to_string()),
        }
        let log = self.socket.with_extension("log");
        if start {
            let stdout = self.file(&log).map_err(|err| err.to_string())?;
            let stderr = stdout.try_clone().map_err(|err| err.to_string())?;
            let executable = std::env::current_exe().map_err(|err| err.to_string())?;
            Command::new(executable)
                .arg("--serve")
                .process_group(0)
                .current_dir(&self.directory)
                .stdin(Stdio::null())
                .stdout(stdout)
                .stderr(stderr)
                .spawn()
                .map_err(|err| format!("Could not start Comarchy: {err}"))?;
        }
        let deadline = Instant::now()
            + if start {
                STARTUP_TIMEOUT
            } else {
                Duration::from_secs(2)
            };
        loop {
            match UnixStream::connect(&self.socket) {
                Ok(stream) => return Ok(stream),
                Err(error)
                    if matches!(
                        error.kind(),
                        io::ErrorKind::ConnectionRefused | io::ErrorKind::NotFound
                    ) && Instant::now() < deadline =>
                {
                    thread::sleep(Duration::from_millis(50))
                }
                Err(error) => {
                    return Err(format!(
                        "Could not connect to Comarchy: {error}. Runtime log: {}",
                        log.display()
                    ))
                }
            }
        }
    }
}

pub(crate) struct Listener {
    socket: UnixListener,
    endpoint: Endpoint,
    _lock: File,
}

impl Listener {
    pub fn config(&self) -> Option<PathBuf> {
        self.endpoint
            .config
            .as_ref()
            .map(|directory| directory.join("workspace.json"))
    }

    pub fn start(self, app: AppHandle) {
        thread::spawn(move || {
            let clients = Arc::new(AtomicUsize::new(0));
            for stream in self.socket.incoming() {
                match stream {
                    Ok(stream) => {
                        if clients.fetch_add(1, Ordering::AcqRel) >= MAX_CLIENTS {
                            clients.fetch_sub(1, Ordering::AcqRel);
                            let _ = stream.set_write_timeout(Some(Duration::from_millis(100)));
                            let _ =
                                respond(stream, Err("Comarchy is busy. Retry the command.".into()));
                            continue;
                        }
                        let app = app.clone();
                        let clients = clients.clone();
                        thread::spawn(move || {
                            let _slot = ClientSlot(clients);
                            serve(stream, app);
                        });
                    }
                    Err(error) if error.kind() == io::ErrorKind::Interrupted => continue,
                    Err(_) => break,
                }
            }
        });
    }
}

impl Drop for Listener {
    fn drop(&mut self) {
        let _ = fs::remove_file(&self.endpoint.socket);
    }
}

struct ClientSlot(Arc<AtomicUsize>);

impl Drop for ClientSlot {
    fn drop(&mut self) {
        self.0.fetch_sub(1, Ordering::AcqRel);
    }
}

fn serve(stream: UnixStream, app: AppHandle) {
    let _ = stream.set_read_timeout(Some(Duration::from_secs(5)));
    let _ = stream.set_write_timeout(Some(Duration::from_secs(15)));
    let request = read_request(&stream);
    let quit = request
        .as_ref()
        .is_ok_and(|request| request.command == "app quit");
    let result = request
        .and_then(|request| tauri::async_runtime::block_on(crate::app::dispatch(&app, request)));
    let exit = quit && result.is_ok();
    let _ = respond(stream, result);
    if exit {
        app.exit(0);
    }
}

fn read_request(stream: &UnixStream) -> Result<Request, String> {
    let mut line = Vec::new();
    BufReader::new(stream.take(MAX_REQUEST + 1))
        .read_until(b'\n', &mut line)
        .map_err(|err| err.to_string())?;
    if line.len() as u64 > MAX_REQUEST || line.last() != Some(&b'\n') {
        return Err("Send one newline-terminated JSON request of at most 1 MiB.".into());
    }
    let request: Request =
        serde_json::from_slice(&line).map_err(|err| format!("Invalid CLI request: {err}"))?;
    if request.version != PROTOCOL {
        return Err("CLI protocol mismatch. Restart the desktop with the same build.".into());
    }
    Ok(request)
}

fn respond(mut stream: UnixStream, result: Result<Value, String>) -> io::Result<()> {
    let result = match result {
        Ok(result) => Reply::Ok { result },
        Err(error) => Reply::Error { error },
    };
    serde_json::to_writer(
        &mut stream,
        &Response {
            version: PROTOCOL,
            result,
        },
    )?;
    stream.write_all(b"\n")
}

pub(super) fn call(request: &Request, start: bool) -> Result<Value, String> {
    let endpoint = Endpoint::open()?;
    let mut message = serde_json::to_vec(request).map_err(|err| err.to_string())?;
    message.push(b'\n');
    if message.len() as u64 > MAX_REQUEST {
        return Err("CLI requests are limited to 1 MiB.".into());
    }
    let mut stream = endpoint.connect(start)?;
    stream
        .set_write_timeout(Some(Duration::from_secs(5)))
        .map_err(|err| err.to_string())?;
    stream.write_all(&message).map_err(|err| err.to_string())?;
    let reader = BufReader::new(stream);
    let response: Response = serde_json::from_reader(reader)
        .map_err(|error| format!("Invalid reply from Comarchy: {error}"))?;
    if response.version != PROTOCOL {
        return Err("CLI protocol mismatch. Restart the desktop with the same build.".into());
    }
    match response.result {
        Reply::Ok { result } => Ok(result),
        Reply::Error { error } => Err(error),
    }
}
