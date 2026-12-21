//! Bridge between the Tauri webview and the ASIO4LINUX engine daemon.
//!
//! * Request/response: synchronous JSON-line RPC over the daemon's Unix socket
//!   (executed on Tauri's blocking thread pool).
//! * Events: a dedicated thread holds a `subscribe` connection and forwards
//!   every daemon event to the frontend as a Tauri event.
//! * Service management: if the daemon is not running, the desktop app launches
//!   the `a4l-engine` binary (sibling of the app binary, PATH, or
//!   `A4L_ENGINE_BIN`). The engine itself remains an independent daemon.

use a4l_core::paths;
use a4l_core::protocol::{error_codes, ClientMessage, RpcError, ServerMessage};
use serde::Serialize;
use serde_json::{json, Value};
use std::fs::OpenOptions;
use std::io::{BufRead, BufReader, Write};
use std::os::unix::net::UnixStream;
use std::path::PathBuf;
use std::process::{Command, Stdio};
use std::sync::{Mutex, OnceLock};
use std::time::{Duration, Instant};
use tauri::{AppHandle, Emitter};

#[derive(Clone, Serialize)]
struct BridgeEvent {
    event: String,
    data: Value,
}

fn last_spawn() -> &'static Mutex<Option<Instant>> {
    static LAST: OnceLock<Mutex<Option<Instant>>> = OnceLock::new();
    LAST.get_or_init(|| Mutex::new(None))
}

fn find_engine_binary() -> Option<PathBuf> {
    if let Ok(explicit) = std::env::var("A4L_ENGINE_BIN") {
        let p = PathBuf::from(explicit);
        if p.exists() {
            return Some(p);
        }
    }
    if let Ok(exe) = std::env::current_exe() {
        if let Some(dir) = exe.parent() {
            let sibling = dir.join("a4l-engine");
            if sibling.exists() {
                return Some(sibling);
            }
        }
    }
    // Fall back to PATH; `spawn` reports an error if it cannot be found.
    Some(PathBuf::from("a4l-engine"))
}

/// Launch the daemon in the background, at most once every two seconds, so a
/// burst of failing RPC calls cannot start several processes.
pub fn spawn_daemon_throttled() {
    let mut guard = last_spawn().lock().unwrap_or_else(|e| e.into_inner());
    if let Some(t) = *guard {
        if t.elapsed() < Duration::from_secs(2) {
            return;
        }
    }
    *guard = Some(Instant::now());
    drop(guard);

    let Some(bin) = find_engine_binary() else {
        return;
    };
    let log = paths::logs_dir();
    let _ = std::fs::create_dir_all(&log);
    let log_file = OpenOptions::new()
        .create(true)
        .append(true)
        .open(log.join("engine.log"));
    let mut cmd = Command::new(&bin);
    cmd.arg("daemon").stdin(Stdio::null());
    match log_file {
        Ok(file) => {
            let file2 = file.try_clone().ok();
            cmd.stdout(Stdio::from(file));
            if let Some(f2) = file2 {
                cmd.stderr(Stdio::from(f2));
            } else {
                cmd.stderr(Stdio::null());
            }
        }
        Err(_) => {
            cmd.stdout(Stdio::null()).stderr(Stdio::null());
        }
    }
    if let Err(e) = cmd.spawn() {
        eprintln!("a4l-desktop: could not launch a4l-engine ({}): {e}", bin.display());
    }
}

fn try_connect() -> Result<UnixStream, std::io::Error> {
    UnixStream::connect(paths::socket_path())
}

/// Connect to the daemon, starting it on demand and waiting for the socket.
pub fn ensure_connection(timeout: Duration) -> Result<UnixStream, String> {
    match try_connect() {
        Ok(s) => return Ok(s),
        Err(first_err) => {
            spawn_daemon_throttled();
            let deadline = Instant::now() + timeout;
            let mut last_err = first_err;
            loop {
                std::thread::sleep(Duration::from_millis(120));
                match try_connect() {
                    Ok(s) => return Ok(s),
                    Err(e) => last_err = e,
                }
                if Instant::now() >= deadline {
                    return Err(format!(
                        "The ASIO4LINUX engine daemon is not reachable at {} ({last_err}). Install the engine (scripts/install.sh) or start it with `a4l-engine daemon`.",
                        paths::socket_path().display()
                    ));
                }
            }
        }
    }
}

