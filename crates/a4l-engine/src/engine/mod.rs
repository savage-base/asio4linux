//! Engine controller: owns the running session, converts RT counters into
//! telemetry, keeps the XRUN history and handles clean startup/shutdown.

mod builder;

use crate::backend_workers::AlsaControl;
use crate::config::EngineConfig;
use crate::device::{BackendKind, DeviceList};
use crate::jack::JackControl;
use crate::pipewire;
use crate::pipewire::worker::PwControl;
pub(crate) use builder::build_idle_summary;
use builder::build_session;
use crate::realtime;
use crate::rt::processor::{RtShared, StreamRole, FAILURE_NONE};
use crate::telemetry::{
    now_rfc3339, AggregationStatus, ChannelMeter, ClockMode, ClockStatus, DeviceRef, EngineStatus,
    EngineTelemetry, HealthStatus, RealtimeStatus, StreamStatus, XrunEvent, XrunKind,
};
use crate::validation::{validate_config, ValidationReport};
use chrono::Utc;
use std::collections::VecDeque;
use std::fmt;
use std::sync::atomic::Ordering;
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::Instant;

#[derive(Debug, Clone)]
pub enum EngineError {
    Validation(ValidationReport),
    Start(String),
    Io(String),
}

impl fmt::Display for EngineError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            EngineError::Validation(r) => write!(f, "configuration is invalid ({} error(s))", r.error_count),
            EngineError::Start(e) => write!(f, "{e}"),
            EngineError::Io(e) => write!(f, "{e}"),
        }
    }
}

impl std::error::Error for EngineError {}

pub(crate) enum WorkerControl {
    Alsa(AlsaControl),
    Pw(PwControl),
    Jack(JackControl),
}

impl WorkerControl {
    pub(crate) fn request_stop(&self) {
        match self {
            WorkerControl::Alsa(c) => c.request_stop(),
            WorkerControl::Pw(c) => c.request_stop(),
            WorkerControl::Jack(c) => c.request_stop(),
        }
    }
}

pub(crate) struct Session {
    pub shared: Arc<RtShared>,
    pub workers: builder::WorkerSet,
    pub config: EngineConfig,
    pub summary: builder::SessionSummary,
    pub started_at: String,
    pub started_instant: Instant,
    /// Previously forced PipeWire clock values to restore on stop.
    pub pw_clock_prev: Option<(u32, u32)>,
    /// PipeWire null sinks created for this session.
    pub virtual_nodes: Vec<String>,
}

struct CpuSampler {
    last_ticks: Option<u64>,
    last_at: Option<Instant>,
    last_percent: f64,
}

impl CpuSampler {
    fn new() -> Self {
        Self { last_ticks: None, last_at: None, last_percent: 0.0 }
    }

    fn sample(&mut self) -> f64 {
        let Some(ticks) = process_cpu_ticks() else {
            self.last_percent = 0.0;
            return 0.0;
        };
        let now = Instant::now();
        let percent = match (self.last_ticks, self.last_at) {
            (Some(prev_ticks), Some(prev_at)) => {
                let dt = now.duration_since(prev_at).as_secs_f64();
                let dticks = ticks.saturating_sub(prev_ticks) as f64;
                // Linux USER_HZ is 100 on all supported architectures.
                if dt > 0.001 {
                    (dticks / 100.0 / dt * 100.0).clamp(0.0, 64_000.0)
                } else {
                    self.last_percent
                }
            }
            _ => 0.0,
        };
        self.last_ticks = Some(ticks);
        self.last_at = Some(now);
        self.last_percent = percent;
        percent
    }
}

/// utime + stime of the whole daemon process, in clock ticks.
fn process_cpu_ticks() -> Option<u64> {
    let stat = std::fs::read_to_string("/proc/self/stat").ok()?;
    let close = stat.rfind(')')?;
    let rest = stat.get(close + 1..)?.trim_start();
    let fields: Vec<&str> = rest.split_whitespace().collect();
    // fields[0] is state (field 3); utime is field 14 -> index 11, stime index 12.
    let utime: u64 = fields.get(11)?.parse().ok()?;
    let stime: u64 = fields.get(12)?.parse().ok()?;
    Some(utime + stime)
}

