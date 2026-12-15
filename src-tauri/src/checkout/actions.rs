use super::branches::pull_request::{merge_changes_into_main, snapshot_tree, summary};
use super::{
    git::{branch_name, git, index_lock, read_git, revision, root_for, GitOutput, MAX_GIT_OUTPUT},
    paths::{if_confirmed, inside, relative},
    CheckoutState,
};
use crate::{
    platform::{background, process::with_command_output},
    workspace::{Preferences, WorkspaceStore},
};
use serde::{Deserialize, Serialize};
use std::{fs, path::Path};
use tauri::{ipc::Channel, State};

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
    GenerateCommitMessage {
        all: bool,
    },
    PrMergeMain {
        message: String,
        #[serde(default)]
        ai: bool,
    },
    Fetch,
    Pull {
        confirmed: bool,
    },
    Push,
    CreateBranch {
        branch: String,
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
    pub(super) text: String,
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

pub(super) fn perform_git(
    state: &CheckoutState,
    root: &Path,
    action: GitAction,
    preferences: &Preferences,
) -> Result<GitReply, String> {
    use GitAction::*;
    let run_write = |args: &[&str], changes_checkout: bool| {
        with_writable_index(state, root, changes_checkout, || write(root, args))
    };
    let run_read = |args: &[&str], accepted: &[i32]| read(root, args, accepted);

    match action {
        Stage { path, old_path } => with_writable_index(state, root, false, || {
            stage(root, &path, old_path.as_deref())
        }),
        Unstage { path, old_path } => with_writable_index(state, root, false, || {
            unstage(root, Some(&path), old_path.as_deref())
        }),
        StageAll => run_write(&["add", "-A", "--", "."], false),
        UnstageAll => with_writable_index(state, root, false, || unstage(root, None, None)),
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
        } => diff(root, &path, old_path.as_deref(), staged, untracked),
        Commit { message } => {
            if message.trim().is_empty() {
                return Err("Enter a commit message.".into());
            }
            run_write(&["commit", "-m", &message], false)
        }
        GenerateCommitMessage { all } => with_writable_index(state, root, false, || {
            let text = if all {
                let tree = snapshot_tree(root)?;
                let head = revision(root, "HEAD")?;
                summary::commit_message(preferences, root, &[&head, &tree])?
            } else {
                summary::commit_message(preferences, root, &["--cached"])?
            };
            Ok(GitReply {
                text,
                truncated: false,
            })
        }),
        PrMergeMain { message, ai } => {
            let pr = merge_changes_into_main(state, root, &message, ai.then_some(preferences))?;
            Ok(GitReply {
                text: pr.merge_status(),
                truncated: false,
            })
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

fn with_writable_index(
    state: &CheckoutState,
    root: &Path,
    changes_checkout: bool,
    operation: impl FnOnce() -> Result<GitReply, String>,
) -> Result<GitReply, String> {
    let _mutation = state.mutate(root, changes_checkout.then_some(root), false)?;
    if index_lock(root)?.exists() {
        return Err("Git is using an index lock. Wait for it to finish and try again.".into());
    }
    operation()
}

fn write(root: &Path, args: &[&str]) -> Result<GitReply, String> {
    Ok(git(root, args, false, None, MAX_GIT_OUTPUT)?
        .checked(&[0])?
        .into())
}

fn read(root: &Path, args: &[&str], accepted: &[i32]) -> Result<GitReply, String> {
    Ok(git(root, args, true, None, MAX_GIT_OUTPUT)?
        .checked(accepted)?
        .into())
}

fn stage(root: &Path, path: &str, old_path: Option<&str>) -> Result<GitReply, String> {
    relative(path, false)?;
    let mut args = vec!["add", "-A", "--", path];
    if let Some(previous) = old_path {
        relative(previous, false)?;
        if !read_git(root, &["ls-files", "-z", "--cached", "--", previous])?
            .bytes
            .is_empty()
        {
            args.push(previous);
        }
    }
    write(root, &args)
}

fn unstage(root: &Path, path: Option<&str>, old_path: Option<&str>) -> Result<GitReply, String> {
    if let Some(path) = path {
        relative(path, false)?;
    }
    if let Some(previous) = old_path {
        relative(previous, false)?;
    }
    let head = git(
        root,
        &["rev-parse", "--verify", "--quiet", "HEAD"],
        true,
        None,
        4096,
    )?
    .checked(&[0, 1])?;
    let mut args = if head.status.success() {
        vec!["restore", "--staged"]
    } else {
        let mut args = vec!["rm", "--force", "--cached", "--ignore-unmatch"];
        if path.is_none() {
            args.push("-r");
        }
        args
    };
    args.extend(["--", path.unwrap_or(".")]);
    args.extend(old_path);
    write(root, &args)
}

fn diff(
    root: &Path,
    path: &str,
    old_path: Option<&str>,
    staged: bool,
    untracked: bool,
) -> Result<GitReply, String> {
    let file = relative(path, false)?;
    if let Some(previous) = old_path {
        relative(previous, false)?;
    }
    let mut args = vec!["diff", "--no-color", "--no-ext-diff", "--no-textconv"];
    if untracked {
        let parent = inside(
            root,
            file.parent().ok_or("Choose a file inside the checkout.")?,
        )?;
        let metadata =
            fs::symlink_metadata(parent.join(file.file_name().ok_or("Choose a file to compare.")?))
                .map_err(|error| error.to_string())?;
        if !metadata.is_file() && !metadata.file_type().is_symlink() {
            return Err("Choose a file to compare.".into());
        }
        let empty = if cfg!(windows) { "NUL" } else { "/dev/null" };
        args.extend(["--no-index", "--", empty, path]);
        return read(root, &args, &[0, 1]);
    }
    if staged {
        args.push("--cached");
    }
    args.extend(["--", path]);
    args.extend(old_path);
    read(root, &args, &[0])
}

#[tauri::command]
pub async fn checkout_git(
    cwd: String,
    action: GitAction,
    state: State<'_, CheckoutState>,
    store: State<'_, WorkspaceStore>,
    on_progress: Channel<String>,
) -> Result<GitReply, String> {
    let state = state.inner().clone();
    let preferences = store.read(|config| config.preferences.clone());
    background(move || {
        with_command_output(
            move |line| {
                let _ = on_progress.send(line);
            },
            || perform_git(&state, &root_for(Path::new(&cwd))?, action, &preferences),
        )
    })
    .await
}
