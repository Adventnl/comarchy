mod github;
mod summary;

use super::{current_branch, protected, LOCAL, ORIGIN};
use crate::checkout::{
    git::{git, git_path, read_git, revision, root_for, MAX_GIT_OUTPUT},
    status::get_status,
    CheckoutState,
};
use serde::{Deserialize, Serialize};
use std::{
    io::Write,
    path::{Path, PathBuf},
};

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct RemoteRepository {
    default_branch_ref: RemoteBranch,
    merge_commit_allowed: bool,
    squash_merge_allowed: bool,
    rebase_merge_allowed: bool,
}

#[derive(Deserialize)]
struct RemoteBranch {
    name: String,
}

#[derive(Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PullRequest {
    number: u64,
    url: String,
    state: String,
    head_ref_oid: String,
    is_cross_repository: bool,
    #[serde(default, skip_deserializing)]
    cleanup_error: Option<String>,
}

fn json<T: serde::de::DeserializeOwned>(text: &str) -> Result<T, String> {
    serde_json::from_str(text)
        .map_err(|error| format!("Could not read the GitHub response: {error}"))
}

fn write_git(root: &Path, args: &[&str]) -> Result<(), String> {
    git(root, args, false, None, MAX_GIT_OUTPUT)?.checked(&[0])?;
    Ok(())
}

const PR_FIELDS: &str = "number,url,state,headRefOid,isCrossRepository";

fn find_pr(
    github: &impl Fn(&[&str]) -> Result<String, String>,
    repo: &str,
    base: &str,
    branch: &str,
    head: &str,
) -> Result<Option<PullRequest>, String> {
    let prs: Vec<PullRequest> = json(&github(&[
        "pr", "list", "--repo", repo, "--head", branch, "--base", base, "--state", "all", "--json",
        PR_FIELDS,
    ])?)?;
    Ok(prs
        .into_iter()
        .filter(|pr| !pr.is_cross_repository)
        .find(|pr| pr.state == "OPEN" || (pr.state == "MERGED" && pr.head_ref_oid == head)))
}

#[derive(Clone, Copy)]
struct Target<'a> {
    repo: &'a str,
    branch: &'a str,
    expected_base: &'a str,
    session_name: &'a str,
}

impl Target<'_> {
    fn merge_strategy(
        &self,
        github: &impl Fn(&[&str]) -> Result<String, String>,
    ) -> Result<&'static str, String> {
        let remote: RemoteRepository = json(&github(&[
            "repo",
            "view",
            self.repo,
            "--json",
            "defaultBranchRef,mergeCommitAllowed,squashMergeAllowed,rebaseMergeAllowed",
        ])?)?;
        let base = remote.default_branch_ref.name;
        if base != self.expected_base {
            return Err(format!(
                "The GitHub default branch is {base}. Fetch branches and try again."
            ));
        }
        if remote.merge_commit_allowed {
            Ok("--merge")
        } else if remote.squash_merge_allowed {
            Ok("--squash")
        } else if remote.rebase_merge_allowed {
            Ok("--rebase")
        } else {
            Err("Enable a merge method on GitHub before merging.".into())
        }
    }

    fn name(&self) -> &str {
        self.session_name
            .lines()
            .next()
            .filter(|name| !name.trim().is_empty())
            .unwrap_or(self.branch)
    }

    fn commit_checkout(&self, root: &Path) -> Result<String, String> {
        let status = get_status(root)?;
        if status.changes.iter().any(|change| change.conflict) {
            return Err("Resolve conflicts before opening a pull request.".into());
        }
        let git_dir = git_path(root, "--absolute-git-dir")?;
        let in_progress = [
            "MERGE_HEAD",
            "CHERRY_PICK_HEAD",
            "REVERT_HEAD",
            "rebase-merge",
            "rebase-apply",
        ];
        if in_progress.iter().any(|state| git_dir.join(state).exists()) {
            return Err(
                "Finish the in-progress Git operation before opening a pull request.".into(),
            );
        }
        if !status.is_clean() {
            write_git(root, &["add", "-A", "--", "."])?;
            if current_branch(root)?.as_deref() != Some(self.branch) {
                return Err(
                    "The current branch changed. Review the staged files and try again.".into(),
                );
            }
            write_git(root, &["commit", "-m", &format!("Update {}", self.name())])?;
        }
        revision(root, "HEAD")
    }

    fn create_pr(
        &self,
        root: &Path,
        head: &str,
        count: u64,
        body: &Path,
        github: &impl Fn(&[&str]) -> Result<String, String>,
    ) -> Result<PullRequest, String> {
        let title = if count == 1 {
            read_git(root, &["show", "-s", "--format=%s", head, "--"])?
                .text()
                .trim()
                .to_owned()
        } else {
            format!("Update {}", self.name())
        };
        let body = body
            .to_str()
            .ok_or("The PR summary path is not valid Unicode.")?;
        let url = github(&[
            "pr",
            "create",
            "--repo",
            self.repo,
            "--base",
            self.expected_base,
            "--head",
            self.branch,
            "--title",
            &title,
            "--body-file",
            body,
        ])?;
        json(&github(&[
            "pr", "view", &url, "--repo", self.repo, "--json", PR_FIELDS,
        ])?)
    }

    fn merge_pr(
        &self,
        pr: PullRequest,
        head: &str,
        strategy: &str,
        github: &impl Fn(&[&str]) -> Result<String, String>,
    ) -> Result<PullRequest, String> {
        let number = pr.number.to_string();
        github(&[
            "pr",
            "merge",
            &number,
            "--repo",
            self.repo,
            strategy,
            "--match-head-commit",
            head,
        ])
        .map_err(|error| format!("PR #{} is open. {error}", pr.number))?;
        json(&github(&[
            "pr", "view", &number, "--repo", self.repo, "--json", PR_FIELDS,
        ])?)
    }
}

