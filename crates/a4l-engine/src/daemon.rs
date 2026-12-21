//! The ASIO4LINUX daemon: persistent configuration, profile store, RPC method
//! dispatch, device monitoring, automatic recovery and telemetry broadcast.

use crate::audit;
use crate::config::{EngineConfig, Preferences};
use crate::device::{AudioDevice, BackendKind, DeviceList};
use crate::diagnostics;
use crate::engine::EngineController;
use crate::profiles::{builtin_profiles, ProfileStore};
use crate::protocol::{error_codes, methods, RpcError, ServerMessage};
use crate::telemetry::{now_rfc3339, XrunKind};
use crate::{alsa, jack, paths, pipewire};
use serde_json::{json, Value};
use std::fs::{self, File, OpenOptions};
use std::os::fd::AsRawFd;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, RwLock};
use std::time::{Duration, Instant};
use tokio::sync::broadcast;

#[derive(Default)]
struct RecoveryState {
    active: bool,
    attempts: u32,
    max_attempts: u32,
    next_attempt: Option<Instant>,
}

pub struct Daemon {
    pub started_at: String,
    pub events: broadcast::Sender<ServerMessage>,
    devices: RwLock<DeviceList>,
    config: Mutex<EngineConfig>,
    preferences: Mutex<Preferences>,
    profiles: ProfileStore,
    pub engine: Arc<EngineController>,
    recovery: Mutex<RecoveryState>,
    device_signature: Mutex<String>,
    _lock_file: Mutex<Option<File>>,
    shutting_down: AtomicBool,
}

fn engine_error_to_rpc(e: crate::EngineError) -> RpcError {
    match e {
        crate::EngineError::Validation(report) => RpcError::new(
            error_codes::VALIDATION_FAILED,
            format!("Configuration is invalid: {} error(s).", report.error_count),
        )
        .with_data(json!({ "report": report })),
        crate::EngineError::Start(msg) => RpcError::new(error_codes::BACKEND_ERROR, msg),
        crate::EngineError::Io(msg) => RpcError::new(error_codes::IO_ERROR, msg),
    }
}

fn err(code: &str, msg: impl Into<String>) -> RpcError {
    RpcError::new(code, msg)
}

fn acquire_lock() -> Result<File, String> {
    let dir = paths::runtime_dir();
    fs::create_dir_all(&dir).map_err(|e| format!("cannot create runtime directory {}: {e}", dir.display()))?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let _ = fs::set_permissions(&dir, fs::Permissions::from_mode(0o700));
    }
    let lock_path = paths::lock_path();
    let file = OpenOptions::new()
        .create(true)
        .read(true)
        .write(true)
        .truncate(false)
        .open(&lock_path)
        .map_err(|e| format!("cannot open lock file {}: {e}", lock_path.display()))?;
    // SAFETY: flock on a valid owned file descriptor.
    let rc = unsafe { libc::flock(file.as_raw_fd(), libc::LOCK_EX | libc::LOCK_NB) };
    if rc != 0 {
        return Err("another ASIO4LINUX engine daemon is already running for this user".to_string());
    }
    Ok(file)
}

/// Discover devices from every backend. Each backend is isolated so a failing
/// stack never prevents the others from being reported.
pub fn discover_all() -> DeviceList {
    let (mut pw_devices, pw_info, clock) = pipewire::discover();
    let (alsa_devices, alsa_info) = alsa::discover();
    let (jack_devices, jack_info) = jack::discover();
    let (default_sink, default_source) = pipewire::default_nodes();
    pw_devices.extend(alsa_devices);
    pw_devices.extend(jack_devices);
    DeviceList {
        devices: pw_devices,
        backends: vec![pw_info, alsa_info, jack_info],
        refreshed_at: now_rfc3339(),
        pipewire_clock: clock,
        default_sink,
        default_source,
    }
}

/// Stable signature of a device list, used to detect connect/disconnect and
/// capability changes without being disturbed by transient rate counters.
fn device_signature(list: &DeviceList) -> String {
    let mut parts: Vec<String> = Vec::new();
    for d in &list.devices {
        parts.push(format!(
            "{}|{:?}|{:?}|{:?}|{}|{}|{:?}|{:?}|{:?}|{:?}|{}|{}",
            d.id, d.kind, d.status, d.backend, d.input_channels, d.output_channels, d.name, d.sample_rates, d.buffer_sizes, d.sample_rates, d.is_default, d.connection
        ));
    }
    for b in &list.backends {
        parts.push(format!("B:{}:{}", b.backend.key(), b.available));
    }
    parts.sort();
    parts.join("\n")
}

