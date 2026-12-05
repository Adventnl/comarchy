use super::model::RepositorySettings;
use std::{collections::BTreeMap, fs, path::Path};

pub fn environment(
    settings: &RepositorySettings,
    cwd: &Path,
) -> Result<BTreeMap<String, String>, String> {
    let root = cwd.canonicalize().map_err(|error| error.to_string())?;
    let mut result = BTreeMap::new();
    for relative in &settings.env_files {
        let path = root
            .join(relative)
            .canonicalize()
            .map_err(|error| format!("Could not open environment file {relative}: {error}"))?;
        if Path::new(relative).is_absolute() || !path.starts_with(&root) || !path.is_file() {
            return Err(format!(
                "Environment file must be inside the checkout: {relative}"
            ));
        }
        let contents = fs::read_to_string(&path).map_err(|error| format!("{relative}: {error}"))?;
        for (index, line) in contents.lines().enumerate() {
            let line = line.trim();
            if line.is_empty() || line.starts_with('#') {
                continue;
            }
            let line = line.strip_prefix("export ").unwrap_or(line);
            let (key, value) = line
                .split_once('=')
                .ok_or_else(|| format!("{relative}:{}: expected NAME=value.", index + 1))?;
            let value = value.trim();
            let value = value
                .strip_prefix('"')
                .and_then(|value| value.strip_suffix('"'))
                .or_else(|| {
                    value
                        .strip_prefix('\'')
                        .and_then(|value| value.strip_suffix('\''))
                })
                .unwrap_or(value);
            insert_environment(&mut result, key.trim(), value)?;
        }
    }
    for (key, value) in &settings.environment {
        insert_environment(&mut result, key, value)?;
    }
    if let Some(port) = settings.port {
        result.insert("PORT".into(), port.to_string());
    }
    Ok(result)
}

fn insert_environment(
    result: &mut BTreeMap<String, String>,
    key: &str,
    value: &str,
) -> Result<(), String> {
    let mut chars = key.chars();
    if !matches!(chars.next(), Some(ch) if ch.is_ascii_alphabetic() || ch == '_')
        || !chars.all(|ch| ch.is_ascii_alphanumeric() || ch == '_')
        || value.contains('\0')
    {
        return Err("Invalid environment variable. Use a valid NAME=value entry.".into());
    }
    result.insert(key.into(), value.into());
    Ok(())
}
