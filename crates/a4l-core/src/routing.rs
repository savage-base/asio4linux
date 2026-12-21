//! Routing, channel and virtual device primitives.

use crate::config::EngineConfig;
use crate::device::{AudioDevice, ChannelDirection, DeviceList};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

/// A single connection in the routing matrix.
///
/// `source` and `destination` are channel ids produced by [`derive_channels`].
/// Connections may fan out (one source to many destinations) or mix down (many
/// sources into one destination).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct RouteConnection {
    pub source: String,
    pub destination: String,
    /// Linear gain expressed in decibels, -60..=+12 dB.
    #[serde(default)]
    pub gain_db: f32,
    #[serde(default = "default_true")]
    pub enabled: bool,
}

fn default_true() -> bool {
    true
}

impl RouteConnection {
    pub fn linear_gain(&self) -> f32 {
        if self.enabled {
            10.0_f32.powf(self.gain_db.clamp(-60.0, 12.0) / 20.0)
        } else {
            0.0
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum VirtualKind {
    /// Applications play into this node; the engine captures it as a source.
    Input,
    /// The engine plays into this node; applications capture its monitor.
    Output,
}

impl VirtualKind {
    pub fn label(self) -> &'static str {
        match self {
            VirtualKind::Input => "Virtual Input",
            VirtualKind::Output => "Virtual Output",
        }
    }

    pub fn description(self) -> &'static str {
        match self {
            VirtualKind::Input => "Applications send audio into the ASIO4LINUX routing environment through this PipeWire node.",
            VirtualKind::Output => "Applications receive audio from the routing environment by capturing this PipeWire node.",
        }
    }
}

/// A PipeWire-backed virtual audio device.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct VirtualDevice {
    /// Stable identifier `[a-z0-9_-]`, also determines the PipeWire node name.
    pub id: String,
    pub name: String,
    pub kind: VirtualKind,
    /// 1..=8 channels.
    pub channels: u32,
    #[serde(default = "default_true")]
    pub enabled: bool,
}

impl VirtualDevice {
    /// PipeWire node name used for the underlying null sink.
    pub fn node_name(&self) -> String {
        format!("a4l_v_{}", sanitize_id(&self.id))
    }

    /// PipeWire description shown to other applications.
    pub fn node_description(&self) -> String {
        match self.kind {
            VirtualKind::Input => format!("ASIO4LINUX Virtual Input: {}", self.name),
            VirtualKind::Output => format!("ASIO4LINUX Virtual Output: {}", self.name),
        }
    }
}

