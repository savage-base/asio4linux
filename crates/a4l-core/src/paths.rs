//! Filesystem locations used by the daemon and desktop application.
//!
//! Every path can be overridden through environment variables, which makes
//! sandboxed tests and development instances easy to isolate.

use std::path::PathBuf;

fn env_path(key: &str) -> Option<PathBuf> {
    std::env::var_os(key)
        .filter(|v| !v.is_empty())
        .map(PathBuf::from)
}

fn home_dir() -> PathBuf {
    env_path("HOME").unwrap_or_else(|| PathBuf::from("/tmp"))
}

fn uid() -> u32 {
    // Avoid a libc dependency in the core crate.
    std::fs::read_link("/proc/self")
        .ok()
        .and_then(|p| p.file_name().and_then(|n| n.to_str()).map(|s| s.to_string()))
        .and_then(|s| s.parse::<u32>().ok())
        .unwrap_or(1000)
}

/// `$XDG_CONFIG_HOME/asio4linux` (default `~/.config/asio4linux`).
pub fn config_dir() -> PathBuf {
    if let Some(dir) = env_path("A4L_CONFIG_DIR") {
        return dir;
    }
    if let Some(xdg) = env_path("XDG_CONFIG_HOME") {
        return xdg.join("asio4linux");
    }
    home_dir().join(".config").join("asio4linux")
}

pub fn config_file() -> PathBuf {
    config_dir().join("config.toml")
}

pub fn preferences_file() -> PathBuf {
    config_dir().join("preferences.toml")
}

pub fn profiles_dir() -> PathBuf {
    config_dir().join("profiles")
}

/// Runtime directory for the control socket. Prefer `$XDG_RUNTIME_DIR` so the
/// socket lives on a user-private tmpfs; fall back to `/tmp/asio4linux-<uid>`.
pub fn runtime_dir() -> PathBuf {
    if let Some(dir) = env_path("A4L_RUNTIME_DIR") {
        return dir;
    }
    if let Some(xdg) = env_path("XDG_RUNTIME_DIR") {
        return xdg.join("asio4linux");
    }
    std::env::temp_dir().join(format!("asio4linux-{}", uid()))
}

pub fn socket_path() -> PathBuf {
    runtime_dir().join("engine.sock")
}

pub fn lock_path() -> PathBuf {
    runtime_dir().join("engine.lock")
}

pub fn data_dir() -> PathBuf {
    if let Some(dir) = env_path("A4L_DATA_DIR") {
        return dir;
    }
    if let Some(xdg) = env_path("XDG_DATA_HOME") {
        return xdg.join("asio4linux");
    }
    home_dir().join(".local").join("share").join("asio4linux")
}

pub fn logs_dir() -> PathBuf {
    data_dir().join("logs")
}

/// Where exported profiles and diagnostic reports are written by default.
pub fn exports_dir() -> PathBuf {
    if let Some(dir) = env_path("A4L_EXPORT_DIR") {
        return dir;
    }
    let documents = env_path("XDG_DOCUMENTS_DIR").unwrap_or_else(|| home_dir().join("Documents"));
    documents.join("ASIO4LINUX").join("exports")
}

/// State file used by the desktop app to remember UI-only preferences.
pub fn ui_state_file() -> PathBuf {
    config_dir().join("ui-state.json")
}
