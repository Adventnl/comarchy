use crate::platform::{
    background,
    launch_env::system_tool,
    process::{capture, capture_lines, command_output, spawn_piped},
};
use std::{
    fs,
    io::{self, Write},
    path::{Path, PathBuf},
    process::{Child, ExitStatus, Stdio},
    sync::{Arc, Mutex},
    thread,
    time::{Duration, Instant},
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
    run_git(
        cwd,
        args,
        read_only,
        input,
        limit,
        GitOptions {
            literal: args.first() != Some(&"check-ignore"),
            ..Default::default()
        },
    )
}

pub(super) fn clean_git(cwd: &Path, args: &[&str], read_only: bool) -> Result<GitOutput, String> {
    run_git(
        cwd,
        args,
        read_only,
        None,
        MAX_GIT_OUTPUT,
        GitOptions::default(),
    )
}

type GitProgress = Box<dyn FnMut(String) + Send>;

pub(super) fn git_with_index(cwd: &Path, index: &Path, args: &[&str]) -> Result<GitOutput, String> {
    run_git(
        cwd,
        args,
        false,
        None,
        MAX_GIT_OUTPUT,
        GitOptions {
            literal: true,
            index: Some(index),
            ..Default::default()
        },
    )?
    .checked(&[0])
}

#[derive(Default)]
struct GitOptions<'a> {
    literal: bool,
    index: Option<&'a Path>,
    progress: Option<GitProgress>,
}

fn run_git(
    cwd: &Path,
    args: &[&str],
    read_only: bool,
    input: Option<&[u8]>,
    limit: usize,
    options: GitOptions<'_>,
) -> Result<GitOutput, String> {
    let GitOptions {
        literal,
        index,
        progress,
    } = options;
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
    if let Some(index) = index {
        command.env("GIT_INDEX_FILE", index);
    }
    if literal {
        command.arg("--literal-pathspecs");
    }
    let output = command_output();
    let transfer = matches!(args.first(), Some(&("fetch" | "pull" | "push")));
    let network = transfer
        || matches!(args.first(), Some(&("clone" | "ls-remote")))
        || args.starts_with(&["remote", "set-head"]);
    if network {
        command.args(["-c", "http.lowSpeedLimit=1", "-c", "http.lowSpeedTime=30"]);
        #[cfg(unix)]
        std::os::unix::process::CommandExt::process_group(&mut command, 0);
    }
    if transfer {
        command.args([args[0], "--progress"]).args(&args[1..]);
    } else {
        command.args(args);
    }
    command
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
    let diagnostic_output = output.clone();
    let activity = network.then(|| Arc::new(Mutex::new(Instant::now())));
    let stderr_activity = activity.clone();
    let stderr = thread::spawn(move || {
        if progress.is_none() && diagnostic_output.is_none() && stderr_activity.is_none() {
            return capture(stderr, 16 * 1024).map(|(bytes, _)| bytes);
        }
        let mut progress = progress;
        capture_lines(stderr, |line| {
            if let Some(activity) = &stderr_activity {
                *activity.lock().unwrap() = Instant::now();
            }
            if let Some(progress) = &mut progress {
                progress(line);
            } else if let Some(output) = &diagnostic_output {
                output(line);
            }
        })
    });
    if let (Some(input), Some(mut stdin)) = (input, child.stdin.take()) {
        if let Err(err) = stdin.write_all(input) {
            if err.kind() != io::ErrorKind::BrokenPipe {
                let _ = child.kill();
            }
        }
    }
    let status = if let Some(activity) = activity {
        wait_for_transfer(&mut child, &activity, Duration::from_secs(45), || {
            stdout.is_finished() && stderr.is_finished()
        })?
    } else {
        child.wait().map_err(|err| err.to_string())?
    };
    let (bytes, truncated) = stdout
        .join()
        .map_err(|_| "Could not read Git output.")?
        .map_err(|err| err.to_string())?;
    let error = stderr
        .join()
        .map_err(|_| "Could not read Git diagnostics.")?
        .map_err(|err| err.to_string())?;
    if !read_only {
        if let Some(output) = output {
            capture_lines(&bytes[..], |line| output(line)).map_err(|err| err.to_string())?;
        }
    }
    Ok(GitOutput {
        bytes,
        truncated,
        status,
        error: String::from_utf8_lossy(&error).trim().to_owned(),
    })
}

