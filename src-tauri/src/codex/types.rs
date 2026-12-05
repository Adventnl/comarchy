use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum Status {
    #[default]
    Idle,
    Unknown,
    #[cfg(unix)]
    Working,
    #[cfg(unix)]
    NeedsApproval,
    #[cfg(unix)]
    NeedsInput,
    #[cfg(unix)]
    Finished,
    Error,
    Disconnected,
}

impl Status {
    pub fn has_active_prompt(self) -> bool {
        #[cfg(unix)]
        {
            matches!(self, Self::Working | Self::NeedsApproval | Self::NeedsInput)
        }
        #[cfg(not(unix))]
        {
            false
        }
    }
}

#[derive(Clone, Debug, Default, Eq, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct LiveState {
    pub status: Status,
    pub thread_id: Option<String>,
    pub saved_thread_id: Option<String>,
    pub turn_id: Option<String>,
    pub message: Option<String>,
    pub can_compose: bool,
}

#[derive(Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct HistoryThread {
    pub id: String,
    pub cwd: String,
    pub name: Option<String>,
    pub preview: String,
    pub created_at: i64,
    pub updated_at: i64,
}

#[derive(Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct HistoryPage {
    pub data: Vec<HistoryThread>,
    pub next_cursor: Option<String>,
}
