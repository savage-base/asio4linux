//! Unix domain socket server speaking the newline-delimited JSON protocol.

use crate::daemon::Daemon;
use crate::protocol::{error_codes, ClientMessage, RpcError, ServerMessage, MAX_FRAME_BYTES};
use crate::paths;
use std::fs;
use std::sync::Arc;
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};
use tokio::net::{UnixListener, UnixStream};
use tokio::sync::broadcast::error::RecvError;

async fn send(writer: &mut tokio::net::unix::OwnedWriteHalf, msg: &ServerMessage) -> std::io::Result<()> {
    let mut text = serde_json::to_string(msg).map_err(|e| std::io::Error::new(std::io::ErrorKind::InvalidData, e))?;
    text.push('\n');
    writer.write_all(text.as_bytes()).await?;
    writer.flush().await
}

async fn handle_connection(stream: UnixStream, daemon: Arc<Daemon>) {
    let (reader, mut writer) = stream.into_split();
    let mut lines = BufReader::new(reader).lines();
    let mut events = daemon.events.subscribe();
    let mut subscribed = false;

    loop {
        tokio::select! {
            line = lines.next_line() => {
                let line = match line {
                    Ok(Some(l)) => l,
                    Ok(None) => break,
                    Err(_) => break,
                };
                if line.trim().is_empty() {
                    continue;
                }
                if line.len() > MAX_FRAME_BYTES {
                    let msg = ServerMessage::err(0, RpcError::new(error_codes::BAD_REQUEST, "request exceeds maximum frame size"));
                    let _ = send(&mut writer, &msg).await;
                    break;
                }
                let request = match serde_json::from_str::<ClientMessage>(&line) {
                    Ok(r) => r,
                    Err(e) => {
                        let msg = ServerMessage::err(0, RpcError::new(error_codes::BAD_REQUEST, format!("invalid request JSON: {e}")));
                        if send(&mut writer, &msg).await.is_err() {
                            break;
                        }
                        continue;
                    }
                };
                let ClientMessage::Request { id, method, params } = request;
                let response = match method.as_str() {
                    "subscribe" => {
                        subscribed = true;
                        ServerMessage::ok(id, serde_json::json!({ "subscribed": true, "events": ["telemetry", "devices.changed", "xrun", "notice"] }))
                    }
                    "unsubscribe" => {
                        subscribed = false;
                        ServerMessage::ok(id, serde_json::json!({ "subscribed": false }))
                    }
                    _ => {
                        let d = daemon.clone();
                        let m = method.clone();
                        match tokio::task::spawn_blocking(move || d.handle_rpc(&m, params)).await {
                            Ok(Ok(result)) => ServerMessage::ok(id, result),
                            Ok(Err(e)) => ServerMessage::err(id, e),
                            Err(e) => ServerMessage::err(id, RpcError::new(error_codes::INTERNAL, format!("request handler failed: {e}"))),
                        }
                    }
                };
                if send(&mut writer, &response).await.is_err() {
                    break;
                }
            }
            ev = events.recv(), if subscribed => {
                match ev {
                    Ok(msg) => {
                        if send(&mut writer, &msg).await.is_err() {
                            break;
                        }
                    }
                    Err(RecvError::Lagged(skipped)) => {
                        let msg = ServerMessage::event("notice", serde_json::json!({
                            "level": "warning",
                            "message": format!("Event stream lagged; {skipped} telemetry updates were skipped."),
                        }));
                        if send(&mut writer, &msg).await.is_err() {
                            break;
                        }
                    }
                    Err(RecvError::Closed) => break,
                }
            }
        }
    }
}

/// Bind the control socket and serve connections forever.
pub async fn run_server(daemon: Arc<Daemon>) -> Result<(), String> {
    let dir = paths::runtime_dir();
    fs::create_dir_all(&dir).map_err(|e| format!("cannot create runtime directory {}: {e}", dir.display()))?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let _ = fs::set_permissions(&dir, fs::Permissions::from_mode(0o700));
    }
    let socket_path = paths::socket_path();
    if socket_path.exists() {
        // The single-instance lock is held, so any existing socket is stale.
        let _ = fs::remove_file(&socket_path);
    }
    let listener = UnixListener::bind(&socket_path)
        .map_err(|e| format!("cannot bind control socket {}: {e}", socket_path.display()))?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let _ = fs::set_permissions(&socket_path, fs::Permissions::from_mode(0o600));
    }
    eprintln!("a4l-engine: listening on {}", socket_path.display());
    loop {
        match listener.accept().await {
            Ok((stream, _addr)) => {
                let d = daemon.clone();
                tokio::spawn(async move {
                    handle_connection(stream, d).await;
                });
            }
            Err(e) => {
                eprintln!("a4l-engine: accept failed: {e}");
                tokio::time::sleep(std::time::Duration::from_millis(100)).await;
            }
        }
    }
}