fn delete_merged_branch(root: &Path, branch: &str, head: &str) -> Result<(), String> {
    let reference = format!("{LOCAL}{branch}");
    let remote = read_git(root, &["ls-remote", "--refs", "origin", &reference])?;
    if !remote.bytes.is_empty() {
        write_git(
            root,
            &[
                "push",
                "--no-mirror",
                &format!("--force-with-lease={reference}:{head}"),
                "origin",
                &format!(":{reference}"),
            ],
        )?;
    }

    let tracking_ref = format!("{ORIGIN}{branch}");
    if revision(root, &tracking_ref).is_ok_and(|tip| tip == head) {
        write_git(root, &["update-ref", "-d", &tracking_ref, head])?;
    }
    if current_branch(root)?.as_deref() != Some(branch) || revision(root, "HEAD")? != head {
        return Err("The local branch changed during the merge.".into());
    }
    // Detach at the existing commit without changing the index or checkout files.
    write_git(root, &["update-ref", "--no-deref", "HEAD", head, head])?;
    if super::list_worktrees(root, false)?
        .iter()
        .any(|tree| tree.branch.as_deref() == Some(branch))
    {
        return Err("The branch is checked out in another worktree.".into());
    }
    write_git(root, &["update-ref", "-d", &reference, head])
}

fn finish_merge(
    root: &Path,
    branch: &str,
    head: &str,
    base_refspec: &str,
    mut pr: PullRequest,
) -> PullRequest {
    if pr.state == "MERGED" && pr.head_ref_oid == head && !pr.is_cross_repository {
        let _ = write_git(root, &["fetch", "origin", base_refspec]);
        pr.cleanup_error = delete_merged_branch(root, branch, head).err();
    }
    pr
}

fn publish(
    state: &CheckoutState,
    root: &Path,
    target: Target<'_>,
    github: impl Fn(&[&str]) -> Result<String, String>,
    summary: impl FnOnce(&str, &str) -> Result<String, String>,
) -> Result<PullRequest, String> {
    let Target {
        repo,
        branch,
        expected_base: base,
        ..
    } = target;
    let _mutation = state.mutate(root, None, false)?;
    if current_branch(root)?.as_deref() != Some(branch) || protected(branch, Some(base)) {
        return Err("Select a feature branch to open a pull request.".into());
    }
    let strategy = target.merge_strategy(&github)?;
    let base_ref = format!("{ORIGIN}{base}");
    let refspec = format!("+{LOCAL}{base}:{base_ref}");
    write_git(root, &["fetch", "origin", &refspec])?;
    let base_sha = revision(root, &base_ref)?;
    let head = target.commit_checkout(root)?;
    let mut existing = find_pr(&github, repo, base, branch, &head)?;
    if let Some(pr) = existing.take_if(|pr| pr.state == "MERGED") {
        return Ok(finish_merge(root, branch, &head, &refspec, pr));
    }
    let count = read_git(
        root,
        &["rev-list", "--count", &format!("{base_sha}..{head}"), "--"],
    )?
    .text()
    .trim()
    .parse::<u64>()
    .map_err(|_| "Could not count commits for the pull request.")?;
    if count == 0 {
        return Err(format!("This branch has no commits ahead of {base}."));
    }
    enum Draft {
        Existing(PullRequest),
        New(tempfile::NamedTempFile),
    }
    let draft = if let Some(pr) = existing {
        Draft::Existing(pr)
    } else {
        let mut file = tempfile::NamedTempFile::new().map_err(|error| error.to_string())?;
        file.write_all(summary(&base_sha, &head)?.as_bytes())
            .map_err(|error| error.to_string())?;
        Draft::New(file)
    };
    if current_branch(root)?.as_deref() != Some(branch)
        || revision(root, "HEAD")? != head
        || !get_status(root)?.is_clean()
    {
        return Err(
            "The checkout changed while preparing the PR. Review your changes and try again."
                .into(),
        );
    }
    write_git(
        root,
        &[
            "push",
            "--no-mirror",
            "--no-follow-tags",
            "origin",
            &format!("{head}:{LOCAL}{branch}"),
        ],
    )?;
    let pr = match draft {
        Draft::Existing(pr) => pr,
        Draft::New(body) => target.create_pr(root, &head, count, body.path(), &github)?,
    };
    if pr.state == "MERGED" {
        return Ok(finish_merge(root, branch, &head, &refspec, pr));
    }
    let result = target.merge_pr(pr, &head, strategy, &github)?;
    Ok(finish_merge(root, branch, &head, &refspec, result))
}

pub(crate) fn merge_current_branch(
    state: &CheckoutState,
    cwd: &Path,
    branch: &str,
    base: &str,
    name: &str,
    executable: impl FnOnce() -> Result<PathBuf, String>,
) -> Result<PullRequest, String> {
    let root = root_for(cwd)?;
    let repo = github::github_origin(&root)?;
    publish(
        state,
        &root,
        Target {
            repo: &repo,
            branch,
            expected_base: base,
            session_name: name,
        },
        |args| github::gh(&root, args),
        |base, head| summary::summarize(&executable()?, &root, base, head),
    )
}

#[cfg(test)]
mod tests;