struct State {
    status: EngineStatus,
    session: Option<Session>,
    /// Summary of the configured (not necessarily running) setup, used for
    /// stopped snapshots and previews.
    idle_summary: Option<builder::SessionSummary>,
    last_error: Option<String>,
    xruns: VecDeque<XrunEvent>,
    xrun_seq: u64,
    xrun_limit: usize,
    engine_errors: Vec<String>,
    started_at: Option<String>,
    started_instant: Option<Instant>,
    recovering: bool,
    recovery_attempt: u32,
    rtkit_available: bool,
    cpu: CpuSampler,
}

impl State {
    fn record_xrun(
        &mut self,
        kind: XrunKind,
        device_id: Option<String>,
        device_name: Option<String>,
        message: String,
        engine_time_secs: Option<f64>,
    ) -> XrunEvent {
        self.xrun_seq = self.xrun_seq.wrapping_add(1);
        let ev = XrunEvent {
            seq: self.xrun_seq,
            timestamp: now_rfc3339(),
            kind,
            device_id,
            device_name,
            message,
            engine_time_secs,
        };
        self.xruns.push_back(ev.clone());
        while self.xruns.len() > self.xrun_limit {
            self.xruns.pop_front();
        }
        ev
    }

    fn push_error(&mut self, msg: String) {
        self.engine_errors.push(format!("{} {msg}", now_rfc3339()));
        let cap = 300usize;
        if self.engine_errors.len() > cap {
            let drop = self.engine_errors.len() - cap;
            self.engine_errors.drain(0..drop);
        }
    }
}

/// Thread-safe control surface for the audio engine. All methods are safe to
/// call from RPC handler tasks; the engine mutex is never taken on the audio
/// callback path.
pub struct EngineController {
    inner: Mutex<State>,
}

impl Default for EngineController {
    fn default() -> Self {
        Self::new()
    }
}

impl EngineController {
    pub fn new() -> Self {
        Self {
            inner: Mutex::new(State {
                status: EngineStatus::Stopped,
                session: None,
                idle_summary: None,
                last_error: None,
                xruns: VecDeque::new(),
                xrun_seq: 0,
                xrun_limit: 300,
                engine_errors: Vec::new(),
                started_at: None,
                started_instant: None,
                recovering: false,
                recovery_attempt: 0,
                rtkit_available: realtime::rtkit_available(),
                cpu: CpuSampler::new(),
            }),
        }
    }

