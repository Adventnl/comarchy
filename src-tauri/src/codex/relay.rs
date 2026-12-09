use super::{
    protocol::{connect, connect_rpc, json_message, rpc, CONNECT_TIMEOUT},
    question::Submission,
    thread_state::ThreadState,
    unattended::guide,
    HasWindow, Observe, Status,
};
use futures_util::{SinkExt, StreamExt};
use serde_json::{json, Value};
use std::{
    collections::HashSet,
    path::PathBuf,
    sync::{
        atomic::{AtomicBool, Ordering},
        Arc, Mutex,
    },
    time::Duration,
};
use tauri::async_runtime::JoinHandle;
use tokio::{net::UnixListener, sync::mpsc, time::timeout};
use tokio_tungstenite::{accept_async, tungstenite::Message};

const INTERRUPT_TIMEOUT: Duration = Duration::from_millis(800);

pub(super) struct Relay {
    pub(super) route: Arc<Route>,
    pub(super) task: JoinHandle<()>,
    pub(super) answers: mpsc::Sender<Submission>,
}

impl Drop for Relay {
    fn drop(&mut self) {
        self.task.abort();
    }
}

pub(super) struct Route {
    pub(super) server_path: PathBuf,
    pub(super) checkout: PathBuf,
    pub(super) instructions: Option<String>,
    pub(super) model: Mutex<ThreadState>,
    pub(super) sending: Mutex<()>,
    pub(super) emit: Observe,
    pub(super) has_window: HasWindow,
    pub(super) unattended: Arc<AtomicBool>,
}

impl Route {
    pub(super) async fn update<T>(&self, apply: impl FnOnce(&mut ThreadState) -> T) -> T {
        let (result, changed) = {
            let mut model = self.model.lock().unwrap();
            let last = model.live.clone();
            let result = apply(&mut model);
            model.refresh();
            (result, (model.live != last).then(|| model.live.clone()))
        };
        if let Some(state) = changed {
            let emit = Arc::clone(&self.emit);
            let _ = tauri::async_runtime::spawn_blocking(move || emit(state)).await;
        }
        result
    }

    async fn attach(&self, result: &Value) {
        let thread = &result["thread"];
        if thread.is_null() || thread["ephemeral"] == true {
            return;
        }
        let matches_checkout = if let Some(cwd) = thread["cwd"].as_str() {
            let cwd = PathBuf::from(cwd);
            let checkout = self.checkout.clone();
            tauri::async_runtime::spawn_blocking(move || {
                cwd.canonicalize().is_ok_and(|cwd| cwd == checkout)
            })
            .await
            .unwrap_or(false)
        } else {
            false
        };
        self.update(|model| {
            model.attach(thread, matches_checkout);
            if model.status == Status::Working && model.turn_id.is_none() {
                model.turn_id = resumed_turn(result).map(str::to_owned);
            }
        })
        .await;
    }
}

pub(super) async fn run_relay(
    listener: UnixListener,
    route: Arc<Route>,
    mut answers: mpsc::Receiver<Submission>,
) -> Result<(), String> {
    let (stream, _) = listener.accept().await.map_err(|error| error.to_string())?;
    let mut terminal = timeout(CONNECT_TIMEOUT, accept_async(stream))
        .await
        .map_err(|_| "Codex TUI handshake timed out.".to_owned())?
        .map_err(|error| error.to_string())?;
    let mut server = connect(&route.server_path).await?;
    let mut attachments = HashSet::new();
    loop {
        tokio::select! {
            Some(submission) = answers.recv() => {
                let response = {
                    let mut model = route.model.lock().unwrap();
                    model.questions.iter_mut().find(|question| question.view.token == submission.token)
                        .ok_or_else(|| "This question has closed.".to_owned())
                        .and_then(|question| {
                            let response = question.response(&submission.answers)?;
                            question.sent = true;
                            Ok(response)
                        })
                };
                match response {
                    Ok(response) => {
                        let sent = timeout(CONNECT_TIMEOUT, server.send(Message::text(response.to_string())))
                            .await
                            .map_err(|_| "Sending the answer to Codex timed out.".to_owned())
                            .and_then(|result| result.map_err(|error| error.to_string()));
                        let _ = submission.reply.send(sent.clone());
                        sent?;
                    }
                    Err(error) => { let _ = submission.reply.send(Err(error)); }
                }
            }
            incoming = terminal.next() => {
                let Some(message) = incoming else { return Ok(()) };
                let message = message.map_err(|error| error.to_string())?;
                if message.is_close() { return Ok(()) }
                let mut message = message;
                if let Some(mut value) = json_message(&message) {
                    if is_attachment(&value) {
                        attachments.insert(value["id"].to_string());
                        if let Some(instructions) = &route.instructions {
                            value["params"]["developerInstructions"] = json!(instructions);
                            value["params"]["approvalsReviewer"] = json!("user");
                            message = tokio_tungstenite::tungstenite::Message::text(value.to_string());
                        }
                    } else if value["method"] == "turn/start"
                        && route.unattended.load(Ordering::Acquire)
                        && guide(&mut value["params"]["input"])
                    {
                        message = tokio_tungstenite::tungstenite::Message::text(value.to_string());
                    }
                }
                if message.is_text() || message.is_binary() {
                    server.send(message).await.map_err(|error| error.to_string())?;
                }
            }
            incoming = server.next() => {
                let Some(message) = incoming else { return Err("Codex App Server disconnected.".into()) };
                let message = message.map_err(|error| error.to_string())?;
                if message.is_close() { return Err("Codex App Server disconnected.".into()) }
                if let Some(value) = json_message(&message) {
                    if value["method"].is_null() && attachments.remove(&value["id"].to_string()) {
                        route.attach(&value["result"]).await;
                    } else {
                        let captured = route.update(|model| {
                            model.observe(&value);
                            model.capture_question(&value, &route.has_window)
                        }).await;
                        if captured {
                            continue;
                        }
                    }
                }
                if message.is_text() || message.is_binary() {
                    terminal.send(message).await.map_err(|error| error.to_string())?;
                }
            }
        }
    }
}

fn is_attachment(value: &Value) -> bool {
    matches!(
        value["method"].as_str(),
        Some("thread/start" | "thread/resume" | "thread/fork")
    ) && !value["id"].is_null()
        && value["params"]["ephemeral"] != true
}

pub(super) async fn interrupt(route: &Route) {
    let target = {
        let model = route.model.lock().unwrap();
        model.thread_id.clone().zip(model.turn_id.clone())
    };
    if let Some((thread_id, turn_id)) = target {
        let _ = timeout(INTERRUPT_TIMEOUT, async {
            let mut connection = connect_rpc(&route.server_path).await?;
            rpc(
                &mut connection,
                "turn/interrupt",
                json!({
                    "threadId": thread_id, "turnId": turn_id
                }),
            )
            .await
        })
        .await;
    }
}

fn resumed_turn(result: &Value) -> Option<&str> {
    [
        &result["thread"]["turns"],
        &result["initialTurnsPage"]["data"],
    ]
    .into_iter()
    .filter_map(Value::as_array)
    .flatten()
    .find(|turn| turn["status"] == "inProgress")?["id"]
        .as_str()
}

#[cfg(test)]
mod tests;
