use crate::{
    checkout::git::read_git,
    platform::{
        launch_env::system_tool,
        process::{command_output, run_with_timeout},
    },
};
use std::{path::Path, process::Stdio, time::Duration};

fn github_repo(remote: &str) -> Result<String, String> {
    let path = [
        "https://github.com/",
        "git@github.com:",
        "ssh://git@github.com/",
    ]
    .iter()
    .find_map(|prefix| remote.strip_prefix(prefix));
    let path = path.and_then(|path| {
        let path = path.trim_end_matches('/');
        let path = path.strip_suffix(".git").unwrap_or(path);
        let (owner, repo) = path.split_once('/')?;
        let valid = |value: &str| {
            !value.is_empty()
                && !matches!(value, "." | "..")
                && value
                    .bytes()
                    .all(|byte| byte.is_ascii_alphanumeric() || b"-_.".contains(&byte))
        };
        (valid(owner) && valid(repo)).then_some(path)
    });
    path.map(|path| format!("github.com/{path}"))
        .ok_or_else(|| "Set origin to a GitHub.com repository to use PR & Merge.".into())
}

pub(super) fn gh(root: &Path, args: &[&str]) -> Result<String, String> {
    let mut command = system_tool("gh");
    command
        .current_dir(root)
        .env("GH_PROMPT_DISABLED", "1")
        .stdin(Stdio::null())
        .args(args);
    let result = run_with_timeout(&mut command, "GitHub CLI", Duration::from_secs(45))?;
    if args.starts_with(&["pr", "create"]) {
        if let Some(output) = command_output() {
            output(result.clone());
        }
    }
    Ok(result)
}

pub(super) fn github_origin(root: &Path) -> Result<String, String> {
    let repo = github_repo(
        read_git(root, &["remote", "get-url", "origin"])?
            .text()
            .trim(),
    )?;
    let push = github_repo(
        read_git(root, &["remote", "get-url", "--push", "--all", "origin"])?
            .text()
            .trim(),
    )?;
    if !repo.eq_ignore_ascii_case(&push) {
        return Err("Origin must fetch and push to the same GitHub repository.".into());
    }
    Ok(repo)
}