    fn lock(&self) -> MutexGuard<'_, State> {
        self.inner.lock().unwrap_or_else(|e| e.into_inner())
    }

    pub fn refresh_rtkit(&self) {
        let avail = realtime::rtkit_available();
        self.lock().rtkit_available = avail;
    }

    pub fn set_xrun_limit(&self, limit: usize) {
        let mut st = self.lock();
        st.xrun_limit = limit.clamp(20, 1000);
        while st.xruns.len() > st.xrun_limit {
            st.xruns.pop_front();
        }
    }

    /// Update the preview summary shown while the engine is stopped.
    pub fn set_preview_config(&self, config: &EngineConfig, devices: &DeviceList) {
        let mut st = self.lock();
        st.idle_summary = Some(build_idle_summary(config, devices));
    }

    pub fn is_running(&self) -> bool {
        self.lock().session.is_some()
    }

    pub fn status(&self) -> EngineStatus {
        self.lock().status
    }

    pub fn start(&self, config: &EngineConfig, devices: &DeviceList) -> Result<(), EngineError> {
        let report = validate_config(config, devices);
        if !report.valid {
            return Err(EngineError::Validation(report));
        }
        let mut st = self.lock();
        st.idle_summary = Some(build_idle_summary(config, devices));
        if let Some(old) = st.session.take() {
            st.status = EngineStatus::Stopping;
            let errors = stop_session(old);
            for e in errors {
                st.push_error(e);
            }
        }
        st.status = EngineStatus::Starting;
        st.last_error = None;
        st.recovering = false;
        st.recovery_attempt = 0;
        match build_session(config, devices) {
            Ok(session) => {
                st.started_at = Some(session.started_at.clone());
                st.started_instant = Some(session.started_instant);
                st.status = EngineStatus::Running;
                st.session = Some(session);
                Ok(())
            }
            Err(e) => {
                st.status = EngineStatus::Error;
                st.last_error = Some(e.clone());
                st.started_at = None;
                st.started_instant = None;
                st.push_error(format!("Engine start failed: {e}"));
                Err(EngineError::Start(e))
            }
        }
    }

    pub fn stop(&self) -> Result<(), EngineError> {
        let mut st = self.lock();
        st.recovering = false;
        st.recovery_attempt = 0;
        if let Some(session) = st.session.take() {
            st.status = EngineStatus::Stopping;
            let errors = stop_session(session);
            for e in errors {
                st.push_error(e);
            }
        }
        st.status = EngineStatus::Stopped;
        st.started_at = None;
        st.started_instant = None;
        Ok(())
    }

    pub fn shutdown(&self) {
        let _ = self.stop();
    }

    /// Inspect the running session for an unrecoverable backend failure. If
    /// one is found the session is shut down and its message is returned.
    pub fn poll_failure(&self) -> Option<String> {
        let mut st = self.lock();
        let failed = st
            .session
            .as_ref()
            .map(|s| s.shared.failure_code.load(Ordering::Acquire) != FAILURE_NONE)
            .unwrap_or(false);
        if !failed {
            return None;
        }
        let session = st.session.take()?;
        let code = session.shared.failure_code.load(Ordering::Acquire);
        let idx = session.shared.failure_stream.load(Ordering::Acquire);
        let msg = failure_message(&session.shared, code, idx);
        st.status = EngineStatus::Stopping;
        let stop_errors = stop_session(session);
        for e in stop_errors {
            st.push_error(e);
        }
        st.status = EngineStatus::Error;
        st.last_error = Some(msg.clone());
        st.started_at = None;
        st.started_instant = None;
        st.push_error(format!("Engine stopped after failure: {msg}"));
        let _ = st.record_xrun(XrunKind::Disconnect, None, None, msg.clone(), None);
        Some(msg)
    }

    /// Convert queued real-time events into timestamped history records.
    pub fn drain_rt_events(&self) -> Vec<XrunEvent> {
        let mut st = self.lock();
        let Some(shared) = st.session.as_ref().map(|s| s.shared.clone()) else {
            return Vec::new();
        };
        let raw = shared.drain_events();
        if raw.is_empty() {
            return Vec::new();
        }
        let mut out = Vec::with_capacity(raw.len());
        for ev in raw {
            let (device_id, device_name, role) = shared
                .topology
                .streams
                .get(ev.stream_idx)
                .map(|m| (Some(m.device_id.clone()), Some(m.device_name.clone()), Some(m.role)))
                .unwrap_or((None, None, None));
            let role_label = role.map(|r| r.as_str()).unwrap_or("engine");
            let message = match ev.kind {
                XrunKind::Xrun => format!("Hardware XRUN recovered on {role_label} stream"),
                XrunKind::Underrun => format!("Ring buffer underrun on {role_label} stream: missing frames were filled with silence"),
                XrunKind::Overrun => format!("Ring buffer overrun on {role_label} stream: excess frames were dropped"),
                XrunKind::Startup => format!("Asynchronous {role_label} stream was not prefilled within 2 s; startup may contain silence"),
                XrunKind::Disconnect => format!("{role_label} stream stopped unexpectedly"),
                _ => format!("{} on {role_label} stream", ev.kind.label()),
            };
            let rec = st.record_xrun(ev.kind, device_id, device_name, message, Some(ev.engine_time_ms as f64 / 1000.0));
            out.push(rec);
        }
        out
    }

    pub fn xruns(&self) -> Vec<XrunEvent> {
        self.lock().xruns.iter().cloned().collect()
    }

    pub fn engine_errors(&self) -> Vec<String> {
        self.lock().engine_errors.clone()
    }

    /// Record a control-plane event (disconnect, recovery, operator action).
    pub fn log_event(
        &self,
        kind: XrunKind,
        device_id: Option<String>,
        device_name: Option<String>,
        message: impl Into<String>,
    ) -> XrunEvent {
        self.lock().record_xrun(kind, device_id, device_name, message.into(), None)
    }

    /// Update the last error shown while idle (used by the recovery supervisor).
    pub fn set_last_error(&self, msg: Option<String>) {
        let mut st = self.lock();
        st.last_error = msg;
    }

    pub fn set_recovering(&self, attempt: u32, message: &str) {
        let mut st = self.lock();
        st.recovering = attempt > 0;
        st.recovery_attempt = attempt;
        if attempt > 0 && !message.is_empty() {
            st.push_error(message.to_string());
            let _ = st.record_xrun(XrunKind::Recovery, None, None, message.to_string(), None);
        }
    }

    /// Telemetry snapshot. While running this also consumes accumulated meter
    /// peaks (one telemetry reader is expected, normally the daemon's push task).
    pub fn snapshot(&self) -> EngineTelemetry {
        let mut st = self.lock();
        if st.session.is_some() {
            running_telemetry(&mut st)
        } else {
            idle_telemetry(&mut st)
        }
    }
}

