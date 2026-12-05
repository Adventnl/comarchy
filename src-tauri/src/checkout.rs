use notify::{EventKind, RecommendedWatcher, RecursiveMode, Watcher};
use serde::{Deserialize, Serialize};
use std::{
    collections::{HashMap, HashSet},
    ffi::OsStr,
    fs,
    io::{self, Read, Write},
    path::{Component, Path, PathBuf},
    process::{Command, Stdio},
    sync::{mpsc, Arc, Mutex},
    thread,
    time::{Duration, Instant},
};
use tauri::{AppHandle, Emitter, State};

const MAX_GIT_OUTPUT: usize = 8 * 1024 * 1024;
const MAX_PREVIEW: usize = 256 * 1024;
const MAX_ENTRIES: usize = 2_000;
const MAX_MATCHES: usize = 300;

#[derive(Clone, Default)]
pub struct CheckoutState {
    protection: Arc<Mutex<Protection>>,
    watchers: Arc<Mutex<HashMap<PathBuf, WatchEntry>>>,
}

#[derive(Default)]
struct Protection {
    active: HashMap<(PathBuf, bool), usize>,
    busy: HashSet<PathBuf>,
    changing: HashSet<PathBuf>,
}

pub struct CheckoutLease {
    protection: Arc<Mutex<Protection>>,
    key: (PathBuf, bool),
}

struct Mutation {
    protection: Arc<Mutex<Protection>>,
    common: PathBuf,
    changing: Option<PathBuf>,
}

impl CheckoutState {
    pub fn protect(&self, cwd: impl AsRef<Path>) -> Result<CheckoutLease, String> {
        self.lease(cwd.as_ref(), true)
    }

    pub fn protect_shell(&self, cwd: impl AsRef<Path>) -> Result<CheckoutLease, String> {
        self.lease(cwd.as_ref(), false)
    }

    fn lease(&self, cwd: &Path, codex: bool) -> Result<CheckoutLease, String> {
        let cwd = cwd.canonicalize().map_err(|err| err.to_string())?;
        let mut guard = self.protection.lock().map_err(|err| err.to_string())?;
        if guard.changing.iter().any(|path| cwd.starts_with(path)) {
            return Err(
                "A Git operation is changing this checkout. Try again when it finishes.".into(),
            );
        }
        let key = (cwd, codex);
        *guard.active.entry(key.clone()).or_insert(0) += 1;
        Ok(CheckoutLease {
            protection: self.protection.clone(),
            key,
        })
    }

    fn mutate(
        &self,
        root: &Path,
        changing: Option<&Path>,
        block_shells: bool,
    ) -> Result<Mutation, String> {
        let common = git_path(root, "--git-common-dir")?;
        let mut guard = self.protection.lock().map_err(|err| err.to_string())?;
        if guard.busy.contains(&common) {
            return Err("Another Git operation is running for this repository.".into());
        }
        if let Some(path) = changing {
            if guard
                .active
                .keys()
                .any(|(cwd, codex)| (*codex || block_shells) && cwd.starts_with(path))
            {
                return Err(
                    "Stop the running sessions in this checkout before changing it.".into(),
                );
            }
            guard.changing.insert(path.to_owned());
        }
        guard.busy.insert(common.clone());
        Ok(Mutation {
            protection: self.protection.clone(),
            common,
            changing: changing.map(Path::to_path_buf),
        })
    }
}

impl Drop for CheckoutLease {
    fn drop(&mut self) {
        if let Ok(mut guard) = self.protection.lock() {
            if let Some(count) = guard.active.get_mut(&self.key) {
                *count -= 1;
                if *count == 0 {
                    guard.active.remove(&self.key);
                }
            }
        }
    }
}

impl Drop for Mutation {
    fn drop(&mut self) {
        if let Ok(mut guard) = self.protection.lock() {
            guard.busy.remove(&self.common);
            if let Some(path) = &self.changing {
                guard.changing.remove(path);
            }
        }
    }
}

struct GitOutput {
    bytes: Vec<u8>,
    truncated: bool,
    code: Option<i32>,
    error: String,
}

impl GitOutput {
    fn checked(self, accepted: &[i32]) -> Result<Self, String> {
        if self.code.is_some_and(|code| accepted.contains(&code)) {
            return Ok(self);
        }
        if self.error.contains("index.lock")
            || self.error.contains("Unable to create") && self.error.contains(".lock")
        {
            return Err("Git is using a lock for this checkout. Wait for the operation to finish and try again.".into());
        }
        if self.error.is_empty() {
            return Err(format!(
                "Git exited with status {}.",
                self.code
                    .map_or_else(|| "unknown".into(), |code| code.to_string())
            ));
        }
        Err(self.error)
    }

    fn text(&self) -> String {
        String::from_utf8_lossy(&self.bytes).into_owned()
    }
}

fn capture(mut reader: impl Read, limit: usize) -> io::Result<(Vec<u8>, bool)> {
    let mut result = Vec::new();
    let mut chunk = [0u8; 8192];
    let mut truncated = false;
    loop {
        let count = reader.read(&mut chunk)?;
        if count == 0 {
            break;
        }
        let remaining = limit.saturating_sub(result.len());
        result.extend_from_slice(&chunk[..count.min(remaining)]);
        truncated |= count > remaining;
    }
    Ok((result, truncated))
}

fn git(
    cwd: &Path,
    args: &[&str],
    read_only: bool,
    input: Option<&[u8]>,
    limit: usize,
) -> Result<GitOutput, String> {
    let mut command = Command::new("git");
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
        .env("PATH", crate::pty::gui_path())
        .env("GIT_TERMINAL_PROMPT", "0")
        .stdin(if input.is_some() {
            Stdio::piped()
        } else {
            Stdio::null()
        })
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    if read_only {
        command.env("GIT_OPTIONAL_LOCKS", "0");
    }
    let mut child = command
        .spawn()
        .map_err(|err| format!("Could not start Git: {err}"))?;
    let stdout = child.stdout.take().expect("piped Git stdout");
    let stderr = child.stderr.take().expect("piped Git stderr");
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
        code: status.code(),
        error: String::from_utf8_lossy(&stderr).trim().to_owned(),
    })
}