/// Perform one JSON-RPC request against the daemon.
pub fn rpc(method: &str, params: Value) -> Result<Value, RpcError> {
    let mut stream = ensure_connection(Duration::from_secs(5))
        .map_err(|e| RpcError::new(error_codes::IO_ERROR, e))?;
    let _ = stream.set_read_timeout(Some(Duration::from_secs(45)));
    let _ = stream.set_write_timeout(Some(Duration::from_secs(10)));
    let params = if params.is_null() { json!({}) } else { params };
    let req = ClientMessage::Request {
        id: 1,
        method: method.to_string(),
        params,
    };
    let mut line = serde_json::to_string(&req).map_err(|e| RpcError::new(error_codes::INTERNAL, e.to_string()))?;
    line.push('\n');
    stream
        .write_all(line.as_bytes())
        .and_then(|_| stream.flush())
        .map_err(|e| RpcError::new(error_codes::IO_ERROR, format!("could not send request to engine daemon: {e}")))?;
    let mut reader = BufReader::new(stream);
    loop {
        let mut buf = String::new();
        let n = reader
            .read_line(&mut buf)
            .map_err(|e| RpcError::new(error_codes::IO_ERROR, format!("lost connection to engine daemon: {e}")))?;
        if n == 0 {
            return Err(RpcError::new(
                error_codes::IO_ERROR,
                "the engine daemon closed the connection without replying",
            ));
        }
        match serde_json::from_str::<ServerMessage>(&buf) {
            Ok(ServerMessage::Response { id: 1, ok: true, result, .. }) => return Ok(result.unwrap_or(Value::Null)),
            Ok(ServerMessage::Response { id: 1, ok: false, error, .. }) => {
                return Err(error.unwrap_or_else(|| RpcError::new(error_codes::INTERNAL, "unknown daemon error")));
            }
            Ok(_) => continue,
            Err(e) => return Err(RpcError::new(error_codes::INTERNAL, format!("invalid daemon response: {e}"))),
        }
    }
}

fn emit_bridge(app: &AppHandle, connected: bool, error: Option<String>) {
    let _ = app.emit("a4l-bridge", json!({ "connected": connected, "error": error }));
}

/// Start the background event subscription thread.
pub fn start_event_bridge(app: AppHandle) {
    let _ = std::thread::Builder::new()
        .name("a4l-event-bridge".to_string())
        .spawn(move || loop {
            match ensure_connection(Duration::from_secs(4)) {
                Ok(stream) => {
                    let _ = stream.set_read_timeout(None);
                    emit_bridge(&app, true, None);
                    let mut writer = match stream.try_clone() {
                        Ok(s) => s,
                        Err(_) => {
                            emit_bridge(&app, false, Some("could not clone daemon socket".to_string()));
                            std::thread::sleep(Duration::from_millis(800));
                            continue;
                        }
                    };
                    let sub = ClientMessage::Request {
                        id: 1,
                        method: "subscribe".to_string(),
                        params: json!({ "events": ["telemetry", "devices.changed", "xrun", "notice"] }),
                    };
                    if let Ok(mut text) = serde_json::to_string(&sub) {
                        text.push('\n');
                        let _ = writer.write_all(text.as_bytes());
                        let _ = writer.flush();
                    }
                    let reader = BufReader::new(stream);
                    for line in reader.lines() {
                        let Ok(line) = line else { break };
                        if let Ok(ServerMessage::Event { event, data }) = serde_json::from_str::<ServerMessage>(&line) {
                            let _ = app.emit("a4l-event", BridgeEvent { event, data });
                        }
                    }
                    emit_bridge(&app, false, Some("Connection to the engine daemon was closed. Reconnecting…".to_string()));
                    std::thread::sleep(Duration::from_millis(500));
                }
                Err(e) => {
                    emit_bridge(&app, false, Some(e));
                    std::thread::sleep(Duration::from_millis(1000));
                }
            }
        })
        .map_err(|e| eprintln!("a4l-desktop: failed to start event bridge thread: {e}"));
}
