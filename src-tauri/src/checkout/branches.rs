use super::{
    git::{branch_name, git, line_ending, read_git, revision, root_for, MAX_GIT_OUTPUT},
    worktrees::list_worktrees,
    CheckoutState,
};
use std::path::Path;
use tauri::{ipc::Channel, State};

pub(crate) mod listing;
pub(crate) mod pull_request;
use crate::platform::{background, process::with_command_output};

const LOCAL: &str = "refs/heads/";
const ORIGIN: &str = "refs/remotes/origin/";

pub(super) fn symbolic_ref(
    root: &Path,
    name: &str,
    prefix: &str,
) -> Result<Option<String>, String> {
    let result =
        git(root, &["symbolic-ref", "--quiet", name], true, None, 4096)?.checked(&[0, 1])?;
    Ok(line_ending(&result.text())
        .strip_prefix(prefix)
        .map(str::to_owned))
}

fn current_branch(root: &Path) -> Result<Option<String>, String> {
    symbolic_ref(root, "HEAD", LOCAL)
}

fn default_branch(root: &Path) -> Result<Option<String>, String> {
    if let Some(branch) = symbolic_ref(root, "refs/remotes/origin/HEAD", ORIGIN)? {
        return Ok(Some(branch));
    }
    for branch in ["main", "master"] {
        if [ORIGIN, LOCAL]
            .iter()
            .any(|prefix| revision(root, &format!("{prefix}{branch}")).is_ok())
        {
            return Ok(Some(branch.into()));
        }
    }
    Ok(list_worktrees(root, false)?
        .into_iter()
        .find(|tree| tree.main)
        .and_then(|tree| tree.branch))
}

fn protected(branch: &str, base: Option<&str>) -> bool {
    matches!(branch, "main" | "master") || Some(branch) == base
}

#[tauri::command]
pub async fn checkout_fetch_branches(
    cwd: String,
    state: State<'_, CheckoutState>,
    on_progress: Channel<String>,
) -> Result<(), String> {
    let state = state.inner().clone();
    background(move || {
        with_command_output(
            move |line| {
                let _ = on_progress.send(line);
            },
            || {
                let root = root_for(Path::new(&cwd))?;
                let _mutation = state.mutate(&root, None, false)?;
                git(
                    &root,
                    &["fetch", "--prune", "origin"],
                    false,
                    None,
                    MAX_GIT_OUTPUT,
                )?
                .checked(&[0])?;
                git(
                    &root,
                    &["remote", "set-head", "origin", "--auto"],
                    false,
                    None,
                    MAX_GIT_OUTPUT,
                )?
                .checked(&[0])?;
                Ok(())
            },
        )
    })
    .await
}

#[tauri::command]
pub async fn checkout_switch_branch(
    cwd: String,
    branch: String,
    state: State<'_, CheckoutState>,
    on_progress: Channel<String>,
) -> Result<String, String> {
    let state = state.inner().clone();
    background(move || {
        with_command_output(
            move |line| {
                let _ = on_progress.send(line);
            },
            || {
                let root = root_for(Path::new(&cwd))?;
                branch_name(&root, &branch)?;
                if let Some(tree) = list_worktrees(&root, false)?
                    .into_iter()
                    .find(|tree| !tree.prunable && tree.branch.as_deref() == Some(&branch))
                {
                    return Ok(tree.path);
                }
                let _mutation = state.mutate(&root, Some(&root), true)?;
                if !super::status::get_status(&root)?.is_clean() {
                    return Err("Commit or stash your changes before switching branches.".into());
                }
                let local = format!("{LOCAL}{branch}");
                let remote = format!("{ORIGIN}{branch}");
                let mut args = vec!["switch", "--no-overwrite-ignore", "--no-guess"];
                if revision(&root, &local).is_ok() {
                    args.extend(["--", &branch]);
                } else {
                    revision(&root, &remote)?;
                    args.extend(["--track", "-c", &branch, &remote]);
                }
                git(&root, &args, false, None, MAX_GIT_OUTPUT)?.checked(&[0])?;
                Ok(root.to_string_lossy().into_owned())
            },
        )
    })
    .await
}

#[cfg(test)]
mod tests;

#[tauri::command]
pub async fn checkout_branch(cwd: String) -> Result<Option<String>, String> {
    background(move || symbolic_ref(Path::new(&cwd), "HEAD", "refs/heads/")).await
}