fn read_git(cwd: &Path, args: &[&str]) -> Result<GitOutput, String> {
    git(cwd, args, true, None, MAX_GIT_OUTPUT)?.checked(&[0])
}

fn line_ending(value: &str) -> &str {
    value.strip_suffix('\n').unwrap_or(value)
}

fn root_for(path: &Path) -> Result<PathBuf, String> {
    let result = read_git(path, &["rev-parse", "--show-toplevel"])?;
    let text = result.text();
    Path::new(line_ending(&text))
        .canonicalize()
        .map_err(|err| err.to_string())
}

fn git_path(root: &Path, argument: &str) -> Result<PathBuf, String> {
    let result = read_git(root, &["rev-parse", "--path-format=absolute", argument])?;
    Ok(PathBuf::from(line_ending(&result.text())))
}

fn index_lock(root: &Path) -> Result<PathBuf, String> {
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

async fn background<T: Send + 'static>(
    work: impl FnOnce() -> Result<T, String> + Send + 'static,
) -> Result<T, String> {
    tauri::async_runtime::spawn_blocking(work)
        .await
        .map_err(|err| err.to_string())?
}

#[tauri::command]
pub async fn repository_root(path: String) -> Result<String, String> {
    background(move || Ok(root_for(Path::new(&path))?.to_string_lossy().into_owned())).await
}

#[derive(Serialize, Clone)]
#[serde(rename_all = "camelCase")]
pub struct Change {
    path: String,
    old_path: Option<String>,
    staged: Option<char>,
    unstaged: Option<char>,
    conflict: bool,
    untracked: bool,
}

#[derive(Serialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct CheckoutStatus {
    branch: Option<String>,
    detached: bool,
    upstream: Option<String>,
    ahead: u32,
    behind: u32,
    locked: bool,
    unborn: bool,
    changes: Vec<Change>,
    truncated: bool,
}

fn parse_status(output: GitOutput) -> CheckoutStatus {
    let mut status = CheckoutStatus {
        truncated: output.truncated,
        ..Default::default()
    };
    let mut records = output
        .bytes
        .split_inclusive(|byte| *byte == 0)
        .filter_map(|record| record.strip_suffix(&[0]));
    while let Some(record) = records.next() {
        let kind = record.first().copied().unwrap_or_default();
        let previous_path = (kind == b'2').then(|| records.next()).flatten();
        let Ok(text) = std::str::from_utf8(record) else {
            continue;
        };
        if let Some(head) = text.strip_prefix("# branch.head ") {
            status.detached = head == "(detached)";
            status.branch = (!status.detached).then(|| head.to_owned());
        } else if let Some(upstream) = text.strip_prefix("# branch.upstream ") {
            status.upstream = Some(upstream.into());
        } else if let Some(counts) = text.strip_prefix("# branch.ab ") {
            if let Some((ahead, behind)) = counts.split_once(' ') {
                status.ahead = ahead.trim_start_matches('+').parse().unwrap_or(0);
                status.behind = behind.trim_start_matches('-').parse().unwrap_or(0);
            }
        } else if text == "# branch.oid (initial)" {
            status.unborn = true;
        } else if let Some(path) = text.strip_prefix("? ") {
            status.changes.push(Change {
                path: path.into(),
                old_path: None,
                staged: None,
                unstaged: None,
                conflict: false,
                untracked: true,
            });
        } else if let Some(fields) = match kind {
            b'1' => Some(9),
            b'2' => Some(10),
            b'u' => Some(11),
            _ => None,
        } {
            let mut parts = text.splitn(fields, ' ');
            let Some(codes) = parts.nth(1) else { continue };
            let Some(path) = parts.last() else { continue };
            let mut codes = codes.chars().map(|code| (code != '.').then_some(code));
            status.changes.push(Change {
                path: path.into(),
                old_path: previous_path
                    .and_then(|path| std::str::from_utf8(path).ok())
                    .map(str::to_owned),
                staged: codes.next().flatten(),
                unstaged: codes.next().flatten(),
                conflict: kind == b'u',
                untracked: false,
            });
        }
    }
    status
}

fn get_status(root: &Path) -> Result<CheckoutStatus, String> {
    let output = read_git(
        root,
        &[
            "status",
            "--porcelain=v2",
            "--branch",
            "--untracked-files=all",
            "--renames",
            "-z",
        ],
    )?;
    let mut status = parse_status(output);
    status.locked = index_lock(root)?.exists();
    Ok(status)
}

#[tauri::command]
pub async fn checkout_status(cwd: String) -> Result<CheckoutStatus, String> {
    background(move || get_status(&root_for(Path::new(&cwd))?)).await
}

#[tauri::command]
pub async fn checkout_branch(cwd: String) -> Result<Option<String>, String> {
    background(move || {
        let output = git(
            Path::new(&cwd),
            &["symbolic-ref", "--quiet", "--short", "HEAD"],
            true,
            None,
            4_096,
        )?
        .checked(&[0, 1])?;
        Ok((output.code == Some(0)).then(|| line_ending(&output.text()).to_owned()))
    })
    .await
}

fn relative(path: &str, allow_empty: bool) -> Result<&Path, String> {
    let path = Path::new(path);
    if (!allow_empty && path.as_os_str().is_empty())
        || path.components().any(
            |component| !matches!(component, Component::Normal(name) if name != OsStr::new(".git")),
        )
    {
        return Err("Choose a path inside the checkout.".into());
    }
    Ok(path)
}

fn inside(root: &Path, path: &Path) -> Result<PathBuf, String> {
    let full = root
        .join(path)
        .canonicalize()
        .map_err(|err| err.to_string())?;
    if !full.starts_with(root) {
        return Err("This path points outside the checkout.".into());
    }
    Ok(full)
}

