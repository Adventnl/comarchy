use serde::{Deserialize, Serialize};
use std::{
    collections::{BTreeMap, HashSet},
    fs,
    io::Write,
    path::{Path, PathBuf},
    sync::Mutex,
};

#[derive(Clone, Default, Deserialize, Serialize)]
#[serde(default, rename_all = "camelCase")]
pub struct RepositorySettings {
    pub setup_program: String,
    pub setup_args: Vec<String>,
    pub environment: BTreeMap<String, String>,
    pub env_files: Vec<String>,
    pub port: Option<u16>,
}

#[derive(Clone, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Repository {
    pub id: String,
    pub name: String,
    pub path: PathBuf,
    #[serde(default)]
    pub expanded: bool,
    #[serde(default)]
    pub history_paths: Vec<PathBuf>,
    #[serde(default)]
    pub settings: RepositorySettings,
}

#[derive(Clone, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Workspace {
    pub id: String,
    pub name: String,
    pub repositories: Vec<Repository>,
}

#[derive(Clone, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Session {
    pub id: String,
    pub workspace_id: String,
    pub repo_id: String,
    pub cwd: PathBuf,
    pub name: String,
    pub thread_id: Option<String>,
}

#[derive(Clone, Deserialize, Serialize)]
#[serde(default, rename_all = "camelCase")]
pub struct Preferences {
    pub codex_path: String,
    pub structured: bool,
    pub option_is_meta: bool,
    pub multiline_key: String,
    pub notify_approval: bool,
    pub notify_input: bool,
    pub notify_finished: bool,
    pub notify_error: bool,
    pub notify_disconnected: bool,
}

impl Default for Preferences {
    fn default() -> Self {
        Self {
            codex_path: String::new(),
            structured: true,
            option_is_meta: false,
            multiline_key: "native".into(),
            notify_approval: true,
            notify_input: true,
            notify_finished: true,
            notify_error: true,
            notify_disconnected: true,
        }
    }
}

#[derive(Clone, Deserialize, Serialize)]
#[serde(default, rename_all = "camelCase")]
pub struct Config {
    pub workspaces: Vec<Workspace>,
    pub sessions: Vec<Session>,
    pub active_workspace: String,
    pub layout: String,
    pub sidebar_hidden: bool,
    pub split: BTreeMap<String, Vec<f64>>,
    pub preferences: Preferences,
}

impl Default for Config {
    fn default() -> Self {
        Self {
            workspaces: vec![Workspace {
                id: "default".into(),
                name: "Workspace".into(),
                repositories: Vec::new(),
            }],
            sessions: Vec::new(),
            active_workspace: "default".into(),
            layout: "wide".into(),
            sidebar_hidden: false,
            split: BTreeMap::new(),
            preferences: Preferences::default(),
        }
    }
}

pub struct WorkspaceStore {
    path: PathBuf,
    config: Mutex<Config>,
}

impl WorkspaceStore {
    pub fn open(path: PathBuf) -> Result<Self, String> {
        let config = match fs::read(&path) {
            Ok(bytes) => serde_json::from_slice(&bytes)
                .map_err(|error| format!("Could not read {}: {error}", path.display()))?,
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => Config::default(),
            Err(error) => return Err(error.to_string()),
        };
        Ok(Self {
            path,
            config: Mutex::new(config),
        })
    }

    pub fn get(&self) -> Config {
        self.config.lock().unwrap().clone()
    }

    pub fn save(&self, mut next: Config) -> Result<(), String> {
        let mut current = self.config.lock().unwrap();
        let mut ids = HashSet::new();
        for session in &mut next.sessions {
            if !ids.insert(&session.id) {
                return Err("Duplicate session ID.".into());
            }
            if let Some(old) = current
                .sessions
                .iter()
                .find(|old| old.id == session.id && old.cwd == session.cwd)
            {
                session.thread_id.clone_from(&old.thread_id);
            }
        }
        self.persist(&next)?;
        *current = next;
        Ok(())
    }

    pub fn set_thread(&self, id: &str, thread: &str) -> Result<(), String> {
        let mut current = self.config.lock().unwrap();
        let mut next = current.clone();
        let Some(session) = next.sessions.iter_mut().find(|session| session.id == id) else {
            return Ok(());
        };
        if session.thread_id.as_deref() == Some(thread) {
            return Ok(());
        }
        session.thread_id = Some(thread.into());
        self.persist(&next)?;
        *current = next;
        Ok(())
    }

    fn persist(&self, config: &Config) -> Result<(), String> {
        let directory = self.path.parent().ok_or("Workspace path has no parent.")?;
        fs::create_dir_all(directory).map_err(|error| error.to_string())?;
        let mut file =
            tempfile::NamedTempFile::new_in(directory).map_err(|error| error.to_string())?;
        serde_json::to_writer_pretty(file.as_file_mut(), config)
            .map_err(|error| error.to_string())?;
        file.write_all(b"\n").map_err(|error| error.to_string())?;
        file.as_file()
            .sync_all()
            .map_err(|error| error.to_string())?;
        file.persist(&self.path)
            .map_err(|error| error.to_string())?;
        Ok(())
    }
}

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

pub fn same_checkout_family(repository: &Path, cwd: &Path) -> Result<PathBuf, String> {
    fn common(path: &Path) -> Result<PathBuf, String> {
        let result = std::process::Command::new("git")
            .args(["rev-parse", "--path-format=absolute", "--git-common-dir"])
            .env("PATH", crate::pty::gui_path())
            .current_dir(path)
            .output()
            .map_err(|error| error.to_string())?;
        if !result.status.success() {
            return Err("Choose a Git checkout.".into());
        }
        Path::new(String::from_utf8_lossy(&result.stdout).trim_end_matches(['\r', '\n']))
            .canonicalize()
            .map_err(|error| error.to_string())
    }
    let cwd = cwd.canonicalize().map_err(|error| error.to_string())?;
    if common(repository)? != common(&cwd)? {
        return Err("The checkout does not belong to this repository.".into());
    }
    Ok(cwd)
}