fn stop_session(session: Session) -> Vec<String> {
    let Session { shared: _, workers, config: _, summary: _, started_at: _, started_instant: _, pw_clock_prev, virtual_nodes } = session;
    let mut errors = workers.stop_and_join();
    if let Some((rate, quantum)) = pw_clock_prev {
        if let Err(e) = pipewire::restore_clock(rate, quantum) {
            errors.push(format!("Failed to restore PipeWire clock settings: {e}"));
        }
    }
    for node in &virtual_nodes {
        if let Err(e) = pipewire::destroy_virtual_sink(node) {
            errors.push(format!("Failed to destroy virtual PipeWire node '{node}': {e}"));
        }
    }
    errors
}

fn failure_message(shared: &RtShared, code: u32, idx: usize) -> String {
    let stream = shared.topology.streams.get(idx);
    match stream {
        Some(m) => format!(
            "{} stream on '{}' failed (failure code {}). The device may have been disconnected or the PipeWire/JACK graph changed.",
            match m.role {
                StreamRole::Input => "Input",
                StreamRole::Output => "Output",
            },
            m.device_name,
            code
        ),
        None => format!("An audio worker stopped unexpectedly (failure code {code})."),
    }
}

fn policy_name(code: i32) -> &'static str {
    match code & !0x4000_0000 {
        libc::SCHED_FIFO => "SCHED_FIFO",
        libc::SCHED_RR => "SCHED_RR",
        libc::SCHED_OTHER => "SCHED_OTHER",
        libc::SCHED_BATCH => "SCHED_BATCH",
        libc::SCHED_IDLE => "SCHED_IDLE",
        _ => "UNKNOWN",
    }
}

fn idle_telemetry(st: &mut State) -> EngineTelemetry {
    let cpu = st.cpu.sample();
    let mut t = EngineTelemetry::default();
    t.status = st.status;
    t.health = if matches!(st.status, EngineStatus::Error) { HealthStatus::Critical } else { HealthStatus::Idle };
    t.last_error = st.last_error.clone();
    t.recovering = st.recovering;
    t.recovery_attempt = st.recovery_attempt;
    t.cpu_load_percent = 0.0;
    t.rtkit_available_hint(st.rtkit_available);
    if let Some(summary) = st.idle_summary.clone() {
        summary.apply_to(&mut t);
        let (im, om) = summary.zero_meters();
        t.input_meters = im;
        t.output_meters = om;
        t.input_channels = summary.input_channels;
        t.output_channels = summary.output_channels;
    }
    let _ = cpu;
    t
}

