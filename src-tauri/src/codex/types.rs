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
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub question_requests: Vec<QuestionRequest>,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize)]
pub struct QuestionRequest {
    pub token: String,
    pub questions: Vec<Question>,
}

#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Question {
    pub id: String,
    pub question: String,
    #[serde(default)]
    pub is_other: bool,
    #[serde(default)]
    pub is_secret: bool,
    pub options: Option<Vec<QuestionOption>>,
}

#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
pub struct QuestionOption {
    pub label: String,
    pub description: String,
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
