//! Configuration validation shared by the daemon, profiles and the UI.

use crate::config::EngineConfig;
use crate::device::{BackendKind, ChannelDirection, DeviceList};
use crate::routing::{derive_channels, ChannelSide};
use serde::{Deserialize, Serialize};
use std::collections::{HashMap, HashSet};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum IssueSeverity {
    Error,
    Warning,
    Info,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ValidationIssue {
    pub severity: IssueSeverity,
    /// Machine readable code, e.g. `missing_input_device`.
    pub code: String,
    pub message: String,
    pub field: Option<String>,
    /// Device the issue refers to (useful for resolution flows).
    pub device_id: Option<String>,
}

impl ValidationIssue {
    pub fn error(code: &str, message: impl Into<String>) -> Self {
        Self {
            severity: IssueSeverity::Error,
            code: code.to_string(),
            message: message.into(),
            field: None,
            device_id: None,
        }
    }

    pub fn warning(code: &str, message: impl Into<String>) -> Self {
        Self {
            severity: IssueSeverity::Warning,
            code: code.to_string(),
            message: message.into(),
            field: None,
            device_id: None,
        }
    }

    pub fn info(code: &str, message: impl Into<String>) -> Self {
        Self {
            severity: IssueSeverity::Info,
            code: code.to_string(),
            message: message.into(),
            field: None,
            device_id: None,
        }
    }

    pub fn with_field(mut self, field: &str) -> Self {
        self.field = Some(field.to_string());
        self
    }

    pub fn with_device(mut self, device_id: &str) -> Self {
        self.device_id = Some(device_id.to_string());
        self
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct ValidationReport {
    pub valid: bool,
    pub issues: Vec<ValidationIssue>,
    pub error_count: usize,
    pub warning_count: usize,
}

impl ValidationReport {
    pub fn missing_devices(&self) -> Vec<(&str, &str)> {
        self.issues
            .iter()
            .filter(|i| i.severity == IssueSeverity::Error)
            .filter(|i| {
                matches!(
                    i.code.as_str(),
                    "missing_input_device" | "missing_output_device" | "wrong_backend_input_device" | "wrong_backend_output_device"
                )
            })
            .filter_map(|i| {
                let role = match i.field.as_deref() {
                    Some("input_devices") => "input",
                    Some("output_devices") => "output",
                    _ => "unknown",
                };
                i.device_id.as_deref().map(|id| (role, id))
            })
            .collect()
    }
}

/// Validate a complete engine configuration against the currently discovered
/// devices. This function is pure and side-effect free so it can be used both
/// before saving a profile and immediately before starting the engine.
pub fn validate_config(config: &EngineConfig, devices: &DeviceList) -> ValidationReport {
    let mut issues: Vec<ValidationIssue> = Vec::new();

    // ---- Basic scalar limits -------------------------------------------------
    if !crate::STANDARD_SAMPLE_RATES.contains(&config.sample_rate) {
        issues.push(
            ValidationIssue::error(
                "unsupported_sample_rate",
                format!(
                    "{} Hz is not a supported engine sample rate.",
                    config.sample_rate
                ),
            )
            .with_field("sample_rate"),
        );
    }
    if !crate::STANDARD_BUFFER_FRAMES.contains(&config.buffer_frames) {
        issues.push(
            ValidationIssue::error(
                "unsupported_buffer_size",
                format!(
                    "{} frames is not a supported buffer size.",
                    config.buffer_frames
                ),
            )
            .with_field("buffer_frames"),
        );
    }
    if !(2..=8).contains(&config.periods) {
        issues.push(
            ValidationIssue::error(
                "unsupported_period_count",
                format!("{} periods is outside the supported range (2-8).", config.periods),
            )
            .with_field("periods"),
        );
    }
    let priority_ok = (1..=99).contains(&config.realtime.priority);
    if !priority_ok {
        issues.push(
            ValidationIssue::error(
                "invalid_rt_priority",
                format!(
                    "Real-time priority {} is invalid; use 1-99 (80 is a good default).",
                    config.realtime.priority
                ),
            )
            .with_field("realtime.priority"),
        );
    }
    if config.sync.max_drift_ppm < 50 || config.sync.max_drift_ppm > 5000 {
        issues.push(
            ValidationIssue::error(
                "invalid_drift_limit",
                format!(
                    "Maximum drift compensation {} ppm is outside the supported range (50-5000 ppm).",
                    config.sync.max_drift_ppm
                ),
            )
            .with_field("sync.max_drift_ppm"),
        );
    }
    if !(25..=75).contains(&config.sync.target_fill_percent) {
        issues.push(
            ValidationIssue::error(
                "invalid_fill_target",
                "Ring buffer target fill must be between 25% and 75%.".to_string(),
            )
            .with_field("sync.target_fill_percent"),
        );
    }

    // ---- Backend availability ------------------------------------------------
    if let Some(info) = devices.backend_info(config.backend) {
        if !info.available {
            issues.push(
                ValidationIssue::error(
                    "backend_unavailable",
                    format!(
                        "{} is not available on this system: {}",
                        config.backend.label(),
                        info.summary
                    ),
                )
                .with_field("backend"),
            );
        }
    }

    // ---- Virtual devices -----------------------------------------------------
    if config.backend != BackendKind::PipeWire && config.virtual_devices.iter().any(|v| v.enabled) {
        issues.push(
            ValidationIssue::error(
                "virtual_devices_require_pipewire",
                "Virtual audio devices are implemented as PipeWire nodes and require the PipeWire backend.",
            )
            .with_field("virtual_devices"),
        );
    }
    let mut vdev_ids = HashSet::new();
    for (idx, vdev) in config.virtual_devices.iter().enumerate() {
        if vdev.id.trim().is_empty() {
            issues.push(
                ValidationIssue::error("invalid_virtual_device", "Virtual device id must not be empty.")
                    .with_field(&format!("virtual_devices[{idx}].id")),
            );
        } else if !vdev_ids.insert(vdev.id.clone()) {
            issues.push(
                ValidationIssue::error(
                    "duplicate_virtual_device",
                    format!("Virtual device id '{}' is used more than once.", vdev.id),
                )
                .with_field(&format!("virtual_devices[{idx}].id")),
            );
        }
        if vdev.name.trim().is_empty() {
            issues.push(
                ValidationIssue::error(
                    "invalid_virtual_device",
                    "Virtual device name must not be empty.",
                )
                .with_field(&format!("virtual_devices[{idx}].name")),
            );
        }
        if !(1..=8).contains(&vdev.channels) {
            issues.push(
                ValidationIssue::error(
                    "invalid_virtual_device",
                    format!(
                        "Virtual device '{}' has {} channels; 1-8 channels are supported.",
                        vdev.name, vdev.channels
                    ),
                )
                .with_field(&format!("virtual_devices[{idx}].channels")),
            );
        }
        let clean = vdev
            .id
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-');
        if !clean {
            issues.push(
                ValidationIssue::error(
                    "invalid_virtual_device",
                    format!(
                        "Virtual device id '{}' may only contain letters, digits, '_' and '-'.",
                        vdev.id
                    ),
                )
                .with_field(&format!("virtual_devices[{idx}].id")),
            );
        }
    }

    // ---- Devices -------------------------------------------------------------
    let validate_side = |ids: &[String],
                         direction: ChannelDirection,
                         field: &str,
                         missing_code: &str,
                         backend_code: &str,
                         issues: &mut Vec<ValidationIssue>| {
        let mut seen = HashSet::new();
        for id in ids {
            if !seen.insert(id.clone()) {
                issues.push(
                    ValidationIssue::error(
                        "duplicate_device",
                        format!("Device '{id}' is selected more than once in {field}."),
                    )
                    .with_field(field)
                    .with_device(id),
                );
                continue;
            }
            let Some(device) = devices.find(id) else {
                issues.push(
                    ValidationIssue::error(
                        missing_code,
                        format!(
                            "{} device '{id}' is not connected. Reconnect it or map the profile to an available device.",
                            direction.label()
                        ),
                    )
                    .with_field(field)
                    .with_device(id),
                );
                continue;
            };
            if device.backend != config.backend {
                issues.push(
                    ValidationIssue::error(
                        backend_code,
                        format!(
                            "'{}' belongs to the {} backend, but the configuration uses {}.",
                            device.name,
                            device.backend.label(),
                            config.backend.label()
                        ),
                    )
                    .with_field(field)
                    .with_device(id),
                );
                continue;
            }
            let channels = device.channels_for(direction);
            if channels == 0 {
                issues.push(
                    ValidationIssue::error(
                        "device_lacks_direction",
                        format!(
                            "'{}' has no {} channels.",
                            device.name,
                            direction.label().to_lowercase()
                        ),
                    )
                    .with_field(field)
                    .with_device(id),
                );
            }
            if !device.supports_rate(direction, config.sample_rate) {
                let supported = device
                    .rates_for(direction)
                    .iter()
                    .map(|r| r.to_string())
                    .collect::<Vec<_>>()
                    .join(", ");
                issues.push(
                    ValidationIssue::error(
                        "unsupported_sample_rate",
                        format!(
                            "'{}' does not support {} Hz on its {} path (supported: {} Hz).",
                            device.name,
                            config.sample_rate,
                            direction.label().to_lowercase(),
                            if supported.is_empty() { "none reported".to_string() } else { supported }
                        ),
                    )
                    .with_field("sample_rate")
                    .with_device(id),
                );
            }
            if !device.supports_buffer(config.buffer_frames) {
                let supported = device
                    .buffer_sizes
                    .iter()
                    .map(|b| b.to_string())
                    .collect::<Vec<_>>()
                    .join(", ");
                issues.push(
                    ValidationIssue::error(
                        "unsupported_buffer_size",
                        format!(
                            "'{}' does not support a {}-frame period (supported: {}).",
                            device.name,
                            config.buffer_frames,
                            if supported.is_empty() { "none reported".to_string() } else { supported }
                        ),
                    )
                    .with_field("buffer_frames")
                    .with_device(id),
                );
            }
        }
    };

    validate_side(
        &config.input_devices,
        ChannelDirection::Input,
        "input_devices",
        "missing_input_device",
        "wrong_backend_input_device",
        &mut issues,
    );
    validate_side(
        &config.output_devices,
        ChannelDirection::Output,
        "output_devices",
        "missing_output_device",
        "wrong_backend_output_device",
        &mut issues,
    );

    // ---- Enough devices to do anything --------------------------------------
    let enabled_virtual = config.virtual_devices.iter().any(|v| v.enabled);
    if config.input_devices.is_empty() && config.output_devices.is_empty() && !enabled_virtual {
        issues.push(
            ValidationIssue::error(
                "no_audio_device",
                "Select at least one input or output device (or enable a virtual device).",
            )
            .with_field("output_devices"),
        );
    }

    // ---- JACK specifics ------------------------------------------------------
    if config.backend == BackendKind::Jack {
        if config.input_devices.len() > 1 || config.output_devices.len() > 1 {
            issues.push(
                ValidationIssue::error(
                    "jack_single_device",
                    "The JACK backend uses the JACK server graph as one device; channel aggregation is performed inside JACK, not by selecting several JACK devices.",
                )
                .with_field("input_devices"),
            );
        }
        for id in config.input_devices.iter().chain(config.output_devices.iter()) {
            if id != "jack:system" {
                issues.push(
                    ValidationIssue::error(
                        "jack_unknown_device",
                        format!("'{id}' is not the JACK system device."),
                    )
                    .with_device(id),
                );
            }
        }
    }

    // ---- Clock domains and aggregation --------------------------------------
    let mut selected: Vec<(&crate::device::AudioDevice, ChannelDirection)> = Vec::new();
    for id in &config.input_devices {
        if let Some(d) = devices.find(id) {
            if d.backend == config.backend && d.input_channels > 0 {
                selected.push((d, ChannelDirection::Input));
            }
        }
    }
    for id in &config.output_devices {
        if let Some(d) = devices.find(id) {
            if d.backend == config.backend && d.output_channels > 0 {
                // Avoid pushing the same device twice if it is also the first input.
                if !selected.iter().any(|(x, _)| x.id == d.id) {
                    selected.push((d, ChannelDirection::Output));
                }
            }
        }
    }

    let master_domain = config
        .output_devices
        .first()
        .and_then(|id| devices.find(id))
        .map(|d| d.clock_domain.clone())
        .or_else(|| {
            config
                .input_devices
                .first()
                .and_then(|id| devices.find(id))
                .map(|d| d.clock_domain.clone())
        });

    if config.backend == BackendKind::PipeWire {
        if config.is_aggregated() || enabled_virtual {
            issues.push(ValidationIssue::info(
                "pipewire_graph_clock",
                "PipeWire clocks every linked node from one graph driver. Independent hardware clocks are resampled inside the PipeWire graph; the engine still monitors ring-buffer stability.",
            ));
        }
    } else if config.backend == BackendKind::Alsa {
        let mut domains: Vec<(String, String)> = Vec::new();
        for (d, _) in &selected {
            if !domains.iter().any(|(dom, _)| dom == &d.clock_domain) {
                domains.push((d.clock_domain.clone(), d.name.clone()));
            }
        }
        let master = master_domain.clone().unwrap_or_default();
        let async_devices: Vec<&crate::device::AudioDevice> = selected
            .iter()
            .filter(|(d, _)| d.clock_domain != master)
            .map(|(d, _)| *d)
            .collect();
        let unique_async: Vec<&crate::device::AudioDevice> = {
            let mut seen = HashSet::new();
            async_devices
                .into_iter()
                .filter(|d| seen.insert(d.id.clone()))
                .collect()
        };
        if !unique_async.is_empty() {
            let names = unique_async
                .iter()
                .map(|d| format!("{} ({})", d.name, d.clock_domain))
                .collect::<Vec<_>>()
                .join(", ");
            let master_name = selected
                .iter()
                .find(|(d, _)| d.clock_domain == master)
                .map(|(d, _)| format!("{} ({})", d.name, d.clock_domain))
                .unwrap_or_else(|| master.clone());
            if !config.sync.allow_async_aggregation {
                issues.push(ValidationIssue::error(
                    "async_aggregation_disabled",
                    format!(
                        "Independent hardware clocks cannot be combined while asynchronous aggregation is disabled. Master: {master_name}; async: {names}. Enable asynchronous aggregation and drift compensation, or use devices on one card.",
                    ),
                ).with_field("sync.allow_async_aggregation"));
            } else if !config.sync.drift_compensation {
                issues.push(ValidationIssue::error(
                    "drift_compensation_required",
                    format!(
                        "Aggregating {names} with the master clock {master_name} requires clock drift compensation. Enable adaptive resampling or remove the devices with independent clocks.",
                    ),
                ).with_field("sync.drift_compensation"));
            } else {
                issues.push(ValidationIssue::info(
                    "async_clock_aggregation",
                    format!(
                        "{names} run{} on independent hardware clock(s) from the master {master_name}. Matching sample rates do not synchronise these clocks: ASIO4LINUX resamples them adaptively (up to ±{} ppm) and reports the measured drift and lock state live.",
                        if unique_async.len() > 1 { "" } else { "s" },
                        config.sync.max_drift_ppm
                    ),
                ).with_field("sync"));
                if domains.len() > 2 {
                    issues.push(ValidationIssue::warning(
                        "many_clock_domains",
                        format!(
                            "{} independent clock domains are selected. Each asynchronous device adds buffering latency and scheduling load; prefer devices that share a card when possible.",
                            domains.len()
                        ),
                    ));
                }
            }
        }
    }

    // ---- Routing -------------------------------------------------------------
    let layout = derive_channels(config, &devices.devices);
    let source_ids: HashSet<&str> = layout.sources.iter().map(|c| c.id.as_str()).collect();
    let dest_ids: HashSet<&str> = layout.destinations.iter().map(|c| c.id.as_str()).collect();
    let mut route_keys: HashMap<(&str, &str), usize> = HashMap::new();
    let mut enabled_routes = 0usize;
    for (idx, route) in config.routing.connections.iter().enumerate() {
        let mut route_ok = true;
        if !source_ids.contains(route.source.as_str()) {
            issues.push(
                ValidationIssue::error(
                    "unknown_route_source",
                    format!(
                        "Route #{} references source '{}' which is not available with the selected input devices and virtual devices.",
                        idx + 1,
                        route.source
                    ),
                )
                .with_field(&format!("routing.connections[{idx}].source")),
            );
            route_ok = false;
        }
        if !dest_ids.contains(route.destination.as_str()) {
            issues.push(
                ValidationIssue::error(
                    "unknown_route_destination",
                    format!(
                        "Route #{} references destination '{}' which is not available with the selected output devices and virtual devices.",
                        idx + 1,
                        route.destination
                    ),
                )
                .with_field(&format!("routing.connections[{idx}].destination")),
            );
            route_ok = false;
        }
        if !(-60.0..=12.0).contains(&route.gain_db) || !route.gain_db.is_finite() {
            issues.push(
                ValidationIssue::error(
                    "invalid_route_gain",
                    format!(
                        "Route #{} has gain {} dB; allowed range is -60 to +12 dB.",
                        idx + 1,
                        route.gain_db
                    ),
                )
                .with_field(&format!("routing.connections[{idx}].gain_db")),
            );
            route_ok = false;
        }
        if route_ok {
            let key = (route.source.as_str(), route.destination.as_str());
            if let Some(prev) = route_keys.insert(key, idx) {
                issues.push(
                    ValidationIssue::error(
                        "duplicate_route",
                        format!(
                            "Routes #{} and #{} connect the same source and destination. Adjust the gain of the existing route instead.",
                            prev + 1,
                            idx + 1
                        ),
                    )
                    .with_field(&format!("routing.connections[{idx}]")),
                );
            }
            if route.enabled {
                enabled_routes += 1;
            }
        }
    }
    if enabled_routes == 0 && config.backend == BackendKind::PipeWire && enabled_virtual {
        issues.push(ValidationIssue::warning(
            "no_routes",
            "The routing matrix has no active connections. The engine will run, but physical outputs and virtual outputs will receive silence.",
        ));
    }

    // ---- Latency risk warnings ----------------------------------------------
    if matches!(config.buffer_frames, 16 | 32) {
        issues.push(ValidationIssue::warning(
            "low_buffer_risk",
            format!(
                "A {}-frame period is {} ms at {} Hz. Very small periods depend heavily on real-time scheduling, a performance CPU governor and well-behaved drivers; they may produce dropouts on some systems. Validate with the Performance Monitor before relying on it.",
                config.buffer_frames,
                1000.0 * config.buffer_frames as f64 / config.sample_rate as f64,
                config.sample_rate
            ),
        ));
    }

    // De-duplicate identical issues (e.g. both roles of one device reporting the
    // same unsupported rate), preserving order.
    let mut seen_codes: HashSet<(String, Option<String>, String)> = HashSet::new();
    issues.retain(|i| seen_codes.insert((i.code.clone(), i.device_id.clone(), i.message.clone())));

    let error_count = issues
        .iter()
        .filter(|i| i.severity == IssueSeverity::Error)
        .count();
    let warning_count = issues
        .iter()
        .filter(|i| i.severity == IssueSeverity::Warning)
        .count();

    ValidationReport {
        valid: error_count == 0,
        issues,
        error_count,
        warning_count,
    }
}

/// Resolve a profile that references missing devices by substituting primary
/// input/output devices. Returns the new configuration and the list of
/// substitutions made. Used by built-in profile materialisation and by the
/// "resolve missing devices" workflow on the engine side.
pub fn substitute_missing_devices(
    config: &EngineConfig,
    devices: &DeviceList,
    replacement_input: Option<&str>,
    replacement_output: Option<&str>,
) -> EngineConfig {
    let mut new_config = config.clone();
    let existing: HashSet<&str> = devices.devices.iter().map(|d| d.id.as_str()).collect();
    let mut used = HashSet::new();
    for id in new_config.input_devices.iter_mut() {
        if !existing.contains(id.as_str()) {
            if let Some(rep) = replacement_input {
                if used.insert(rep.to_string()) {
                    *id = rep.to_string();
                }
            }
        }
    }
    new_config.input_devices.retain(|id| existing.contains(id.as_str()));
    for id in new_config.output_devices.iter_mut() {
        if !existing.contains(id.as_str()) {
            if let Some(rep) = replacement_output {
                if used.insert(rep.to_string()) {
                    *id = rep.to_string();
                }
            }
        }
    }
    new_config.output_devices.retain(|id| existing.contains(id.as_str()));
    // Drop routes referring to channels that no longer exist so the
    // substituted configuration is immediately usable.
    let layout = derive_channels(&new_config, &devices.devices);
    let src: HashSet<&str> = layout.sources.iter().map(|c| c.id.as_str()).collect();
    let dst: HashSet<&str> = layout.destinations.iter().map(|c| c.id.as_str()).collect();
    new_config
        .routing
        .connections
        .retain(|r| src.contains(r.source.as_str()) && dst.contains(r.destination.as_str()));
    new_config
}

/// Suggest a valid sample rate / buffer combination for a set of devices.
/// Returns the highest quality combination that all selected devices support.
pub fn recommend_configuration(
    config: &EngineConfig,
    devices: &DeviceList,
) -> Option<(u32, u32)> {
    let mut selected: Vec<&crate::device::AudioDevice> = Vec::new();
    for id in config.input_devices.iter().chain(config.output_devices.iter()) {
        if let Some(d) = devices.find(id) {
            selected.push(d);
        }
    }
    if selected.is_empty() {
        return None;
    }
    for rate in [48_000u32, 44_100, 96_000, 88_200, 176_400, 192_000] {
        let rate_ok = selected.iter().all(|d| {
            (!config.input_devices.contains(&d.id) || d.input_sample_rates.contains(&rate))
                && (!config.output_devices.contains(&d.id) || d.output_sample_rates.contains(&rate))
        });
        if !rate_ok {
            continue;
        }
        for buffer in [256u32, 512, 128, 1024, 64, 2048, 32, 16] {
            if selected.iter().all(|d| d.supports_buffer(buffer)) {
                return Some((rate, buffer));
            }
        }
    }
    None
}

/// Helper for tests and the UI: true when the channel side matches a route.
pub fn side_of_id(config: &EngineConfig, devices: &[crate::device::AudioDevice], id: &str) -> Option<ChannelSide> {
    derive_channels(config, devices)
        .all()
        .find(|c| c.id == id)
        .map(|c| c.side)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::device::BackendKind;

    #[test]
    fn built_in_validation_helpers_do_not_panic() {
        let list = DeviceList::default();
        let cfg = EngineConfig::default();
        let report = validate_config(&cfg, &list);
        assert!(!report.valid);
        assert!(report.issues.iter().any(|i| i.code == "no_audio_device"));
        assert_eq!(side_of_id(&cfg, &list.devices, "nope"), None);
        assert_eq!(BackendKind::PipeWire.key(), "pipewire");
    }
}