trait TelemetryHint {
    fn rtkit_available_hint(&mut self, available: bool);
}

impl TelemetryHint for EngineTelemetry {
    fn rtkit_available_hint(&mut self, available: bool) {
        self.realtime.rtkit_available = available;
    }
}

fn running_telemetry(st: &mut State) -> EngineTelemetry {
    let cpu = st.cpu.sample();
    let rtkit_available = st.rtkit_available;
    let recovering = st.recovering;
    let recovery_attempt = st.recovery_attempt;
    let xrun_limit_ppm = 0u32;
    let _ = xrun_limit_ppm;

    let Some(sess) = st.session.as_ref() else {
        return EngineTelemetry::default();
    };
    let shared = &sess.shared;
    let topo = &shared.topology;
    let sum = &sess.summary;
    let mut t = EngineTelemetry::default();
    t.status = EngineStatus::Running;
    t.backend = Some(topo.backend);
    t.active_input_devices = sum.active_input_devices.clone();
    t.active_output_devices = sum.active_output_devices.clone();
    t.input_channels = sum.input_channels;
    t.output_channels = sum.output_channels;
    t.total_sources = topo.sources.len() as u32;
    t.total_destinations = topo.destinations.len() as u32;
    t.active_routes = topo.active_routes;
    t.sample_rate = Some(topo.sample_rate);
    t.buffer_frames = Some(topo.buffer_frames);
    t.periods = Some(topo.periods);
    t.estimated_block_ms = Some(topo.buffer_frames as f64 / topo.sample_rate as f64 * 1000.0);
    t.estimated_input_latency_ms = sum.estimated_input_latency_ms;
    t.estimated_output_latency_ms = sum.estimated_output_latency_ms;
    t.estimated_roundtrip_latency_ms = sum.estimated_roundtrip_latency_ms;
    t.reported_input_latency_ms = shared.reported_latency_ms(StreamRole::Input);
    t.reported_output_latency_ms = shared.reported_latency_ms(StreamRole::Output);
    t.xruns = shared.total_xruns();
    t.underruns = shared.total_underruns();
    t.overruns = shared.total_overruns();
    t.dropouts = t.xruns + t.underruns + t.overruns;
    t.dsp_load_percent = shared.dsp_load_percent();
    t.cpu_load_percent = cpu;

    // Real-time scheduling status (observed, never assumed).
    let realtime = match topo.backend {
        BackendKind::PipeWire => {
            if shared.cb_sched_observed.load(Ordering::Acquire) {
                let code = (shared.cb_sched_policy.load(Ordering::Relaxed) as i32) & !0x4000_0000;
                let prio = shared.cb_sched_priority.load(Ordering::Relaxed) as i32;
                let policy = policy_name(code).to_string();
                let active = code == libc::SCHED_FIFO || code == libc::SCHED_RR;
                RealtimeStatus {
                    rtkit_available,
                    active,
                    priority: prio,
                    policy: policy.clone(),
                    method: "pipewire-data-loop".to_string(),
                    note: Some(if active {
                        format!("PipeWire's real-time data-loop thread is running with {policy} priority {prio}.")
                    } else {
                        "PipeWire's data-loop thread is not running with real-time priority. PipeWire (via RTKit) usually promotes it when allowed; check the optimisation audit.".to_string()
                    }),
                }
            } else {
                RealtimeStatus {
                    rtkit_available,
                    active: false,
                    priority: 0,
                    policy: "pending".to_string(),
                    method: "pipewire-data-loop".to_string(),
                    note: Some("Waiting for the first PipeWire graph cycle to observe the data-loop thread policy.".to_string()),
                }
            }
        }
        _ => shared.rt_status(),
    };
    t.realtime = realtime;

    // Clock and stream status.
    let mut clocks: Vec<ClockStatus> = Vec::with_capacity(topo.streams.len());
    let mut streams: Vec<StreamStatus> = Vec::with_capacity(topo.streams.len());
    let mut warnings: Vec<String> = sum.warnings.clone();
    for m in &topo.streams {
        let c = &shared.counters[m.idx];
        let xr = c.xruns.load(Ordering::Relaxed);
        let un = c.underruns.load(Ordering::Relaxed);
        let ov = c.overruns.load(Ordering::Relaxed);
        let drift = f32::from_bits(c.drift_ppm_bits.load(Ordering::Relaxed)) as f64;
        let cap = c.ring_capacity.load(Ordering::Relaxed) as usize;
        let fill = c.ring_fill.load(Ordering::Relaxed) as usize;
        let fill_pct = if cap > 0 { Some((fill as f64 / cap as f64 * 100.0).clamp(0.0, 100.0)) } else { None };
        let counter_locked = c.locked.load(Ordering::Relaxed);
        let unstable = c.unstable.load(Ordering::Relaxed);
        let mode = match topo.backend {
            BackendKind::PipeWire => ClockMode::PipeWireGraph,
            BackendKind::Jack => ClockMode::JackGraph,
            BackendKind::Alsa => {
                if m.is_master {
                    ClockMode::Master
                } else if m.resampled {
                    ClockMode::AsyncResampled
                } else {
                    ClockMode::SharedClock
                }
            }
        };
        let locked = match mode {
            ClockMode::AsyncResampled => counter_locked && !unstable,
            // Master callbacks and JACK/shared-clock streams are inherently
            // synchronous. PipeWire non-master streams use adaptive
            // resampling, so their lock state comes from the drift controller.
            ClockMode::PipeWireGraph => !unstable && (m.is_master || counter_locked),
            ClockMode::SharedClock | ClockMode::Master | ClockMode::JackGraph => !unstable,
        };
        let note = match mode {
            ClockMode::AsyncResampled => {
                if unstable {
                    let msg = format!(
                        "{}: clock drift exceeds the ±{} ppm compensation range; aggregation is not reliable.",
                        m.device_name, sess.config.sync.max_drift_ppm
                    );
                    if !warnings.contains(&msg) {
                        warnings.push(msg.clone());
                    }
                    Some(msg)
                } else if !locked {
                    Some("Acquiring drift lock…".to_string())
                } else {
                    Some("Drift lock active".to_string())
                }
            }
            ClockMode::PipeWireGraph => {
                if m.is_master {
                    Some("Clocked by the PipeWire graph".to_string())
                } else if unstable {
                    let msg = format!(
                        "{}: clock drift exceeds the ±{} ppm compensation range; aggregation is not reliable.",
                        m.device_name, sess.config.sync.max_drift_ppm
                    );
                    if !warnings.contains(&msg) {
                        warnings.push(msg.clone());
                    }
                    Some(msg)
                } else if !locked {
                    Some("Clocked by PipeWire · acquiring drift lock…".to_string())
                } else {
                    Some("Clocked by PipeWire · adaptive drift lock active".to_string())
                }
            }
            ClockMode::JackGraph => Some("Clocked by the JACK server".to_string()),
            ClockMode::SharedClock => Some("Shares the master device's hardware clock domain".to_string()),
            ClockMode::Master => Some("Engine clock master".to_string()),
        };
        clocks.push(ClockStatus {
            device_id: m.device_id.clone(),
            device_name: m.device_name.clone(),
            role: m.role.as_str().to_string(),
            clock_domain: m.clock_domain.clone(),
            mode,
            drift_ppm: drift,
            ring_fill_percent: fill_pct,
            locked,
            note: note.clone(),
        });
        streams.push(StreamStatus {
            role: m.role.as_str().to_string(),
            device_id: m.device_id.clone(),
            device_name: m.device_name.clone(),
            channels: m.channels,
            sample_rate: topo.sample_rate,
            buffer_frames: topo.buffer_frames,
            is_master: m.is_master,
            async_clock: m.async_clock,
            resampled: m.resampled,
            drift_ppm: drift,
            ring_fill_percent: fill_pct.unwrap_or(0.0),
            xruns: xr,
            underruns: un,
            overruns: ov,
            node_name: m.node_name.clone(),
        });
    }
    t.streams = streams;
    t.clocks = clocks;

    let any_unstable = t
        .clocks
        .iter()
        .any(|c| c.note.as_deref().map(|n| n.contains("not reliable")).unwrap_or(false));
    let unlocked_count = t.clocks.iter().filter(|c| !c.locked).count();
    let any_unlocked = unlocked_count > 0;
    let mut aggregation = sum.aggregation.clone();
    aggregation.locked = !any_unstable && !any_unlocked;
    if any_unstable {
        let msg = format!(
            "Clock synchronisation is not reliable: at least one asynchronous stream exceeded the ±{} ppm drift compensation range.",
            sess.config.sync.max_drift_ppm
        );
        if !aggregation.notes.contains(&msg) {
            aggregation.notes.push(msg);
        }
    } else if any_unlocked {
        let msg = format!(
            "Drift controllers are acquiring lock on {unlocked_count} asynchronous stream{}; lock normally establishes within about a second of stable audio.",
            if unlocked_count == 1 { "" } else { "s" }
        );
        if !aggregation.notes.contains(&msg) {
            aggregation.notes.push(msg);
        }
    }
    t.aggregation = aggregation;
    t.backend_detail = sum.backend_detail.clone();
    t.warnings = warnings;

    // Meters.
    let meters = shared.read_meters();
    let mk = |channels: &[crate::routing::ChannelInfo], values: &[(f32, f32, f32)]| -> Vec<ChannelMeter> {
        channels
            .iter()
            .enumerate()
            .map(|(i, ch)| {
                let (peak, rms, hold) = values.get(i).copied().unwrap_or((0.0, 0.0, 0.0));
                ChannelMeter {
                    id: ch.id.clone(),
                    name: ch.name.clone(),
                    device_name: ch.device_name.clone(),
                    peak,
                    rms,
                    peak_hold: hold,
                    clipping: peak >= 0.999,
                }
            })
            .collect()
    };
    t.input_meters = mk(&topo.sources, &meters.sources);
    t.output_meters = mk(&topo.destinations, &meters.destinations);

    t.last_error = st.last_error.clone();
    t.started_at = Some(sess.started_at.clone());
    t.uptime_secs = sess.started_instant.elapsed().as_secs_f64();
    t.recovering = recovering;
    t.recovery_attempt = recovery_attempt;

    t.health = if any_unstable {
        HealthStatus::Critical
    } else if t.dropouts > 0 || !t.realtime.active || !t.warnings.is_empty() || recovering || any_unlocked {
        HealthStatus::Degraded
    } else {
        HealthStatus::Healthy
    };
    let _ = (Utc::now(), xrun_limit_ppm);
    t
}

/// Convenience for diagnostics: true when `KIND` is an XRUN-ish event.
pub fn is_dropout_kind(kind: &XrunKind) -> bool {
    matches!(kind, XrunKind::Xrun | XrunKind::Underrun | XrunKind::Overrun | XrunKind::Dropout)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn controller_starts_stopped_and_handles_invalid_config() {
        let c = EngineController::new();
        assert_eq!(c.status(), EngineStatus::Stopped);
        let t = c.snapshot();
        assert_eq!(t.status, EngineStatus::Stopped);
        let devices = DeviceList::default();
        let cfg = EngineConfig::default();
        let err = c.start(&cfg, &devices).unwrap_err();
        assert!(matches!(err, EngineError::Validation(_)));
        assert!(c.stop().is_ok());
        assert_eq!(c.status(), EngineStatus::Stopped);
    }

    #[test]
    fn cpu_sampler_returns_sane_values() {
        let mut s = CpuSampler::new();
        let _ = s.sample();
        std::thread::sleep(std::time::Duration::from_millis(20));
        let v = s.sample();
        assert!(v.is_finite() && v >= 0.0);
    }
}
