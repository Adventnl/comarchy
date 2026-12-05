use serde::{Deserialize, Serialize};
use std::{path::Path, sync::Arc};

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum Status {
    #[default]
    Idle,
    Unknown,
    Working,
    NeedsApproval,
    NeedsInput,
    Finished,
    Error,
    Disconnected,
}

#[derive(Clone, Debug, Default, Eq, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct LiveState {
    pub status: Status,
    pub thread_id: Option<String>,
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

type Observe = Arc<dyn Fn(LiveState) + Send + Sync>;

#[cfg(unix)]
mod implementation {
    use super::*;
    use futures_util::{future::join_all, SinkExt, StreamExt};
    use serde_json::{json, Value};
    use std::{
        collections::HashMap,
        env, io,
        os::unix::process::CommandExt,
        path::PathBuf,
        process::{self, Child, Command, ExitStatus, Stdio},
        sync::{mpsc, Mutex},
        thread,
        time::{Duration, Instant},
    };
    use tauri::async_runtime::JoinHandle;
    use tempfile::TempDir;
    use tokio::{
        net::{UnixListener, UnixStream},
        time::timeout,
    };
    use tokio_tungstenite::{accept_async, client_async, tungstenite::Message, WebSocketStream};

    type Socket = WebSocketStream<UnixStream>;
    const CONNECT_TIMEOUT: Duration = Duration::from_secs(5);
    const RPC_TIMEOUT: Duration = Duration::from_secs(15);
    const INTERRUPT_TIMEOUT: Duration = Duration::from_millis(800);
    const SUPERVISOR_MODE: &str = "--comarchy-internal-supervise-codex";
    const SERVER_STOP_GRACE: Duration = Duration::from_millis(400);

    enum SupervisorEvent {
        ParentClosed,
        ServerExited(io::Result<()>),
    }

    pub fn run_supervisor_if_requested() {
        let mut args = env::args_os().skip(1);
        if args.next().as_deref() != Some(SUPERVISOR_MODE.as_ref()) {
            return;
        }
        let (Some(executable), Some(socket), None) = (args.next(), args.next(), args.next()) else {
            process::exit(2);
        };
        let status = supervise_server(Path::new(&executable), Path::new(&socket));
        process::exit(status.ok().and_then(|status| status.code()).unwrap_or(1));
    }

    fn supervise_server(executable: &Path, socket: &Path) -> io::Result<ExitStatus> {
        let (events, notices) = mpsc::channel();
        let parent_events = events.clone();
        thread::Builder::new().spawn(move || {
            let _ = io::copy(&mut io::stdin().lock(), &mut io::sink());
            let _ = parent_events.send(SupervisorEvent::ParentClosed);
        })?;
        let mut child = Command::new(executable)
            .args(["app-server", "--listen"])
            .arg(format!("unix://{}", socket.display()))
            .stdin(Stdio::null())
            .process_group(0)
            .spawn()?;
        let pid = child.id() as libc::pid_t;
        let watcher = thread::Builder::new().spawn(move || {
            let _ = events.send(SupervisorEvent::ServerExited(wait_for_server_exit(pid)));
        });
        let result = watcher.and_then(|_| match notices.recv() {
            Ok(SupervisorEvent::ParentClosed) => {
                // The unreaped server remains the process-group leader until cleanup completes.
                unsafe { libc::kill(-pid, libc::SIGTERM) };
                let _ = notices.recv_timeout(SERVER_STOP_GRACE);
                Ok(())
            }
            Ok(SupervisorEvent::ServerExited(result)) => result,
            Err(_) => Err(io::Error::other("Codex App Server supervisor stopped")),
        });
        unsafe { libc::kill(-pid, libc::SIGKILL) };
        let status = child.wait();
        result.and(status)
    }

    fn wait_for_server_exit(pid: libc::pid_t) -> io::Result<()> {
        loop {
            let mut info = std::mem::MaybeUninit::<libc::siginfo_t>::uninit();
            // WNOWAIT leaves the child waitable so no other process can reuse its group ID.
            let result = unsafe {
                libc::waitid(
                    libc::P_PID,
                    pid as libc::id_t,
                    info.as_mut_ptr(),
                    libc::WEXITED | libc::WNOWAIT,
                )
            };
            if result == 0 {
                return Ok(());
            }
            let error = io::Error::last_os_error();
            if error.kind() != io::ErrorKind::Interrupted {
                return Err(error);
            }
        }
    }

