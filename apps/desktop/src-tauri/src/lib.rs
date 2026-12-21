//! ASIO4LINUX desktop application (Tauri 2 backend).
//!
//! The desktop app never processes audio itself. It is a control client for
//! the independent `a4l-engine` daemon: every command is forwarded through the
//! daemon's Unix-socket JSON protocol, and live state arrives as events.

mod bridge;

use a4l_core::protocol::RpcError;
use serde_json::Value;
use tauri::Manager;

/// Forward an RPC call to the ASIO4LINUX daemon. Starts the daemon on demand
/// if it is not yet running.
#[tauri::command]
async fn engine_rpc(method: String, params: Option<Value>) -> Result<Value, RpcError> {
    let params = params.unwrap_or_else(|| serde_json::json!({}));
    tauri::async_runtime::spawn_blocking(move || bridge::rpc(&method, params))
        .await
        .map_err(|e| RpcError::new("internal", format!("RPC worker failed: {e}")))?
}

pub fn run() {
    tauri::Builder::default()
        .plugin(tauri_plugin_dialog::init())
        .invoke_handler(tauri::generate_handler![engine_rpc])
        .setup(|app| {
            let handle = app.handle().clone();
            bridge::start_event_bridge(handle.clone());
            // Try to bring the daemon up immediately so the first paint is fast.
            let _ = std::thread::Builder::new()
                .name("a4l-daemon-warmup".to_string())
                .spawn(move || {
                    let _ = bridge::ensure_connection(std::time::Duration::from_secs(3));
                });
            if let Some(window) = app.get_webview_window("main") {
                let _ = window.set_title("ASIO4LINUX — Audio Engine Control Centre");
            }
            Ok(())
        })
        .run(tauri::generate_context!())
        .expect("error while running ASIO4LINUX desktop application");
}
