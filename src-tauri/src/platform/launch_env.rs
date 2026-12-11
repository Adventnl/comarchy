use std::{
    env,
    ffi::{OsStr, OsString},
    path::{Path, PathBuf},
    sync::OnceLock,
};

struct GuiEnvironment {
    path: OsString,
    editor: Vec<(&'static str, OsString)>,
}

static GUI_ENVIRONMENT: OnceLock<GuiEnvironment> = OnceLock::new();

fn gui_environment() -> &'static GuiEnvironment {
    GUI_ENVIRONMENT.get_or_init(|| {
        let (login_path, editor) = login_environment();
        let mut paths = Vec::new();
        #[cfg(target_os = "macos")]
        if let Some(bundled) = bundled_runtime().map(|runtime| runtime.join("bin")) {
            paths.push(bundled);
        }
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

pub(crate) fn gui_path() -> &'static OsStr {
    &gui_environment().path
}

pub(crate) fn system_tool(name: &str) -> std::process::Command {
    #[cfg(target_os = "macos")]
    {
        // Rust can use posix_spawn with an absolute executable and a child PATH override.
        let program = env::split_paths(gui_path())
            .map(|directory| directory.join(name))
            .find(|path| executable(path))
            .unwrap_or_else(|| PathBuf::from(name));
        let mut command = std::process::Command::new(program);
        command.env("PATH", gui_path());
        command.envs(super::proxy::environment(|_| false));
        command
    }
    #[cfg(not(target_os = "macos"))]
    std::process::Command::new(name)
}

#[cfg(target_os = "macos")]
fn bundled_runtime() -> Option<PathBuf> {
    let executable = env::current_exe().ok()?.canonicalize().ok()?;
    let macos = executable.parent()?;
    if macos.file_name()? != "MacOS" {
        return None;
    }
    let runtime = macos.parent()?.join("Resources/comarchy-runtime");
    runtime.is_dir().then_some(runtime)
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

pub(crate) fn installed_codex(configured: &str) -> Result<PathBuf, String> {
    let configured = configured.trim();
    if !configured.is_empty() {
        let path = PathBuf::from(configured);
        if path.is_absolute() && executable(&path) {
            return Ok(path);
        }
        return Err("Set the Codex executable to an absolute path to a runnable file.".into());
    }
    #[cfg(target_os = "macos")]
    if let Some(path) = bundled_runtime()
        .map(|runtime| runtime.join("codex/bin/codex"))
        .filter(|path| executable(path))
    {
        return Ok(path);
    }
    let program = if cfg!(windows) { "codex.exe" } else { "codex" };
    let mut candidates = env::split_paths(gui_path()).map(|path| path.join(program));
    if let Some(path) = candidates.find(|path| executable(path)) {
        return Ok(path);
    }
    #[cfg(target_os = "macos")]
    {
        let applications = PathBuf::from("/Applications");
        let user_applications =
            env::var_os("HOME").map(|home| PathBuf::from(home).join("Applications"));
        let bundled = [applications]
            .into_iter()
            .chain(user_applications)
            .flat_map(|directory| {
                [
                    directory.join("Codex.app/Contents/Resources/codex"),
                    directory.join("ChatGPT.app/Contents/Resources/codex-cli/bin/codex"),
                ]
            });
        if let Some(path) = bundled.into_iter().find(|path| executable(path)) {
            return Ok(path);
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
        io::Read,
        os::unix::ffi::OsStringExt,
        process::{Command, Stdio},
        sync::mpsc,
        thread,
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
    let Some(stdout) = child.stdout.take() else {
        let _ = child.kill();
        let _ = child.wait();
        return (None, Vec::new());
    };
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

pub(crate) fn gui_editor() -> impl Iterator<Item = (&'static str, &'static OsString)> {
    gui_environment()
        .editor
        .iter()
        .filter_map(|(name, value)| env::var_os(name).is_none().then_some((*name, value)))
}
