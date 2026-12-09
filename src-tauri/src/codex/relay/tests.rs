use super::*;
use std::sync::mpsc;
use tokio_tungstenite::tungstenite::Message;

#[test]
fn relay_attaches_and_routes_messages_over_real_local_sockets() {
    tauri::async_runtime::block_on(async {
        for instructions in [None, Some("Organize repositories.")] {
            timeout(Duration::from_secs(5), exercise_relay(instructions))
                .await
                .expect("relay test timed out");
        }
    });
}

async fn exercise_relay(instructions: Option<&str>) {
    let directory = tempfile::tempdir_in("/tmp").unwrap();
    let checkout = directory.path().canonicalize().unwrap();
    let server_path = directory.path().join("server");
    let terminal_path = directory.path().join("terminal");
    let server_listener = UnixListener::bind(&server_path).unwrap();
    let terminal_listener = UnixListener::bind(&terminal_path).unwrap();
    let (events, observed) = mpsc::channel();
    let has_window = Arc::new(AtomicBool::new(true));
    let route = Arc::new(Route {
        server_path,
        checkout: checkout.clone(),
        instructions: instructions.map(str::to_owned),
        model: Mutex::new(ThreadState::default()),
        sending: Mutex::new(()),
        emit: Arc::new(move |state| events.send(state).unwrap()),
        has_window: {
            let has_window = Arc::clone(&has_window);
            Arc::new(move || has_window.load(Ordering::Acquire))
        },
        unattended: Arc::new(AtomicBool::new(false)),
    });
    let unattended = Arc::clone(&route.unattended);
    let (answers, submissions) = tokio::sync::mpsc::channel(1);
    let relay = tauri::async_runtime::spawn(run_relay(terminal_listener, route, submissions));
    let mut terminal = connect(&terminal_path).await.unwrap();
    let (stream, _) = server_listener.accept().await.unwrap();
    let mut server = accept_async(stream).await.unwrap();

    let mut request = json!({"id": 1, "method": "thread/start", "params": {"cwd": checkout}});
    terminal
        .send(Message::text(request.to_string()))
        .await
        .unwrap();
    if let Some(instructions) = instructions {
        request["params"]["developerInstructions"] = json!(instructions);
        request["params"]["approvalsReviewer"] = json!("user");
    }
    assert_eq!(
        json_message(&server.next().await.unwrap().unwrap()),
        Some(request)
    );

    let attached = json!({
        "id": 1,
        "result": {"thread": {"id": "thread", "cwd": checkout, "status": {"type": "idle"}}}
    });
    server
        .send(Message::text(attached.to_string()))
        .await
        .unwrap();
    assert_eq!(
        json_message(&terminal.next().await.unwrap().unwrap()),
        Some(attached)
    );
    let live = observed.try_recv().unwrap();
    assert_eq!(live.thread_id.as_deref(), Some("thread"));
    assert_eq!(live.status, Status::Idle);
    assert!(live.can_compose);

    let unrelated = json!({
        "method": "turn/started",
        "params": {"threadId": "other", "turn": {"id": "unrelated"}}
    });
    server
        .send(Message::text(unrelated.to_string()))
        .await
        .unwrap();
    assert_eq!(
        json_message(&terminal.next().await.unwrap().unwrap()),
        Some(unrelated)
    );
    assert!(matches!(
        observed.try_recv(),
        Err(mpsc::TryRecvError::Empty)
    ));

    let prompt = json!({
        "id": 2, "method": "turn/start", "params": {
            "threadId": "thread", "input": [{"type": "text", "text": "Do the work", "text_elements": []}]
        }
    });
    for enabled in [false, true, false] {
        unattended.store(enabled, Ordering::Release);
        terminal
            .send(Message::text(prompt.to_string()))
            .await
            .unwrap();
        let forwarded = json_message(&server.next().await.unwrap().unwrap()).unwrap();
        if enabled {
            let input = forwarded["params"]["input"].as_array().unwrap();
            assert_eq!(input.len(), 2);
            assert_eq!(input[0], prompt["params"]["input"][0]);
            assert!(input[1]["text"].as_str().unwrap().contains("unattended"));
        } else {
            assert_eq!(forwarded, prompt);
        }
    }

    let started = json!({
        "method": "turn/started", "params": {"threadId": "thread", "turn": {"id": "turn"}}
    });
    server
        .send(Message::text(started.to_string()))
        .await
        .unwrap();
    assert_eq!(
        json_message(&terminal.next().await.unwrap().unwrap()),
        Some(started)
    );
    assert_eq!(observed.try_recv().unwrap().status, Status::Working);

    let question = json!({
        "id": "server-1", "method": "item/tool/requestUserInput",
        "params": {"threadId": "thread", "turnId": "turn", "isBlocking": false, "autoResolutionMs": 60000, "questions": [
            {"id": "choice", "question": "Pick one?", "options": [{"label": "First", "description": "One"}]},
            {"id": "written", "question": "What should it say?", "options": null}
        ]}
    });
    server
        .send(Message::text(question.to_string()))
        .await
        .unwrap();
    let status = json!({
        "method": "thread/status/changed",
        "params": {"threadId": "thread", "status": {"type": "active", "activeFlags": []}}
    });
    server
        .send(Message::text(status.to_string()))
        .await
        .unwrap();
    // The TUI stays usable without opening its own input prompt.
    assert_eq!(
        json_message(&terminal.next().await.unwrap().unwrap()),
        Some(status)
    );
    let live = observed.try_recv().unwrap();
    assert_eq!(live.status, Status::Working);
    let token = live.question_requests[0].token.clone();
    let submit = |token: String, choice: &str| {
        let (reply, result) = tokio::sync::oneshot::channel();
        answers
            .try_send(Submission {
                token,
                answers: [
                    ("choice".into(), choice.into()),
                    ("written".into(), "A custom answer ✓".into()),
                ]
                .into(),
                reply,
            })
            .unwrap();
        result
    };
    assert!(submit("wrong token".into(), "First")
        .await
        .unwrap()
        .is_err());
    assert!(submit(token.clone(), "Unknown").await.unwrap().is_err());
    submit(token.clone(), "First").await.unwrap().unwrap();
    assert_eq!(
        json_message(&server.next().await.unwrap().unwrap()),
        Some(json!({"id": "server-1", "result": {"answers": {
            "choice": {"answers": ["First"]}, "written": {"answers": ["A custom answer ✓"]}
        }}}))
    );
    assert!(submit(token.clone(), "First").await.unwrap().is_err());
    let resolved = json!({"method": "serverRequest/resolved", "params": {
        "threadId": "thread", "requestId": "server-1"
    }});
    server
        .send(Message::text(resolved.to_string()))
        .await
        .unwrap();
    assert_eq!(
        json_message(&terminal.next().await.unwrap().unwrap()),
        Some(resolved)
    );
    assert!(observed.try_recv().unwrap().question_requests.is_empty());
    assert!(submit(token, "First").await.unwrap().is_err());

    has_window.store(false, Ordering::Release);
    server
        .send(Message::text(question.to_string()))
        .await
        .unwrap();
    assert_eq!(
        json_message(&terminal.next().await.unwrap().unwrap()),
        Some(question)
    );
    assert!(matches!(
        observed.try_recv(),
        Err(mpsc::TryRecvError::Empty)
    ));

    drop(server);
    assert!(relay.await.unwrap().is_err());
}
