pub(crate) mod files;
pub(crate) mod mutations;
pub(crate) mod search;

use super::{
    git::{git, read_git, root_for, MAX_GIT_OUTPUT},
    paths::{inside, relative},
};
use crate::platform::background;
use serde::Serialize;
use std::{
    collections::HashSet,
    fs,
    path::{Path, PathBuf},
};

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct FileEntry {
    name: String,
    pub(super) path: String,
    directory: bool,
    symlink: bool,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct TreeReply {
    pub(super) entries: Vec<FileEntry>,
    truncated: bool,
}

fn hidden(path: &str) -> bool {
    path.split('/').any(|component| component.starts_with('.'))
}

fn entry_path(path: &Path) -> String {
    path.iter()
        .map(|part| part.to_string_lossy())
        .collect::<Vec<_>>()
        .join("/")
}

fn ignore_root<'a>(root: &'a Path, directory: &'a Path) -> &'a Path {
    directory
        .ancestors()
        .take_while(|parent| *parent != root)
        .find(|parent| parent.join(".git").exists())
        .unwrap_or(root)
}

fn ignored_paths<'a>(
    root: &Path,
    paths: impl Iterator<Item = &'a str>,
) -> Result<HashSet<String>, String> {
    let mut input = String::new();
    for path in paths {
        input.push_str("./");
        input.push_str(path);
        input.push('\0');
    }
    let output = git(
        root,
        &["check-ignore", "-z", "--stdin"],
        true,
        Some(input.as_bytes()),
        MAX_GIT_OUTPUT,
    )?
    .checked(&[0, 1])?;
    Ok(output
        .bytes
        .split(|byte| *byte == 0)
        .filter_map(|path| std::str::from_utf8(path).ok()?.strip_prefix("./"))
        .map(str::to_owned)
        .collect())
}

enum TrackedFolders {
    Complete(HashSet<Vec<u8>>),
    Truncated,
}

impl TrackedFolders {
    fn load(root: &Path, directory: &Path) -> Result<Self, String> {
        let relative = directory
            .strip_prefix(root)
            .map_err(|err| err.to_string())?;
        let mut prefix = entry_path(relative);
        if !prefix.is_empty() {
            prefix.push('/');
        }
        let output = read_git(
            root,
            &[
                "ls-files",
                "-z",
                "--cached",
                "--",
                if prefix.is_empty() { "." } else { &prefix },
            ],
        )?;
        if output.truncated {
            return Ok(Self::Truncated);
        }
        let folders = output.bytes.split(|byte| *byte == 0).filter_map(|path| {
            let child = path.strip_prefix(prefix.as_bytes())?;
            let separator = child.iter().position(|byte| *byte == b'/')?;
            Some(child[..separator].to_vec())
        });
        Ok(Self::Complete(folders.collect()))
    }

    fn contains(&self, root: &Path, name: &str, path: &str) -> Result<bool, String> {
        match self {
            Self::Complete(folders) => Ok(folders.contains(name.as_bytes())),
            // A truncated listing cannot prove that an ignored directory has no tracked files.
            Self::Truncated => Ok(
                !read_git(root, &["ls-files", "-z", "--cached", "--", path])?
                    .bytes
                    .is_empty(),
            ),
        }
    }
}

fn tree_entries(
    root: &Path,
    base: &Path,
    ignore_root: &Path,
    show_hidden: bool,
) -> Result<Vec<(FileEntry, String)>, String> {
    let mut entries = Vec::new();
    for entry in fs::read_dir(base).map_err(|err| err.to_string())? {
        let entry = entry.map_err(|err| err.to_string())?;
        let Ok(name) = entry.file_name().into_string() else {
            continue;
        };
        if name == ".git" || (!show_hidden && name.starts_with('.')) {
            continue;
        }
        let kind = entry.file_type().map_err(|err| err.to_string())?;
        if !kind.is_file() && !kind.is_dir() && !kind.is_symlink() {
            continue;
        }
        let path = entry.path();
        let relative = path.strip_prefix(root).map_err(|err| err.to_string())?;
        let ignore_relative = path
            .strip_prefix(ignore_root)
            .map_err(|err| err.to_string())?;
        let ignore_name = entry_path(ignore_relative);
        let ignore_name = if kind.is_dir() {
            format!("{ignore_name}/")
        } else {
            ignore_name
        };
        entries.push((
            FileEntry {
                name,
                path: entry_path(relative),
                directory: kind.is_dir(),
                symlink: kind.is_symlink(),
            },
            ignore_name,
        ));
    }
    entries.sort_by_cached_key(|(entry, _)| {
        (
            !entry.directory,
            entry.name.to_lowercase(),
            entry.name.clone(),
        )
    });
    Ok(entries)
}

const IGNORE_BATCH_SIZE: usize = 512;

pub(super) fn read_tree(
    root: &Path,
    directory: &str,
    show_hidden: bool,
    show_ignored: bool,
) -> Result<TreeReply, String> {
    let base = inside(root, relative(directory, true)?)?;
    let ignore_root = ignore_root(root, &base);
    let mut entries = tree_entries(root, &base, ignore_root, show_hidden)?.into_iter();
    let mut visible = Vec::new();
    let mut tracked = None;
    let mut chunk = Vec::with_capacity(IGNORE_BATCH_SIZE);
    while entries.len() > 0 {
        chunk.extend(entries.by_ref().take(IGNORE_BATCH_SIZE));
        let ignored = if show_ignored {
            HashSet::new()
        } else {
            ignored_paths(ignore_root, chunk.iter().map(|(_, name)| name.as_str()))?
        };
        for (entry, ignore_name) in chunk.drain(..) {
            if ignored.contains(&ignore_name) {
                if !entry.directory {
                    continue;
                }
                let folders = match &mut tracked {
                    Some(folders) => folders,
                    None => tracked.insert(TrackedFolders::load(ignore_root, &base)?),
                };
                if !folders.contains(ignore_root, &entry.name, &ignore_name)? {
                    continue;
                }
            }
            if visible.len() == MAX_ENTRIES {
                return Ok(TreeReply {
                    entries: visible,
                    truncated: true,
                });
            }
            visible.push(entry);
        }
    }
    Ok(TreeReply {
        entries: visible,
        truncated: false,
    })
}

#[tauri::command]
pub async fn checkout_tree(
    cwd: String,
    directory: String,
    show_hidden: bool,
    show_ignored: bool,
    plain: Option<bool>,
) -> Result<TreeReply, String> {
    background(move || {
        let plain = plain.unwrap_or(false);
        let root = explorer_root(&cwd, plain)?;
        if plain {
            let base = inside(&root, relative(&directory, true)?)?;
            let entries = tree_entries(&root, &base, &root, show_hidden)?;
            return Ok(TreeReply {
                truncated: entries.len() > MAX_ENTRIES,
                entries: entries
                    .into_iter()
                    .take(MAX_ENTRIES)
                    .map(|(entry, _)| entry)
                    .collect(),
            });
        }
        read_tree(&root, &directory, show_hidden, show_ignored)
    })
    .await
}

const MAX_ENTRIES: usize = 2_000;

pub(super) fn explorer_root(cwd: &str, plain: bool) -> Result<PathBuf, String> {
    let path = Path::new(cwd);
    if !plain {
        return root_for(path);
    }
    let root = path.canonicalize().map_err(|err| err.to_string())?;
    if !root.is_dir() {
        return Err("Choose a folder.".into());
    }
    Ok(root)
}
