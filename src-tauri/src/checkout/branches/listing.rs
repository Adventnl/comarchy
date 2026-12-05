use super::{current_branch, default_branch, read_git, root_for, LOCAL, ORIGIN};
use crate::checkout::worktrees::list_worktrees;
use crate::platform::background;
use std::{collections::BTreeMap, path::Path};

const PAGE_SIZE: usize = 30;

#[derive(Default, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct Branch {
    pub(super) name: String,
    pub(super) current: bool,
    pub(super) local: bool,
    pub(super) remote: bool,
    checkout: Option<String>,
    pub(super) ahead: Option<u64>,
    pub(super) behind: Option<u64>,
}

#[derive(serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct BranchPage {
    pub(super) current: Option<String>,
    pub(super) base: Option<String>,
    pub(super) against: Option<String>,
    pub(super) branches: Vec<Branch>,
    pub(super) next_offset: Option<usize>,
}

pub(super) fn branch_page(root: &Path, query: &str, offset: usize) -> Result<BranchPage, String> {
    let base = default_branch(root)?;
    let current = current_branch(root)?;
    let output = read_git(
        root,
        &[
            "for-each-ref",
            "--format=%(refname)%09%(symref)",
            LOCAL,
            ORIGIN,
        ],
    )?;
    if output.truncated {
        return Err("The branch list is too large.".into());
    }
    let mut refs = BTreeMap::new();
    for line in output.text().lines() {
        let Some((reference, symbolic)) = line.split_once('\t') else {
            continue;
        };
        if !symbolic.is_empty() {
            continue;
        }
        let (name, local) = if let Some(name) = reference.strip_prefix(LOCAL) {
            (name, true)
        } else if let Some(name) = reference.strip_prefix(ORIGIN) {
            (name, false)
        } else {
            continue;
        };
        let branch = refs.entry(name.to_owned()).or_insert_with(Branch::default);
        branch.name = name.to_owned();
        branch.current = current.as_deref() == Some(name);
        branch.local |= local;
        branch.remote |= !local;
    }
    if let Some(name) = current.as_deref() {
        refs.entry(name.to_owned()).or_insert_with(|| Branch {
            name: name.to_owned(),
            current: true,
            local: true,
            ..Branch::default()
        });
    }
    for tree in list_worktrees(root, false)?
        .into_iter()
        .filter(|tree| !tree.prunable)
    {
        if let Some(branch) = tree.branch.and_then(|name| refs.get_mut(&name)) {
            branch.checkout = Some(tree.path);
        }
    }
    let base_ref = base.as_ref().and_then(|name| refs.get(name)).map(|branch| {
        let prefix = if branch.remote { ORIGIN } else { LOCAL };
        format!("{prefix}{}", branch.name)
    });
    let query = query.to_lowercase();
    let mut matches: Vec<_> = refs
        .into_values()
        .filter(|branch| branch.name.to_lowercase().contains(&query))
        .collect();
    matches.sort_by_key(|branch| (!branch.current, Some(&branch.name) != base.as_ref()));
    let next_offset =
        (offset.saturating_add(PAGE_SIZE) < matches.len()).then(|| offset + PAGE_SIZE);
    let mut branches: Vec<_> = matches.into_iter().skip(offset).take(PAGE_SIZE).collect();
    if let Some(reference) = &base_ref {
        for branch in &mut branches {
            let prefix = if branch.local { LOCAL } else { ORIGIN };
            let range = format!("{reference}...{prefix}{}", branch.name);
            if let Ok(counts) =
                read_git(root, &["rev-list", "--left-right", "--count", &range, "--"])
            {
                let counts = counts.text();
                if let Some((behind, ahead)) = counts.trim_end().split_once('\t') {
                    branch.behind = behind.parse().ok();
                    branch.ahead = ahead.parse().ok();
                }
            }
        }
    }
    Ok(BranchPage {
        current,
        base,
        against: base_ref.map(|reference| {
            reference
                .trim_start_matches("refs/remotes/")
                .trim_start_matches(LOCAL)
                .to_owned()
        }),
        branches,
        next_offset,
    })
}

#[tauri::command]
pub async fn checkout_branches(
    cwd: String,
    query: String,
    offset: usize,
) -> Result<BranchPage, String> {
    background(move || branch_page(&root_for(Path::new(&cwd))?, &query, offset)).await
}
