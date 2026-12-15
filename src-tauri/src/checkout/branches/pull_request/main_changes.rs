use super::*;
use crate::{
    checkout::git::{git_with_index, line_ending},
    workspace::Preferences,
};
use std::{fs, io};

pub(super) const STAGED_BRANCH_PREFIX: &str = "comarchy/changes/";
const PENDING_REF: &str = "refs/comarchy/pending-main";

pub(in crate::checkout) fn pending_main_merge(root: &Path) -> Result<bool, String> {
    Ok(git(
        root,
        &["show-ref", "--verify", "--quiet", PENDING_REF],
        true,
        None,
        0,
    )?
    .checked(&[0, 1])?
    .status
    .success())
}

pub(in crate::checkout) fn snapshot_tree(root: &Path) -> Result<String, String> {
    let directory = tempfile::tempdir().map_err(|error| error.to_string())?;
    let index = directory.path().join("index");
    let existing = read_git(
        root,
        &["rev-parse", "--path-format=absolute", "--git-path", "index"],
    )?;
    match fs::copy(line_ending(&existing.text()), &index) {
        Ok(_) => {}
        Err(error) if error.kind() == io::ErrorKind::NotFound => {}
        Err(error) => return Err(format!("Could not copy the Git index: {error}")),
    }
    git_with_index(root, &index, &["add", "-A", "--", "."])?;
    Ok(git_with_index(root, &index, &["write-tree"])?
        .text()
        .trim()
        .into())
}

pub(crate) fn merge_changes_into_main(
    state: &CheckoutState,
    root: &Path,
    message: &str,
    ai: Option<&Preferences>,
) -> Result<PullRequest, String> {
    let repo = github::github_origin(root)?;
    publish_main_changes(state, root, &repo, message, ai, |args| {
        github::gh(root, args)
    })
}

pub(super) fn publish_main_changes(
    state: &CheckoutState,
    root: &Path,
    repo: &str,
    message: &str,
    ai: Option<&Preferences>,
    github: impl Fn(&[&str]) -> Result<String, String>,
) -> Result<PullRequest, String> {
    let _mutation = state.mutate(root, None, false)?;
    let current = current_branch(root)?.ok_or("Check out main before using PR & Merge.")?;
    if current != "main" && !current.starts_with(STAGED_BRANCH_PREFIX) {
        return Err("Check out main before using PR & Merge.".into());
    }
    Target::check_checkout(root)?;
    let message = message.trim();
    let strategy = Target {
        repo,
        branch: &current,
        expected_base: "main",
        session_name: message,
    }
    .merge_strategy(&github, false)?;
    let (base, _) = fetch_base(root, "main")?;
    if current_branch(root)?.as_deref() != Some(&current) {
        return Err("The current branch changed. Review your changes and try again.".into());
    }

    let pending = current == "main" && pending_main_merge(root)?;
    let local = revision(root, "HEAD")?;
    let (branch, head) = if pending {
        let head = revision(root, PENDING_REF)?;
        (temporary_branch(&head), head)
    } else if current == "main" {
        if !is_ancestor(root, &local, &base)? {
            return Err("Local main contains commits missing from origin/main. Move those commits to a feature branch first.".into());
        }
        let tree = snapshot_tree(root)?;
        if tree == tree_id(root, &local)? {
            return Err("There are no changes to commit.".into());
        }
        let range = [&*local, &*tree];
        let message = commit_subject(root, message, ai, &range)?;
        let head = create_commit(root, &local, &tree, &message)?;
        (temporary_branch(&head), head)
    } else {
        let target = Target {
            repo,
            branch: &current,
            expected_base: "main",
            session_name: message,
        };
        let message = if get_status(root)?.is_clean() {
            String::new()
        } else {
            let tree = snapshot_tree(root)?;
            commit_subject(root, message, ai, &[&local, &tree])?
        };
        let head = target.commit_checkout(root, &message)?;
        (current.clone(), head)
    };

    let target = Target {
        repo,
        branch: &branch,
        expected_base: "main",
        session_name: message,
    };
    let mut pr = publish_head(
        root,
        target,
        &base,
        &head,
        strategy,
        &github,
        |base, head| {
            let description = if let Some(preferences) = ai {
                summary::describe(preferences, root, base, head)?
            } else {
                let title = read_git(root, &["show", "-s", "--format=%s", head, "--"])?
                    .text()
                    .trim()
                    .into();
                let body = read_git(
                    root,
                    &[
                        "log",
                        "--max-count=30",
                        "--format=- %s",
                        &format!("{base}..{head}"),
                        "--",
                    ],
                )?
                .text();
                Description { title, body }
            };
            if current == "main" && !pending {
                if current_branch(root)?.as_deref() != Some("main")
                    || revision(root, "HEAD")? != local
                    || snapshot_tree(root)? != tree_id(root, head)?
                {
                    return Err("The checkout changed while preparing the PR. Try again.".into());
                }
                // Keep the exact published commit available for retry without creating a local branch.
                write_git(root, &["update-ref", PENDING_REF, head, ""])?;
            }
            Ok(description)
        },
    )?;

    if pr.state == "MERGED" && pr.head_ref_oid == head && !pr.is_cross_repository {
        let sync = sync_main(root, &current, &head, pr.merge_sha.as_deref());
        let cleanup = delete_remote_branch(root, &branch, &head);
        let finish = sync.and(cleanup).and_then(|()| {
            let reference = if current == "main" {
                PENDING_REF.to_owned()
            } else {
                format!("{LOCAL}{branch}")
            };
            write_git(root, &["update-ref", "-d", &reference, &head])
        });
        pr.cleanup_error = finish.err();
    }
    Ok(pr)
}

