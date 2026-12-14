use super::{
    has_saved_rollout,
    protocol::{connect_rpc, rpc},
    question::Submission,
    relay::{interrupt, run_relay, Relay, Route},
    rollout_path,
    server::Server,
    thread_state::ThreadState,
    unattended::guide,
    HasWindow, HistoryPage, HistoryThread, Observe, Status,
};
use crate::platform::launch_env::codex_version;
use futures_util::future::join_all;
use serde_json::{json, Value};
use std::{
    collections::{BTreeMap, HashMap},
    ffi::OsString,
    path::{Path, PathBuf},
    sync::{
        atomic::{AtomicBool, Ordering},
        Arc, Mutex,
    },
};
use tokio::{
    net::UnixListener,
    sync::{mpsc, oneshot},
};

#[derive(Default)]
pub struct CodexManager {
    process: Mutex<Vec<(String, Server)>>,
    routes: Mutex<HashMap<String, Relay>>,
    unattended: Arc<AtomicBool>,
}

async fn trust_checkout(server: &Path, checkout: &Path) -> Result<(), String> {
    let mut connection = connect_rpc(server).await?;
    let config = rpc(&mut connection, "config/read", json!({ "cwd": checkout })).await?;
    if config["config"]["projects"][checkout.to_string_lossy().as_ref()]["trust_level"] == "trusted"
    {
        return Ok(());
    }
    rpc(
        &mut connection,
        "config/batchWrite",
        json!({
            "edits": [{
                "keyPath": format!("projects.{}.trust_level", json!(checkout)),
                "value": "trusted",
                "mergeStrategy": "replace"
            }],
            "reloadUserConfig": true
        }),
    )
    .await?;
    Ok(())
}

impl CodexManager {
    pub fn open(
        &self,
        executable: &Path,
        id: &str,
        cwd: &Path,
        instructions: Option<String>,
        emit: Observe,
        has_window: HasWindow,
    ) -> Result<String, String> {
        let checkout = cwd.canonicalize().map_err(|error| error.to_string())?;
        self.with_server(executable, |server| {
            tauri::async_runtime::block_on(trust_checkout(&server.path, &checkout))?;
            let directory =
                tempfile::tempdir_in(server.directory.path()).map_err(|error| error.to_string())?;

            let path = directory.path().join("t");
            let route = Arc::new(Route {
                server_path: server.path.clone(),
                checkout,
                instructions,
                model: Mutex::new(ThreadState::default()),
                sending: Mutex::new(()),
                emit,
                has_window,
                unattended: Arc::clone(&self.unattended),
            });
            let listener = tauri::async_runtime::block_on(async {
                UnixListener::bind(&path).map_err(|error| error.to_string())
            })?;
            let handle = Arc::clone(&route);
            let (answers, submissions) = mpsc::channel(8);
            let task = tauri::async_runtime::spawn(async move {
                let _directory = directory;
                if let Err(error) = run_relay(listener, Arc::clone(&handle), submissions).await {
                    handle
                        .update(|model| {
                            model.status = Status::Disconnected;
                            model.waiting = None;
                            model.requests.clear();
                            model.live.message = Some(error);
                        })
                        .await;
                }
            });
            self.routes.lock().unwrap().insert(
                id.to_owned(),
                Relay {
                    route,
                    task,
                    answers,
                },
            );
            Ok(format!("unix://{}", path.display()))
        })
    }

    pub fn trust_standalone_checkout(
        &self,
        executable: &Path,
        cwd: &Path,
        environment: &HashMap<OsString, OsString>,
    ) -> Result<(), String> {
        if environment.is_empty() {
            return self.with_server(executable, |server| {
                tauri::async_runtime::block_on(trust_checkout(&server.path, cwd))
            });
        }
        let server = Server::start(executable, Some(cwd), environment)?;
        tauri::async_runtime::block_on(trust_checkout(&server.path, cwd))
    }

