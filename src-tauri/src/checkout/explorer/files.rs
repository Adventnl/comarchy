use crate::{
    checkout::{
        git::root_for,
        paths::{inside, relative},
    },
    platform::background,
};
use serde::Serialize;
use std::{fs, io::Read, path::Path, process::Command};

const MAX_PREVIEW: usize = 256 * 1024;

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Preview {
    text: String,
    truncated: bool,
}

#[tauri::command]
pub async fn checkout_preview(cwd: String, path: String) -> Result<Preview, String> {
    background(move || {
        let root = root_for(Path::new(&cwd))?;
        let full = inside(&root, relative(&path, false)?)?;
        if !full.is_file() {
            return Err("Select a regular file to preview.".into());
        }
        let file = fs::File::open(full).map_err(|err| err.to_string())?;
        let mut bytes = Vec::new();
        file.take(MAX_PREVIEW as u64 + 1)
            .read_to_end(&mut bytes)
            .map_err(|err| err.to_string())?;
        let truncated = bytes.len() > MAX_PREVIEW;
        bytes.truncate(MAX_PREVIEW);
        if bytes.contains(&0) {
            return Err("This file is binary.".into());
        }
        let text = match std::str::from_utf8(&bytes) {
            Ok(text) => text,
            Err(err) if truncated && err.error_len().is_none() => {
                std::str::from_utf8(&bytes[..err.valid_up_to()]).map_err(|err| err.to_string())?
            }
            Err(_) => return Err("This file is not UTF-8 text.".into()),
        };
        Ok(Preview {
            text: text.to_owned(),
            truncated,
        })
    })
    .await
}

#[tauri::command]
pub async fn checkout_reveal(cwd: String, path: String) -> Result<(), String> {
    background(move || {
        let root = root_for(Path::new(&cwd))?;
        let relative = relative(&path, false)?;
        let parent = inside(
            &root,
            relative
                .parent()
                .ok_or("Choose a file inside the checkout.")?,
        )?;
        let path = parent.join(relative.file_name().ok_or("Choose a file to reveal.")?);
        #[cfg(target_os = "macos")]
        let result = Command::new("open").arg("-R").arg(&path).status();
        #[cfg(target_os = "windows")]
        let result = Command::new("explorer.exe")
            .arg("/select,")
            .arg(&path)
            .status();
        #[cfg(not(any(target_os = "macos", target_os = "windows")))]
        let result = Command::new("xdg-open").arg(&parent).status();
        let result = result.map_err(|err| err.to_string())?;
        if result.success() {
            Ok(())
        } else {
            Err("The file could not be revealed.".into())
        }
    })
    .await
}