fn load_toml<T: serde::de::DeserializeOwned>(path: &PathBuf) -> Option<T> {
    let text = fs::read_to_string(path).ok()?;
    match toml::from_str(&text) {
        Ok(v) => Some(v),
        Err(e) => {
            eprintln!("a4l-engine: could not parse {}: {e}", path.display());
            None
        }
    }
}

fn write_toml<T: serde::Serialize>(path: &PathBuf, value: &T) -> Result<(), String> {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent).map_err(|e| format!("cannot create {}: {e}", parent.display()))?;
    }
    let text = toml::to_string_pretty(value).map_err(|e| format!("serialisation failed: {e}"))?;
    let tmp = path.with_extension("tmp");
    fs::write(&tmp, text).map_err(|e| format!("cannot write {}: {e}", tmp.display()))?;
    fs::rename(&tmp, path).map_err(|e| format!("cannot replace {}: {e}", path.display()))
}

fn default_config(devices: &DeviceList) -> EngineConfig {
    if let Some(first) = builtin_profiles(devices).into_iter().next() {
        return first.config;
    }
    let mut cfg = EngineConfig::default();
    if devices.backend_info(BackendKind::PipeWire).map(|b| b.available).unwrap_or(false) {
        cfg.backend = BackendKind::PipeWire;
        if let Some(o) = crate::routing::find_default_output(devices) {
            cfg.output_devices = vec![o.id.clone()];
        }
    } else {
        cfg.backend = BackendKind::Alsa;
        if let Some(d) = devices.devices.iter().find(|d| d.backend == BackendKind::Alsa && d.output_channels > 0) {
            cfg.output_devices = vec![d.id.clone()];
        }
    }
    cfg
}

impl Daemon {
    /// Create the daemon, acquire the single-instance lock, load persisted
    /// state and (if enabled) start the engine.
    pub fn new() -> Result<Arc<Self>, String> {
        let lock_file = acquire_lock()?;
        let started_at = now_rfc3339();
        let devices = discover_all();
        let signature = device_signature(&devices);

        let prefs_path = paths::preferences_file();
        let preferences: Preferences = load_toml::<Preferences>(&prefs_path).unwrap_or_default().sanitize();
        if !prefs_path.exists() {
            let _ = write_toml(&prefs_path, &preferences);
        }
        let config_path = paths::config_file();
        let (config, existed) = match load_toml::<EngineConfig>(&config_path) {
            Some(c) => (c, true),
            None => (default_config(&devices), false),
        };
        if !existed {
            let _ = write_toml(&config_path, &config);
        }

        // Remove virtual nodes left behind by a crashed previous daemon.
        if pipewire::server_version().is_some() {
            let removed = pipewire::cleanup_stale_virtual_nodes();
            if removed > 0 {
                eprintln!("a4l-engine: removed {removed} stale virtual PipeWire node(s)");
            }
        }

        let engine = Arc::new(EngineController::new());
        engine.set_xrun_limit(preferences.xrun_history_limit);
        engine.set_preview_config(&config, &devices);
        let (events, _) = broadcast::channel(512);

        let daemon = Arc::new(Self {
            started_at,
            events,
            devices: RwLock::new(devices),
            config: Mutex::new(config),
            preferences: Mutex::new(preferences),
            profiles: ProfileStore::default_store(),
            engine,
            recovery: Mutex::new(RecoveryState::default()),
            device_signature: Mutex::new(signature),
            _lock_file: Mutex::new(Some(lock_file)),
            shutting_down: AtomicBool::new(false),
        });

        let auto = daemon.preferences.lock().unwrap_or_else(|e| e.into_inner()).auto_start_engine;
        if auto {
            let cfg = daemon.config.lock().unwrap_or_else(|e| e.into_inner()).clone();
            let list = daemon.devices.read().unwrap_or_else(|e| e.into_inner()).clone();
            if let Err(e) = daemon.engine.start(&cfg, &list) {
                eprintln!("a4l-engine: auto-start failed: {e}");
                let msg = format!("Automatic engine start failed: {e}");
                daemon.engine.set_last_error(Some(msg.clone()));
                let _ = daemon.engine.log_event(XrunKind::Engine, None, None, msg);
            }
        }
        Ok(daemon)
    }

