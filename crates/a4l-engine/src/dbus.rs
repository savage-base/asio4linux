//! Optional D-Bus service (`org.asio4linux.Engine` on the session bus) so
//! scripts and desktop integrations can control the engine without knowing the
//! Unix socket protocol. Failures to connect are non-fatal: the daemon and its
//! socket API keep working in sessions without a D-Bus session bus.

use crate::daemon::Daemon;
use crate::protocol::methods;
use serde_json::json;
use std::sync::Arc;

pub struct EngineDbus {
    daemon: Arc<Daemon>,
}

#[zbus::interface(name = "org.asio4linux.Engine1")]
impl EngineDbus {
    /// Human readable daemon version.
    async fn get_version(&self) -> String {
        format!("{} {}", a4l_core::APP_NAME, a4l_core::APP_VERSION)
    }

    /// Live telemetry snapshot as JSON (same schema as the `telemetry` event).
    async fn get_status(&self) -> String {
        serde_json::to_string(&self.daemon.engine.snapshot()).unwrap_or_else(|_| "{}".to_string())
    }

    /// Host and audio stack overview as JSON.
    async fn get_overview(&self) -> String {
        self.daemon
            .handle_rpc(methods::SYSTEM_OVERVIEW, json!({}))
            .map(|v| v.to_string())
            .unwrap_or_else(|_| "{}".to_string())
    }

    /// Discovered devices as JSON.
    async fn list_devices(&self) -> String {
        self.daemon
            .handle_rpc(methods::DEVICES_LIST, json!({}))
            .map(|v| v.to_string())
            .unwrap_or_else(|_| "[]".to_string())
    }

    /// XRUN / dropout history as JSON.
    async fn get_xruns(&self) -> String {
        self.daemon
            .handle_rpc(methods::ENGINE_XRUNS, json!({}))
            .map(|v| v.to_string())
            .unwrap_or_else(|_| "[]".to_string())
    }

    /// Start the audio engine with the persisted configuration. Returns a
    /// telemetry snapshot as JSON.
    async fn start(&self) -> Result<String, zbus::fdo::Error> {
        match self.daemon.handle_rpc(methods::ENGINE_START, json!({})) {
            Ok(v) => Ok(v.to_string()),
            Err(e) => Err(zbus::fdo::Error::Failed(format!("[{}] {}", e.code, e.message))),
        }
    }

    /// Stop the audio engine. Returns a telemetry snapshot as JSON.
    async fn stop(&self) -> Result<String, zbus::fdo::Error> {
        match self.daemon.handle_rpc(methods::ENGINE_STOP, json!({})) {
            Ok(v) => Ok(v.to_string()),
            Err(e) => Err(zbus::fdo::Error::Failed(format!("[{}] {}", e.code, e.message))),
        }
    }

    /// Run the optimisation audit and return it as JSON.
    async fn run_audit(&self) -> String {
        self.daemon
            .handle_rpc(methods::AUDIT_RUN, json!({}))
            .map(|v| v.to_string())
            .unwrap_or_else(|_| "{}".to_string())
    }
}

/// Expose the D-Bus service and keep it alive for the process lifetime.
pub async fn run(daemon: Arc<Daemon>) {
    let iface = EngineDbus { daemon };
    let result: Result<(), zbus::Error> = async {
        let _conn = zbus::connection::Builder::session()?
            .name("org.asio4linux.Engine")?
            .serve_at("/org/asio4linux/Engine", iface)?
            .build()
            .await?;
        eprintln!("a4l-engine: D-Bus service org.asio4linux.Engine is available on the session bus");
        std::future::pending::<()>().await;
        Ok(())
    }
    .await;
    if let Err(e) = result {
        eprintln!("a4l-engine: D-Bus service unavailable (continuing without it): {e}");
    }
}
