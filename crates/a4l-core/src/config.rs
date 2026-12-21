//! Persistent engine configuration (stored as TOML).

use crate::device::BackendKind;
use crate::routing::{RouteConnection, VirtualDevice};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

/// Complete audio engine configuration. This is what profiles store.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct EngineConfig {
    pub backend: BackendKind,
    /// Ordered list of capture devices. The first entry is the primary input;
    /// further entries are aggregated (requires asynchronous clock handling
    /// unless the devices share a clock domain). Empty means no physical input.
    pub input_devices: Vec<String>,
    /// Ordered list of playback devices. The first entry is the primary output.
    pub output_devices: Vec<String>,
    /// Engine sample rate in Hz.
    pub sample_rate: u32,
    /// Processing period / block size in frames. This is what the UI calls
    /// "buffer size".
    pub buffer_frames: u32,
    /// Number of hardware periods (ALSA buffer_size = buffer_frames * periods).
    pub periods: u32,
    /// User assigned channel names, keyed by channel id (see `routing`).
    pub channel_names: BTreeMap<String, String>,
    pub routing: RoutingConfig,
    pub virtual_devices: Vec<VirtualDevice>,
    pub sync: SyncSettings,
    pub pipewire: PipeWireSettings,
    pub realtime: RealtimeSettings,
}

impl Default for EngineConfig {
    fn default() -> Self {
        Self {
            backend: BackendKind::PipeWire,
            input_devices: Vec::new(),
            output_devices: Vec::new(),
            sample_rate: 48_000,
            buffer_frames: 256,
            periods: 2,
            channel_names: BTreeMap::new(),
            routing: RoutingConfig::default(),
            virtual_devices: Vec::new(),
            sync: SyncSettings::default(),
            pipewire: PipeWireSettings::default(),
            realtime: RealtimeSettings::default(),
        }
    }
}

impl EngineConfig {
    /// All selected physical device ids, inputs first.
    pub fn selected_device_ids(&self) -> Vec<String> {
        let mut ids = self.input_devices.clone();
        for id in &self.output_devices {
            if !ids.contains(id) {
                ids.push(id.clone());
            }
        }
        ids
    }

    pub fn is_aggregated(&self) -> bool {
        self.input_devices.len() > 1 || self.output_devices.len() > 1
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Default)]
#[serde(default)]
pub struct RoutingConfig {
    pub connections: Vec<RouteConnection>,
}

/// Settings for aggregating devices with independent hardware clocks.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct SyncSettings {
    /// Allow aggregating devices that do not share a hardware clock domain.
    /// When disabled, only same-card / graph-clocked combinations are allowed.
    pub allow_async_aggregation: bool,
    /// Enable adaptive resampling (Rubato) for clock drift compensation.
    pub drift_compensation: bool,
    /// Maximum drift the resampler may compensate, in parts per million.
    pub max_drift_ppm: u32,
    /// Target fill level of asynchronous ring buffers, in percent of capacity.
    pub target_fill_percent: u32,
    pub resampler_quality: ResamplerQuality,
}

impl Default for SyncSettings {
    fn default() -> Self {
        Self {
            allow_async_aggregation: true,
            drift_compensation: true,
            max_drift_ppm: 1000,
            target_fill_percent: 50,
            resampler_quality: ResamplerQuality::Balanced,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum ResamplerQuality {
    Fast,
    #[default]
    Balanced,
    High,
}

impl ResamplerQuality {
    pub fn label(self) -> &'static str {
        match self {
            ResamplerQuality::Fast => "Fast",
            ResamplerQuality::Balanced => "Balanced",
            ResamplerQuality::High => "High fidelity",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct PipeWireSettings {
    /// Force the PipeWire graph rate and quantum to match the engine while it
    /// is running. This keeps latency deterministic and avoids hidden graph
    /// resampling. The previous values are restored when the engine stops.
    pub manage_clock: bool,
}

impl Default for PipeWireSettings {
    fn default() -> Self {
        Self { manage_clock: true }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct RealtimeSettings {
    /// Attempt RTKit promotion of the audio threads before falling back to
    /// `sched_setscheduler`. The engine never requires root.
    pub request_rtkit: bool,
    /// Requested SCHED_FIFO priority (1-99).
    pub priority: i32,
}

impl Default for RealtimeSettings {
    fn default() -> Self {
        Self {
            request_rtkit: true,
            priority: 75,
        }
    }
}

/// Daemon-wide preferences (not part of audio profiles).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Preferences {
    /// Start the audio engine when the daemon starts.
    pub auto_start_engine: bool,
    /// Attempt to restart the engine after an unexpected failure or device
    /// disconnection.
    pub auto_recover: bool,
    /// Telemetry push interval in milliseconds (20..1000).
    pub telemetry_interval_ms: u64,
    /// Ask before applying changes that interrupt a running engine.
    pub confirm_restart: bool,
    /// Maximum number of XRUN events kept in the daemon history.
    pub xrun_history_limit: usize,
}

impl Default for Preferences {
    fn default() -> Self {
        Self {
            auto_start_engine: false,
            auto_recover: true,
            telemetry_interval_ms: 50,
            confirm_restart: true,
            xrun_history_limit: 300,
        }
    }
}

impl Preferences {
    pub fn sanitize(mut self) -> Self {
        self.telemetry_interval_ms = self.telemetry_interval_ms.clamp(20, 1000);
        self.xrun_history_limit = self.xrun_history_limit.clamp(20, 1000);
        self
    }
}
