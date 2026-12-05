use super::{
    git::{branch_name, git, index_lock, read_git, revision, root_for, MAX_GIT_OUTPUT},
    paths::if_confirmed,
    CheckoutState,
};
use crate::platform::background;
use serde::Serialize;
use std::{fs, path::Path};
use tauri::State;

#[derive(Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Worktree {
    pub(super) path: String,
    pub(super) branch: Option<String>,
    head: Option<String>,
    pub(super) main: bool,
    bare: bool,
    locked: bool,
    pub(super) prunable: bool,
    pub(super) dirty: Option<bool>,
}

pub(super) fn list_worktrees(root: &Path, include_dirty: bool) -> Result<Vec<Worktree>, String> {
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
        let parent = path
            .parent()
            .ok_or("Choose an absolute worktree path with a name.")?;
        let target = parent
            .canonicalize()
            .map_err(|err| err.to_string())?
            .join(path.file_name().ok_or("Choose a name for the worktree.")?);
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
