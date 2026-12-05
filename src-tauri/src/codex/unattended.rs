use serde_json::{json, Value};

const INSTRUCTION: &str = "Comarchy is in unattended mode for this turn. Do not ask for input because no one is available to respond. Continue within the task’s existing scope using reasonable assumptions and reversible choices. If a decision needs explicit authorization or missing information makes part of the task impossible, complete the independent work and report what remains.";

fn instruction() -> Value {
    json!({ "type": "text", "text": INSTRUCTION, "text_elements": [] })
}

pub(super) fn guide(input: &mut Value) -> bool {
    let Some(items) = input.as_array_mut().filter(|items| !items.is_empty()) else {
        return false;
    };
    items.push(instruction());
    true
}

#[cfg(target_os = "macos")]
pub(super) async fn steer_active(routes: Vec<std::sync::Arc<super::relay::Route>>) {
    use super::{
        protocol::{connect_rpc, rpc},
        Status,
    };
    use std::{collections::HashSet, sync::atomic::Ordering, time::Duration};
    use tokio::time::timeout;

    let mut targets = HashSet::new();
    let tasks = routes
        .into_iter()
        .filter_map(|route| {
            let target = {
                let model = route.model.lock().unwrap();
                if model.live.status != Status::Working {
                    return None;
                }
                model
                    .live
                    .thread_id
                    .clone()
                    .zip(model.live.turn_id.clone())?
            };
            targets.insert(target.clone()).then_some((route, target))
        })
        .map(|(route, (thread_id, turn_id))| async move {
            let _ = timeout(Duration::from_secs(3), async {
                let mut connection = connect_rpc(&route.server_path).await?;
                if route.unattended.load(Ordering::Acquire) {
                    rpc(
                        &mut connection,
                        "turn/steer",
                        json!({
                            "threadId": thread_id,
                            "expectedTurnId": turn_id,
                            "input": [instruction()]
                        }),
                    )
                    .await?;
                }
                Ok::<_, String>(())
            })
            .await;
        });
    futures_util::future::join_all(tasks).await;
}