    pub fn shutting_down(&self) {
        self.shutting_down.store(true, Ordering::Release);
    }

    pub fn broadcast(&self, msg: ServerMessage) {
        let _ = self.events.send(msg);
    }

    fn notice(&self, level: &str, message: impl Into<String>) {
        let message = message.into();
        self.broadcast(ServerMessage::event("notice", json!({ "level": level, "message": message })));
    }

    fn devices_snapshot(&self) -> DeviceList {
        self.devices.read().unwrap_or_else(|e| e.into_inner()).clone()
    }

    fn config_snapshot(&self) -> EngineConfig {
        self.config.lock().unwrap_or_else(|e| e.into_inner()).clone()
    }

    fn prefs_snapshot(&self) -> Preferences {
        self.preferences.lock().unwrap_or_else(|e| e.into_inner()).clone()
    }

    fn save_config(&self, config: &EngineConfig) -> Result<(), String> {
        write_toml(&paths::config_file(), config)?;
        *self.config.lock().unwrap_or_else(|e| e.into_inner()) = config.clone();
        Ok(())
    }

    /// Re-scan hardware. Returns true when the device set/capabilities changed.
    pub fn refresh_devices(&self) -> bool {
        let list = discover_all();
        let sig = device_signature(&list);
        let changed = {
            let mut prev = self.device_signature.lock().unwrap_or_else(|e| e.into_inner());
            if *prev != sig {
                *prev = sig;
                true
            } else {
                false
            }
        };
        *self.devices.write().unwrap_or_else(|e| e.into_inner()) = list;
        changed
    }

    fn cancel_recovery(&self) {
        let mut rec = self.recovery.lock().unwrap_or_else(|e| e.into_inner());
        rec.active = false;
        rec.attempts = 0;
        rec.next_attempt = None;
    }

    fn schedule_recovery(&self, message: &str) -> bool {
        let prefs = self.prefs_snapshot();
        if !prefs.auto_recover || self.shutting_down.load(Ordering::Acquire) {
            return false;
        }
        let mut rec = self.recovery.lock().unwrap_or_else(|e| e.into_inner());
        if rec.active {
            return true;
        }
        rec.active = true;
        rec.attempts = 0;
        rec.max_attempts = 8;
        rec.next_attempt = Some(Instant::now() + Duration::from_secs(2));
        drop(rec);
        self.engine.set_recovering(
            1,
            &format!("{message} Automatic recovery is scheduled (up to 8 attempts)."),
        );
        self.notice("warning", format!("{message} Automatic recovery is scheduled."));
        true
    }

    // ---------------------------------------------------------------------
    // RPC dispatch
    // ---------------------------------------------------------------------

