use futures_util::{SinkExt, StreamExt};
use serde_json::{json, Value};
use std::{path::Path, time::Duration};
use tokio::{net::UnixStream, time::timeout};
use tokio_tungstenite::{client_async, tungstenite::Message, WebSocketStream};

pub(super) type Socket = WebSocketStream<UnixStream>;
pub(super) const CONNECT_TIMEOUT: Duration = Duration::from_secs(5);
const RPC_TIMEOUT: Duration = Duration::from_secs(15);

pub(super) fn json_message(message: &Message) -> Option<Value> {
    if let Message::Text(text) = message {
        serde_json::from_str(text.as_str()).ok()
    } else {
        None
    }
}

pub(super) async fn connect(path: &Path) -> Result<Socket, String> {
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

pub(super) async fn connect_rpc(path: &Path) -> Result<Socket, String> {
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

pub(super) async fn rpc(
    connection: &mut Socket,
    method: &str,
    params: Value,
) -> Result<Value, String> {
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
            let Some(mut value) = json_message(&received) else {
                continue;
            };
            if value["id"] != id || !value["method"].is_null() {
                continue;
            }
            if let Some(result) = value.get_mut("result") {
                return Ok(result.take());
            }
            return Err(value["error"]["message"]
                .as_str()
                .unwrap_or("Codex request failed.")
                .to_owned());
        }
    })
    .await
    .map_err(|_| format!("Codex did not answer {method}. Check the terminal before retrying."))?
}
