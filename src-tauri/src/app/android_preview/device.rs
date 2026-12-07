use std::{
    collections::BTreeMap,
    env, fs,
    io::{Read, Write},
    net::{TcpListener, TcpStream},
    path::{Path, PathBuf},
    process::{Child, Command, Output, Stdio},
    sync::Mutex,
    thread,
    time::{Duration, Instant},
};

static RESERVED_PORTS: Mutex<Vec<u16>> = Mutex::new(Vec::new());
const ADB_ADDRESS: &str = "127.0.0.1:5037";

#[derive(Clone)]
pub(super) struct Sdk {
    root: PathBuf,
    environment: BTreeMap<String, String>,
}

impl Sdk {
    pub(super) fn find(
        directory: &Path,
        environment: BTreeMap<String, String>,
    ) -> Result<Self, String> {
        let properties = fs::read_to_string(directory.join("local.properties")).unwrap_or_default();
        let configured = properties.lines().find_map(|line| {
            let (key, value) = line.split_once('=')?;
            (key.trim() == "sdk.dir")
                .then(|| PathBuf::from(value.trim().replace("\\:", ":").replace("\\\\", "\\")))
        });
        let standard = if cfg!(windows) {
            env::var_os("LOCALAPPDATA").map(|home| PathBuf::from(home).join("Android/Sdk"))
        } else {
            env::var_os("HOME").map(|home| {
                PathBuf::from(home).join(if cfg!(target_os = "macos") {
                    "Library/Android/sdk"
                } else {
                    "Android/Sdk"
                })
            })
        };
        let root = configured
            .or_else(|| {
                ["ANDROID_HOME", "ANDROID_SDK_ROOT"]
                    .into_iter()
                    .find_map(|key| {
                        environment
                            .get(key)
                            .map(PathBuf::from)
                            .or_else(|| env::var_os(key).map(PathBuf::from))
                    })
            })
            .or(standard)
            .filter(|root| root.is_dir())
            .ok_or(
                "Set ANDROID_HOME to an Android SDK with Emulator and Platform-Tools installed.",
            )?;
        #[cfg(target_os = "macos")]
        let mut environment = environment;
        #[cfg(target_os = "macos")]
        if !environment.contains_key("JAVA_HOME") && env::var_os("JAVA_HOME").is_none() {
            if let Some(path) = [
                "/Applications/Android Studio.app/Contents/jbr/Contents/Home",
                "/opt/homebrew/opt/openjdk@17/libexec/openjdk.jdk/Contents/Home",
                "/usr/local/opt/openjdk@17/libexec/openjdk.jdk/Contents/Home",
            ]
            .into_iter()
            .find(|path| Path::new(path).join("bin/java").is_file())
            {
                environment.insert("JAVA_HOME".into(), path.into());
            }
        }
        let sdk = Self { root, environment };
        if !sdk.binary("platform-tools/adb").is_file() || !sdk.binary("emulator/emulator").is_file()
        {
            return Err("Install Android Emulator and Platform-Tools in the Android SDK.".into());
        }
        Ok(sdk)
    }

    fn binary(&self, name: &str) -> PathBuf {
        self.root.join(format!("{name}{}", env::consts::EXE_SUFFIX))
    }

    pub(super) fn command(&self, program: impl AsRef<Path>) -> Command {
        let mut command = Command::new(program.as_ref());
        command
            .envs(&self.environment)
            .env("ANDROID_HOME", &self.root)
            .env("ANDROID_SDK_ROOT", &self.root);
        #[cfg(windows)]
        {
            use std::os::windows::process::CommandExt;
            command.creation_flags(0x08000000);
        }
        command
    }

    pub(super) fn avds(&self) -> Result<Vec<String>, String> {
        let mut names: Vec<_> = output(
            self.command(self.binary("emulator/emulator"))
                .arg("-list-avds"),
        )?
        .lines()
        .map(str::trim)
        .filter(|line| !line.is_empty())
        .map(str::to_owned)
        .collect();
        names.sort();
        names.dedup();
        Ok(names)
    }

    pub(super) fn apk_application(&self, apk: &Path) -> Result<String, String> {
        let tool = fs::read_dir(self.root.join("build-tools"))
            .into_iter()
            .flatten()
            .flatten()
            .filter_map(|entry| {
                let name = entry.file_name();
                let version = name
                    .to_str()?
                    .split('.')
                    .map(str::parse::<u32>)
                    .collect::<Result<Vec<_>, _>>()
                    .ok()?;
                let binary = entry
                    .path()
                    .join(format!("aapt2{}", env::consts::EXE_SUFFIX));
                binary.is_file().then_some((version, binary))
            })
            .max()
            .map(|(_, binary)| binary)
            .ok_or("Install Android SDK Build-Tools to open APK files.")?;
        output(self.command(tool).args(["dump", "packagename"]).arg(apk))
            .map_err(|error| format!("Could not read the APK. {error}"))
    }

    fn adb(&self) -> Command {
        let mut command = self.command(self.binary("platform-tools/adb"));
        command
            .env_remove("ADB_SERVER_SOCKET")
            .env_remove("ANDROID_ADB_SERVER_ADDRESS")
            .env_remove("ANDROID_ADB_SERVER_PORT");
        command
    }