    #[derive(Default)]
    pub struct CodexManager {
        process: Mutex<Option<Server>>,
        routes: Mutex<HashMap<String, Relay>>,
    }

    struct Server {
        executable: PathBuf,
        path: PathBuf,
        directory: TempDir,
        child: Child,
    }

    struct Relay {
        route: Arc<Route>,
        task: JoinHandle<()>,
    }

    impl Drop for Relay {
        fn drop(&mut self) {
            self.task.abort();
        }
    }

    struct Route {
        server_path: PathBuf,
        checkout: PathBuf,
        model: Mutex<ThreadState>,
        sending: Mutex<()>,
        emit: Observe,
    }

    #[derive(Default)]
    struct ThreadState {
        live: LiveState,
        thread_id: Option<String>,
        turn_id: Option<String>,
        status: Status,
        waiting: Option<Status>,
        requests: HashMap<String, Status>,
        matches_checkout: bool,
    }

    impl CodexManager {
        pub fn open(
            &self,
            executable: &Path,
            id: &str,
            cwd: &Path,
            emit: Observe,
        ) -> Result<String, String> {
            let checkout = cwd.canonicalize().map_err(|error| error.to_string())?;
            let (server_path, directory) = self.with_server(executable, |server| {
                let directory = tempfile::tempdir_in(server.directory.path())
                    .map_err(|error| error.to_string())?;
                Ok((server.path.clone(), directory))
            })?;
            let path = directory.path().join("t");
            let route = Arc::new(Route {
                server_path,
                checkout,
                model: Mutex::new(ThreadState::default()),
                sending: Mutex::new(()),
                emit,
            });
            let listener = tauri::async_runtime::block_on(async {
                UnixListener::bind(&path).map_err(|error| error.to_string())
            })?;
            let handle = Arc::clone(&route);
            let task = tauri::async_runtime::spawn(async move {
                let _directory = directory;
                if let Err(error) = run_relay(listener, Arc::clone(&handle)).await {
                    handle.update(|model| {
                        model.status = Status::Disconnected;
                        model.waiting = None;
                        model.requests.clear();
                        model.live.message = Some(error);
                    });
                }
            });
            self.routes
                .lock()
                .unwrap()
                .insert(id.to_owned(), Relay { route, task });
            Ok(format!("unix://{}", path.display()))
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
            process.take();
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
                let input = json!([{ "type": "text", "text": text, "text_elements": [] }]);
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
                let recent = rpc(&mut connection, "thread/turns/list", json!({
                    "threadId": thread_id, "limit": 1, "sortDirection": "desc", "itemsView": "full"
                })).await;
                if let Some(preview) = recent.ok().as_ref().and_then(recent_preview) {
                    thread.preview = preview;
                }
                Ok(thread)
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
            if let Some(server) = process.as_mut() {
                if matches!(server.child.try_wait(), Ok(None)) {
                    if server.executable == executable {
                        return run(server);
                    }
                    if !self.routes.lock().unwrap().is_empty() {
                        return Err(
                            "Close live Codex terminals before switching the executable.".into(),
                        );
                    }
                }
            }
            process.take();
            let server = Server::start(executable)?;
            let result = run(&server);
            *process = Some(server);
            result
        }
    }

    impl Server {
        fn start(executable: &Path) -> Result<Self, String> {
            // macOS sockaddr_un paths are limited to 103 bytes.
            let directory = tempfile::Builder::new()
                .prefix("comarchy-")
                .tempdir_in("/tmp")
                .map_err(|error| error.to_string())?;
            let path = directory.path().join("s");
            let current_executable = env::current_exe().map_err(|error| error.to_string())?;
            let child = Command::new(current_executable)
                .arg(SUPERVISOR_MODE)
                .arg(executable)
                .arg(&path)
                .env("PATH", crate::pty::gui_path())
                .stdin(Stdio::piped())
                .stdout(Stdio::null())
                .stderr(Stdio::null())
                .process_group(0)
                .spawn()
                .map_err(|error| format!("Could not start Codex App Server: {error}"))?;
            let mut server = Self {
                executable: executable.to_owned(),
                path,
                directory,
                child,
            };
            let deadline = Instant::now() + CONNECT_TIMEOUT;
            while !server.path.exists() {
                if let Some(status) = server.child.try_wait().map_err(|error| error.to_string())? {
                    return Err(format!("Codex App Server exited ({status})."));
                }
                if Instant::now() >= deadline {
                    return Err("Codex App Server did not open its Unix socket.".into());
                }
                thread::sleep(Duration::from_millis(25));
            }
            tauri::async_runtime::block_on(async {
                let mut connection = connect_rpc(&server.path).await?;
                let probe = rpc(&mut connection, "thread/list", json!({ "limit": 1 })).await?;
                if !probe["data"].is_array() {
                    return Err("Codex App Server returned an unsupported thread list.".to_owned());
                }
                Ok(())
            })?;
            Ok(server)
        }
    }

