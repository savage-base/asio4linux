//! Live engine state, telemetry and event records.

use crate::device::BackendKind;
use chrono::{SecondsFormat, Utc};
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum EngineStatus {
    #[default]
    Stopped,
    Starting,
    Running,
    Stopping,
    Error,
}

impl EngineStatus {
    pub fn label(self) -> &'static str {
        match self {
            EngineStatus::Stopped => "Stopped",
            EngineStatus::Starting => "Starting",
            EngineStatus::Running => "Running",
            EngineStatus::Stopping => "Stopping",
            EngineStatus::Error => "Error",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum HealthStatus {
    #[default]
    Idle,
    Healthy,
    Degraded,
    Critical,
}

/// Real-time scheduling state of the audio worker threads.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct RealtimeStatus {
    pub rtkit_available: bool,
    pub active: bool,
    pub priority: i32,
    pub policy: String,
    pub method: String,
    pub note: Option<String>,
}

impl Default for RealtimeStatus {
    fn default() -> Self {
        Self {
            rtkit_available: false,
            active: false,
            priority: 0,
            policy: "SCHED_OTHER".to_string(),
            method: "none".to_string(),
            note: None,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ClockMode {
    /// Drives the engine and the hardware callbacks directly.
    Master,
    /// Independent hardware clock, adaptively resampled to the engine clock.
    AsyncResampled,
    /// Same hardware clock domain as the master (e.g. another PCM on the same card).
    SharedClock,
    /// Clocked by the PipeWire graph. All engine streams share the graph clock.
    #[serde(rename = "pipewire_graph")]
    PipeWireGraph,
    /// Clocked by the JACK server.
    JackGraph,
}

impl ClockMode {
    pub fn label(self) -> &'static str {
        match self {
            ClockMode::Master => "Master clock",
            ClockMode::AsyncResampled => "Async · resampled",
            ClockMode::SharedClock => "Shared clock",
            ClockMode::PipeWireGraph => "PipeWire graph clock",
            ClockMode::JackGraph => "JACK graph clock",
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ClockStatus {
    pub device_id: String,
    pub device_name: String,
    pub role: String,
    pub clock_domain: String,
    pub mode: ClockMode,
    /// Measured/estimated drift relative to the master clock, in ppm.
    pub drift_ppm: f64,
    pub ring_fill_percent: Option<f64>,
    pub locked: bool,
    pub note: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum AggregationMode {
    #[default]
    Single,
    SharedClock,
    #[serde(rename = "pipewire_graph")]
    PipeWireGraph,
    JackGraph,
    AsyncResampled,
    Timer,
}

impl AggregationMode {
    pub fn label(self) -> &'static str {
        match self {
            AggregationMode::Single => "Single device",
            AggregationMode::SharedClock => "Shared hardware clock",
            AggregationMode::PipeWireGraph => "PipeWire graph clock",
            AggregationMode::JackGraph => "JACK graph clock",
            AggregationMode::AsyncResampled => "Asynchronous · adaptive resampling",
            AggregationMode::Timer => "Virtual clock (timer master)",
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct AggregationStatus {
    pub mode: AggregationMode,
    pub locked: bool,
    pub notes: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct DeviceRef {
    pub id: String,
    pub name: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct ChannelMeter {
    pub id: String,
    pub name: String,
    pub device_name: String,
    /// Peak level of the last processed block (linear, 0..1+).
    pub peak: f32,
    /// RMS level of the last processed block (linear).
    pub rms: f32,
    /// Decaying peak hold (linear).
    pub peak_hold: f32,
    /// True when the signal is at or beyond full scale.
    pub clipping: bool,
}

/// Per-stream information, useful for the performance monitor and diagnostics.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct StreamStatus {
    pub role: String,
    pub device_id: String,
    pub device_name: String,
    pub channels: u32,
    pub sample_rate: u32,
    pub buffer_frames: u32,
    pub is_master: bool,
    pub async_clock: bool,
    pub resampled: bool,
    pub drift_ppm: f64,
    pub ring_fill_percent: f64,
    pub xruns: u64,
    pub underruns: u64,
    pub overruns: u64,
    pub node_name: Option<String>,
}

/// Complete telemetry snapshot pushed to control clients.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct EngineTelemetry {
    pub status: EngineStatus,
    pub health: HealthStatus,
    pub backend: Option<BackendKind>,
    pub active_input_devices: Vec<DeviceRef>,
    pub active_output_devices: Vec<DeviceRef>,
    pub input_channels: u32,
    pub output_channels: u32,
    pub total_sources: u32,
    pub total_destinations: u32,
    pub active_routes: u32,
    pub sample_rate: Option<u32>,
    pub buffer_frames: Option<u32>,
    pub periods: Option<u32>,
    /// Duration of one processing block in milliseconds.
    pub estimated_block_ms: Option<f64>,
    /// Estimate: buffer_frames * periods / sample_rate per direction, plus
    /// asynchronous ring target latency when aggregation requires it.
    pub estimated_input_latency_ms: Option<f64>,
    pub estimated_output_latency_ms: Option<f64>,
    pub estimated_roundtrip_latency_ms: Option<f64>,
    /// Actual delay reported by the backend (ALSA delay, PipeWire pw_time,
    /// JACK port latency) where available. Never synthesised from the buffer
    /// configuration.
    pub reported_input_latency_ms: Option<f64>,
    pub reported_output_latency_ms: Option<f64>,
    pub xruns: u64,
    pub underruns: u64,
    pub overruns: u64,
    pub dropouts: u64,
    pub dsp_load_percent: f64,
    pub cpu_load_percent: f64,
    pub realtime: RealtimeStatus,
    pub clocks: Vec<ClockStatus>,
    pub aggregation: AggregationStatus,
    pub input_meters: Vec<ChannelMeter>,
    pub output_meters: Vec<ChannelMeter>,
    pub streams: Vec<StreamStatus>,
    pub last_error: Option<String>,
    pub warnings: Vec<String>,
    pub started_at: Option<String>,
    pub uptime_secs: f64,
    /// Set while automatic recovery is in progress.
    pub recovering: bool,
    pub recovery_attempt: u32,
    pub backend_detail: Option<String>,
}

impl Default for EngineTelemetry {
    fn default() -> Self {
        Self {
            status: EngineStatus::Stopped,
            health: HealthStatus::Idle,
            backend: None,
            active_input_devices: Vec::new(),
            active_output_devices: Vec::new(),
            input_channels: 0,
            output_channels: 0,
            total_sources: 0,
            total_destinations: 0,
            active_routes: 0,
            sample_rate: None,
            buffer_frames: None,
            periods: None,
            estimated_block_ms: None,
            estimated_input_latency_ms: None,
            estimated_output_latency_ms: None,
            estimated_roundtrip_latency_ms: None,
            reported_input_latency_ms: None,
            reported_output_latency_ms: None,
            xruns: 0,
            underruns: 0,
            overruns: 0,
            dropouts: 0,
            dsp_load_percent: 0.0,
            cpu_load_percent: 0.0,
            realtime: RealtimeStatus::default(),
            clocks: Vec::new(),
            aggregation: AggregationStatus::default(),
            input_meters: Vec::new(),
            output_meters: Vec::new(),
            streams: Vec::new(),
            last_error: None,
            warnings: Vec::new(),
            started_at: None,
            uptime_secs: 0.0,
            recovering: false,
            recovery_attempt: 0,
            backend_detail: None,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum XrunKind {
    Xrun,
    Underrun,
    Overrun,
    Dropout,
    Disconnect,
    Recovery,
    Startup,
    Engine,
    Clock,
}

impl XrunKind {
    pub fn label(&self) -> &'static str {
        match self {
            XrunKind::Xrun => "XRUN",
            XrunKind::Underrun => "Underrun",
            XrunKind::Overrun => "Overrun",
            XrunKind::Dropout => "Dropout",
            XrunKind::Disconnect => "Disconnect",
            XrunKind::Recovery => "Recovery",
            XrunKind::Startup => "Startup",
            XrunKind::Engine => "Engine",
            XrunKind::Clock => "Clock",
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct XrunEvent {
    pub seq: u64,
    /// RFC 3339 local timestamp with millisecond precision.
    pub timestamp: String,
    pub kind: XrunKind,
    pub device_id: Option<String>,
    pub device_name: Option<String>,
    pub message: String,
    /// Seconds since the engine started, when the event originated in the RT path.
    pub engine_time_secs: Option<f64>,
}

pub fn now_rfc3339() -> String {
    Utc::now().to_rfc3339_opts(SecondsFormat::Millis, true)
}