fn wait_for_transfer(
    child: &mut Child,
    activity: &Mutex<Instant>,
    timeout: Duration,
    drained: impl Fn() -> bool,
) -> Result<ExitStatus, String> {
    loop {
        if let Some(status) = child.try_wait().map_err(|err| err.to_string())? {
            if drained() {
                return Ok(status);
            }
        }
        if activity.lock().unwrap().elapsed() >= timeout {
            // The HTTP or SSH helper can keep the pipes open after Git exits.
            #[cfg(unix)]
            unsafe {
                libc::killpg(child.id() as libc::pid_t, libc::SIGKILL);
            }
            let _ = child.kill();
            let _ = child.wait();
            return Err(
                "Git timed out waiting for the remote. Check your connection and retry.".into(),
            );
        }
        thread::sleep(Duration::from_millis(25));
    }
}

pub(super) fn read_git(cwd: &Path, args: &[&str]) -> Result<GitOutput, String> {
    git(cwd, args, true, None, MAX_GIT_OUTPUT)?.checked(&[0])
}

pub(super) fn line_ending(value: &str) -> &str {
    value.strip_suffix('\n').unwrap_or(value)
}

pub(crate) fn root_for(path: &Path) -> Result<PathBuf, String> {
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

#[derive(serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct WorkspaceFolder {
    pub(crate) path: PathBuf,
    pub(crate) plain_folder: bool,
}

#[tauri::command]
pub async fn workspace_folder(path: String) -> Result<WorkspaceFolder, String> {
    background(move || {
        let folder = Path::new(&path)
            .canonicalize()
            .map_err(|error| error.to_string())?;
        if !folder.is_dir() {
            return Err("Choose a folder.".into());
        }
        Ok(match root_for(&folder) {
            Ok(path) => WorkspaceFolder {
                path,
                plain_folder: false,
            },
            Err(_) => WorkspaceFolder {
                path: folder,
                plain_folder: true,
            },
        })
    })
    .await
}

fn github_repository_name(url: &str) -> Result<&str, String> {
    let path = [
        "https://github.com/",
        "git@github.com:",
        "ssh://git@github.com/",
    ]
    .iter()
    .find_map(|prefix| url.strip_prefix(prefix));
    let valid_component = |part: &str| {
        !part.is_empty()
            && part != "."
            && part != ".."
            && part
                .bytes()
                .all(|byte| byte.is_ascii_alphanumeric() || b"._-".contains(&byte))
    };
    if let Some((owner, repo)) = path.and_then(|path| path.split_once('/')) {
        let name = repo.strip_suffix(".git").unwrap_or(repo);
        if valid_component(owner) && valid_component(name) && !name.eq_ignore_ascii_case(".git") {
            return Ok(name);
        }
    }
    Err("Enter a GitHub HTTPS or SSH clone URL.".into())
}

fn clone_repository(
    parent: &Path,
    url: &str,
    name: &str,
    progress: Option<GitProgress>,
) -> Result<WorkspaceFolder, String> {
    let parent = parent.canonicalize().map_err(|error| error.to_string())?;
    let path = parent.join(name);
    fs::create_dir(&path).map_err(|error| match error.kind() {
        io::ErrorKind::AlreadyExists => {
            format!("A folder named {name} already exists. Choose another location.")
        }
        _ => format!("Could not create the destination folder. {error}"),
    })?;
    let result = run_git(
        &parent,
        &[
            "clone",
            if progress.is_some() {
                "--progress"
            } else {
                "--no-progress"
            },
            "--",
            url,
            name,
        ],
        false,
        None,
        0,
        GitOptions {
            literal: true,
            progress,
            ..Default::default()
        },
    )
    .and_then(|output| output.checked(&[0]));
    if let Err(error) = result {
        let _ = fs::remove_dir(&path);
        return Err(format!("Could not clone the repository. {error}"));
    }
    Ok(WorkspaceFolder {
        path,
        plain_folder: false,
    })
}

#[tauri::command]
pub async fn workspace_clone(
    url: String,
    parent: String,
    on_progress: tauri::ipc::Channel<String>,
) -> Result<WorkspaceFolder, String> {
    clone_workspace_repository(
        url,
        parent,
        Some(Box::new(move |line| {
            let _ = on_progress.send(line);
        })),
    )
    .await
}

