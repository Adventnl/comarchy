use super::{
    explorer_root,
    files::{read_preview, MAX_PREVIEW},
};
use crate::{
    checkout::paths::{inside, relative},
    platform::background,
};
use std::{
    fs::{self, File},
    io::{self, Write},
    path::{Path, PathBuf},
    sync::Mutex,
};

static FILE_OPERATIONS: Mutex<()> = Mutex::new(());

fn protected(path: &Path) -> bool {
    path.components().any(|part| {
        part.as_os_str()
            .to_string_lossy()
            .eq_ignore_ascii_case(".git")
    })
}

fn resolve(root: &Path, path: &Path) -> Result<PathBuf, String> {
    let full = inside(root, path)?;
    if protected(path) || protected(full.strip_prefix(root).map_err(|err| err.to_string())?) {
        return Err("Git metadata cannot be edited here.".into());
    }
    Ok(full)
}

fn name_component(name: &str) -> Result<&Path, String> {
    let path = Path::new(name);
    if name.contains(['/', '\\', '\0'])
        || (cfg!(windows) && name.contains(':'))
        || path.file_name() != Some(path.as_os_str())
        || protected(path)
    {
        return Err("Enter a single file or folder name.".into());
    }
    relative(name, false)
}

fn create(root: &Path, directory: &str, name: &str, folder: bool) -> Result<(), String> {
    let target = resolve(root, relative(directory, true)?)?.join(name_component(name)?);
    if folder {
        fs::create_dir(target)
    } else {
        File::create_new(target).map(drop)
    }
    .map_err(|err| err.to_string())
}

fn save(root: &Path, path: &str, original: &str, text: &str) -> Result<(), String> {
    if text.len() > MAX_PREVIEW || text.contains('\0') {
        return Err("Text files must be UTF-8 and at most 256 KB.".into());
    }
    let path = relative(path, false)?;
    let full = resolve(root, path)?;
    if !full.is_file()
        || fs::symlink_metadata(root.join(path))
            .map_err(|err| err.to_string())?
            .is_symlink()
    {
        return Err("Select a regular file to edit.".into());
    }
    let check = || -> Result<(), String> {
        let current = File::open(&full).map_err(|err| err.to_string())?;
        if read_preview(current, MAX_PREVIEW)? != original.as_bytes() {
            return Err("The file changed on disk. Copy your edits before reloading.".into());
        }
        Ok(())
    };
    check()?;
    let mut staged = tempfile::NamedTempFile::new_in(full.parent().ok_or("Missing file parent.")?)
        .map_err(|err| err.to_string())?;
    staged
        .write_all(text.as_bytes())
        .map_err(|err| err.to_string())?;
    staged
        .as_file()
        .set_permissions(
            fs::metadata(&full)
                .map_err(|err| err.to_string())?
                .permissions(),
        )
        .map_err(|err| err.to_string())?;
    check()?;
    staged.persist(full).map_err(|err| err.to_string())?;
    Ok(())
}

fn copy_entry(source: &Path, target: &Path) -> io::Result<()> {
    let kind = fs::symlink_metadata(source)?.file_type();
    if kind.is_file() {
        let mut staged =
            tempfile::NamedTempFile::new_in(target.parent().unwrap_or(Path::new(".")))?;
        io::copy(&mut File::open(source)?, &mut staged)?;
        staged
            .as_file()
            .set_permissions(fs::metadata(source)?.permissions())?;
        staged.persist_noclobber(target).map_err(|err| err.error)?;
    } else if kind.is_dir() {
        fs::create_dir(target)?;
        let result: io::Result<()> = (|| {
            for entry in fs::read_dir(source)? {
                let entry = entry?;
                if !protected(Path::new(&entry.file_name())) {
                    copy_entry(&entry.path(), &target.join(entry.file_name()))?;
                }
            }
            Ok(())
        })();
        if result.is_err() {
            let _ = fs::remove_dir_all(target);
        }
        result?;
    } else {
        return Err(io::Error::other(format!(
            "Cannot copy special file {}.",
            source.display()
        )));
    }
    Ok(())
}

fn import(root: &Path, directory: &str, sources: &[PathBuf]) -> Result<(), String> {
    let destination = resolve(root, relative(directory, true)?)?;
    if sources.is_empty() {
        return Err("Copy files or folders to the clipboard first.".into());
    }
    let mut targets = std::collections::HashSet::new();
    let mut copies = Vec::new();
    for source in sources {
        if !source.is_absolute() || protected(source) {
            return Err("Choose files or folders outside Git metadata.".into());
        }
        let name = source
            .file_name()
            .and_then(|name| name.to_str())
            .ok_or("Invalid file name.")?;
        let target = destination.join(name_component(name)?);
        if target.symlink_metadata().is_ok() || !targets.insert(target.clone()) {
            return Err(format!("{name} already exists in the destination."));
        }
        let canonical = source.canonicalize().map_err(|err| err.to_string())?;
        if protected(&canonical) {
            return Err("Choose files or folders outside Git metadata.".into());
        }
        if destination.starts_with(canonical) {
            return Err("Choose a destination outside the folder being copied.".into());
        }
        copies.push((source, target));
    }
    for (index, (source, target)) in copies.into_iter().enumerate() {
        if let Err(err) = copy_entry(source, &target) {
            return Err(format!(
                "Couldn’t copy {} ({index} copied). {err}",
                source.display()
            ));
        }
    }
    Ok(())
}

