//! JSON-RPC-like wire protocol spoken over the engine's Unix domain socket.
//!
//! Framing: one JSON object per line (`\n` terminated, UTF-8).
//! Requests and responses are correlated by `id`. Events are server-initiated
//! and only sent on connections that issued `subscribe`.
//!
//! Request:  {"type":"request","id":1,"method":"engine.start","params":{}}
//! Response: {"type":"response","id":1,"ok":true,"result":{...}}
//! Error:    {"type":"response","id":1,"ok":false,"error":{"code":"...","message":"..."}}
//! Event:    {"type":"event","event":"telemetry","data":{...}}

use serde::{Deserialize, Serialize};
use serde_json::Value;

/// Maximum accepted request line size (bytes). Guards the daemon against
/// unbounded memory use from a misbehaving local client.
pub const MAX_FRAME_BYTES: usize = 8 * 1024 * 1024;

/// Well-known methods. String literals are used on the wire so clients in
/// other languages can implement the protocol easily.
pub mod methods {
    pub const SYSTEM_OVERVIEW: &str = "system.overview";
    pub const DEVICES_LIST: &str = "devices.list";
    pub const DEVICES_REFRESH: &str = "devices.refresh";
    pub const ENGINE_STATUS: &str = "engine.status";
    pub const ENGINE_START: &str = "engine.start";
    pub const ENGINE_STOP: &str = "engine.stop";
    pub const ENGINE_CONFIGURE: &str = "engine.configure";
    pub const ENGINE_XRUNS: &str = "engine.xruns";
    pub const CONFIG_GET: &str = "config.get";
    pub const PROFILES_LIST: &str = "profiles.list";
    pub const PROFILES_VALIDATE: &str = "profiles.validate";
    pub const PROFILES_SAVE: &str = "profiles.save";
    pub const PROFILES_DUPLICATE: &str = "profiles.duplicate";
    pub const PROFILES_RENAME: &str = "profiles.rename";
    pub const PROFILES_DELETE: &str = "profiles.delete";
    pub const PROFILES_APPLY: &str = "profiles.apply";
    pub const PROFILES_EXPORT: &str = "profiles.export";
    pub const PROFILES_IMPORT: &str = "profiles.import";
    pub const PREFERENCES_GET: &str = "preferences.get";
    pub const PREFERENCES_SET: &str = "preferences.set";
    pub const DIAGNOSTICS_REPORT: &str = "diagnostics.report";
    pub const DIAGNOSTICS_EXPORT: &str = "diagnostics.export";
    pub const AUDIT_RUN: &str = "audit.run";
    pub const AUDIT_APPLY: &str = "audit.apply";
    pub const SUBSCRIBE: &str = "subscribe";
    pub const UNSUBSCRIBE: &str = "unsubscribe";
    pub const PING: &str = "ping";
}

/// Events emitted by the daemon.
pub mod events {
    pub const TELEMETRY: &str = "telemetry";
    pub const DEVICES_CHANGED: &str = "devices.changed";
    pub const XRUN: &str = "xrun";
    pub const NOTICE: &str = "notice";
}

/// Error codes returned in `RpcError.code`.
pub mod error_codes {
    pub const BAD_REQUEST: &str = "bad_request";
    pub const UNKNOWN_METHOD: &str = "unknown_method";
    pub const VALIDATION_FAILED: &str = "validation_failed";
    pub const NOT_FOUND: &str = "not_found";
    pub const BACKEND_ERROR: &str = "backend_error";
    pub const ENGINE_NOT_RUNNING: &str = "engine_not_running";
    pub const UNSUPPORTED: &str = "unsupported";
    pub const IO_ERROR: &str = "io_error";
    pub const INTERNAL: &str = "internal";
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum ClientMessage {
    Request {
        id: u64,
        method: String,
        #[serde(default)]
        params: Value,
    },
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RpcError {
    pub code: String,
    pub message: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub data: Option<Value>,
}

impl RpcError {
    pub fn new(code: &str, message: impl Into<String>) -> Self {
        Self {
            code: code.to_string(),
            message: message.into(),
            data: None,
        }
    }

    pub fn with_data(mut self, data: Value) -> Self {
        self.data = Some(data);
        self
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum ServerMessage {
    Response {
        id: u64,
        ok: bool,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        result: Option<Value>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        error: Option<RpcError>,
    },
    Event {
        event: String,
        data: Value,
    },
}

impl ServerMessage {
    pub fn ok(id: u64, result: Value) -> Self {
        ServerMessage::Response {
            id,
            ok: true,
            result: Some(result),
            error: None,
        }
    }

    pub fn err(id: u64, error: RpcError) -> Self {
        ServerMessage::Response {
            id,
            ok: false,
            result: None,
            error: Some(error),
        }
    }

    pub fn event(event: &str, data: Value) -> Self {
        ServerMessage::Event {
            event: event.to_string(),
            data,
        }
    }
}

/// Request parameters with typed accessors, so handlers stay concise.
#[derive(Debug, Clone)]
pub struct Params(pub Value);

impl Params {
    pub fn new(value: Value) -> Self {
        let value = if value.is_null() {
            Value::Object(Default::default())
        } else {
            value
        };
        Self(value)
    }

    pub fn get(&self, key: &str) -> Option<&Value> {
        self.0.get(key)
    }

    pub fn string(&self, key: &str) -> Result<String, RpcError> {
        self.0
            .get(key)
            .and_then(|v| v.as_str())
            .map(|s| s.to_string())
            .ok_or_else(|| RpcError::new(error_codes::BAD_REQUEST, format!("missing string parameter '{key}'")))
    }

    pub fn optional_string(&self, key: &str) -> Option<String> {
        self.0.get(key).and_then(|v| v.as_str()).map(|s| s.to_string())
    }

    pub fn bool_or(&self, key: &str, default: bool) -> bool {
        self.0.get(key).and_then(|v| v.as_bool()).unwrap_or(default)
    }

    pub fn deserialize<T: serde::de::DeserializeOwned>(&self, key: &str) -> Result<T, RpcError> {
        let value = self
            .0
            .get(key)
            .ok_or_else(|| RpcError::new(error_codes::BAD_REQUEST, format!("missing parameter '{key}'")))?;
        serde_json::from_value(value.clone()).map_err(|e| {
            RpcError::new(
                error_codes::BAD_REQUEST,
                format!("parameter '{key}' has an invalid shape: {e}"),
            )
        })
    }

    pub fn optional_deserialize<T: serde::de::DeserializeOwned>(&self, key: &str) -> Result<Option<T>, RpcError> {
        match self.0.get(key) {
            None | Some(Value::Null) => Ok(None),
            Some(value) => serde_json::from_value(value.clone()).map(Some).map_err(|e| {
                RpcError::new(
                    error_codes::BAD_REQUEST,
                    format!("parameter '{key}' has an invalid shape: {e}"),
                )
            }),
        }
    }
}
