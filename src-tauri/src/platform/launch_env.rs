use semver::Version;
use std::{
    collections::HashSet,
    env,
    ffi::{OsStr, OsString},
    path::{Path, PathBuf},
    process::{Command, Stdio},
    sync::OnceLock,
    time::Duration,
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
        for path in login_path
            .iter()
            .chain(env::var_os("PATH").iter())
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
        if let Some(bin) = bundled_bin() {
            paths.push(bin);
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
        let program = bundled_bin()
            .into_iter()
            .chain(env::split_paths(gui_path()))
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

fn bundled_bin() -> Option<PathBuf> {
    #[cfg(target_os = "macos")]
    return bundled_runtime().map(|runtime| runtime.join("bin"));
    #[cfg(not(target_os = "macos"))]
    None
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
    let program = if cfg!(windows) { "codex.exe" } else { "codex" };
    let mut candidates: Vec<_> = env::split_paths(gui_path())
        .filter(|path| path.is_absolute())
        .map(|directory| directory.join(program))
        .collect();
    #[cfg(target_os = "macos")]
    {
        let applications = PathBuf::from("/Applications");
        let user_applications =
            env::var_os("HOME").map(|home| PathBuf::from(home).join("Applications"));
        candidates.extend(
            [applications]
                .into_iter()
                .chain(user_applications)
                .flat_map(|directory| {
                    [
                        directory.join("Codex.app/Contents/Resources/codex"),
                        directory.join("ChatGPT.app/Contents/Resources/codex-cli/bin/codex"),
                    ]
                }),
        );
    }
    if let Some(bin) = bundled_bin() {
        candidates.push(bin.join(program));
    }
    newest_codex(candidates)
}

pub(crate) fn codex_version(executable: &Path) -> Result<String, String> {
    super::process::run_with_timeout(
        Command::new(executable)
            .arg("--version")
            .stdin(Stdio::null()),
        "Codex version check",
        Duration::from_secs(5),
    )
}

fn newest_codex(candidates: impl IntoIterator<Item = PathBuf>) -> Result<PathBuf, String> {
    let mut seen = HashSet::new();
    let mut newest: Option<(Version, PathBuf)> = None;
    let mut first_error = None;
    for path in candidates {
        if !executable(&path) || !seen.insert(path.canonicalize().unwrap_or_else(|_| path.clone()))
        {
            continue;
        }
        let version = codex_version(&path).and_then(|output| {
            output
                .lines()
                .filter_map(|line| line.trim().strip_prefix("codex-cli "))
                .find_map(|version| Version::parse(version.trim()).ok())
                .ok_or_else(|| "Codex returned an unrecognized version.".into())
        });
        match version {
            Ok(version) => {
                if newest
                    .as_ref()
                    .is_none_or(|(current, _)| version.cmp_precedence(current).is_gt())
                {
                    newest = Some((version, path));
                }
            }
            Err(error) => {
                first_error.get_or_insert_with(|| format!("{}: {error}", path.display()));
            }
        }
    }
    if let Some((_, path)) = newest {
        return Ok(path);
    }
    Err(match first_error {
        Some(error) => format!(
            "Could not detect a working Codex CLI. {error} Set its executable path in Settings."
        ),
        None => {
            "Codex CLI was not found. Install it or set its executable path in Settings.".into()
        }
    })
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

#[cfg(all(test, unix))]
mod tests {
    use super::*;
    use std::{fs, os::unix::fs::PermissionsExt};

    fn write_cli(path: &Path, output: &str, status: u8) {
        fs::write(
            path,
            format!("#!/bin/sh\nprintf '%s\\n' '{output}'\nexit {status}\n"),
        )
        .unwrap();
        fs::set_permissions(path, fs::Permissions::from_mode(0o755)).unwrap();
    }

    #[test]
    fn auto_detection_follows_installed_versions_across_launches() {
        let directory = tempfile::tempdir().unwrap();
        let first = directory.path().join("first");
        let second = directory.path().join("second");
        let broken = directory.path().join("broken");
        let candidates = || [first.clone(), second.clone(), broken.clone()];

        write_cli(&first, "codex-cli 1.7.9", 0);
        write_cli(&second, "codex-cli 1.7.10", 0);
        write_cli(&broken, "codex-cli 99.0.0", 1);
        assert_eq!(newest_codex(candidates()).unwrap(), second);

        write_cli(&first, "codex-cli 1.7.10-rc.1", 0);
        assert_eq!(newest_codex(candidates()).unwrap(), second);

        write_cli(&first, "codex-cli 1.7.11", 0);
        assert_eq!(newest_codex(candidates()).unwrap(), first);

        write_cli(&first, "unrecognized version", 0);
        assert_eq!(newest_codex(candidates()).unwrap(), second);
        fs::remove_file(&second).unwrap();
        assert!(newest_codex(candidates())
            .unwrap_err()
            .contains("unrecognized version"));

        assert_eq!(installed_codex(broken.to_str().unwrap()).unwrap(), broken);
    }
}
