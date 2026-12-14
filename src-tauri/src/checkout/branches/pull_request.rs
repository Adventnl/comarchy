mod github;
mod summary;

use super::{current_branch, protected, LOCAL, ORIGIN};
use crate::checkout::{
    git::{git, git_path, index_lock, read_git, revision, root_for, MAX_GIT_OUTPUT},
    status::get_status,
    CheckoutState,
};
use serde::{Deserialize, Serialize};
use std::{
    io::Write,
    path::{Path, PathBuf},
};

#[derive(Deserialize)]
struct RemoteRepository {
    default_branch: String,
    allow_merge_commit: bool,
    allow_squash_merge: bool,
    allow_rebase_merge: bool,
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

impl PullRequest {
    pub(crate) fn merge_status(&self) -> String {
        if self.state == "MERGED" {
            format!("Merged PR #{} into main", self.number)
        } else {
            format!(
                "PR #{} is {}. Check merge status on GitHub.",
                self.number,
                self.state.to_lowercase()
            )
        }
    }
}

fn json<T: serde::de::DeserializeOwned>(text: &str) -> Result<T, String> {
    serde_json::from_str(text)
        .map_err(|error| format!("Could not read the GitHub response: {error}"))
}

fn write_git(root: &Path, args: &[&str]) -> Result<(), String> {
    git(root, args, false, None, MAX_GIT_OUTPUT)?.checked(&[0])?;
    Ok(())
}

const PR_FIELDS: &str = r#"{number, url: .html_url, headRefOid: .head.sha,
    state: (if .merged_at then "MERGED" else (.state | ascii_upcase) end),
    isCrossRepository: ((.head.repo.id // 0) != .base.repo.id)}"#;

fn find_pr(
    github: &impl Fn(&[&str]) -> Result<String, String>,
    repo: &str,
    base: &str,
    branch: &str,
    head: &str,
) -> Result<Option<PullRequest>, String> {
    let (owner, _) = repo.split_once('/').ok_or("Invalid GitHub repository.")?;
    let prs: Vec<PullRequest> = json(&github(&[
        "GET",
        &format!("repos/{repo}/pulls"),
        "-f",
        &format!("head={owner}:{branch}"),
        "-f",
        &format!("base={base}"),
        "-f",
        "state=all",
        "--jq",
        &format!("map({PR_FIELDS})"),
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
        require_default: bool,
    ) -> Result<&'static str, String> {
        let remote: RemoteRepository = json(&github(&["GET", &format!("repos/{}", self.repo)])?)?;
        let base = remote.default_branch;
        if require_default && base != self.expected_base {
            return Err(format!(
                "The GitHub default branch is {base}. Fetch branches and try again."
            ));
        }
        if remote.allow_merge_commit {
            Ok("merge")
        } else if remote.allow_squash_merge {
            Ok("squash")
        } else if remote.allow_rebase_merge {
            Ok("rebase")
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

    fn check_checkout(root: &Path) -> Result<(), String> {
        if index_lock(root)?.exists() {
            return Err("Git is using an index lock. Wait for it to finish and try again.".into());
        }
        if !read_git(root, &["ls-files", "--unmerged"])?
            .bytes
            .is_empty()
        {
            return Err("Resolve conflicts before opening a pull request.".into());
        }
        let git_dir = git_path(root, "--absolute-git-dir")?;
        let in_progress = [
            "MERGE_HEAD",
            "CHERRY_PICK_HEAD",
            "REVERT_HEAD",
            "rebase-merge",
            "rebase-apply",
            "sequencer",
        ];
        if in_progress.iter().any(|state| git_dir.join(state).exists()) {
            return Err(
                "Finish the in-progress Git operation before opening a pull request.".into(),
            );
        }
        Ok(())
    }

    fn commit_checkout(&self, root: &Path, message: &str) -> Result<String, String> {
        Self::check_checkout(root)?;
        if !get_status(root)?.is_clean() {
            write_git(root, &["add", "-A", "--", "."])?;
            if current_branch(root)?.as_deref() != Some(self.branch) {
                return Err(
                    "The current branch changed. Review the staged files and try again.".into(),
                );
            }
            if !git(
                root,
                &["diff", "--cached", "--quiet", "--"],
                true,
                None,
                4096,
            )?
            .checked(&[0, 1])?
            .status
            .success()
            {
                write_git(root, &["commit", "-m", message])?;
            }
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
        let pr: PullRequest = json(&github(&[
            "POST",
            &format!("repos/{}/pulls", self.repo),
            "-f",
            &format!("base={}", self.expected_base),
            "-f",
            &format!("head={}", self.branch),
            "-f",
            &format!("title={title}"),
            "-F",
            &format!("body=@{body}"),
            "--jq",
            PR_FIELDS,
        ])?)?;
        if let Some(output) = crate::platform::process::command_output() {
            output(pr.url.clone());
        }
        Ok(pr)
    }

    fn merge_pr(
        &self,
        pr: PullRequest,
        head: &str,
        strategy: &str,
        github: &impl Fn(&[&str]) -> Result<String, String>,
    ) -> Result<PullRequest, String> {
        #[derive(Deserialize)]
        struct MergeResult {
            merged: bool,
            message: String,
        }

        let result = github(&[
            "PUT",
            &format!("repos/{}/pulls/{}/merge", self.repo, pr.number),
            "-f",
            &format!("merge_method={strategy}"),
            "-f",
            &format!("sha={head}"),
        ])
        .map_err(|error| {
            if github::connection_failed(&error) || error.starts_with("GitHub CLI timed out.") {
                format!(
                    "Check the merge status of PR #{} on GitHub. {error}",
                    pr.number
                )
            } else {
                format!("PR #{} is open. {error}", pr.number)
            }
        })?;
        let result: MergeResult = json(&result)?;
        if !result.merged {
            return Err(format!(
                "PR #{} could not be merged. {}",
                pr.number, result.message
            ));
        }
        Ok(PullRequest {
            state: "MERGED".into(),
            head_ref_oid: head.into(),
            ..pr
        })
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
    let _mutation = state.mutate(root, None, false)?;
    if current_branch(root)?.as_deref() != Some(target.branch)
        || protected(target.branch, Some(target.expected_base))
    {
        return Err("Select a feature branch to open a pull request.".into());
    }
    let strategy = target.merge_strategy(&github, true)?;
    let (base_sha, refspec) = fetch_base(root, target.expected_base)?;
    let head = target.commit_checkout(root, &format!("Update {}", target.name()))?;
    let pr = publish_head(root, target, &base_sha, &head, strategy, &github, summary)?;
    Ok(finish_merge(root, target.branch, &head, &refspec, pr))
}

fn fetch_base(root: &Path, base: &str) -> Result<(String, String), String> {
    let base_ref = format!("{ORIGIN}{base}");
    let refspec = format!("+{LOCAL}{base}:{base_ref}");
    let args = ["fetch", "origin", &refspec];
    github::retry_read(&format!("fetch of origin/{base}"), || {
        write_git(root, &args)
    })
    .map_err(|error| format!("Could not fetch origin/{base}. Retry PR & Merge.\n{error}"))?;
    Ok((revision(root, &base_ref)?, refspec))
}

fn publish_head(
    root: &Path,
    target: Target<'_>,
    base_sha: &str,
    head: &str,
    strategy: &str,
    github: &impl Fn(&[&str]) -> Result<String, String>,
    summary: impl FnOnce(&str, &str) -> Result<String, String>,
) -> Result<PullRequest, String> {
    let Target {
        repo,
        branch,
        expected_base: base,
        ..
    } = target;
    let mut existing = find_pr(github, repo, base, branch, head)?;
    if let Some(pr) = existing.take_if(|pr| pr.state == "MERGED") {
        return Ok(pr);
    }
    let merge = git(
        root,
        &["merge-tree", "--write-tree", "--quiet", base_sha, head],
        true,
        None,
        4096,
    )?
    .checked(&[0, 1])?;
    if !merge.status.success() {
        return Err(format!("Merge conflicts with origin/{base}. Update {branch}, resolve the conflicts, and retry."));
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
        file.write_all(summary(base_sha, head)?.as_bytes())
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
    if !matches!(&draft, Draft::Existing(pr) if pr.head_ref_oid == head) {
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
    }
    let pr = match draft {
        Draft::Existing(pr) => pr,
        Draft::New(body) => target.create_pr(root, head, count, body.path(), github)?,
    };
    if pr.state == "MERGED" {
        return Ok(pr);
    }
    target.merge_pr(pr, head, strategy, github)
}

const STAGED_BRANCH_PREFIX: &str = "comarchy/changes/";

pub(crate) fn merge_changes_into_main(
    state: &CheckoutState,
    root: &Path,
    message: &str,
) -> Result<PullRequest, String> {
    let repo = github::github_origin(root)?;
    publish_main_changes(state, root, &repo, message, |args| github::gh(root, args))
}

fn publish_main_changes(
    state: &CheckoutState,
    root: &Path,
    repo: &str,
    message: &str,
    github: impl Fn(&[&str]) -> Result<String, String>,
) -> Result<PullRequest, String> {
    let _mutation = state.mutate(root, None, false)?;
    let current = current_branch(root)?.ok_or("Check out main before using PR & Merge.")?;
    if current != "main" && !current.starts_with(STAGED_BRANCH_PREFIX) {
        return Err("Check out main before using PR & Merge.".into());
    }
    Target::check_checkout(root)?;
    let dirty = !get_status(root)?.is_clean();
    let message = message.trim();
    if dirty && message.is_empty() {
        return Err("Enter a commit message.".into());
    }
    if current == "main" && !dirty {
        return Err("There are no changes to commit.".into());
    }
    let branch = if current == "main" {
        format!("{STAGED_BRANCH_PREFIX}{}", uuid::Uuid::new_v4().simple())
    } else {
        current.clone()
    };
    let target = Target {
        repo,
        branch: &branch,
        expected_base: "main",
        session_name: message,
    };
    let strategy = target.merge_strategy(&github, false)?;
    let (base_sha, _) = fetch_base(root, "main")?;
    if current_branch(root)?.as_deref() != Some(&current) {
        return Err("The current branch changed. Review your changes and try again.".into());
    }
    if current == "main" {
        let ancestor = git(
            root,
            &["merge-base", "--is-ancestor", "HEAD", &base_sha],
            true,
            None,
            4096,
        )?
        .checked(&[0, 1])?;
        if !ancestor.status.success() {
            return Err("Local main contains commits missing from origin/main. Move those commits to a feature branch first.".into());
        }
        // The new branch starts at the current commit, so staged and unstaged edits carry over.
        write_git(root, &["switch", "-c", &branch])?;
    }
    let head = target.commit_checkout(root, message)?;
    publish_head(
        root,
        target,
        &base_sha,
        &head,
        strategy,
        &github,
        |base, head| {
            let log = read_git(
                root,
                &[
                    "log",
                    "--max-count=30",
                    "--format=- %s",
                    &format!("{base}..{head}"),
                    "--",
                ],
            )?;
            Ok(log.text())
        },
    )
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
