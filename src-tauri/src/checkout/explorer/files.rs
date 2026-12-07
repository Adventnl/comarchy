use crate::{
    checkout::{
        explorer::explorer_root,
        paths::{inside, relative},
    },
    platform::background,
};
use serde::Serialize;
use std::{fs, io::Read, path::Path, process::Command};
use tauri::ipc::Response;

pub(super) const MAX_PREVIEW: usize = 256 * 1024;
const MAX_MEDIA: usize = 32 * 1024 * 1024;
const MAX_DOCUMENT_XML: usize = 4 * 1024 * 1024;

fn open_preview(cwd: &str, path: &str, plain: bool) -> Result<(fs::File, bool), String> {
    let root = explorer_root(cwd, plain)?;
    let path = relative(path, false)?;
    let full = inside(&root, path)?;
    if !full.is_file() {
        return Err("Select a regular file to preview.".into());
    }
    let regular = fs::symlink_metadata(root.join(path)).is_ok_and(|metadata| metadata.is_file());
    let file = fs::File::open(full).map_err(|err| err.to_string())?;
    Ok((file, regular))
}

fn extension(path: &str) -> String {
    Path::new(path)
        .extension()
        .and_then(|ext| ext.to_str())
        .unwrap_or_default()
        .to_ascii_lowercase()
}

pub(super) fn read_preview(reader: impl Read, limit: usize) -> Result<Vec<u8>, String> {
    let mut bytes = Vec::new();
    reader
        .take(limit as u64 + 1)
        .read_to_end(&mut bytes)
        .map_err(|err| err.to_string())?;
    Ok(bytes)
}

#[tauri::command]
pub async fn checkout_preview_media(
    cwd: String,
    path: String,
    plain: Option<bool>,
) -> Result<Response, String> {
    preview_media(cwd, path, plain.unwrap_or(false))
        .await
        .map(Response::new)
}

pub(crate) async fn preview_media(
    cwd: String,
    path: String,
    plain: bool,
) -> Result<Vec<u8>, String> {
    background(move || {
        if !matches!(
            extension(&path).as_str(),
            "pdf" | "avif" | "gif" | "ico" | "jpeg" | "jpg" | "png" | "svg" | "webp"
        ) {
            return Err("Inline preview is unavailable for this format.".into());
        }
        let bytes = read_preview(open_preview(&cwd, &path, plain)?.0, MAX_MEDIA)?;
        if bytes.len() > MAX_MEDIA {
            return Err("This file exceeds the 32 MB preview limit.".into());
        }
        Ok(bytes)
    })
    .await
}

fn word_preview(file: fs::File) -> Result<Preview, String> {
    if file.metadata().map_err(|err| err.to_string())?.len() > MAX_MEDIA as u64 {
        return Err("This file exceeds the 32 MB preview limit.".into());
    }
    let mut archive =
        zip::ZipArchive::new(file).map_err(|_| "Could not read this Word document.")?;
    let document = archive
        .by_name("word/document.xml")
        .map_err(|_| "Could not find the Word document content.")?;
    let xml = read_preview(document, MAX_DOCUMENT_XML)?;
    if xml.len() > MAX_DOCUMENT_XML {
        return Err("This Word document is too large to preview.".into());
    }
    let xml = std::str::from_utf8(&xml).map_err(|_| "Could not read the Word document text.")?;
    let document =
        roxmltree::Document::parse(xml).map_err(|_| "Could not read the Word document text.")?;
    let mut text = String::new();
    for node in document.descendants().filter(roxmltree::Node::is_element) {
        let tag = node.tag_name();
        if !matches!(
            tag.namespace(),
            Some(
                "http://schemas.openxmlformats.org/wordprocessingml/2006/main"
                    | "http://purl.oclc.org/ooxml/wordprocessingml/main"
            )
        ) {
            continue;
        }
        match tag.name() {
            "p" if !text.is_empty() => text.push('\n'),
            "t" => text.push_str(node.text().unwrap_or_default()),
            "tab" => text.push('\t'),
            "br" | "cr" => text.push('\n'),
            _ => {}
        }
        if text.len() > MAX_PREVIEW {
            text.truncate(text.floor_char_boundary(MAX_PREVIEW));
            return Ok(Preview {
                text,
                truncated: true,
                editable: false,
            });
        }
    }
    Ok(Preview {
        text,
        truncated: false,
        editable: false,
    })
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Preview {
    text: String,
    truncated: bool,
    editable: bool,
}

#[tauri::command]
pub async fn checkout_preview(
    cwd: String,
    path: String,
    plain: Option<bool>,
) -> Result<Preview, String> {
    background(move || {
        let (file, regular) = open_preview(&cwd, &path, plain.unwrap_or(false))?;
        if extension(&path) == "docx" {
            return word_preview(file);
        }
        let mut bytes = read_preview(file, MAX_PREVIEW)?;
        let truncated = bytes.len() > MAX_PREVIEW;
        bytes.truncate(MAX_PREVIEW);
        if bytes.contains(&0) {
            return Err("Inline preview is unavailable for this format.".into());
        }
        let text = match std::str::from_utf8(&bytes) {
            Ok(text) => text,
            Err(err) if truncated && err.error_len().is_none() => {
                std::str::from_utf8(&bytes[..err.valid_up_to()]).map_err(|err| err.to_string())?
            }
            Err(_) => return Err("Inline preview requires UTF-8 text for this format.".into()),
        };
        Ok(Preview {
            text: text.to_owned(),
            truncated,
            editable: !truncated && regular,
        })
    })
    .await
}

#[tauri::command]
pub async fn checkout_reveal(cwd: String, path: String, plain: Option<bool>) -> Result<(), String> {
    background(move || {
        let root = explorer_root(&cwd, plain.unwrap_or(false))?;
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

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::{Seek, Write};
    use zip::write::SimpleFileOptions;

    fn word_file(xml: &str) -> fs::File {
        let mut archive = zip::ZipWriter::new(tempfile::tempfile().unwrap());
        archive
            .start_file(
                "word/document.xml",
                SimpleFileOptions::default().compression_method(zip::CompressionMethod::Deflated),
            )
            .unwrap();
        archive.write_all(xml.as_bytes()).unwrap();
        let mut file = archive.finish().unwrap();
        file.rewind().unwrap();
        file
    }

    #[test]
    fn word_preview_reads_paragraphs_and_escaped_text() {
        let file = word_file(
            r#"<w:document xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main">
                 <w:body><w:p><w:r><w:t>One &amp; two</w:t><w:tab/><w:t>three</w:t></w:r></w:p>
                 <w:p><w:r><w:t>四</w:t></w:r></w:p></w:body>
               </w:document>"#,
        );
        let preview = word_preview(file).unwrap();
        assert_eq!(preview.text, "One & two\tthree\n四");
        assert!(!preview.truncated);
    }

    #[test]
    fn word_preview_rejects_oversized_xml_and_invalid_archives() {
        let too_large = word_file(&" ".repeat(MAX_DOCUMENT_XML + 1));
        assert!(word_preview(too_large).is_err());
        assert!(word_preview(tempfile::tempfile().unwrap()).is_err());
    }
}