    pub(super) fn open(&self, avd: &str, log: &Path) -> Result<Device, String> {
        let mut reserved = RESERVED_PORTS.lock().unwrap();
        let devices = output(self.adb().arg("devices"))?;
        let mut port = None;
        for candidate in (5554..=5584).step_by(2) {
            let serial = format!("emulator-{candidate}");
            if devices
                .lines()
                .any(|line| line.split_whitespace().next() == Some(&serial))
            {
                let device = Device {
                    sdk: self.clone(),
                    serial,
                    owned: None,
                };
                if output(device.adb().args(["emu", "avd", "name"]))
                    .is_ok_and(|name| name.lines().next() == Some(avd))
                {
                    return Ok(device);
                }
            } else if port.is_none()
                && !reserved.contains(&candidate)
                && TcpListener::bind(("127.0.0.1", candidate)).is_ok()
                && TcpListener::bind(("127.0.0.1", candidate + 1)).is_ok()
            {
                port = Some(candidate);
            }
        }
        let port =
            port.ok_or("No free Android Emulator port. Stop an unused emulator and try again.")?;
        let child = spawn_logged(
            self.command(self.binary("emulator/emulator")).args([
                "-avd",
                avd,
                "-no-window",
                "-gpu",
                "host",
                "-port",
                &port.to_string(),
            ]),
            log,
        )?;
        reserved.push(port);
        Ok(Device {
            sdk: self.clone(),
            serial: format!("emulator-{port}"),
            owned: Some((child, port)),
        })
    }
}

pub(super) struct Device {
    sdk: Sdk,
    serial: String,
    owned: Option<(Child, u16)>,
}

impl Device {
    pub(super) fn adb(&self) -> Command {
        let mut command = self.sdk.adb();
        command.args(["-s", &self.serial]);
        command
    }

    pub(super) fn check(&mut self) -> Result<(), String> {
        if let Some((child, _)) = &mut self.owned {
            if let Some(status) = child.try_wait().map_err(|error| error.to_string())? {
                return Err(format!(
                    "Android Emulator exited ({status}). See Build output."
                ));
            }
        }
        Ok(())
    }

    pub(super) fn socket(&self, name: &str) -> std::io::Result<TcpStream> {
        let timeout = Some(Duration::from_secs(2));
        let mut socket = TcpStream::connect(ADB_ADDRESS)?;
        socket.set_read_timeout(timeout)?;
        socket.set_write_timeout(timeout)?;
        socket.set_nodelay(true)?;
        adb_request(&mut socket, &format!("host:transport:{}", self.serial))?;
        adb_request(&mut socket, &format!("localabstract:{name}"))?;
        Ok(socket)
    }
}

impl Drop for Device {
    fn drop(&mut self) {
        if let Some((mut child, port)) = self.owned.take() {
            if matches!(child.try_wait(), Ok(None))
                && output(self.adb().args(["emu", "kill"])).is_ok()
            {
                let deadline = Instant::now() + Duration::from_secs(3);
                while matches!(child.try_wait(), Ok(None)) && Instant::now() < deadline {
                    thread::sleep(Duration::from_millis(50));
                }
            }
            let _ = stop_child(&mut child);
            RESERVED_PORTS.lock().unwrap().retain(|item| *item != port);
        }
    }
}

fn adb_request(socket: &mut TcpStream, request: &str) -> std::io::Result<()> {
    write!(socket, "{:04x}{request}", request.len())?;
    let mut status = [0; 4];
    socket.read_exact(&mut status)?;
    if &status == b"OKAY" {
        return Ok(());
    }
    Err(std::io::Error::other("ADB socket is unavailable"))
}

pub(super) fn output(command: &mut Command) -> Result<String, String> {
    let Output {
        status,
        stdout,
        stderr,
    } = command
        .output()
        .map_err(|error| format!("Could not run {:?}. {error}", command.get_program()))?;
    if status.success() {
        return Ok(String::from_utf8_lossy(&stdout).trim().to_owned());
    }
    let details = if stderr.is_empty() { &stdout } else { &stderr };
    Err(format!(
        "{} ({status})",
        String::from_utf8_lossy(details).trim()
    ))
}

pub(super) fn spawn_logged(command: &mut Command, log: &Path) -> Result<Child, String> {
    let file = fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(log)
        .map_err(|error| error.to_string())?;
    let stderr = file.try_clone().map_err(|error| error.to_string())?;
    #[cfg(unix)]
    {
        use std::os::unix::process::CommandExt;
        command.process_group(0);
    }
    command
        .stdin(Stdio::null())
        .stdout(file)
        .stderr(stderr)
        .spawn()
        .map_err(|error| format!("Could not run {:?}. {error}", command.get_program()))
}

pub(super) fn stop_child(child: &mut Child) -> std::io::Result<()> {
    if child.try_wait()?.is_some() {
        return Ok(());
    }
    #[cfg(unix)]
    unsafe {
        libc::kill(-(child.id() as libc::pid_t), libc::SIGKILL);
    }
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        let _ = Command::new("taskkill.exe")
            .args(["/PID", &child.id().to_string(), "/T", "/F"])
            .creation_flags(0x08000000)
            .output();
    }
    let _ = child.kill();
    child.wait().map(|_| ())
}
