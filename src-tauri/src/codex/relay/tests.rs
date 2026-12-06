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
    let route = Arc::new(Route {
        server_path,
        checkout: checkout.clone(),
        instructions: instructions.map(str::to_owned),
        model: Mutex::new(ThreadState::default()),
        sending: Mutex::new(()),
        emit: Arc::new(move |state| events.send(state).unwrap()),
        unattended: Arc::new(AtomicBool::new(false)),
    });
    let unattended = Arc::clone(&route.unattended);
    let relay = tauri::async_runtime::spawn(run_relay(terminal_listener, route));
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

    drop(server);
    assert!(relay.await.unwrap().is_err());
}
