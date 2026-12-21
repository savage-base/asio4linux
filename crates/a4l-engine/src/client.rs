//! Minimal synchronous control client used by the `a4l-engine` CLI.

use crate::paths;
use crate::protocol::{ClientMessage, RpcError, ServerMessage, error_codes};
use serde_json::Value;
use std::io::{BufRead, BufReader, Write};
use std::os::unix::net::UnixStream;
use std::time::Duration;

pub struct Client {
    socket: std::path::PathBuf,
}

impl Default for Client {
    fn default() -> Self {
        Self::new()
    }
}

impl Client {
    pub fn new() -> Self {
        Self { socket: paths::socket_path() }
    }

    pub fn request(&self, method: &str, params: Value) -> Result<Value, RpcError> {
        let mut stream = UnixStream::connect(&self.socket).map_err(|e| {
            RpcError::new(
                error_codes::IO_ERROR,
                format!(
                    "cannot connect to the ASIO4LINUX daemon at {} ({e}). Start it with `a4l-engine daemon` or enable the systemd user service.",
                    self.socket.display()
                ),
            )
        })?;
        let _ = stream.set_read_timeout(Some(Duration::from_secs(30)));
        let _ = stream.set_write_timeout(Some(Duration::from_secs(10)));
        let request = ClientMessage::Request { id: 1, method: method.to_string(), params };
        let mut line = serde_json::to_string(&request).map_err(|e| RpcError::new(error_codes::INTERNAL, e.to_string()))?;
        line.push('\n');
        stream.write_all(line.as_bytes()).map_err(|e| RpcError::new(error_codes::IO_ERROR, e.to_string()))?;
        stream.flush().ok();
        let mut reader = BufReader::new(stream);
        loop {
            let mut buf = String::new();
            let n = reader.read_line(&mut buf).map_err(|e| RpcError::new(error_codes::IO_ERROR, e.to_string()))?;
            if n == 0 {
                return Err(RpcError::new(error_codes::IO_ERROR, "daemon closed the connection without a response"));
            }
            match serde_json::from_str::<ServerMessage>(&buf) {
                Ok(ServerMessage::Response { id: 1, ok: true, result, .. }) => return Ok(result.unwrap_or(Value::Null)),
                Ok(ServerMessage::Response { id: 1, ok: false, error, .. }) => {
                    return Err(error.unwrap_or_else(|| RpcError::new(error_codes::INTERNAL, "unknown daemon error")));
                }
                Ok(ServerMessage::Event { .. }) => continue,
                Ok(_) => continue,
                Err(e) => return Err(RpcError::new(error_codes::INTERNAL, format!("invalid response from daemon: {e}"))),
            }
        }
    }
}