    impl Drop for Server {
        fn drop(&mut self) {
            drop(self.child.stdin.take());
            let _ = self.child.wait();
        }
    }

    impl Route {
        fn update(&self, apply: impl FnOnce(&mut ThreadState)) {
            let mut model = self.model.lock().unwrap();
            let last = model.live.clone();
            apply(&mut model);
            model.refresh();
            let current = model.live.clone();
            drop(model);
            if current != last {
                (self.emit)(current);
            }
        }
    }

    impl ThreadState {
        fn attach(&mut self, thread: &Value, matches_checkout: bool) {
            let Some(id) = thread["id"].as_str() else {
                return;
            };
            if self.thread_id.as_deref() == Some(id) && self.matches_checkout == matches_checkout {
                return;
            }
            *self = Self::default();
            self.matches_checkout = matches_checkout;
            self.thread_id = Some(id.to_owned());
            self.read_status(&thread["status"]);
        }

        fn refresh(&mut self) {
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
            self.live.thread_id.clone_from(&self.thread_id);
            self.live.turn_id.clone_from(&self.turn_id);
            self.live.status = if self
                .requests
                .values()
                .any(|status| *status == Status::NeedsApproval)
            {
                Status::NeedsApproval
            } else if !self.requests.is_empty() {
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

        fn observe(&mut self, message: &Value) {
            let params = &message["params"];
            if self.thread_id.is_none() || params["threadId"].as_str() != self.thread_id.as_deref()
            {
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

        fn record_request(&mut self, message: &Value, status: Status) {
            if !message["id"].is_null() {
                self.requests.insert(message["id"].to_string(), status);
            }
        }
    }

    async fn run_relay(listener: UnixListener, route: Arc<Route>) -> Result<(), String> {
        let (stream, _) = listener.accept().await.map_err(|error| error.to_string())?;
        let mut terminal = timeout(CONNECT_TIMEOUT, accept_async(stream))
            .await
            .map_err(|_| "Codex TUI handshake timed out.".to_owned())?
            .map_err(|error| error.to_string())?;
        let mut server = connect(&route.server_path).await?;
        let mut attachments = HashMap::new();
        loop {
            tokio::select! {
                incoming = terminal.next() => {
                    let Some(message) = incoming else { return Ok(()) };
                    let message = message.map_err(|error| error.to_string())?;
                    if message.is_close() { return Ok(()) }
                    if let Some(value) = json_message(&message).filter(is_attachment) {
                        attachments.insert(value["id"].to_string(), ());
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
                        if value["method"].is_null() && attachments.remove(&value["id"].to_string()).is_some() {
                            let thread = &value["result"]["thread"];
                            if !thread.is_null() && thread["ephemeral"] != true {
                                let matches_checkout = thread["cwd"].as_str()
                                    .and_then(|cwd| Path::new(cwd).canonicalize().ok())
                                    .is_some_and(|cwd| cwd == route.checkout);
                                route.update(|model| {
                                    model.attach(thread, matches_checkout);
                                    if model.status == Status::Working && model.turn_id.is_none() {
                                        model.turn_id = resumed_turn(&value["result"]).map(str::to_owned);
                                    }
                                });
                            }
                        } else {
                            route.update(|model| model.observe(&value));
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

    fn json_message(message: &Message) -> Option<Value> {
        if let Message::Text(text) = message {
            serde_json::from_str(text.as_str()).ok()
        } else {
            None
        }
    }

    async fn connect(path: &Path) -> Result<Socket, String> {
        timeout(CONNECT_TIMEOUT, async {
            let stream = UnixStream::connect(path)
                .await
                .map_err(|error| error.to_string())?;
            let (ws, _) = client_async("ws://localhost/", stream)
                .await
                .map_err(|error| error.to_string())?;
            Ok(ws)
        })
        .await
        .map_err(|_| "Connection to Codex App Server timed out.".to_owned())?
    }

    async fn connect_rpc(path: &Path) -> Result<Socket, String> {
        let mut connection = connect(path).await?;
        rpc(
            &mut connection,
            "initialize",
            json!({
                "clientInfo": { "name": "comarchy", "version": env!("CARGO_PKG_VERSION") },
                "capabilities": { "experimentalApi": true }
            }),
        )
        .await?;
        connection
            .send(Message::text(r#"{"method":"initialized"}"#))
            .await
            .map_err(|error| error.to_string())?;
        Ok(connection)
    }

    async fn interrupt(route: &Route) {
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

    async fn rpc(connection: &mut Socket, method: &str, params: Value) -> Result<Value, String> {
        timeout(RPC_TIMEOUT, async {
            let id = format!("comarchy-{method}");
            let request = json!({ "id": id, "method": method, "params": params });
            connection
                .send(Message::text(request.to_string()))
                .await
                .map_err(|error| error.to_string())?;
            loop {
                let received = connection
                    .next()
                    .await
                    .ok_or_else(|| "Codex App Server disconnected.".to_owned())?
                    .map_err(|error| error.to_string())?;
                let Some(value) = json_message(&received) else {
                    continue;
                };
                if value["id"] != id || !value["method"].is_null() {
                    continue;
                }
                if let Some(result) = value.get("result") {
                    return Ok(result.clone());
                }
                return Err(value["error"]["message"]
                    .as_str()
                    .unwrap_or("Codex request failed.")
                    .to_owned());
            }
        })
        .await
        .map_err(|_| {
            format!("Codex did not answer {method}. Check the terminal before retrying.")
        })?
    }

    fn recent_preview(result: &Value) -> Option<String> {
        let turn = result["data"].as_array()?.first()?;
        let text = turn["items"].as_array()?.iter().rev().find_map(|item| {
            match item["type"].as_str()? {
                "agentMessage" => item["text"].as_str(),
                "userMessage" => item["content"]
                    .as_array()?
                    .iter()
                    .find_map(|part| part["text"].as_str()),
                _ => None,
            }
        })?;
        Some(text.chars().take(240).collect())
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
    mod tests {
        use super::*;

        #[test]
        fn routes_matching_turn_and_waiting_requests() {
            let mut state = ThreadState::default();
            state.attach(&json!({"id":"x","status":{"type":"idle"}}), true);
            state.refresh();
            assert!(state.live.can_compose);
            state.observe(&json!({"method":"turn/started","params":{"threadId":"unrelated","turn":{"id":"other"}}}));
            assert_eq!(state.live.turn_id, None);
            state.observe(
                &json!({"method":"turn/started","params":{"threadId":"x","turn":{"id":"t"}}}),
            );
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
}

#[cfg(unix)]
pub use implementation::{run_supervisor_if_requested, CodexManager};

#[cfg(not(unix))]
pub fn run_supervisor_if_requested() {}

#[cfg(not(unix))]
#[derive(Default)]
pub struct CodexManager;

#[cfg(not(unix))]
impl CodexManager {
    pub fn open(&self, _: &Path, _: &str, _: &Path, _: Observe) -> Result<String, String> {
        Err("Structured Codex control is unavailable on this platform.".into())
    }

    pub fn close(&self, _: &str) {}

    pub fn shutdown(&self) {}

    pub fn send(&self, _: &str, _: &str, _: &str) -> Result<(), String> {
        Err("Use the terminal to send an instruction.".into())
    }

    pub fn history(
        &self,
        _: &Path,
        _: &[String],
        _: Option<&str>,
        _: Option<&str>,
    ) -> Result<HistoryPage, String> {
        Err("Use Codex resume in the terminal to access history.".into())
    }

    pub fn inspect(&self, _: &Path, _: &str) -> Result<HistoryThread, String> {
        Err("Codex history is unavailable on this platform.".into())
    }
}