fn if_confirmed(confirmed: bool) -> Result<(), String> {
    if confirmed {
        Ok(())
    } else {
        Err("This operation requires confirmation.".into())
    }
}

fn branch_name(root: &Path, branch: &str) -> Result<(), String> {
    if branch.starts_with('-') || branch.contains("@{") {
        return Err("Enter a valid branch name.".into());
    }
    read_git(root, &["check-ref-format", "--branch", branch])?;
    Ok(())
}

fn revision(root: &Path, value: &str) -> Result<String, String> {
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

#[derive(Deserialize)]
#[serde(
    tag = "kind",
    rename_all = "camelCase",
    rename_all_fields = "camelCase"
)]
pub enum GitAction {
    Stage {
        path: String,
        old_path: Option<String>,
    },
    Unstage {
        path: String,
        old_path: Option<String>,
    },
    StageAll,
    UnstageAll,
    Discard {
        path: String,
        untracked: bool,
        confirmed: bool,
    },
    Diff {
        path: String,
        old_path: Option<String>,
        staged: bool,
        untracked: bool,
    },
    Commit {
        message: String,
    },
    Fetch,
    Pull {
        confirmed: bool,
    },
    Push,
    CreateBranch {
        branch: String,
    },
    SwitchBranch {
        branch: String,
        confirmed: bool,
    },
    Branches,
    Stash {
        message: String,
        confirmed: bool,
    },
    StashPop {
        confirmed: bool,
    },
    History,
    Compare {
        branch: String,
    },
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct GitReply {
    text: String,
    truncated: bool,
}

impl From<GitOutput> for GitReply {
    fn from(output: GitOutput) -> Self {
        let text = if output.bytes.is_empty() {
            output.error
        } else {
            output.text()
        };
        Self {
            text,
            truncated: output.truncated,
        }
    }
}

fn perform_git(state: &CheckoutState, root: &Path, action: GitAction) -> Result<GitReply, String> {
    use GitAction::*;
    let run_write = |args: &[&str], changes_checkout: bool| {
        let _mutation = state.mutate(root, changes_checkout.then_some(root), false)?;
        if index_lock(root)?.exists() {
            return Err("Git is using an index lock. Wait for it to finish and try again.".into());
        }
        Ok(git(root, args, false, None, MAX_GIT_OUTPUT)?
            .checked(&[0])?
            .into())
    };
    let run_read = |args: &[&str], accepted: &[i32]| {
        Ok(git(root, args, true, None, MAX_GIT_OUTPUT)?
            .checked(accepted)?
            .into())
    };

    match action {
        Stage { path, old_path } => {
            relative(&path, false)?;
            let mut args = vec!["add", "-A", "--", &path];
            if let Some(previous) = &old_path {
                relative(previous, false)?;
                if !read_git(root, &["ls-files", "-z", "--cached", "--", previous])?
                    .bytes
                    .is_empty()
                {
                    args.push(previous);
                }
            }
            run_write(&args, false)
        }
        Unstage { path, old_path } => {
            relative(&path, false)?;
            let mut args = if get_status(root)?.unborn {
                vec!["rm", "--force", "--cached", "--ignore-unmatch", "--", &path]
            } else {
                vec!["restore", "--staged", "--", &path]
            };
            if let Some(previous) = &old_path {
                relative(previous, false)?;
                args.push(previous);
            }
            run_write(&args, false)
        }
        StageAll => run_write(&["add", "-A", "--", "."], false),
        UnstageAll => {
            if get_status(root)?.unborn {
                run_write(
                    &[
                        "rm",
                        "--force",
                        "--cached",
                        "-r",
                        "--ignore-unmatch",
                        "--",
                        ".",
                    ],
                    false,
                )
            } else {
                run_write(&["restore", "--staged", "--", "."], false)
            }
        }
        Discard {
            path,
            untracked,
            confirmed,
        } => {
            if_confirmed(confirmed)?;
            let file = relative(&path, false)?;
            if fs::symlink_metadata(root.join(file)).is_ok_and(|meta| meta.is_dir()) {
                return Err("Choose a single file to restore or discard.".into());
            }
            if untracked {
                run_write(&["clean", "-f", "--", &path], false)
            } else {
                run_write(&["restore", "--worktree", "--", &path], false)
            }
        }
        Diff {
            path,
            old_path,
            staged,
            untracked,
        } => {
            relative(&path, false)?;
            if let Some(previous) = &old_path {
                relative(previous, false)?;
            }
            let mut args = vec!["diff", "--no-color", "--no-ext-diff", "--no-textconv"];
            if untracked {
                args.extend([
                    "--no-index",
                    "--",
                    if cfg!(windows) { "NUL" } else { "/dev/null" },
                    &path,
                ]);
                return run_read(&args, &[0, 1]);
            }
            if staged {
                args.push("--cached");
            }
            args.extend(["--", &path]);
            if let Some(previous) = &old_path {
                args.push(previous);
            }
            run_read(&args, &[0])
        }
        Commit { message } => {
            if message.trim().is_empty() {
                return Err("Enter a commit message.".into());
            }
            run_write(&["commit", "-m", &message], false)
        }
        Fetch => run_write(&["fetch"], false),
        Pull { confirmed } => {
            if_confirmed(confirmed)?;
            run_write(&["pull", "--ff-only"], true)
        }
        Push => run_write(&["push"], false),
        CreateBranch { branch } => {
            branch_name(root, &branch)?;
            run_write(&["branch", "--", &branch], false)
        }
        SwitchBranch { branch, confirmed } => {
            if_confirmed(confirmed)?;
            branch_name(root, &branch)?;
            run_write(&["switch", "--no-guess", "--", &branch], true)
        }
        Branches => run_read(
            &["for-each-ref", "--format=%(refname:short)", "refs/heads"],
            &[0],
        ),
        Stash { message, confirmed } => {
            if_confirmed(confirmed)?;
            let mut args = vec!["stash", "push", "--include-untracked"];
            if !message.trim().is_empty() {
                args.extend(["-m", &message]);
            }
            run_write(&args, true)
        }
        StashPop { confirmed } => {
            if_confirmed(confirmed)?;
            run_write(&["stash", "pop"], true)
        }
        History => run_read(
            &[
                "log",
                "--max-count=60",
                "--no-color",
                "--date=short",
                "--format=%h  %ad  %s",
            ],
            &[0],
        ),
        Compare { branch } => {
            let target = revision(root, &branch)?;
            run_read(
                &[
                    "diff",
                    "--no-color",
                    "--no-ext-diff",
                    "--no-textconv",
                    &format!("HEAD...{target}"),
                    "--",
                ],
                &[0],
            )
        }
    }
}

#[tauri::command]
pub async fn checkout_git(
    cwd: String,
    action: GitAction,
    state: State<'_, CheckoutState>,
) -> Result<GitReply, String> {
    let state = state.inner().clone();
    background(move || perform_git(&state, &root_for(Path::new(&cwd))?, action)).await
}

#[derive(Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Worktree {
    path: String,
    branch: Option<String>,
    head: Option<String>,
    main: bool,
    bare: bool,
    locked: bool,
    prunable: bool,
    dirty: Option<bool>,
}

