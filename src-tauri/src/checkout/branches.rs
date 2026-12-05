use super::{
    git::{branch_name, git, line_ending, read_git, revision, root_for, MAX_GIT_OUTPUT},
    worktrees::list_worktrees,
    CheckoutState,
};
use std::{
    fs,
    path::{Path, PathBuf},
};
use tauri::{AppHandle, Manager, State};

pub(crate) mod listing;
pub(crate) mod pull_request;
use crate::platform::background;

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

pub fn require_agent_branch(root: &Path) -> Result<(), String> {
    let branch = current_branch(root)?;
    let base = default_branch(root)?;
    if branch
        .as_deref()
        .is_some_and(|name| !protected(name, base.as_deref()))
    {
        return Ok(());
    }
    Err("Open a feature checkout before starting Codex.".into())
}

fn create_agent_checkout(
    state: &CheckoutState,
    root: &Path,
    directory: &Path,
    name: &str,
) -> Result<PathBuf, String> {
    let _mutation = state.mutate(root, None, false)?;
    let branch = current_branch(root)?;
    let base = default_branch(root)?;
    if branch
        .as_deref()
        .is_some_and(|name| !protected(name, base.as_deref()))
    {
        return Ok(root.to_owned());
    }

    let mut head = revision(root, "HEAD")
        .map_err(|_| "Create an initial commit before opening a Codex session.")?;
    if let Some(branch) = branch {
        if let Ok(remote) = revision(root, &format!("{ORIGIN}{branch}")) {
            let ancestor = git(
                root,
                &["merge-base", "--is-ancestor", &head, &remote],
                true,
                None,
                4096,
            )?
            .checked(&[0, 1])?;
            if ancestor.status.success() {
                head = remote;
            }
        }
    }

    let slug = name
        .split(|ch: char| !ch.is_ascii_alphanumeric())
        .filter(|word| !word.is_empty())
        .take(8)
        .collect::<Vec<_>>()
        .join("-")
        .to_ascii_lowercase();
    let slug = slug
        .get(..slug.len().min(48))
        .unwrap_or("session")
        .trim_end_matches('-');
    let slug = if slug.is_empty() { "session" } else { slug };
    let id = uuid::Uuid::new_v4().simple().to_string();
    let stem = format!("{slug}-{}", &id[..12]);
    let branch = format!("codex/{stem}");
    fs::create_dir_all(directory).map_err(|error| error.to_string())?;
    let target = directory
        .canonicalize()
        .map_err(|error| error.to_string())?
        .join(stem);
    let path = target
        .to_str()
        .ok_or("The worktree path is not valid Unicode.")?;
    git(
        root,
        &["worktree", "add", "-b", &branch, "--", path, &head],
        false,
        None,
        MAX_GIT_OUTPUT,
    )?
    .checked(&[0])?;
    Ok(target)
}

#[tauri::command]
pub async fn prepare_agent_checkout(
    app: AppHandle,
    repository: String,
    cwd: String,
    name: String,
) -> Result<PathBuf, String> {
    let state = app.state::<CheckoutState>().inner().clone();
    let directory = app
        .path()
        .app_local_data_dir()
        .map_err(|error| error.to_string())?
        .join("worktrees");
    background(move || {
        let cwd = super::git::same_checkout_family(Path::new(&repository), Path::new(&cwd))?;
        create_agent_checkout(&state, &root_for(&cwd)?, &directory, &name)
    })
    .await
}

#[tauri::command]
pub async fn checkout_fetch_branches(
    cwd: String,
    state: State<'_, CheckoutState>,
) -> Result<(), String> {
    let state = state.inner().clone();
    background(move || {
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
    })
    .await
}

#[tauri::command]
pub async fn checkout_switch_branch(
    cwd: String,
    branch: String,
    state: State<'_, CheckoutState>,
) -> Result<String, String> {
    let state = state.inner().clone();
    background(move || {
        let root = root_for(Path::new(&cwd))?;
        branch_name(&root, &branch)?;
        if let Some(tree) = list_worktrees(&root, false)?
            .into_iter()
            .find(|tree| !tree.prunable && tree.branch.as_deref() == Some(&branch))
        {
            return Ok(tree.path);
        }
        let _mutation = state.mutate(&root, Some(&root), true)?;
        if !super::status::get_status(&root)?.changes.is_empty() {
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
    })
    .await
}

#[cfg(test)]
mod tests;

#[tauri::command]
pub async fn checkout_branch(cwd: String) -> Result<Option<String>, String> {
    background(move || symbolic_ref(Path::new(&cwd), "HEAD", "refs/heads/")).await
}