fn create_commit(root: &Path, parent: &str, tree: &str, message: &str) -> Result<String, String> {
    let config = git(
        root,
        &["config", "--type=bool", "--get", "commit.gpgSign"],
        true,
        None,
        128,
    )?
    .checked(&[0, 1])?;
    let mut args = vec!["commit-tree", tree, "-p", parent, "-F", "-"];
    if config.text().trim() == "true" {
        args.push("-S");
    }
    Ok(
        git(root, &args, false, Some(message.as_bytes()), MAX_GIT_OUTPUT)?
            .checked(&[0])?
            .text()
            .trim()
            .into(),
    )
}

fn temporary_branch(head: &str) -> String {
    format!("{STAGED_BRANCH_PREFIX}robo-monkey-{}", &head[..12])
}

fn commit_subject(
    root: &Path,
    message: &str,
    ai: Option<&Preferences>,
    changes: &[&str],
) -> Result<String, String> {
    if !message.is_empty() {
        return Ok(message.into());
    }
    let preferences = ai.ok_or("Enter a commit message.")?;
    summary::commit_message(preferences, root, changes)
}

fn tree_id(root: &Path, commit: &str) -> Result<String, String> {
    Ok(
        read_git(root, &["rev-parse", &format!("{commit}^{{tree}}")])?
            .text()
            .trim()
            .into(),
    )
}

fn is_ancestor(root: &Path, ancestor: &str, descendant: &str) -> Result<bool, String> {
    Ok(git(
        root,
        &["merge-base", "--is-ancestor", ancestor, descendant],
        true,
        None,
        4096,
    )?
    .checked(&[0, 1])?
    .status
    .success())
}

fn sync_main(root: &Path, current: &str, head: &str, merged: Option<&str>) -> Result<(), String> {
    let (remote, _) = fetch_base(root, "main")?;
    let merged = merged.ok_or("GitHub did not report the merge commit. Retry PR & Merge.")?;
    // Resolve GitHub's reported SHA to a fetched commit before using it in Git writes.
    let merged = revision(root, merged)?;
    let local = revision(root, "refs/heads/main")?;
    if !is_ancestor(root, &merged, &remote)? || !is_ancestor(root, &local, &remote)? {
        return Err("Origin and local main diverged. Review main and retry PR & Merge.".into());
    }
    if current_branch(root)?.as_deref() != Some(current) {
        return Err("The current branch changed. Switch back and retry PR & Merge.".into());
    }
    if current != "main" {
        if revision(root, "HEAD")? != head || !get_status(root)?.is_clean() {
            return Err(
                "The checkout changed. Save your changes before retrying PR & Merge.".into(),
            );
        }
        write_git(root, &["switch", "--no-overwrite-ignore", "main"])?;
    }
    if local == remote {
        return Ok(());
    }
    if get_status(root)?.is_clean() {
        return write_git(
            root,
            &["merge", "--ff-only", "--no-overwrite-ignore", &remote],
        );
    }

    let snapshot = tree_id(root, head)?;
    if snapshot_tree(root)? != snapshot {
        return Err(
            "Local edits changed after publication. Stash them and retry PR & Merge to sync main."
                .into(),
        );
    }
    Target::check_checkout(root)?;
    write_git(root, &["add", "-A", "--", "."])?;
    if read_git(root, &["write-tree"])?.text().trim() != snapshot {
        return Err(
            "Local edits changed while syncing main. Review staged files and retry PR & Merge."
                .into(),
        );
    }
    // Use the already-published tree as the starting point so Git can keep new edits and reject overlaps.
    write_git(root, &["read-tree", "-m", "-u", &snapshot, &remote])?;
    write_git(
        root,
        &[
            "update-ref",
            "-m",
            "PR & Merge: sync main",
            "refs/heads/main",
            &remote,
            &local,
        ],
    )
}