    pub fn set_unattended(&self, enabled: bool) {
        self.unattended.store(enabled, Ordering::Release);
    }

    #[cfg(target_os = "macos")]
    pub fn steer_active_unattended(&self) {
        let routes = self
            .routes
            .lock()
            .unwrap()
            .values()
            .map(|relay| Arc::clone(&relay.route))
            .collect::<Vec<_>>();
        tauri::async_runtime::block_on(super::unattended::steer_active(routes));
    }

    pub fn close(&self, id: &str) {
        let (relay, shared_thread) = {
            let mut routes = self.routes.lock().unwrap();
            let Some(relay) = routes.remove(id) else {
                return;
            };
            let thread_id = relay.route.model.lock().unwrap().thread_id.clone();
            let shared_thread = routes.values().any(|other| {
                if other.route.server_path != relay.route.server_path {
                    return false;
                }
                let other = &other.route.model.lock().unwrap();
                other.status != Status::Disconnected && other.thread_id == thread_id
            });
            (relay, shared_thread)
        };
        if !shared_thread {
            tauri::async_runtime::block_on(interrupt(&relay.route));
        }
    }

    pub fn shutdown(&self) {
        let mut process = self.process.lock().unwrap();
        let routes = std::mem::take(&mut *self.routes.lock().unwrap());
        tauri::async_runtime::block_on(join_all(
            routes.values().map(|relay| interrupt(&relay.route)),
        ));
        drop(routes);
        process.clear();
    }

    pub fn send(&self, id: &str, text: &str, expected_thread_id: &str) -> Result<(), String> {
        if text.trim().is_empty() {
            return Err("Enter an instruction.".into());
        }
        let route = self.route(id)?;
        let _sending = route
            .sending
            .try_lock()
            .map_err(|_| "An instruction is already being sent to this terminal.".to_owned())?;
        tauri::async_runtime::block_on(async {
            let mut connection = connect_rpc(&route.server_path).await?;
            let live = route.model.lock().unwrap().live.clone();
            if live.thread_id.as_deref() != Some(expected_thread_id) {
                return Err("The terminal switched conversations. Reopen the composer.".into());
            }
            if !live.can_compose {
                return Err("Use the terminal to continue this conversation.".into());
            }
            let mut input = json!([{ "type": "text", "text": text, "text_elements": [] }]);
            if live.turn_id.is_none() && self.unattended.load(Ordering::Acquire) {
                guide(&mut input);
            }
            let (method, params) = match live.turn_id {
                Some(turn_id) => (
                    "turn/steer",
                    json!({
                        "threadId": expected_thread_id, "expectedTurnId": turn_id, "input": input
                    }),
                ),
                None => (
                    "turn/start",
                    json!({ "threadId": expected_thread_id, "input": input }),
                ),
            };
            rpc(&mut connection, method, params).await.map(|_| ())
        })
    }

    pub fn answer(
        &self,
        id: &str,
        token: String,
        answers: BTreeMap<String, String>,
    ) -> Result<(), String> {
        let sender = self
            .routes
            .lock()
            .unwrap()
            .get(id)
            .map(|relay| relay.answers.clone())
            .ok_or("This Codex session has closed.")?;
        let (reply, result) = oneshot::channel();
        sender
            .try_send(Submission {
                token,
                answers,
                reply,
            })
            .map_err(|error| match error {
                mpsc::error::TrySendError::Full(_) => {
                    "Codex is busy. Try sending your answer again."
                }
                mpsc::error::TrySendError::Closed(_) => "This Codex session has closed.",
            })?;
        tauri::async_runtime::block_on(result)
            .map_err(|_| "This Codex session has closed.".to_owned())?
    }

