use super::types::{Question, QuestionRequest};
use serde::Deserialize;
use serde_json::{json, Value};
use std::collections::{BTreeMap, HashSet};
use tokio::sync::oneshot;

pub(super) struct Submission {
    pub token: String,
    pub answers: BTreeMap<String, String>,
    pub reply: oneshot::Sender<Result<(), String>>,
}

pub(super) struct PendingQuestion {
    pub id: Value,
    pub view: QuestionRequest,
    pub sent: bool,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct QuestionParams {
    questions: Vec<Question>,
    is_blocking: Option<bool>,
    auto_resolution_ms: Option<u64>,
}

impl PendingQuestion {
    pub fn read(message: &Value) -> Option<Self> {
        let id = message["id"].clone();
        if !id.is_string() && !id.is_i64() {
            return None;
        }
        let params = QuestionParams::deserialize(&message["params"]).ok()?;
        // Older servers can send a terminal-managed deadline without an explicit mode.
        if params.is_blocking.is_none() && params.auto_resolution_ms.is_some() {
            return None;
        }
        let mut ids = HashSet::new();
        if params.questions.is_empty()
            || params.questions.iter().any(|question| {
                question.id.is_empty()
                    || question.question.trim().is_empty()
                    || !ids.insert(&question.id)
                    || question
                        .options
                        .iter()
                        .flatten()
                        .any(|option| option.label.trim().is_empty())
            })
        {
            return None;
        }
        Some(Self {
            id,
            view: QuestionRequest {
                token: uuid::Uuid::new_v4().to_string(),
                questions: params.questions,
            },
            sent: false,
        })
    }

    pub fn response(&self, answers: &BTreeMap<String, String>) -> Result<Value, String> {
        if self.sent {
            return Err("This answer has already been sent.".into());
        }
        let mut result = BTreeMap::new();
        if answers.len() != self.view.questions.len() {
            return Err("Answer every question before sending.".into());
        }
        for question in &self.view.questions {
            let answer = answers
                .get(&question.id)
                .filter(|answer| !answer.trim().is_empty())
                .ok_or("Answer every question before sending.")?;
            let options = question.options.as_deref().unwrap_or_default();
            if !question.is_other
                && !options.is_empty()
                && !options.iter().any(|option| option.label == *answer)
            {
                return Err("Choose one of the listed options.".into());
            }
            result.insert(&question.id, json!({ "answers": [answer] }));
        }
        Ok(json!({ "id": self.id, "result": { "answers": result } }))
    }
}