pub fn sanitize_id(raw: &str) -> String {
    let mut out = String::new();
    let mut last_sep = false;
    for ch in raw.chars() {
        if ch.is_ascii_alphanumeric() {
            out.push(ch.to_ascii_lowercase());
            last_sep = false;
        } else if !last_sep && !out.is_empty() {
            out.push('_');
            last_sep = true;
        }
    }
    while out.ends_with('_') {
        out.pop();
    }
    if out.is_empty() {
        "virtual".to_string()
    } else {
        out
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ChannelSide {
    /// Can be used as a routing source (physical or virtual input).
    Source,
    /// Can be used as a routing destination (physical or virtual output).
    Destination,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ChannelKind {
    PhysicalInput,
    PhysicalOutput,
    VirtualInput,
    VirtualOutput,
}

impl ChannelKind {
    pub fn side(self) -> ChannelSide {
        match self {
            ChannelKind::PhysicalInput | ChannelKind::VirtualInput => ChannelSide::Source,
            ChannelKind::PhysicalOutput | ChannelKind::VirtualOutput => ChannelSide::Destination,
        }
    }

    pub fn is_virtual(self) -> bool {
        matches!(self, ChannelKind::VirtualInput | ChannelKind::VirtualOutput)
    }
}

/// One routable audio channel.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ChannelInfo {
    pub id: String,
    /// Effective name (user override or generated default).
    pub name: String,
    pub default_name: String,
    pub side: ChannelSide,
    pub kind: ChannelKind,
    pub device_id: Option<String>,
    pub device_name: String,
    /// Zero-based channel index on the owning device / virtual node.
    pub channel_index: u32,
    /// Total channels on the owning device / virtual node.
    pub channel_count: u32,
    /// Id of the paired channel for stereo pairs (1-based even/odd channels).
    pub paired_with: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct ChannelLayout {
    pub sources: Vec<ChannelInfo>,
    pub destinations: Vec<ChannelInfo>,
}

impl ChannelLayout {
    pub fn source_index(&self, id: &str) -> Option<usize> {
        self.sources.iter().position(|c| c.id == id)
    }

    pub fn dest_index(&self, id: &str) -> Option<usize> {
        self.destinations.iter().position(|c| c.id == id)
    }

    pub fn all(&self) -> impl Iterator<Item = &ChannelInfo> {
        self.sources.iter().chain(self.destinations.iter())
    }
}

pub fn physical_input_id(device_id: &str, index: u32) -> String {
    format!("in:{device_id}:{index}")
}

pub fn physical_output_id(device_id: &str, index: u32) -> String {
    format!("out:{device_id}:{index}")
}

pub fn virtual_input_id(device_id: &str, index: u32) -> String {
    format!("vin:{device_id}:{index}")
}

pub fn virtual_output_id(device_id: &str, index: u32) -> String {
    format!("vout:{device_id}:{index}")
}

/// Format a 1-based channel position as a familiar hardware label.
pub fn channel_position_label(index_zero_based: u32, total: u32) -> String {
    if total == 1 {
        return "Mono".to_string();
    }
    if total == 2 {
        return match index_zero_based {
            0 => "Left".to_string(),
            _ => "Right".to_string(),
        };
    }
    match index_zero_based {
        0 => "Ch 1".to_string(),
        1 => "Ch 2".to_string(),
        2 => "Ch 3".to_string(),
        3 => "Ch 4".to_string(),
        4 => "Ch 5".to_string(),
        5 => "Ch 6".to_string(),
        6 => "Ch 7".to_string(),
        7 => "Ch 8".to_string(),
        n => format!("Ch {}", n + 1),
    }
}

fn push_physical(
    out: &mut Vec<ChannelInfo>,
    device: &AudioDevice,
    index: u32,
    total: u32,
    direction: ChannelDirection,
    overrides: &BTreeMap<String, String>,
) {
    let (id, kind, prefix, side) = match direction {
        ChannelDirection::Input => (
            physical_input_id(&device.id, index),
            ChannelKind::PhysicalInput,
            "In",
            ChannelSide::Source,
        ),
        ChannelDirection::Output => (
            physical_output_id(&device.id, index),
            ChannelKind::PhysicalOutput,
            "Out",
            ChannelSide::Destination,
        ),
    };
    let default_name = format!("{} · {} {}", device.name, prefix, index + 1);
    let name = overrides
        .get(&id)
        .filter(|s| !s.trim().is_empty())
        .cloned()
        .unwrap_or_else(|| default_name.clone());
    let paired_index = if index % 2 == 0 { index + 1 } else { index - 1 };
    let paired_with = if paired_index < total {
        Some(match direction {
            ChannelDirection::Input => physical_input_id(&device.id, paired_index),
            ChannelDirection::Output => physical_output_id(&device.id, paired_index),
        })
    } else {
        None
    };
    out.push(ChannelInfo {
        id,
        name,
        default_name,
        side,
        kind,
        device_id: Some(device.id.clone()),
        device_name: device.name.clone(),
        channel_index: index,
        channel_count: total,
        paired_with,
    });
}

/// Derive the routable source and destination channels for a configuration.
/// Unknown devices contribute no channels.
pub fn derive_channels(config: &EngineConfig, devices: &[AudioDevice]) -> ChannelLayout {
    let mut layout = ChannelLayout::default();

    for device_id in &config.input_devices {
        let Some(device) = devices.iter().find(|d| &d.id == device_id) else {
            continue;
        };
        let total = device.input_channels;
        for index in 0..total {
            push_physical(
                &mut layout.sources,
                device,
                index,
                total,
                ChannelDirection::Input,
                &config.channel_names,
            );
        }
    }

    for vdev in config
        .virtual_devices
        .iter()
        .filter(|v| v.enabled && v.kind == VirtualKind::Input)
    {
        let channels = vdev.channels.clamp(1, 64);
        for index in 0..channels {
            let id = virtual_input_id(&vdev.id, index);
            let kind = ChannelKind::VirtualInput;
            let default_name = format!("{} · In {}", vdev.name, index + 1);
            let name = config
                .channel_names
                .get(&id)
                .filter(|s| !s.trim().is_empty())
                .cloned()
                .unwrap_or_else(|| default_name.clone());
            let paired_index = if index % 2 == 0 { index + 1 } else { index - 1 };
            let paired_with = if paired_index < channels {
                Some(virtual_input_id(&vdev.id, paired_index))
            } else {
                None
            };
            layout.sources.push(ChannelInfo {
                id,
                name,
                default_name,
                side: ChannelSide::Source,
                kind,
                device_id: Some(vdev.id.clone()),
                device_name: vdev.name.clone(),
                channel_index: index,
                channel_count: channels,
                paired_with,
            });
        }
    }

    for device_id in &config.output_devices {
        let Some(device) = devices.iter().find(|d| &d.id == device_id) else {
            continue;
        };
        let total = device.output_channels;
        for index in 0..total {
            push_physical(
                &mut layout.destinations,
                device,
                index,
                total,
                ChannelDirection::Output,
                &config.channel_names,
            );
        }
    }

    for vdev in config
        .virtual_devices
        .iter()
        .filter(|v| v.enabled && v.kind == VirtualKind::Output)
    {
        let channels = vdev.channels.clamp(1, 64);
        for index in 0..channels {
            let id = virtual_output_id(&vdev.id, index);
            let default_name = format!("{} · Out {}", vdev.name, index + 1);
            let name = config
                .channel_names
                .get(&id)
                .filter(|s| !s.trim().is_empty())
                .cloned()
                .unwrap_or_else(|| default_name.clone());
            let paired_index = if index % 2 == 0 { index + 1 } else { index - 1 };
            let paired_with = if paired_index < channels {
                Some(virtual_output_id(&vdev.id, paired_index))
            } else {
                None
            };
            layout.destinations.push(ChannelInfo {
                id,
                name,
                default_name,
                side: ChannelSide::Destination,
                kind: ChannelKind::VirtualOutput,
                device_id: Some(vdev.id.clone()),
                device_name: vdev.name.clone(),
                channel_index: index,
                channel_count: channels,
                paired_with,
            });
        }
    }

    layout
}

/// Convenience used by profiles and built-in templates.
pub fn find_default_output(devices: &DeviceList) -> Option<&AudioDevice> {
    let pw = devices
        .devices
        .iter()
        .filter(|d| d.backend == crate::device::BackendKind::PipeWire && d.output_channels > 0);
    if let Some(default_sink) = &devices.default_sink {
        if let Some(dev) = pw
            .clone()
            .find(|d| d.output_node.as_deref() == Some(default_sink.as_str()))
        {
            return Some(dev);
        }
    }
    pw.clone()
        .find(|d| d.kind != crate::device::DeviceKind::Hdmi && d.status == crate::device::DeviceStatus::Available)
        .or_else(|| pw.into_iter().next())
}

pub fn find_default_input(devices: &DeviceList) -> Option<&AudioDevice> {
    let pw = devices
        .devices
        .iter()
        .filter(|d| d.backend == crate::device::BackendKind::PipeWire && d.input_channels > 0);
    if let Some(default_source) = &devices.default_source {
        if let Some(dev) = pw
            .clone()
            .find(|d| d.input_node.as_deref() == Some(default_source.as_str()))
        {
            return Some(dev);
        }
    }
    // Prefer a USB interface for capture when it is not the built-in webcam-style
    // device, otherwise fall back to the first available input.
    pw.clone()
        .find(|d| d.kind == crate::device::DeviceKind::Usb && d.status == crate::device::DeviceStatus::Available)
        .or_else(|| pw.into_iter().find(|d| d.status == crate::device::DeviceStatus::Available))
        .or_else(|| {
            devices
                .devices
                .iter()
                .find(|d| d.backend == crate::device::BackendKind::PipeWire && d.input_channels > 0)
        })
}