#[tauri::command]
pub async fn checkout_create_entry(
    cwd: String,
    plain: bool,
    directory: String,
    name: String,
    folder: bool,
) -> Result<(), String> {
    background(move || {
        let _guard = FILE_OPERATIONS.lock().map_err(|err| err.to_string())?;
        create(&explorer_root(&cwd, plain)?, &directory, &name, folder)
    })
    .await
}

#[tauri::command]
pub async fn checkout_save_file(
    cwd: String,
    plain: bool,
    path: String,
    original: String,
    text: String,
) -> Result<(), String> {
    background(move || {
        let _guard = FILE_OPERATIONS.lock().map_err(|err| err.to_string())?;
        save(&explorer_root(&cwd, plain)?, &path, &original, &text)
    })
    .await
}

#[derive(Default)]
pub(crate) struct FileClipboard(Mutex<Option<arboard::Clipboard>>);

#[tauri::command]
pub async fn checkout_copy_entry(
    cwd: String,
    plain: bool,
    path: String,
    clipboard: tauri::State<'_, std::sync::Arc<FileClipboard>>,
) -> Result<(), String> {
    let clipboard = clipboard.inner().clone();
    background(move || {
        let root = explorer_root(&cwd, plain)?;
        let relative = relative(&path, false)?;
        resolve(&root, relative)?;
        let source = root.join(relative);
        if source
            .symlink_metadata()
            .map_err(|err| err.to_string())?
            .is_symlink()
        {
            return Err("Choose a regular file or folder to copy.".into());
        }
        let mut state = clipboard.0.lock().map_err(|err| err.to_string())?;
        let mut writer = arboard::Clipboard::new().map_err(|err| err.to_string())?;
        writer
            .set()
            .file_list(&[source])
            .map_err(|err| err.to_string())?;
        *state = Some(writer);
        Ok(())
    })
    .await
}

#[tauri::command]
pub async fn checkout_import_entries(
    cwd: String,
    plain: bool,
    directory: String,
    paths: Option<Vec<PathBuf>>,
) -> Result<(), String> {
    background(move || {
        let paths = match paths {
            Some(paths) => paths,
            None => arboard::Clipboard::new()
                .and_then(|mut clipboard| clipboard.get().file_list())
                .map_err(|err| match err {
                    arboard::Error::ContentNotAvailable => {
                        "Copy files or folders to the clipboard first.".into()
                    }
                    _ => err.to_string(),
                })?,
        };
        let _guard = FILE_OPERATIONS.lock().map_err(|err| err.to_string())?;
        import(&explorer_root(&cwd, plain)?, &directory, &paths)
    })
    .await
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn save_preserves_line_endings_and_rejects_stale_or_truncated_content() {
        let temp = tempfile::tempdir().unwrap();
        let root = temp.path().canonicalize().unwrap();
        create(&root, "", "example.py", false).unwrap();
        assert!(create(&root, "", "example.py", false).is_err());
        save(&root, "example.py", "", "first\r\n").unwrap();
        assert!(save(&root, "example.py", "", "stale\n").is_err());
        assert_eq!(fs::read(root.join("example.py")).unwrap(), b"first\r\n");
        fs::write(root.join("example.py"), "a".repeat(MAX_PREVIEW + 1)).unwrap();
        assert!(save(&root, "example.py", &"a".repeat(MAX_PREVIEW), "short").is_err());
        assert_eq!(
            fs::metadata(root.join("example.py")).unwrap().len(),
            MAX_PREVIEW as u64 + 1
        );
    }

    #[test]
    fn import_copies_folders_and_rejects_collisions_and_self_copies() {
        let temp = tempfile::tempdir().unwrap();
        let root = temp.path().canonicalize().unwrap();
        create(&root, "", "source", true).unwrap();
        create(&root, "", "destination", true).unwrap();
        create(&root, "source", "assets", true).unwrap();
        fs::write(root.join("source/assets/hello.txt"), "hello").unwrap();
        let sources = [root.join("source")];
        assert!(import(&root, "source/assets", &sources).is_err());
        import(&root, "destination", &sources).unwrap();
        assert!(import(&root, "destination", &sources).is_err());
        assert_eq!(
            fs::read_to_string(root.join("destination/source/assets/hello.txt")).unwrap(),
            "hello"
        );
    }

    #[cfg(unix)]
    #[test]
    fn mutations_cannot_follow_links_out_of_the_folder_or_into_git_metadata() {
        let temp = tempfile::tempdir().unwrap();
        let base = temp.path().canonicalize().unwrap();
        let root = base.join("root");
        fs::create_dir(&root).unwrap();
        fs::create_dir(root.join(".git")).unwrap();
        std::os::unix::fs::symlink(&base, root.join("outside")).unwrap();
        std::os::unix::fs::symlink(root.join(".git"), root.join("metadata")).unwrap();
        assert!(create(&root, "outside", "unexpected.txt", false).is_err());
        assert!(create(&root, "metadata", "unexpected.txt", false).is_err());
        assert!(!base.join("unexpected.txt").exists());
        assert!(!root.join(".git/unexpected.txt").exists());
    }
}