pub(crate) async fn clone_workspace_repository(
    url: String,
    parent: String,
    progress: Option<GitProgress>,
) -> Result<WorkspaceFolder, String> {
    background(move || {
        let url = url.trim().trim_end_matches('/');
        let name = github_repository_name(url)?;
        clone_repository(Path::new(&parent), url, name, progress)
    })
    .await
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn clone_url_requires_a_github_repository() {
        for url in [
            "https://github.com/owner/my-repo.git",
            "git@github.com:owner/my-repo.git",
            "ssh://git@github.com/owner/my-repo",
        ] {
            assert_eq!(github_repository_name(url).unwrap(), "my-repo");
        }
        for url in [
            "https://github.com.example/owner/repo.git",
            "https://token@github.com/owner/repo.git",
            "https://github.com/owner/../repo",
            "https://github.com/owner/..",
            "https://github.com/owner/.git.git",
        ] {
            assert!(github_repository_name(url).is_err(), "{url}");
        }
    }

    #[test]
    fn clone_uses_chosen_parent_and_preserves_existing_destinations() {
        let temp = tempfile::tempdir().unwrap();
        let source = temp.path().join("source");
        fs::create_dir(&source).unwrap();
        git(&source, &["init", "--bare"], false, None, MAX_GIT_OUTPUT)
            .unwrap()
            .checked(&[0])
            .unwrap();
        let parent = temp.path().join("chosen");
        fs::create_dir(&parent).unwrap();
        let url = source.to_str().unwrap();
        let (progress, output) = std::sync::mpsc::channel();
        let folder = clone_repository(
            &parent,
            url,
            "repo",
            Some(Box::new(move |line| {
                progress.send(line).unwrap();
            })),
        )
        .unwrap();
        assert!(output.try_iter().any(|line| line.contains("repo")));
        assert_eq!(folder.path, parent.canonicalize().unwrap().join("repo"));
        assert_eq!(root_for(&folder.path).unwrap(), folder.path);
        assert!(!folder.plain_folder);
        let marker = folder.path.join("keep");
        fs::write(&marker, "keep").unwrap();
        assert!(clone_repository(&parent, url, "repo", None).is_err());
        assert_eq!(fs::read_to_string(marker).unwrap(), "keep");
        assert!(clone_repository(&parent, "./missing", "retry", None).is_err());
        assert!(!parent.join("retry").exists());
        assert!(clone_repository(&parent, url, "retry", None).is_ok());
    }

    #[test]
    fn clone_progress_reads_carriage_returns_and_preserves_the_final_diagnostic() {
        let (progress, output) = std::sync::mpsc::channel();
        let stderr = b"Receiving objects: 25%\rReceiving objects: 100%\r\nfatal: connection closed";
        let tail = capture_lines(&stderr[..], |line| progress.send(line).unwrap()).unwrap();
        drop(progress);
        assert_eq!(
            output.into_iter().collect::<Vec<_>>(),
            [
                "Receiving objects: 25%",
                "Receiving objects: 100%",
                "fatal: connection closed",
            ]
        );
        assert!(tail.ends_with(b"fatal: connection closed\n"));
    }

    #[cfg(unix)]
    #[test]
    fn idle_git_transfer_terminates_the_remote_helper() {
        use std::{os::unix::process::CommandExt, process::Command};

        let mut command = Command::new("sh");
        command.args(["-c", "sleep 20 & wait"]).process_group(0);
        let (mut child, stdout, stderr) = spawn_piped(&mut command, "Git").unwrap();
        let (send, drained) = std::sync::mpsc::channel();
        let reader = thread::spawn(move || {
            capture(stdout, 0).unwrap();
            capture(stderr, 0).unwrap();
            send.send(()).unwrap();
        });
        let error = wait_for_transfer(
            &mut child,
            &Mutex::new(Instant::now()),
            Duration::from_millis(100),
            || reader.is_finished(),
        )
        .unwrap_err();
        assert!(error.contains("timed out waiting for the remote"));
        drained.recv_timeout(Duration::from_secs(2)).unwrap();
        reader.join().unwrap();
    }
}
