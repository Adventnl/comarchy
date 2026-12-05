use super::git::{index_lock, read_git, root_for, GitOutput};
use crate::platform::background;
use serde::Serialize;
use std::path::Path;

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Change {
    pub(super) path: String,
    pub(super) old_path: Option<String>,
    pub(super) staged: Option<char>,
    unstaged: Option<char>,
    pub(super) conflict: bool,
    pub(super) untracked: bool,
}

#[derive(Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CheckoutStatus {
    pub(super) branch: Option<String>,
    detached: bool,
    upstream: Option<String>,
    ahead: u32,
    pub(super) behind: u32,
    pub(super) locked: bool,
    pub(super) unborn: bool,
    pub(super) changes: Vec<Change>,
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

pub(super) fn get_status(root: &Path) -> Result<CheckoutStatus, String> {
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
