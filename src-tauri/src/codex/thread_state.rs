use super::question::PendingQuestion;
use super::{has_saved_rollout, rollout_path, LiveState, Status};
use serde_json::Value;
use std::{collections::HashMap, path::PathBuf};

#[derive(Default)]
pub(super) struct ThreadState {
    pub(super) live: LiveState,
    pub(super) thread_id: Option<String>,
    pub(super) turn_id: Option<String>,
    pub(super) status: Status,
    pub(super) waiting: Option<Status>,
    pub(super) requests: HashMap<String, Status>,
    pub(super) questions: Vec<PendingQuestion>,
    matches_checkout: bool,
    rollout: Option<PathBuf>,
}

impl ThreadState {
    pub(super) fn attach(&mut self, thread: &Value, matches_checkout: bool) {
        let Some(id) = thread["id"].as_str() else {
            return;
        };
        if self.thread_id.as_deref() == Some(id) && self.matches_checkout == matches_checkout {
            return;
        }
        *self = Self::default();
        self.matches_checkout = matches_checkout;
        self.thread_id = Some(id.to_owned());
        self.rollout = rollout_path(thread).map(ToOwned::to_owned);
        self.read_status(&thread["status"]);
    }

    pub(super) fn refresh(&mut self) {
        if self.thread_id.is_some() && !self.matches_checkout {
            self.live = LiveState {
                status: Status::Error,
                message: Some(
                    "This conversation uses a different checkout. Open it from that checkout."
                        .into(),
                ),
                ..LiveState::default()
            };
            return;
        }
        self.questions
            .retain(|question| self.requests.contains_key(&question.id.to_string()));
        self.live.question_requests = self
            .questions
            .iter()
            .map(|question| question.view.clone())
            .collect();
        self.live.thread_id.clone_from(&self.thread_id);
        // Codex can announce a rollout path before writing the first turn.
        if self.live.saved_thread_id.is_none()
            && self.rollout.as_deref().is_some_and(has_saved_rollout)
        {
            self.live.saved_thread_id.clone_from(&self.thread_id);
        }
        self.live.turn_id.clone_from(&self.turn_id);
        self.live.status = if self
            .requests
            .values()
            .any(|status| *status == Status::NeedsApproval)
        {
            Status::NeedsApproval
        } else if self
            .requests
            .values()
            .any(|status| *status == Status::NeedsInput)
        {
            Status::NeedsInput
        } else {
            self.waiting.unwrap_or(self.status)
        };
        self.live.can_compose = self.matches_checkout
            && self.live.thread_id.is_some()
            && match self.live.status {
                Status::Idle | Status::Finished => self.live.turn_id.is_none(),
                Status::Working => self.live.turn_id.is_some(),
                _ => false,
            };
    }

    fn read_status(&mut self, status: &Value) {
        self.waiting = None;
        match status["type"].as_str() {
            Some("active") => {
                self.status = Status::Working;
                if let Some(flags) = status["activeFlags"].as_array() {
                    if flags.iter().any(|flag| flag == "waitingOnApproval") {
                        self.waiting = Some(Status::NeedsApproval);
                    } else if flags.iter().any(|flag| flag == "waitingOnUserInput") {
                        self.waiting = Some(Status::NeedsInput);
                    }
                }
            }
            Some("idle") if self.turn_id.is_none() && self.status == Status::Working => {
                self.status = Status::Idle;
            }
            Some("notLoaded") => {
                self.status = Status::Disconnected;
                self.requests.clear();
                self.turn_id = None;
            }
            Some("systemError") => self.status = Status::Error,
            _ => {}
        }
    }

    pub(super) fn observe(&mut self, message: &Value) {
        let params = &message["params"];
        if self.thread_id.is_none() || params["threadId"].as_str() != self.thread_id.as_deref() {
            return;
        }
        let Some(method) = message["method"].as_str() else {
            return;
        };
        let turn = &params["turn"];
        match method {
            "thread/status/changed" => self.read_status(&params["status"]),
            "turn/started" => {
                self.status = Status::Working;
                self.turn_id = turn["id"].as_str().map(str::to_owned);
                self.live.message = None;
            }
            "turn/completed" if self.turn_id.as_deref().is_none_or(|id| turn["id"] == id) => {
                self.turn_id = None;
                self.waiting = None;
                self.requests.clear();
                self.status = match turn["status"].as_str() {
                    Some("completed") => Status::Finished,
                    Some("failed") => Status::Error,
                    _ => Status::Idle,
                };
                if self.status == Status::Error {
                    self.live.message = turn["error"]["message"].as_str().map(str::to_owned);
                }
            }
            "item/commandExecution/requestApproval"
            | "item/fileChange/requestApproval"
            | "item/permissions/requestApproval" => {
                self.record_request(message, Status::NeedsApproval)
            }
            "item/tool/requestUserInput" | "tool/requestUserInput"
                if params["isBlocking"] == false =>
            {
                self.record_request(message, Status::Working);
            }
            "item/tool/requestUserInput"
            | "tool/requestUserInput"
            | "mcpServer/elicitation/request" => {
                self.record_request(message, Status::NeedsInput);
            }
            "serverRequest/resolved" => {
                self.requests.remove(&params["requestId"].to_string());
            }
            "error" if params["willRetry"] == false => {
                self.status = Status::Error;
                self.live.message = params["error"]["message"].as_str().map(str::to_owned);
            }
            "thread/closed" => {
                self.status = Status::Disconnected;
                self.waiting = None;
                self.requests.clear();
                self.turn_id = None;
            }
            _ => {}
        }
    }

