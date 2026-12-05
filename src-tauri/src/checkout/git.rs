use crate::platform::{
    background,
    launch_env::system_tool,
    process::{capture, spawn_piped},
};
use std::{
    io::{self, Write},
    path::{Path, PathBuf},
    process::{ExitStatus, Stdio},
    thread,
};

pub(super) struct GitOutput {
    pub(super) bytes: Vec<u8>,
    pub(super) truncated: bool,
    pub(super) status: ExitStatus,
    pub(super) error: String,
}

impl GitOutput {
    pub(super) fn checked(self, accepted: &[i32]) -> Result<Self, String> {
        if self
            .status
            .code()
            .is_some_and(|code| accepted.contains(&code))
        {
            return Ok(self);
        }
        if self.error.contains("index.lock")
            || self.error.contains("Unable to create") && self.error.contains(".lock")
        {
            return Err("Git is using a lock for this checkout. Wait for the operation to finish and try again.".into());
        }
        if self.error.is_empty() {
            return Err(format!("Git exited with {}.", self.status));
        }
        Err(self.error)
    }

    pub(super) fn text(&self) -> String {
        String::from_utf8_lossy(&self.bytes).into_owned()
    }
}

pub(super) fn git(
    cwd: &Path,
    args: &[&str],
    read_only: bool,
    input: Option<&[u8]>,
    limit: usize,
) -> Result<GitOutput, String> {
    let mut command = system_tool("git");
    command.current_dir(cwd).arg("--no-pager");
    for key in [
        "GIT_DIR",
        "GIT_WORK_TREE",
        "GIT_INDEX_FILE",
        "GIT_COMMON_DIR",
        "GIT_PREFIX",
        "GIT_OBJECT_DIRECTORY",
        "GIT_ALTERNATE_OBJECT_DIRECTORIES",
        "GIT_LITERAL_PATHSPECS",
        "GIT_GLOB_PATHSPECS",
        "GIT_NOGLOB_PATHSPECS",
        "GIT_ICASE_PATHSPECS",
    ] {
        command.env_remove(key);
    }
    if args.first() != Some(&"check-ignore") {
        command.arg("--literal-pathspecs");
    }
    command
        .args(args)
        .env("GIT_TERMINAL_PROMPT", "0")
        .stdin(if input.is_some() {
            Stdio::piped()
        } else {
            Stdio::null()
        });
    if read_only {
        command.env("GIT_OPTIONAL_LOCKS", "0");
    }
    let (mut child, stdout, stderr) = spawn_piped(&mut command, "Git")?;
    let stdout = thread::spawn(move || capture(stdout, limit));
    let stderr = thread::spawn(move || capture(stderr, 16 * 1024));
    if let (Some(input), Some(mut stdin)) = (input, child.stdin.take()) {
        if let Err(err) = stdin.write_all(input) {
            if err.kind() != io::ErrorKind::BrokenPipe {
                let _ = child.kill();
            }
        }
    }
    let status = child.wait().map_err(|err| err.to_string())?;
    let (bytes, truncated) = stdout
        .join()
        .map_err(|_| "Could not read Git output.")?
        .map_err(|err| err.to_string())?;
    let (stderr, _) = stderr
        .join()
        .map_err(|_| "Could not read Git diagnostics.")?
        .map_err(|err| err.to_string())?;
    Ok(GitOutput {
        bytes,
        truncated,
        status,
        error: String::from_utf8_lossy(&stderr).trim().to_owned(),
    })
}

pub(super) fn read_git(cwd: &Path, args: &[&str]) -> Result<GitOutput, String> {
    git(cwd, args, true, None, MAX_GIT_OUTPUT)?.checked(&[0])
}

pub(super) fn line_ending(value: &str) -> &str {
    value.strip_suffix('\n').unwrap_or(value)
}

pub(super) fn root_for(path: &Path) -> Result<PathBuf, String> {
    let result = read_git(path, &["rev-parse", "--show-toplevel"])?;
    let text = result.text();
    Path::new(line_ending(&text))
        .canonicalize()
        .map_err(|err| err.to_string())
}

pub(super) fn git_path(root: &Path, argument: &str) -> Result<PathBuf, String> {
    let result = read_git(root, &["rev-parse", "--path-format=absolute", argument])?;
    Ok(PathBuf::from(line_ending(&result.text())))
}

pub(super) fn index_lock(root: &Path) -> Result<PathBuf, String> {
    let result = read_git(
        root,
        &[
            "rev-parse",
            "--path-format=absolute",
            "--git-path",
            "index.lock",
        ],
    )?;
    Ok(PathBuf::from(line_ending(&result.text())))
}

#[tauri::command]
pub async fn repository_root(path: String) -> Result<String, String> {
    background(move || Ok(root_for(Path::new(&path))?.to_string_lossy().into_owned())).await
}

pub(super) fn branch_name(root: &Path, branch: &str) -> Result<(), String> {
    if branch.starts_with('-') || branch.contains("@{") {
        return Err("Enter a valid branch name.".into());
    }
    read_git(root, &["check-ref-format", "--branch", branch])?;
    Ok(())
}

pub(super) fn revision(root: &Path, value: &str) -> Result<String, String> {
    let result = read_git(
        root,
        &[
            "rev-parse",
            "--verify",
            "--end-of-options",
            &format!("{value}^{{commit}}"),
        ],
    )?;
    Ok(line_ending(&result.text()).to_owned())
}

pub(super) const MAX_GIT_OUTPUT: usize = 8 * 1024 * 1024;

pub(crate) fn same_checkout_family(repository: &Path, cwd: &Path) -> Result<PathBuf, String> {
    fn common(path: &Path) -> Result<PathBuf, String> {
        git_path(path, "--git-common-dir")
            .map_err(|_| "Choose a Git checkout.".to_owned())?
            .canonicalize()
            .map_err(|error| error.to_string())
    }

    let cwd = cwd.canonicalize().map_err(|error| error.to_string())?;
    if common(repository)? != common(&cwd)? {
        return Err("The checkout does not belong to this repository.".into());
    }
    Ok(cwd)
}