    pub fn handle_rpc(&self, method: &str, params: Value) -> Result<Value, RpcError> {
        let to_value = |v: &Value| v.clone();
        match method {
            methods::PING => Ok(json!({ "pong": true, "time": now_rfc3339() })),
            methods::SYSTEM_OVERVIEW => {
                let list = self.devices_snapshot();
                let overview = diagnostics::build_overview(&list, &self.started_at);
                Ok(serde_json::to_value(overview).map_err(|e| err(error_codes::INTERNAL, e.to_string()))?)
            }
            methods::DEVICES_LIST => {
                let list = self.devices_snapshot();
                Ok(serde_json::to_value(list).map_err(|e| err(error_codes::INTERNAL, e.to_string()))?)
            }
            methods::DEVICES_REFRESH => {
                let changed = self.refresh_devices();
                let list = self.devices_snapshot();
                if changed {
                    let _ = self.events.send(ServerMessage::event("devices.changed", serde_json::to_value(&list).unwrap_or(Value::Null)));
                }
                Ok(serde_json::to_value(list).map_err(|e| err(error_codes::INTERNAL, e.to_string()))?)
            }
            methods::ENGINE_STATUS => Ok(serde_json::to_value(self.engine.snapshot()).map_err(|e| err(error_codes::INTERNAL, e.to_string()))?),
            methods::ENGINE_START => {
                let cfg = self.config_snapshot();
                let list = self.devices_snapshot();
                self.cancel_recovery();
                self.engine.start(&cfg, &list).map_err(engine_error_to_rpc)?;
                self.notice("info", "Audio engine started.");
                Ok(serde_json::to_value(self.engine.snapshot()).map_err(|e| err(error_codes::INTERNAL, e.to_string()))?)
            }
            methods::ENGINE_STOP => {
                self.cancel_recovery();
                self.engine.stop().map_err(engine_error_to_rpc)?;
                self.notice("info", "Audio engine stopped.");
                Ok(serde_json::to_value(self.engine.snapshot()).map_err(|e| err(error_codes::INTERNAL, e.to_string()))?)
            }
            methods::ENGINE_CONFIGURE => {
                let p = crate::protocol::Params::new(params);
                let config: EngineConfig = p.deserialize("config")?;
                let list = self.devices_snapshot();
                let report = crate::validation::validate_config(&config, &list);
                if !report.valid {
                    return Err(RpcError::new(error_codes::VALIDATION_FAILED, "Configuration is invalid.")
                        .with_data(json!({ "report": report })));
                }
                self.save_config(&config).map_err(|e| err(error_codes::IO_ERROR, e))?;
                self.engine.set_preview_config(&config, &list);
                self.cancel_recovery();
                let was_running = self.engine.is_running();
                if was_running {
                    if let Err(e) = self.engine.start(&config, &list) {
                        return Err(engine_error_to_rpc(e));
                    }
                }
                let mut telemetry = self.engine.snapshot();
                let _ = &mut telemetry;
                Ok(json!({
                    "telemetry": telemetry,
                    "config": config,
                    "restarted": was_running,
                }))
            }
            methods::ENGINE_XRUNS => {
                let evs = self.engine.xruns();
                Ok(serde_json::to_value(evs).map_err(|e| err(error_codes::INTERNAL, e.to_string()))?)
            }
            methods::CONFIG_GET => {
                let cfg = self.config_snapshot();
                Ok(serde_json::to_value(cfg).map_err(|e| err(error_codes::INTERNAL, e.to_string()))?)
            }
            methods::PROFILES_LIST => {
                let list = self.devices_snapshot();
                let profiles = self.profiles.list(&list);
                Ok(serde_json::to_value(profiles).map_err(|e| err(error_codes::INTERNAL, e.to_string()))?)
            }
            methods::PROFILES_VALIDATE => {
                let p = crate::protocol::Params::new(params);
                let config: EngineConfig = p.deserialize("config")?;
                let list = self.devices_snapshot();
                Ok(serde_json::to_value(crate::validation::validate_config(&config, &list)).map_err(|e| err(error_codes::INTERNAL, e.to_string()))?)
            }
            methods::PROFILES_SAVE => {
                let p = crate::protocol::Params::new(params);
                let id = p.optional_string("id");
                let name = p.string("name")?;
                let description = p.optional_string("description").unwrap_or_default();
                let config: EngineConfig = p.deserialize("config")?;
                let list = self.devices_snapshot();
                let saved = self
                    .profiles
                    .save(id.as_deref(), &name, &description, config, &list)
                    .map_err(|e| err(error_codes::BAD_REQUEST, e))?;
                Ok(serde_json::to_value(saved).map_err(|e| err(error_codes::INTERNAL, e.to_string()))?)
            }
            methods::PROFILES_DUPLICATE => {
                let p = crate::protocol::Params::new(params);
                let id = p.string("id")?;
                let list = self.devices_snapshot();
                let dup = self.profiles.duplicate(&id, &list).map_err(|e| err(error_codes::NOT_FOUND, e))?;
                Ok(serde_json::to_value(dup).map_err(|e| err(error_codes::INTERNAL, e.to_string()))?)
            }
            methods::PROFILES_RENAME => {
                let p = crate::protocol::Params::new(params);
                let id = p.string("id")?;
                let name = p.string("name")?;
                let list = self.devices_snapshot();
                let p2 = self.profiles.rename(&id, &name, &list).map_err(|e| err(error_codes::BAD_REQUEST, e))?;
                Ok(serde_json::to_value(p2).map_err(|e| err(error_codes::INTERNAL, e.to_string()))?)
            }
            methods::PROFILES_DELETE => {
                let p = crate::protocol::Params::new(params);
                let id = p.string("id")?;
                self.profiles.delete(&id).map_err(|e| err(error_codes::BAD_REQUEST, e))?;
                Ok(json!({ "deleted": id }))
            }
            methods::PROFILES_APPLY => {
                let p = crate::protocol::Params::new(params);
                let id = p.string("id")?;
                let start = p.bool_or("start", true);
                let override_config: Option<EngineConfig> = p.optional_deserialize("override_config")?;
                let list = self.devices_snapshot();
                let profile = self.profiles.get(&id, &list).ok_or_else(|| err(error_codes::NOT_FOUND, format!("Profile '{id}' was not found.")))?;
                let config = override_config.unwrap_or_else(|| profile.config.clone());
                let report = crate::validation::validate_config(&config, &list);
                if !report.valid {
                    return Err(RpcError::new(error_codes::VALIDATION_FAILED, "Profile cannot be applied to the current devices.")
                        .with_data(json!({ "report": report, "profile_id": id })));
                }
                self.save_config(&config).map_err(|e| err(error_codes::IO_ERROR, e))?;
                self.engine.set_preview_config(&config, &list);
                self.cancel_recovery();
                if start {
                    if let Err(e) = self.engine.start(&config, &list) {
                        return Err(engine_error_to_rpc(e));
                    }
                }
                let mut applied = profile;
                applied.config = config.clone();
                Ok(json!({
                    "profile": applied,
                    "telemetry": self.engine.snapshot(),
                    "report": report,
                    "config": config,
                }))
            }
            methods::PROFILES_EXPORT => {
                let p = crate::protocol::Params::new(params);
                let id = p.string("id")?;
                let path = p.optional_string("path");
                let list = self.devices_snapshot();
                let (written, content, filename) = self.profiles.export(&id, path.as_deref(), &list).map_err(|e| err(error_codes::BAD_REQUEST, e))?;
                Ok(json!({ "path": written, "content": content, "filename": filename }))
            }
            methods::PROFILES_IMPORT => {
                let p = crate::protocol::Params::new(params);
                let content = p.optional_string("content");
                let path = p.optional_string("path");
                let list = self.devices_snapshot();
                let imported = self.profiles.import(content.as_deref(), path.as_deref(), &list).map_err(|e| err(error_codes::BAD_REQUEST, e))?;
                Ok(serde_json::to_value(imported).map_err(|e| err(error_codes::INTERNAL, e.to_string()))?)
            }
            methods::PREFERENCES_GET => {
                let prefs = self.prefs_snapshot();
                Ok(serde_json::to_value(prefs).map_err(|e| err(error_codes::INTERNAL, e.to_string()))?)
            }
            methods::PREFERENCES_SET => {
                let mut prefs: Preferences = serde_json::from_value(params).map_err(|e| err(error_codes::BAD_REQUEST, format!("invalid preferences: {e}")))?;
                prefs = prefs.sanitize();
                write_toml(&paths::preferences_file(), &prefs).map_err(|e| err(error_codes::IO_ERROR, e))?;
                self.engine.set_xrun_limit(prefs.xrun_history_limit);
                *self.preferences.lock().unwrap_or_else(|e| e.into_inner()) = prefs.clone();
                Ok(serde_json::to_value(prefs).map_err(|e| err(error_codes::INTERNAL, e.to_string()))?)
            }
            methods::AUDIT_RUN => {
                let cfg = self.config_snapshot();
                let list = self.devices_snapshot();
                let telemetry = self.engine.snapshot();
                self.engine.refresh_rtkit();
                let audit = audit::run_audit(&cfg, &list, &telemetry);
                Ok(serde_json::to_value(audit).map_err(|e| err(error_codes::INTERNAL, e.to_string()))?)
            }
            methods::AUDIT_APPLY => {
                let p = crate::protocol::Params::new(params);
                let action = p.string("action")?;
                let cfg = self.config_snapshot();
                let result = audit::apply_action(&action, &cfg);
                if result.ok {
                    self.notice("info", result.message.clone());
                }
                Ok(serde_json::to_value(result).map_err(|e| err(error_codes::INTERNAL, e.to_string()))?)
            }
            methods::DIAGNOSTICS_REPORT => {
                let report = self.build_diagnostic_report();
                Ok(serde_json::to_value(report).map_err(|e| err(error_codes::INTERNAL, e.to_string()))?)
            }
            methods::DIAGNOSTICS_EXPORT => {
                let p = crate::protocol::Params::new(params);
                let path = p.optional_string("path");
                let report = self.build_diagnostic_report();
                let (written, content, filename) = diagnostics::export_markdown(&report, path.as_deref()).map_err(|e| err(error_codes::IO_ERROR, e))?;
                Ok(json!({ "path": written, "content": content, "filename": filename, "report": report }))
            }
            other => Err(err(error_codes::UNKNOWN_METHOD, format!("unknown method '{other}'"))),
        }
        .map(|v| to_value(&v))
    }

