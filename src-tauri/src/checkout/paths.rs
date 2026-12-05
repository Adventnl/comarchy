use std::{
    ffi::OsStr,
    path::{Component, Path, PathBuf},
};

pub(super) fn relative(path: &str, allow_empty: bool) -> Result<&Path, String> {
    let path = Path::new(path);
    if (!allow_empty && path.as_os_str().is_empty())
        || path.components().any(
            |component| !matches!(component, Component::Normal(name) if name != OsStr::new(".git")),
        )
    {
        return Err("Choose a path inside the checkout.".into());
    }
    Ok(path)
}

pub(super) fn inside(root: &Path, path: &Path) -> Result<PathBuf, String> {
    let full = root
        .join(path)
        .canonicalize()
        .map_err(|err| err.to_string())?;
    if !full.starts_with(root) {
        return Err("This path points outside the checkout.".into());
    }
    Ok(full)
}

pub(super) fn if_confirmed(confirmed: bool) -> Result<(), String> {
    if confirmed {
        Ok(())
    } else {
        Err("This operation requires confirmation.".into())
    }
}
