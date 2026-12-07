use super::{explorer_root, hidden, tree_entries, FileEntry, TreeReply};
use crate::{
    checkout::{git::read_git, paths::relative},
    platform::background,
};
use std::{collections::HashSet, ffi::OsStr, fs, path::Path};

const MAX_MATCHES: usize = 300;

pub(in crate::checkout) fn search(
    root: &Path,
    query: &str,
    show_hidden: bool,
    show_ignored: bool,
) -> Result<TreeReply, String> {
    let query = query.trim().to_lowercase();
    if query.is_empty() {
        return Ok(TreeReply {
            entries: Vec::new(),
            truncated: false,
        });
    }
    let mut args = vec!["ls-files", "-z", "--cached", "--others", "--deduplicate"];
    if !show_ignored {
        args.push("--exclude-standard");
    }
    let output = read_git(root, &args)?;
    let mut results = Vec::new();
    let mut seen = HashSet::new();
    let mut truncated = output.truncated;
    for path in output
        .bytes
        .split_inclusive(|byte| *byte == 0)
        .filter_map(|path| std::str::from_utf8(path.strip_suffix(&[0])?).ok())
    {
        if !show_hidden && hidden(path) {
            continue;
        }
        let Ok(relative) = relative(path, false) else {
            continue;
        };
        let Some(name) = relative.file_name().and_then(OsStr::to_str) else {
            continue;
        };
        if !name.to_lowercase().contains(&query) || !seen.insert(path) {
            continue;
        }
        if results.len() == MAX_MATCHES {
            truncated = true;
            break;
        }
        let symlink = fs::symlink_metadata(root.join(relative))
            .is_ok_and(|meta| meta.file_type().is_symlink());
        results.push(FileEntry {
            name: name.into(),
            path: path.into(),
            directory: false,
            symlink,
        });
    }
    results.sort_unstable_by(|left, right| left.path.cmp(&right.path));
    Ok(TreeReply {
        entries: results,
        truncated,
    })
}

fn search_folder(root: &Path, query: &str, show_hidden: bool) -> Result<TreeReply, String> {
    let query = query.trim().to_lowercase();
    let mut entries = Vec::new();
    let mut pending = vec![root.to_owned()];
    let mut scanned = 0;
    while let Some(directory) = pending.pop() {
        for (entry, _) in tree_entries(root, &directory, root, show_hidden)? {
            scanned += 1;
            if scanned > 50_000 || entries.len() == MAX_MATCHES {
                return Ok(TreeReply {
                    entries,
                    truncated: true,
                });
            }
            if entry.directory {
                pending.push(root.join(&entry.path));
            }
            if entry.name.to_lowercase().contains(&query) {
                entries.push(entry);
            }
        }
    }
    Ok(TreeReply {
        entries,
        truncated: false,
    })
}

#[tauri::command]
pub async fn checkout_search(
    cwd: String,
    query: String,
    show_hidden: bool,
    show_ignored: bool,
    plain: Option<bool>,
) -> Result<TreeReply, String> {
    background(move || {
        let plain = plain.unwrap_or(false);
        let root = explorer_root(&cwd, plain)?;
        if plain {
            search_folder(&root, &query, show_hidden)
        } else {
            search(&root, &query, show_hidden, show_ignored)
        }
    })
    .await
}