    fn build_diagnostic_report(&self) -> crate::system::DiagnosticReport {
        let list = self.devices_snapshot();
        let config = self.config_snapshot();
        let prefs = self.prefs_snapshot();
        self.engine.refresh_rtkit();
        let telemetry = self.engine.snapshot();
        let overview = diagnostics::build_overview(&list, &self.started_at);
        let audit = audit::run_audit(&config, &list, &telemetry);
        diagnostics::build_report(
            &overview,
            &list,
            &telemetry,
            &config,
            &audit,
            &self.engine.xruns(),
            &self.engine.engine_errors(),
            &prefs,
        )
    }

    // ---------------------------------------------------------------------
    // Supervisor task (telemetry, device watch, auto recovery)
    // ---------------------------------------------------------------------

    pub fn spawn_supervisor(self: &Arc<Self>) {
        let daemon = self.clone();
        tokio::spawn(async move {
            let mut last_device_refresh = Instant::now();
            loop {
                if daemon.shutting_down.load(Ordering::Acquire) {
                    break;
                }
                let prefs = daemon.prefs_snapshot();
                let interval = prefs.telemetry_interval_ms.clamp(20, 1000);

                // 1. Device hotplug / capability watch every 2 seconds.
                if last_device_refresh.elapsed() >= Duration::from_secs(2) {
                    last_device_refresh = Instant::now();
                    let changed = daemon.refresh_devices();
                    if changed {
                        let list = daemon.devices_snapshot();
                        let _ = daemon.events.send(ServerMessage::event(
                            "devices.changed",
                            serde_json::to_value(&list).unwrap_or(Value::Null),
                        ));
                        // Disconnection while running: stop cleanly, then recover.
                        if daemon.engine.is_running() {
                            let cfg = daemon.config_snapshot();
                            let missing: Vec<String> = cfg
                                .selected_device_ids()
                                .into_iter()
                                .filter(|id| list.find(id).is_none())
                                .collect();
                            if !missing.is_empty() {
                                let names: Vec<String> = missing
                                    .iter()
                                    .map(|id| {
                                        list.devices
                                            .iter()
                                            .find(|d| &d.id == id)
                                            .map(|d| d.name.clone())
                                            .unwrap_or_else(|| id.clone())
                                    })
                                    .collect();
                                let msg = format!("Audio device disconnected while running: {}", missing.join(", "));
                                let _ = daemon.engine.stop();
                                for id in &missing {
                                    let _ = daemon.engine.log_event(XrunKind::Disconnect, Some(id.clone()), None, msg.clone());
                                }
                                daemon.engine.set_last_error(Some(msg.clone()));
                                let _ = names;
                                daemon.notice("error", msg.clone());
                                daemon.schedule_recovery(&msg);
                            }
                        }
                    }
                }

                // 2. Unexpected worker failures.
                if let Some(msg) = daemon.engine.poll_failure() {
                    daemon.engine.set_last_error(Some(msg.clone()));
                    daemon.notice("error", format!("Audio engine failed: {msg}"));
                    if !daemon.schedule_recovery(&msg) {
                        let _ = daemon.engine.log_event(XrunKind::Engine, None, None, format!("Engine stopped after failure: {msg}"));
                    }
                }

                // 3. Automatic recovery state machine.
                let due = {
                    let rec = daemon.recovery.lock().unwrap_or_else(|e| e.into_inner());
                    rec.active && rec.next_attempt.map(|t| Instant::now() >= t).unwrap_or(false) && !daemon.engine.is_running()
                };
                if due {
                    let (attempt, max_attempts) = {
                        let mut rec = daemon.recovery.lock().unwrap_or_else(|e| e.into_inner());
                        rec.attempts += 1;
                        (rec.attempts, rec.max_attempts.max(1))
                    };
                    // Refresh devices so a reconnected interface is seen.
                    daemon.refresh_devices();
                    let cfg = daemon.config_snapshot();
                    let list = daemon.devices_snapshot();
                    match daemon.engine.start(&cfg, &list) {
                        Ok(()) => {
                            daemon.cancel_recovery();
                            daemon.engine.set_recovering(0, "");
                            daemon.engine.set_last_error(None);
                            let _ = daemon.engine.log_event(
                                XrunKind::Recovery,
                                None,
                                None,
                                format!("Audio engine recovered automatically on attempt {attempt}."),
                            );
                            daemon.notice("info", format!("Audio engine recovered automatically on attempt {attempt}."));
                        }
                        Err(e) => {
                            let msg = e.to_string();
                            if attempt >= max_attempts {
                                daemon.cancel_recovery();
                                daemon.engine.set_recovering(0, "");
                                daemon.engine.set_last_error(Some(format!(
                                    "Automatic recovery stopped after {max_attempts} attempts. Last error: {msg}"
                                )));
                                let _ = daemon.engine.log_event(
                                    XrunKind::Engine,
                                    None,
                                    None,
                                    format!("Automatic recovery stopped after {max_attempts} attempts: {msg}"),
                                );
                                daemon.notice("error", format!("Audio engine could not recover after {max_attempts} attempts: {msg}"));
                            } else {
                                {
                                    let mut rec = daemon.recovery.lock().unwrap_or_else(|e| e.into_inner());
                                    rec.next_attempt = Some(Instant::now() + Duration::from_secs(2));
                                }
                                let note = format!("Recovery attempt {attempt} of {max_attempts} failed: {msg}. Retrying in 2 s.");
                                daemon.engine.set_recovering(attempt + 1, &note);
                                daemon.notice("warning", note);
                            }
                        }
                    }
                }

                // 4. Forward real-time XRUN events to subscribed clients.
                for ev in daemon.engine.drain_rt_events() {
                    if let Ok(v) = serde_json::to_value(&ev) {
                        let _ = daemon.events.send(ServerMessage::event("xrun", v));
                    }
                }

                // 5. Push telemetry only when somebody is listening.
                if daemon.events.receiver_count() > 0 {
                    let telemetry = daemon.engine.snapshot();
                    if let Ok(v) = serde_json::to_value(&telemetry) {
                        let _ = daemon.events.send(ServerMessage::event("telemetry", v));
                    }
                }

                tokio::time::sleep(Duration::from_millis(interval)).await;
            }
        });
    }
}

