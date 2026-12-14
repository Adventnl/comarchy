use crate::{
    checkout::git::read_git,
    platform::{
        launch_env::system_tool,
        process::{command_output, run_with_timeout},
    },
};
use std::{path::Path, process::Stdio, thread, time::Duration};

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
    path.map(str::to_owned)
        .ok_or_else(|| "Set origin to a GitHub.com repository to use PR & Merge.".into())
}

pub(super) fn gh(root: &Path, args: &[&str]) -> Result<String, String> {
    let run = || {
        let mut command = system_tool("gh");
        command
            .current_dir(root)
            .env("GH_PROMPT_DISABLED", "1")
            .stdin(Stdio::null())
            .args(["api", "--hostname", "github.com", "--method"])
            .args(args);
        run_with_timeout(&mut command, "GitHub CLI", Duration::from_secs(45))
    };
    run_request(args, run).map_err(|error| {
        if connection_failed(&error) {
            format!(
                "GitHub connection failed. Check your connection and retry PR & Merge.\n{error}"
            )
        } else {
            error
        }
    })
}

fn run_request(
    args: &[&str],
    mut run: impl FnMut() -> Result<String, String>,
) -> Result<String, String> {
    match args {
        ["GET", ..] => retry_read("GitHub lookup", run),
        _ => run(),
    }
}

pub(super) fn connection_failed(error: &str) -> bool {
    error.lines().any(|line| {
        let line = line.to_ascii_lowercase();
        line.ends_with(": eof")
            || [
                "unexpected eof",
                "connection reset by peer",
                "connection refused",
                "ssl_error_syscall",
                "empty reply from server",
                "operation timed out",
                "i/o timeout",
                "tls handshake timeout",
            ]
            .iter()
            .any(|message| line.contains(message))
    })
}

pub(super) fn retry_read<T>(
    operation: &str,
    mut run: impl FnMut() -> Result<T, String>,
) -> Result<T, String> {
    // A timeout from the command runner already consumed its full deadline.
    let mut result = run();
    for delay in [250, 750] {
        if !result.as_ref().is_err_and(|error| connection_failed(error)) {
            break;
        }
        if let Some(output) = command_output() {
            output(format!("Connection dropped. Retrying {operation}…"));
        }
        thread::sleep(Duration::from_millis(delay));
        result = run();
    }
    result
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn retries_a_disconnected_lookup_without_replaying_writes_or_auth_errors() {
        let eof = r#"Get "https://api.github.com/repos/owner/repo/pulls": EOF"#;
        let mut attempts = 0;
        let result = run_request(&["GET", "repos/owner/repo"], || {
            attempts += 1;
            if attempts == 1 {
                Err(eof.into())
            } else {
                Ok("repository".into())
            }
        });
        assert_eq!(result.as_deref(), Ok("repository"));
        assert_eq!(attempts, 2);

        for (args, error) in [
            (["POST", "repos/owner/repo/pulls"], eof),
            (["PUT", "repos/owner/repo/pulls/1/merge"], eof),
            (
                ["GET", "repos/owner/repo/pulls"],
                "HTTP 401: Bad credentials",
            ),
        ] {
            let mut attempts = 0;
            let result = run_request(&args, || {
                attempts += 1;
                Err(error.into())
            });
            assert_eq!(result.unwrap_err(), error);
            assert_eq!(attempts, 1);
        }
    }
}
