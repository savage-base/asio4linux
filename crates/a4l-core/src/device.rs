//! Audio device model produced by the engine's discovery layer.

use serde::{Deserialize, Serialize};
use std::fmt;
use std::str::FromStr;

/// Audio backend used by the engine.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize, Default)]
pub enum BackendKind {
    #[default]
    #[serde(rename = "pipewire")]
    PipeWire,
    #[serde(rename = "alsa")]
    Alsa,
    #[serde(rename = "jack")]
    Jack,
}

impl BackendKind {
    /// Stable, lowercase identifier used in configuration files and device IDs.
    pub fn key(self) -> &'static str {
        match self {
            BackendKind::PipeWire => "pipewire",
            BackendKind::Alsa => "alsa",
            BackendKind::Jack => "jack",
        }
    }

    /// Name shown in the user interface.
    pub fn label(self) -> &'static str {
        match self {
            BackendKind::PipeWire => "PipeWire",
            BackendKind::Alsa => "ALSA Direct",
            BackendKind::Jack => "JACK",
        }
    }

    pub fn description(self) -> &'static str {
        match self {
            BackendKind::PipeWire => "Native PipeWire graph. Shares hardware with desktop audio, supports virtual devices and multi-device aggregation.",
            BackendKind::Alsa => "Direct kernel ALSA hardware access (hw:). Lowest level path; exclusive access to the selected devices.",
            BackendKind::Jack => "Native JACK client. Uses the JACK server (including PipeWire's JACK implementation) for clocking and routing.",
        }
    }
}

impl fmt::Display for BackendKind {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.label())
    }
}

impl FromStr for BackendKind {
    type Err = String;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        match s.to_ascii_lowercase().as_str() {
            "pipewire" | "pw" => Ok(BackendKind::PipeWire),
            "alsa" => Ok(BackendKind::Alsa),
            "jack" => Ok(BackendKind::Jack),
            other => Err(format!("unknown backend '{other}'")),
        }
    }
}

/// High level classification of a device. The classification is based on
/// metadata reported by ALSA, sysfs and PipeWire; it never changes how the
/// device is accessed.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum DeviceKind {
    Usb,
    Onboard,
    Hdmi,
    Bluetooth,
    Professional,
    Virtual,
    #[default]
    Other,
}

impl DeviceKind {
    pub fn label(self) -> &'static str {
        match self {
            DeviceKind::Usb => "USB audio",
            DeviceKind::Onboard => "Onboard audio",
            DeviceKind::Hdmi => "HDMI audio",
            DeviceKind::Bluetooth => "Bluetooth audio",
            DeviceKind::Professional => "Professional interface",
            DeviceKind::Virtual => "Virtual audio",
            DeviceKind::Other => "Audio device",
        }
    }
}

/// Direction in which a device is used.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ChannelDirection {
    Input,
    Output,
}

impl ChannelDirection {
    pub fn label(self) -> &'static str {
        match self {
            ChannelDirection::Input => "Input",
            ChannelDirection::Output => "Output",
        }
    }
}

/// Current availability of a device.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum DeviceStatus {
    #[default]
    Available,
    /// The device exists but is currently owned by another audio server
    /// (for example PipeWire holding an ALSA `hw:` PCM).
    Busy,
    Unavailable,
    Disconnected,
}

impl DeviceStatus {
    pub fn label(self) -> &'static str {
        match self {
            DeviceStatus::Available => "Available",
            DeviceStatus::Busy => "In use",
            DeviceStatus::Unavailable => "Unavailable",
            DeviceStatus::Disconnected => "Disconnected",
        }
    }
}

/// A logical audio device discovered through a backend.
///
/// For PipeWire, the sink and source nodes that belong to one physical card are
/// merged into a single logical device (`input_node` / `output_node` hold the
/// actual PipeWire node names used to open streams).
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AudioDevice {
    /// Stable id used in configuration, e.g. `pipewire:alsa_card...` or
    /// `alsa:hw:CARD=PCH,DEV=0`. Never a transient PipeWire object id.
    pub id: String,
    pub backend: BackendKind,
    pub kind: DeviceKind,
    pub name: String,
    pub description: String,
    pub manufacturer: Option<String>,
    /// Human readable connection / bus description.
    pub connection: String,
    pub bus_path: Option<String>,
    pub alsa_card: Option<u32>,
    pub alsa_device: Option<u32>,
    pub input_channels: u32,
    pub output_channels: u32,
    /// Union of rates supported on input and output.
    pub sample_rates: Vec<u32>,
    pub input_sample_rates: Vec<u32>,
    pub output_sample_rates: Vec<u32>,
    pub formats: Vec<String>,
    pub input_formats: Vec<String>,
    pub output_formats: Vec<String>,
    pub buffer_sizes: Vec<u32>,
    pub status: DeviceStatus,
    pub status_detail: Option<String>,
    pub current_sample_rate: Option<u32>,
    pub current_buffer_frames: Option<u32>,
    pub is_default: bool,
    pub duplex: bool,
    /// Hardware clock domain. Devices with the same domain share a clock.
    /// Different domains are independent and must be resampled when aggregated.
    pub clock_domain: String,
    /// PipeWire node names (absent for ALSA / JACK devices).
    pub input_node: Option<String>,
    pub output_node: Option<String>,
    pub note: Option<String>,
}

impl AudioDevice {
    pub fn find<'a>(devices: &'a [AudioDevice], id: &str) -> Option<&'a AudioDevice> {
        devices.iter().find(|d| d.id == id)
    }

    pub fn rates_for(&self, direction: ChannelDirection) -> &[u32] {
        match direction {
            ChannelDirection::Input => &self.input_sample_rates,
            ChannelDirection::Output => &self.output_sample_rates,
        }
    }

    pub fn channels_for(&self, direction: ChannelDirection) -> u32 {
        match direction {
            ChannelDirection::Input => self.input_channels,
            ChannelDirection::Output => self.output_channels,
        }
    }

    pub fn supports_rate(&self, direction: ChannelDirection, rate: u32) -> bool {
        self.rates_for(direction).contains(&rate)
    }

    pub fn supports_buffer(&self, frames: u32) -> bool {
        self.buffer_sizes.contains(&frames)
    }

    pub fn is_available(&self) -> bool {
        self.status == DeviceStatus::Available
    }

    pub fn is_virtual(&self) -> bool {
        self.kind == DeviceKind::Virtual
    }
}

/// Availability and version information for one backend.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct BackendInfo {
    pub backend: BackendKind,
    pub available: bool,
    pub version: Option<String>,
    pub summary: String,
    pub detail: Option<String>,
}

/// Live clock settings read from PipeWire metadata.
#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct PipeWireClockInfo {
    pub rate: u32,
    pub quantum: u32,
    pub min_quantum: u32,
    pub max_quantum: u32,
    pub allowed_rates: Vec<u32>,
    pub forced_rate: u32,
    pub forced_quantum: u32,
}

/// Result of a device discovery pass.
#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct DeviceList {
    pub devices: Vec<AudioDevice>,
    pub backends: Vec<BackendInfo>,
    /// RFC 3339 timestamp of this snapshot.
    pub refreshed_at: String,
    pub pipewire_clock: Option<PipeWireClockInfo>,
    pub default_sink: Option<String>,
    pub default_source: Option<String>,
}

impl DeviceList {
    pub fn find(&self, id: &str) -> Option<&AudioDevice> {
        AudioDevice::find(&self.devices, id)
    }

    pub fn backend_info(&self, backend: BackendKind) -> Option<&BackendInfo> {
        self.backends.iter().find(|b| b.backend == backend)
    }
}