fn list_worktrees(root: &Path, include_dirty: bool) -> Result<Vec<Worktree>, String> {
    let output = read_git(root, &["worktree", "list", "--porcelain", "-z"])?;
    if output.truncated {
        return Err("The worktree list is too large.".into());
    }
    let mut worktrees = Vec::new();
    let mut current = Worktree::default();
    for record in output.bytes.split(|byte| *byte == 0) {
        let Ok(record) = std::str::from_utf8(record) else {
            continue;
        };
        if let Some(path) = record.strip_prefix("worktree ") {
            current = Worktree {
                path: path.to_owned(),
                main: worktrees.is_empty(),
                ..Default::default()
            };
        } else if let Some(branch) = record.strip_prefix("branch refs/heads/") {
            current.branch = Some(branch.to_owned());
        } else if let Some(head) = record.strip_prefix("HEAD ") {
            current.head = Some(head.to_owned());
        } else if record == "bare" {
            current.bare = true;
        } else if record == "locked" || record.starts_with("locked ") {
            current.locked = true;
        } else if record == "prunable" || record.starts_with("prunable ") {
            current.prunable = true;
        } else if record.is_empty() && !current.path.is_empty() {
            if include_dirty && !current.prunable && !current.bare {
                current.dirty = worktree_dirty(Path::new(&current.path)).ok();
            }
            worktrees.push(std::mem::take(&mut current));
        }
    }
    Ok(worktrees)
}

fn worktree_dirty(path: &Path) -> Result<bool, String> {
    Ok(!read_git(
        path,
        &[
            "status",
            "--porcelain",
            "--untracked-files=normal",
            "--ignored=matching",
            "--ignore-submodules=none",
            "-z",
        ],
    )?
    .bytes
    .is_empty())
}

#[tauri::command]
pub async fn checkout_worktrees(
    cwd: String,
    include_dirty: Option<bool>,
) -> Result<Vec<Worktree>, String> {
    background(move || list_worktrees(&root_for(Path::new(&cwd))?, include_dirty.unwrap_or(false)))
        .await
}

#[tauri::command]
pub async fn checkout_worktree_create(
    cwd: String,
    path: String,
    branch: String,
    base: Option<String>,
    state: State<'_, CheckoutState>,
) -> Result<Worktree, String> {
    let state = state.inner().clone();
    background(move || {
        let root = root_for(Path::new(&cwd))?;
        let path = Path::new(&path);
        if !path.is_absolute() || fs::symlink_metadata(path).is_ok() || path.file_name().is_none() {
            return Err("Choose an unused absolute directory for the worktree.".into());
        }
        let parent = path.parent().expect("absolute path with a name");
        let target = parent
            .canonicalize()
            .map_err(|err| err.to_string())?
            .join(path.file_name().expect("validated name"));
        let target = target
            .to_str()
            .ok_or("The worktree path is not valid Unicode.")?;
        branch_name(&root, &branch)?;
        let base = revision(
            &root,
            base.as_deref()
                .filter(|value| !value.is_empty())
                .unwrap_or("HEAD"),
        )?;
        let _mutation = state.mutate(&root, None, false)?;
        git(
            &root,
            &["worktree", "add", "-b", &branch, "--", target, &base],
            false,
            None,
            MAX_GIT_OUTPUT,
        )?
        .checked(&[0])?;
        list_worktrees(&root, false)?
            .into_iter()
            .find(|item| item.path == target)
            .ok_or_else(|| "Git created the worktree. Refresh the worktree list to find it.".into())
    })
    .await
}