    pub(super) fn capture_question(
        &mut self,
        message: &Value,
        has_window: &super::HasWindow,
    ) -> bool {
        let params = &message["params"];
        if !self.matches_checkout
            || params["threadId"].as_str() != self.thread_id.as_deref()
            || self
                .turn_id
                .as_deref()
                .is_some_and(|id| params["turnId"] != id)
            || !matches!(
                message["method"].as_str(),
                Some("item/tool/requestUserInput" | "tool/requestUserInput")
            )
        {
            return false;
        }
        if self
            .questions
            .iter()
            .any(|question| question.id == message["id"])
        {
            return true;
        }
        if !has_window() {
            return false;
        }
        let Some(question) = PendingQuestion::read(message) else {
            return false;
        };
        self.questions.push(question);
        true
    }

    fn record_request(&mut self, message: &Value, status: Status) {
        if !message["id"].is_null() {
            self.requests.insert(message["id"].to_string(), status);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn reports_a_saved_id_only_after_codex_writes_the_rollout() {
        let directory = tempfile::tempdir().unwrap();
        let first = directory.path().join("first.jsonl");
        let mut state = ThreadState::default();
        state.attach(&json!({"id":"first","path":first}), true);
        state.refresh();
        assert_eq!(state.live.thread_id.as_deref(), Some("first"));
        assert_eq!(state.live.saved_thread_id, None);
        assert!(state.live.can_compose);

        std::fs::File::create(&first).unwrap();
        state.refresh();
        assert_eq!(state.live.saved_thread_id, None);

        std::fs::write(&first, b"rollout").unwrap();
        state.refresh();
        assert_eq!(state.live.saved_thread_id.as_deref(), Some("first"));

        let second = directory.path().join("second.jsonl");
        state.attach(&json!({"id":"second","path":second}), true);
        state.refresh();
        assert_eq!(state.live.thread_id.as_deref(), Some("second"));
        assert_eq!(state.live.saved_thread_id, None);
    }

    #[test]
    fn routes_matching_turn_and_waiting_requests() {
        let mut state = ThreadState::default();
        state.attach(&json!({"id":"x","status":{"type":"idle"}}), true);
        state.refresh();
        assert!(state.live.can_compose);
        state.observe(&json!({"method":"turn/started","params":{"threadId":"unrelated","turn":{"id":"other"}}}));
        assert_eq!(state.live.turn_id, None);
        state
            .observe(&json!({"method":"turn/started","params":{"threadId":"x","turn":{"id":"t"}}}));
        state.refresh();
        assert_eq!(state.live.status, Status::Working);
        assert_eq!(state.live.turn_id.as_deref(), Some("t"));
        state.observe(
            &json!({"id":6,"method":"item/tool/requestUserInput","params":{"threadId":"x"}}),
        );
        state.refresh();
        assert_eq!(state.live.status, Status::NeedsInput);
        assert!(!state.live.can_compose);
        state.observe(
            &json!({"method":"serverRequest/resolved","params":{"threadId":"x","requestId":6}}),
        );
        state.observe(&json!({"method":"thread/status/changed","params":{"threadId":"x","status":{"type":"idle"}}}));
        state.observe(&json!({"method":"turn/completed","params":{"threadId":"x","turn":{"id":"t","status":"completed"}}}));
        state.refresh();
        assert_eq!(state.live.status, Status::Finished);
        assert!(state.live.can_compose);
    }

    #[test]
    fn thread_from_another_checkout_is_hidden_until_a_valid_attachment() {
        let mut state = ThreadState::default();
        state.attach(&json!({"id":"original","status":{"type":"idle"}}), true);
        state.refresh();
        assert_eq!(state.live.thread_id.as_deref(), Some("original"));
        state.attach(
            &json!({"id":"other","status":{"type":"active","activeFlags":["waitingOnApproval"]}}),
            false,
        );
        state.observe(
            &json!({"method":"turn/started","params":{"threadId":"other","turn":{"id":"t"}}}),
        );
        state.refresh();
        assert_eq!(state.live.status, Status::Error);
        assert_eq!(state.live.thread_id, None);
        assert_eq!(state.live.turn_id, None);
        assert!(!state.live.can_compose);
        assert!(state
            .live
            .message
            .as_deref()
            .unwrap()
            .contains("different checkout"));
        assert_eq!(state.thread_id.as_deref(), Some("other"));
        assert_eq!(state.turn_id.as_deref(), Some("t"));
        state.observe(&json!({"method":"turn/completed","params":{"threadId":"other","turn":{"id":"t","status":"completed"}}}));
        state.refresh();
        assert_eq!(state.live.status, Status::Error);
        state.attach(&json!({"id":"original","status":{"type":"idle"}}), true);
        state.refresh();
        assert_eq!(state.live.status, Status::Idle);
        assert_eq!(state.live.thread_id.as_deref(), Some("original"));
        assert!(state.live.can_compose);
    }
}
