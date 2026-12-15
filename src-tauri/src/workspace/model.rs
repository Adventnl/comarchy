use serde::{Deserialize, Serialize};
use std::{collections::BTreeMap, path::PathBuf};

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
    pub plain_folder: bool,
    #[serde(default)]
    pub last_opened_at: Option<u64>,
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
    pub git_message_model: String,
    pub git_message_effort: MessageEffort,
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
            git_message_model: DEFAULT_GIT_MESSAGE_MODEL.into(),
            git_message_effort: MessageEffort::Low,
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

pub(crate) const DEFAULT_GIT_MESSAGE_MODEL: &str = "gpt-6-luna";

#[derive(Clone, Copy, Deserialize, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum MessageEffort {
    None,
    Low,
    Medium,
    High,
    Xhigh,
    Max,
}

impl MessageEffort {
    pub(crate) fn as_str(self) -> &'static str {
        match self {
            Self::None => "none",
            Self::Low => "low",
            Self::Medium => "medium",
            Self::High => "high",
            Self::Xhigh => "xhigh",
            Self::Max => "max",
        }
    }
}

#[derive(Clone, Deserialize, Serialize)]
#[serde(default, rename_all = "camelCase")]
pub struct Config {
    pub revision: u64,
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
            revision: 0,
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

impl Config {
    pub fn session_repository(&self, id: &str) -> Result<(&Session, &Repository), String> {
        let session = self
            .sessions
            .iter()
            .find(|session| session.id == id)
            .ok_or("Session no longer exists.")?;
        let repository = self
            .workspaces
            .iter()
            .find(|workspace| workspace.id == session.workspace_id)
            .and_then(|workspace| {
                workspace
                    .repositories
                    .iter()
                    .find(|repo| repo.id == session.repo_id)
            })
            .ok_or("Repository no longer exists.")?;
        Ok((session, repository))
    }
}