    pub fn history(
        &self,
        executable: &Path,
        cwds: &[String],
        search: Option<&str>,
        cursor: Option<&str>,
    ) -> Result<HistoryPage, String> {
        if cwds.is_empty() {
            return Ok(HistoryPage {
                data: Vec::new(),
                next_cursor: None,
            });
        }
        let path = self.with_server(executable, |server| Ok(server.path.clone()))?;
        tauri::async_runtime::block_on(async {
            let mut connection = connect_rpc(&path).await?;
            let result = rpc(
                &mut connection,
                "thread/list",
                json!({
                    "cwd": cwds, "searchTerm": search, "cursor": cursor,
                    "sortKey": "updated_at", "limit": 40, "currentAccountOnly": true
                }),
            )
            .await?;
            serde_json::from_value(result).map_err(|error| error.to_string())
        })
    }

    pub fn inspect(&self, executable: &Path, thread_id: &str) -> Result<HistoryThread, String> {
        let path = self.with_server(executable, |server| Ok(server.path.clone()))?;
        tauri::async_runtime::block_on(async {
            let mut connection = connect_rpc(&path).await?;
            let result = rpc(
                &mut connection,
                "thread/read",
                json!({ "threadId": thread_id }),
            )
            .await?;
            let mut thread: HistoryThread = serde_json::from_value(result["thread"].clone())
                .map_err(|error| error.to_string())?;
            let recent = rpc(
                &mut connection,
                "thread/turns/list",
                json!({
                    "threadId": thread_id, "limit": 1, "sortDirection": "desc", "itemsView": "full"
                }),
            )
            .await;
            if let Some(preview) = recent.ok().as_ref().and_then(recent_preview) {
                thread.preview = preview;
            }
            Ok(thread)
        })
    }

    pub fn saved_rollout(&self, executable: &Path, thread_id: &str) -> Option<PathBuf> {
        let path = self
            .with_server(executable, |server| Ok(server.path.clone()))
            .ok()?;
        tauri::async_runtime::block_on(async {
            let mut connection = connect_rpc(&path).await.ok()?;
            let result = rpc(
                &mut connection,
                "thread/read",
                json!({ "threadId": thread_id }),
            )
            .await
            .ok()?;
            let thread = &result["thread"];
            let rollout = rollout_path(thread)?;
            (thread["id"] == thread_id && thread["ephemeral"] != true && has_saved_rollout(rollout))
                .then(|| rollout.to_owned())
        })
    }

    fn route(&self, id: &str) -> Result<Arc<Route>, String> {
        self.routes
            .lock()
            .unwrap()
            .get(id)
            .map(|relay| Arc::clone(&relay.route))
            .ok_or_else(|| "Structured Codex control is unavailable for this terminal.".into())
    }

    fn with_server<T>(
        &self,
        executable: &Path,
        run: impl FnOnce(&Server) -> Result<T, String>,
    ) -> Result<T, String> {
        let mut process = self.process.lock().unwrap();
        let version = codex_version(executable)?;
        {
            let routes = self.routes.lock().unwrap();
            process.retain_mut(|(running_version, server)| {
                matches!(server.child.try_wait(), Ok(None))
                    && ((server.executable == executable && running_version == &version)
                        || routes
                            .values()
                            .any(|relay| relay.route.server_path == server.path))
            });
        }
        if let Some((_, server)) = process.iter().find(|(running_version, server)| {
            server.executable == executable && running_version == &version
        }) {
            return run(server);
        }
        let server = Server::start(executable, None, &HashMap::new())?;
        let result = run(&server);
        process.push((version, server));
        result
    }
}

fn recent_preview(result: &Value) -> Option<String> {
    let turn = result["data"].as_array()?.first()?;
    let text =
        turn["items"]
            .as_array()?
            .iter()
            .rev()
            .find_map(|item| match item["type"].as_str()? {
                "agentMessage" => item["text"].as_str(),
                "userMessage" => item["content"]
                    .as_array()?
                    .iter()
                    .find_map(|part| part["text"].as_str()),
                _ => None,
            })?;
    Some(text.chars().take(240).collect())
}