#[tauri::command]
pub async fn checkout_worktree_remove(
    cwd: String,
    path: String,
    confirmed: bool,
    force: Option<bool>,
    state: State<'_, CheckoutState>,
) -> Result<(), String> {
    let state = state.inner().clone();
    background(move || {
        if_confirmed(confirmed)?;
        let root = root_for(Path::new(&cwd))?;
        let target = Path::new(&path)
            .canonicalize()
            .map_err(|err| err.to_string())?;
        let worktree = list_worktrees(&root, false)?
            .into_iter()
            .find(|item| Path::new(&item.path) == target)
            .ok_or("This checkout is not a worktree of this repository.")?;
        if worktree.main || worktree.locked {
            return Err("The main checkout and locked worktrees cannot be removed.".into());
        }
        let _mutation = state.mutate(&root, Some(&target), true)?;
        if index_lock(&target)?.exists() {
            return Err(
                "Git is using an index lock in the worktree. Try again after it finishes.".into(),
            );
        }
        let mut args = vec!["worktree", "remove"];
        if force.unwrap_or(false) {
            args.push("--force");
        } else if worktree_dirty(&target)? {
            return Err(
                "This worktree contains uncommitted or ignored files. Review it before removing."
                    .into(),
            );
        }
        args.extend(["--", &worktree.path]);
        git(&root, &args, false, None, MAX_GIT_OUTPUT)?.checked(&[0])?;
        Ok(())
    })
    .await
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct FileEntry {
    name: String,
    path: String,
    directory: bool,
    symlink: bool,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct TreeReply {
    entries: Vec<FileEntry>,
    truncated: bool,
}

fn hidden(path: &str) -> bool {
    path.split('/').any(|component| component.starts_with('.'))
}

fn entry_path(path: &Path) -> String {
    path.iter()
        .map(|part| part.to_string_lossy())
        .collect::<Vec<_>>()
        .join("/")
}

fn ignore_root<'a>(root: &'a Path, directory: &'a Path) -> &'a Path {
    directory
        .ancestors()
        .take_while(|parent| *parent != root)
        .find(|parent| parent.join(".git").exists())
        .unwrap_or(root)
}

fn ignored_paths(root: &Path, paths: &[String]) -> Result<HashSet<String>, String> {
    if paths.is_empty() {
        return Ok(HashSet::new());
    }
    let input = paths
        .iter()
        .map(|path| format!("./{path}\0"))
        .collect::<String>();
    let output = git(
        root,
        &["check-ignore", "-z", "--stdin"],
        true,
        Some(input.as_bytes()),
        MAX_GIT_OUTPUT,
    )?
    .checked(&[0, 1])?;
    Ok(output
        .bytes
        .split(|byte| *byte == 0)
        .filter_map(|path| std::str::from_utf8(path).ok()?.strip_prefix("./"))
        .map(str::to_owned)
        .collect())
}

fn read_tree(
    root: &Path,
    directory: &str,
    show_hidden: bool,
    show_ignored: bool,
) -> Result<TreeReply, String> {
    let base = inside(root, relative(directory, true)?)?;
    let ignore_root = ignore_root(root, &base);
    let mut entries = Vec::new();
    for entry in fs::read_dir(&base).map_err(|err| err.to_string())? {
        let entry = entry.map_err(|err| err.to_string())?;
        let Ok(name) = entry.file_name().into_string() else {
            continue;
        };
        if name == ".git" || (!show_hidden && name.starts_with('.')) {
            continue;
        }
        let kind = entry.file_type().map_err(|err| err.to_string())?;
        if !kind.is_file() && !kind.is_dir() && !kind.is_symlink() {
            continue;
        }
        let path = entry.path();
        let relative = path.strip_prefix(root).map_err(|err| err.to_string())?;
        let ignore_relative = path
            .strip_prefix(ignore_root)
            .map_err(|err| err.to_string())?;
        let ignore_name = entry_path(ignore_relative);
        let ignore_name = if kind.is_dir() {
            format!("{ignore_name}/")
        } else {
            ignore_name
        };
        entries.push((
            FileEntry {
                name,
                path: entry_path(relative),
                directory: kind.is_dir(),
                symlink: kind.is_symlink(),
            },
            ignore_name,
        ));
    }
    entries.sort_by_cached_key(|(entry, _)| {
        (
            !entry.directory,
            entry.name.to_lowercase(),
            entry.name.clone(),
        )
    });
    let mut truncated = false;
    let mut visible = Vec::new();
    for chunk in entries.chunks(512) {
        let ignored = if show_ignored {
            HashSet::new()
        } else {
            ignored_paths(
                ignore_root,
                &chunk
                    .iter()
                    .map(|(_, name)| name.clone())
                    .collect::<Vec<_>>(),
            )?
        };
        for (entry, ignore_name) in chunk {
            if ignored.contains(ignore_name)
                && (!entry.directory
                    || read_git(
                        ignore_root,
                        &["ls-files", "-z", "--cached", "--", ignore_name],
                    )?
                    .bytes
                    .is_empty())
            {
                continue;
            }
            if visible.len() == MAX_ENTRIES {
                truncated = true;
                break;
            }
            visible.push(FileEntry {
                name: entry.name.clone(),
                path: entry.path.clone(),
                directory: entry.directory,
                symlink: entry.symlink,
            });
        }
        if truncated {
            break;
        }
    }
    Ok(TreeReply {
        entries: visible,
        truncated,
    })
}

#[tauri::command]
pub async fn checkout_tree(
    cwd: String,
    directory: String,
    show_hidden: bool,
    show_ignored: bool,
) -> Result<TreeReply, String> {
    background(move || {
        read_tree(
            &root_for(Path::new(&cwd))?,
            &directory,
            show_hidden,
            show_ignored,
        )
    })
    .await
}

fn search(
    root: &Path,
    query: &str,
    show_hidden: bool,
    show_ignored: bool,
) -> Result<TreeReply, String> {
    let query = query.trim().to_lowercase();
    if query.is_empty() {
        return Ok(TreeReply {
            entries: Vec::new(),
            truncated: false,
        });
    }
    let mut args = vec!["ls-files", "-z", "--cached", "--others", "--deduplicate"];
    if !show_ignored {
        args.push("--exclude-standard");
    }
    let output = read_git(root, &args)?;
    let mut results = Vec::new();
    let mut seen = HashSet::new();
    let mut truncated = output.truncated;
    for path in output
        .bytes
        .split_inclusive(|byte| *byte == 0)
        .filter_map(|path| std::str::from_utf8(path.strip_suffix(&[0])?).ok())
    {
        if !show_hidden && hidden(path) {
            continue;
        }
        let Ok(relative) = relative(path, false) else {
            continue;
        };
        let Some(name) = relative.file_name().and_then(OsStr::to_str) else {
            continue;
        };
        if !name.to_lowercase().contains(&query) || !seen.insert(path) {
            continue;
        }
        if results.len() == MAX_MATCHES {
            truncated = true;
            break;
        }
        let symlink = fs::symlink_metadata(root.join(relative))
            .is_ok_and(|meta| meta.file_type().is_symlink());
        results.push(FileEntry {
            name: name.into(),
            path: path.into(),
            directory: false,
            symlink,
        });
    }
    results.sort_unstable_by(|left, right| left.path.cmp(&right.path));
    Ok(TreeReply {
        entries: results,
        truncated,
    })
}

#[tauri::command]
pub async fn checkout_search(
    cwd: String,
    query: String,
    show_hidden: bool,
    show_ignored: bool,
) -> Result<TreeReply, String> {
    background(move || {
        search(
            &root_for(Path::new(&cwd))?,
            &query,
            show_hidden,
            show_ignored,
        )
    })
    .await
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Preview {
    text: String,
    truncated: bool,
}

#[tauri::command]
pub async fn checkout_preview(cwd: String, path: String) -> Result<Preview, String> {
    background(move || {
        let root = root_for(Path::new(&cwd))?;
        let full = inside(&root, relative(&path, false)?)?;
        if !full.is_file() {
            return Err("Select a regular file to preview.".into());
        }
        let file = fs::File::open(full).map_err(|err| err.to_string())?;
        let mut bytes = Vec::new();
        file.take(MAX_PREVIEW as u64 + 1)
            .read_to_end(&mut bytes)
            .map_err(|err| err.to_string())?;
        let truncated = bytes.len() > MAX_PREVIEW;
        bytes.truncate(MAX_PREVIEW);
        if bytes.contains(&0) {
            return Err("This file is binary.".into());
        }
        let text = match std::str::from_utf8(&bytes) {
            Ok(text) => text,
            Err(err) if truncated && err.error_len().is_none() => {
                std::str::from_utf8(&bytes[..err.valid_up_to()]).expect("valid UTF-8 prefix")
            }
            Err(_) => return Err("This file is not UTF-8 text.".into()),
        };
        Ok(Preview {
            text: text.to_owned(),
            truncated,
        })
    })
    .await
}

#[tauri::command]
pub async fn checkout_reveal(cwd: String, path: String) -> Result<(), String> {
    background(move || {
        let root = root_for(Path::new(&cwd))?;
        let relative = relative(&path, false)?;
        let parent = inside(
            &root,
            relative
                .parent()
                .ok_or("Choose a file inside the checkout.")?,
        )?;
        let path = parent.join(relative.file_name().ok_or("Choose a file to reveal.")?);
        #[cfg(target_os = "macos")]
        let result = Command::new("open").arg("-R").arg(&path).status();
        #[cfg(target_os = "windows")]
        let result = Command::new("explorer.exe")
            .arg("/select,")
            .arg(&path)
            .status();
        #[cfg(not(any(target_os = "macos", target_os = "windows")))]
        let result = Command::new("xdg-open").arg(&parent).status();
        let result = result.map_err(|err| err.to_string())?;
        if result.success() {
            Ok(())
        } else {
            Err("The file could not be revealed.".into())
        }
    })
    .await
}

struct WatchEntry {
    _watcher: RecommendedWatcher,
    users: usize,
}

fn relevant(path: &Path, root: &Path, git_dir: &Path, common: &Path) -> bool {
    let metadata = path
        .strip_prefix(git_dir)
        .or_else(|_| path.strip_prefix(common));
    if let Ok(relative) = metadata {
        if relative.as_os_str().is_empty()
            || relative.starts_with("refs")
            || relative.starts_with("worktrees")
        {
            return true;
        }
        return matches!(
            relative.to_str(),
            Some(
                "index"
                    | "index.lock"
                    | "HEAD"
                    | "HEAD.lock"
                    | "packed-refs"
                    | "MERGE_HEAD"
                    | "CHERRY_PICK_HEAD"
                    | "config"
            )
        );
    }
    path.starts_with(root)
}

fn start_watch(
    root: &Path,
    changed: impl Fn() + Send + 'static,
) -> Result<RecommendedWatcher, String> {
    let git_dir = git_path(root, "--git-dir")?;
    let common = git_path(root, "--git-common-dir")?;
    let (pending, changes) = mpsc::sync_channel(1);
    let (watch_root, watch_git_dir, watch_common) =
        (root.to_owned(), git_dir.clone(), common.clone());
    let mut watcher = notify::recommended_watcher(move |event: notify::Result<notify::Event>| {
        if let Ok(event) = event {
            if !matches!(event.kind, EventKind::Access(_))
                && (event.need_rescan()
                    || event
                        .paths
                        .iter()
                        .any(|path| relevant(path, &watch_root, &watch_git_dir, &watch_common)))
            {
                let _ = pending.try_send(());
            }
        }
    })
    .map_err(|err| err.to_string())?;
    watcher
        .watch(root, RecursiveMode::Recursive)
        .map_err(|err| err.to_string())?;
    if !git_dir.starts_with(root) {
        watcher
            .watch(&git_dir, RecursiveMode::Recursive)
            .map_err(|err| err.to_string())?;
    }
    if !common.starts_with(root) && !common.starts_with(&git_dir) {
        watcher
            .watch(&common, RecursiveMode::NonRecursive)
            .map_err(|err| err.to_string())?;
        for path in [common.join("refs"), common.join("worktrees")] {
            if path.is_dir() {
                watcher
                    .watch(&path, RecursiveMode::Recursive)
                    .map_err(|err| err.to_string())?;
            }
        }
    }
    thread::spawn(move || {
        while changes.recv().is_ok() {
            let deadline = Instant::now() + Duration::from_millis(700);
            while changes
                .recv_timeout(
                    deadline
                        .saturating_duration_since(Instant::now())
                        .min(Duration::from_millis(160)),
                )
                .is_ok()
            {
                if Instant::now() >= deadline {
                    break;
                }
            }
            changed();
        }
    });
    Ok(watcher)
}

#[tauri::command]
pub async fn checkout_watch(
    cwd: String,
    app: AppHandle,
    state: State<'_, CheckoutState>,
) -> Result<String, String> {
    let state = state.inner().clone();
    background(move || {
        let root = root_for(Path::new(&cwd))?;
        let mut watches = state.watchers.lock().map_err(|err| err.to_string())?;
        if let Some(watch) = watches.get_mut(&root) {
            watch.users += 1;
        } else {
            let label = root.to_string_lossy().into_owned();
            let watcher = start_watch(&root, move || {
                let _ = app.emit("checkout-changed", &label);
            })?;
            watches.insert(
                root.clone(),
                WatchEntry {
                    _watcher: watcher,
                    users: 1,
                },
            );
        }
        Ok(root.to_string_lossy().into_owned())
    })
    .await
}

#[tauri::command]
pub fn checkout_unwatch(cwd: String, state: State<'_, CheckoutState>) -> Result<(), String> {
    let mut watches = state.watchers.lock().map_err(|err| err.to_string())?;
    let path = Path::new(&cwd);
    if let Some(watch) = watches.get_mut(path) {
        watch.users -= 1;
        if watch.users == 0 {
            watches.remove(path);
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn run(path: &Path, args: &[&str]) {
        git(path, args, false, None, MAX_GIT_OUTPUT)
            .unwrap()
            .checked(&[0])
            .unwrap();
    }

    fn fixture() -> (tempfile::TempDir, PathBuf) {
        let temp = tempfile::tempdir().unwrap();
        let root = temp.path().join("checkout");
        fs::create_dir(&root).unwrap();
        let root = root.canonicalize().unwrap();
        run(&root, &["init", "-b", "main"]);
        run(&root, &["config", "user.email", "test@example.invalid"]);
        run(&root, &["config", "user.name", "Comarchy Test"]);
        run(&root, &["config", "commit.gpgsign", "false"]);
        run(&root, &["config", "core.hooksPath", ".git/disabled-hooks"]);
        (temp, root)
    }

    #[test]
    fn explorer_keeps_tracked_files_inside_ignored_directories() {
        let (_temp, root) = fixture();
        fs::write(root.join(".gitignore"), "dist/\nonly-ignored/\n").unwrap();
        fs::write(root.join(".hidden"), "hidden").unwrap();
        fs::create_dir(root.join("dist")).unwrap();
        fs::create_dir(root.join("only-ignored")).unwrap();
        fs::write(root.join("dist/中文[1].txt"), "tracked").unwrap();
        fs::write(root.join("dist/中文[2].txt"), "ignored").unwrap();
        fs::write(root.join("only-ignored/file.txt"), "ignored").unwrap();
        run(&root, &["add", "--force", "--", "dist/中文[1].txt"]);
        let names = |result: TreeReply| {
            result
                .entries
                .into_iter()
                .map(|entry| entry.path)
                .collect::<Vec<_>>()
        };
        assert_eq!(names(read_tree(&root, "", false, false).unwrap()), ["dist"]);
        assert_eq!(
            names(read_tree(&root, "dist", false, false).unwrap()),
            ["dist/中文[1].txt"]
        );
        assert_eq!(
            names(read_tree(&root, "", true, true).unwrap()),
            ["dist", "only-ignored", ".gitignore", ".hidden"]
        );
        assert_eq!(
            names(search(&root, "中文", false, false).unwrap()),
            ["dist/中文[1].txt"]
        );
        assert_eq!(
            names(search(&root, "中文", false, true).unwrap()),
            ["dist/中文[1].txt", "dist/中文[2].txt"]
        );
    }

    #[test]
    fn git_changes_use_literal_names_and_preserve_unstaged_content() {
        let (_temp, root) = fixture();
        let state = CheckoutState::default();
        let old = "-old [name].txt";
        let new = if cfg!(windows) {
            "new name 中文.txt"
        } else {
            "new name\n中文.txt"
        };
        fs::write(root.join(old), "first\n").unwrap();
        perform_git(
            &state,
            &root,
            GitAction::Stage {
                path: old.into(),
                old_path: None,
            },
        )
        .unwrap();
        let staged = get_status(&root).unwrap();
        assert!(staged.unborn);
        assert_eq!(staged.changes[0].staged, Some('A'));
        fs::write(root.join(old), "modified before initial commit\n").unwrap();
        perform_git(&state, &root, GitAction::UnstageAll).unwrap();
        assert_eq!(
            fs::read_to_string(root.join(old)).unwrap(),
            "modified before initial commit\n"
        );
        assert!(get_status(&root)
            .unwrap()
            .changes
            .iter()
            .any(|change| change.path == old && change.untracked));
        perform_git(&state, &root, GitAction::StageAll).unwrap();
        perform_git(
            &state,
            &root,
            GitAction::Commit {
                message: "Initial".into(),
            },
        )
        .unwrap();
        run(&root, &["mv", "--", old, new]);
        let snapshot = get_status(&root).unwrap();
        let rename = &snapshot.changes[0];
        assert_eq!(rename.path, new);
        assert_eq!(rename.old_path.as_deref(), Some(old));
        assert_eq!(rename.staged, Some('R'));
        let diff = perform_git(
            &state,
            &root,
            GitAction::Diff {
                path: new.into(),
                old_path: Some(old.into()),
                staged: true,
                untracked: false,
            },
        )
        .unwrap();
        assert!(diff.text.contains("rename from"));
        perform_git(
            &state,
            &root,
            GitAction::Unstage {
                path: new.into(),
                old_path: Some(old.into()),
            },
        )
        .unwrap();
        assert!(root.join(new).is_file());
        assert!(!root.join(old).exists());
        assert!(perform_git(
            &state,
            &root,
            GitAction::Discard {
                path: new.into(),
                untracked: true,
                confirmed: false,
            }
        )
        .is_err());
        assert!(root.join(new).exists());
        perform_git(
            &state,
            &root,
            GitAction::Discard {
                path: new.into(),
                untracked: true,
                confirmed: true,
            },
        )
        .unwrap();
        assert!(!root.join(new).exists());
        perform_git(
            &state,
            &root,
            GitAction::Discard {
                path: old.into(),
                untracked: false,
                confirmed: true,
            },
        )
        .unwrap();
        assert!(root.join(old).exists());
        assert!(get_status(&root).unwrap().changes.is_empty());
    }

    #[test]
    fn conflicts_locks_and_active_worktrees_remain_visible() {
        let (temp, root) = fixture();
        let state = CheckoutState::default();
        fs::write(root.join("conflict.txt"), "start\n").unwrap();
        fs::write(root.join(".gitignore"), ".env\n").unwrap();
        run(&root, &["add", "--", "conflict.txt", ".gitignore"]);
        run(&root, &["commit", "-m", "Initial"]);
        let worktree = temp.path().canonicalize().unwrap().join("agent checkout");
        run(
            &root,
            &[
                "worktree",
                "add",
                "-b",
                "agent",
                "--",
                worktree.to_str().unwrap(),
            ],
        );
        let lease = state.protect(&worktree).unwrap();
        assert!(state.mutate(&root, Some(&worktree), true).is_err());
        assert!(state.mutate(&worktree, Some(&worktree), false).is_err());
        assert!(state.mutate(&root, Some(&root), false).is_ok());
        drop(lease);
        let mutation = state.mutate(&root, Some(&worktree), true).unwrap();
        assert!(state.protect_shell(&worktree).is_err());
        drop(mutation);
        fs::write(worktree.join(".env"), "unsaved").unwrap();
        let trees = list_worktrees(&root, true).unwrap();
        assert!(trees[0].main);
        assert_eq!(trees[1].branch.as_deref(), Some("agent"));
        assert_eq!(trees[1].dirty, Some(true));
        fs::write(index_lock(&worktree).unwrap(), "").unwrap();
        assert!(get_status(&worktree).unwrap().locked);
        assert!(perform_git(&state, &worktree, GitAction::StageAll).is_err());
        assert!(index_lock(&worktree).unwrap().exists());
        fs::remove_file(index_lock(&worktree).unwrap()).unwrap();
        fs::write(worktree.join("conflict.txt"), "agent\n").unwrap();
        run(&worktree, &["commit", "-am", "agent"]);
        fs::write(root.join("conflict.txt"), "main\n").unwrap();
        run(&root, &["commit", "-am", "main"]);
        assert_eq!(
            git(&root, &["merge", "agent"], false, None, MAX_GIT_OUTPUT)
                .unwrap()
                .code,
            Some(1)
        );
        let status = get_status(&root).unwrap();
        assert_eq!(status.changes.len(), 1);
        assert!(status.changes[0].conflict);
        assert_eq!(status.changes[0].path, "conflict.txt");
    }

    #[test]
    fn fetch_pull_and_push_are_separate_operations() {
        let (temp, root) = fixture();
        let state = CheckoutState::default();
        let remote = temp.path().join("remote.git");
        let other = temp.path().join("other checkout");
        let as_str = |path: PathBuf| path.into_os_string().into_string().unwrap();
        let remote = as_str(remote);
        run(&root, &["init", "--bare", "--initial-branch=main", &remote]);
        run(&root, &["config", "push.autoSetupRemote", "true"]);
        run(&root, &["remote", "add", "origin", &remote]);
        fs::write(root.join("message.txt"), "initial\n").unwrap();
        perform_git(&state, &root, GitAction::StageAll).unwrap();
        perform_git(
            &state,
            &root,
            GitAction::Commit {
                message: "Initial".into(),
            },
        )
        .unwrap();
        assert!(git(
            Path::new(&remote),
            &["rev-parse", "--verify", "refs/heads/main"],
            true,
            None,
            MAX_GIT_OUTPUT
        )
        .unwrap()
        .checked(&[0])
        .is_err());
        perform_git(&state, &root, GitAction::Push).unwrap();
        run(&root, &["clone", "--", &remote, other.to_str().unwrap()]);
        run(&other, &["config", "user.email", "test@example.invalid"]);
        run(&other, &["config", "user.name", "Comarchy Test"]);
        run(&other, &["config", "commit.gpgsign", "false"]);
        run(&other, &["config", "core.hooksPath", ".git/disabled-hooks"]);
        fs::write(other.join("message.txt"), "from other checkout\n").unwrap();
        run(&other, &["commit", "-am", "Second"]);
        run(&other, &["push"]);
        perform_git(&state, &root, GitAction::Fetch).unwrap();
        assert_eq!(get_status(&root).unwrap().behind, 1);
        assert_eq!(
            fs::read_to_string(root.join("message.txt")).unwrap(),
            "initial\n"
        );
        assert!(perform_git(&state, &root, GitAction::Pull { confirmed: false }).is_err());
        perform_git(&state, &root, GitAction::Pull { confirmed: true }).unwrap();
        assert_eq!(
            fs::read_to_string(root.join("message.txt")).unwrap(),
            "from other checkout\n"
        );
        assert_eq!(get_status(&root).unwrap().behind, 0);
    }

    #[test]
    fn native_watch_delivers_external_changes() {
        let (_temp, root) = fixture();
        let (sender, receiver) = mpsc::channel();
        let _watch = start_watch(&root, move || {
            let _ = sender.send(());
        })
        .unwrap();
        fs::write(root.join("external.txt"), "outside Comarchy\n").unwrap();
        receiver.recv_timeout(Duration::from_secs(4)).unwrap();
        assert!(get_status(&root)
            .unwrap()
            .changes
            .iter()
            .any(|change| change.path == "external.txt"));
    }
}