/// Helper used by tests/main to describe a device for logs.
#[allow(dead_code)]
pub fn device_label(d: &AudioDevice) -> String {
    format!("{} [{}]", d.name, d.backend.label())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn signature_changes_when_device_list_changes() {
        let a = DeviceList::default();
        let mut b = a.clone();
        assert_eq!(device_signature(&a), device_signature(&b));
        b.devices.push(AudioDevice {
            id: "x".into(),
            backend: BackendKind::PipeWire,
            kind: crate::device::DeviceKind::Usb,
            name: "X".into(),
            description: String::new(),
            manufacturer: None,
            connection: "USB".into(),
            bus_path: None,
            alsa_card: None,
            alsa_device: None,
            input_channels: 0,
            output_channels: 2,
            sample_rates: vec![48_000],
            input_sample_rates: vec![],
            output_sample_rates: vec![48_000],
            formats: vec![],
            input_formats: vec![],
            output_formats: vec![],
            buffer_sizes: vec![256],
            status: crate::device::DeviceStatus::Available,
            status_detail: None,
            current_sample_rate: None,
            current_buffer_frames: None,
            is_default: false,
            duplex: false,
            clock_domain: "pipewire:graph".into(),
            input_node: None,
            output_node: None,
            note: None,
        });
        assert_ne!(device_signature(&a), device_signature(&b));
    }
}
