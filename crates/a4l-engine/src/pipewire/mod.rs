//! Native PipeWire backend: node discovery via `pw-dump`, graph clock control
//! via PipeWire's settings metadata, virtual device management, and the
//! `pw_stream` worker used for real audio I/O.

pub mod sys;
pub mod worker;

use crate::device::{
    AudioDevice, BackendInfo, BackendKind, DeviceKind, DeviceStatus, PipeWireClockInfo,
};
use crate::routing::VirtualDevice;
use serde_json::Value;
use std::collections::BTreeMap;
use std::process::{Command, Stdio};

const PRO_KEYWORDS: [&str; 14] = [
    "scarlett", "clarett", "motu", "rme", "fireface", "behringer", "umc", "focusrite", "audient",
    "presonus", "studio", "interface", "mixer", "steinberg",
];

fn run_cmd(cmd: &str, args: &[&str]) -> Result<String, String> {
    let output = Command::new(cmd)
        .args(args)
        .stdin(Stdio::null())
        .output()
        .map_err(|e| format!("failed to run {cmd}: {e}"))?;
    if !output.status.success() {
        let stderr = String::from_utf8_lossy(&output.stderr).trim().to_string();
        let stdout = String::from_utf8_lossy(&output.stdout).trim().to_string();
        return Err(format!(
            "{cmd} {} failed ({}): {} {}",
            args.join(" "),
            output.status,
            stderr,
            stdout
        ));
    }
    Ok(String::from_utf8_lossy(&output.stdout).to_string())
}

/// Version of the running PipeWire daemon, e.g. "1.4.5".
pub fn server_version() -> Option<String> {
    let out = run_cmd("pw-cli", &["info", "0"]).ok()?;
    for line in out.lines() {
        let t = line.trim();
        if let Some(rest) = t.strip_prefix("version:") {
            let v = rest.trim().trim_matches('"').to_string();
            if !v.is_empty() {
                return Some(v);
            }
        }
    }
    None
}

/// Version reported by the linked libpipewire (or the `pipewire` binary).
pub fn linked_version() -> Option<String> {
    let out = run_cmd("pipewire", &["--version"]).ok()?;
    let mut found = None;
    for line in out.lines() {
        if let Some(idx) = line.find("Linked with libpipewire") {
            found = Some(line[idx + "Linked with libpipewire".len()..].trim().to_string());
        }
    }
    found.or_else(|| {
        out.lines().find_map(|l| {
            l.split_whitespace()
                .find(|w| w.chars().next().map(|c| c.is_ascii_digit()).unwrap_or(false))
                .map(|s| s.to_string())
        })
    })
}

/// Read PipeWire's live clock settings from the `settings` metadata object.
pub fn clock_info() -> Option<PipeWireClockInfo> {
    let out = run_cmd("pw-metadata", &["-n", "settings"]).ok()?;
    let mut map: BTreeMap<String, String> = BTreeMap::new();
    for line in out.lines() {
        // update: id:0 key:'clock.rate' value:'48000' type:''
        let Some(kpos) = line.find("key:'") else { continue };
        let rest = &line[kpos + 5..];
        let Some(kend) = rest.find('\'') else { continue };
        let key = rest[..kend].to_string();
        let after = &rest[kend + 1..];
        let Some(vpos) = after.find("value:'") else { continue };
        let vrest = &after[vpos + 7..];
        let Some(vend) = vrest.find('\'') else { continue };
        map.insert(key, vrest[..vend].to_string());
    }
    if map.is_empty() {
        return None;
    }
    let num = |k: &str, default: u32| -> u32 {
        map.get(k)
            .and_then(|v| v.trim().parse::<f64>().ok())
            .map(|v| v.max(0.0) as u32)
            .unwrap_or(default)
    };
    let allowed_rates = map
        .get("clock.allowed-rates")
        .map(|v| {
            v.split(|c: char| !c.is_ascii_digit())
                .filter_map(|t| t.parse::<u32>().ok())
                .filter(|r| *r > 0)
                .collect::<Vec<_>>()
        })
        .unwrap_or_default();
    Some(PipeWireClockInfo {
        rate: num("clock.rate", 48_000),
        quantum: num("clock.quantum", 1024),
        min_quantum: num("clock.min-quantum", 32).max(1),
        max_quantum: num("clock.max-quantum", 2048).max(1),
        allowed_rates,
        forced_rate: num("clock.force-rate", 0),
        forced_quantum: num("clock.force-quantum", 0),
    })
}

fn default_sink_name() -> Option<String> {
    run_cmd("pactl", &["get-default-sink"]).ok().map(|s| s.trim().to_string()).filter(|s| !s.is_empty())
}

fn default_source_name() -> Option<String> {
    run_cmd("pactl", &["get-default-source"]).ok().map(|s| s.trim().to_string()).filter(|s| !s.is_empty())
}

fn json_u32(v: &Value) -> Option<u32> {
    v.as_u64().map(|n| n as u32).or_else(|| v.as_str().and_then(|s| s.parse::<u32>().ok()))
}

fn normalize_format(raw: &str) -> String {
    match raw {
        "S16LE" => "S16_LE".to_string(),
        "S16BE" => "S16_BE".to_string(),
        "S24LE" => "S24_LE".to_string(),
        "S24_32LE" => "S24_32_LE".to_string(),
        "S32LE" => "S32_LE".to_string(),
        "F32LE" => "F32_LE".to_string(),
        "F64LE" => "F64_LE".to_string(),
        "U8" => "U8".to_string(),
        "S8" => "S8".to_string(),
        "S24_3LE" => "S24_3LE".to_string(),
        other => other.to_string(),
    }
}

#[derive(Debug, Clone)]
struct NodeEntry {
    node_name: String,
    class: String, // Audio/Sink | Audio/Source
    channels: u32,
    rates: Vec<u32>,
    formats: Vec<String>,
    device_id: Option<u64>,
    nick: String,
    description: String,
    profile_desc: String,
    state: String,
    current_rate: Option<u32>,
    alsa_period: Option<u32>,
    priority: i64,
}

fn parse_node(node: &Value) -> Option<NodeEntry> {
    let info = node.get("info")?;
    let props = info.get("props")?;
    let class = props.get("media.class")?.as_str()?.to_string();
    if class != "Audio/Sink" && class != "Audio/Source" {
        return None;
    }
    let node_name = props.get("node.name")?.as_str()?.to_string();
    // Our own streams and virtual nodes are managed by ASIO4LINUX itself and
    // are not listed as selectable physical devices.
    if node_name.starts_with("a4l_") {
        return None;
    }
    let params = info.get("params");
    let enum_formats = params
        .and_then(|p| p.get("EnumFormat"))
        .and_then(|v| v.as_array())
        .cloned()
        .unwrap_or_default();
    let mut channels = 0u32;
    let mut rates: Vec<u32> = Vec::new();
    let mut formats: Vec<String> = Vec::new();
    for ef in &enum_formats {
        if let Some(c) = ef.get("channels").and_then(json_u32) {
            channels = channels.max(c);
        }
        if let Some(r) = ef.get("rate") {
            if let Some(n) = json_u32(r) {
                rates.push(n);
            } else if let Some(obj) = r.as_object() {
                let min = obj.get("min").and_then(json_u32).unwrap_or(1);
                let max = obj.get("max").and_then(json_u32).unwrap_or(192_000);
                for sr in a4l_core::STANDARD_SAMPLE_RATES {
                    if sr >= min && sr <= max {
                        rates.push(sr);
                    }
                }
                if let Some(d) = obj.get("default").and_then(json_u32) {
                    if !rates.contains(&d) {
                        rates.push(d);
                    }
                }
            }
        }
        if let Some(f) = ef.get("format") {
            if let Some(s) = f.as_str() {
                let n = normalize_format(s);
                if !formats.contains(&n) {
                    formats.push(n);
                }
            } else if let Some(obj) = f.as_object() {
                for (_, v) in obj {
                    if let Some(s) = v.as_str() {
                        let n = normalize_format(s);
                        if !formats.contains(&n) {
                            formats.push(n);
                        }
                    }
                }
            }
        }
    }
    if channels == 0 {
        channels = props.get("audio.channels").and_then(json_u32).unwrap_or(0);
    }
    if channels == 0 {
        return None;
    }
    rates.sort_unstable();
    rates.dedup();
    rates.retain(|r| *r > 0);
    if rates.is_empty() {
        if let Some(fmt) = params.and_then(|p| p.get("Format")).and_then(|v| v.as_array()) {
            if let Some(r) = fmt.first().and_then(|f| f.get("rate")).and_then(json_u32) {
                rates.push(r);
            }
        }
    }
    let current_rate = params
        .and_then(|p| p.get("Format"))
        .and_then(|v| v.as_array())
        .and_then(|a| a.first())
        .and_then(|f| f.get("rate"))
        .and_then(json_u32);
    let nick = props
        .get("node.nick")
        .and_then(|v| v.as_str())
        .or_else(|| props.get("device.nick").and_then(|v| v.as_str()))
        .or_else(|| props.get("node.description").and_then(|v| v.as_str()))
        .unwrap_or(&node_name)
        .to_string();
    let description = props
        .get("node.description")
        .and_then(|v| v.as_str())
        .unwrap_or(&node_name)
        .to_string();
    let profile_desc = props
        .get("device.profile.description")
        .and_then(|v| v.as_str())
        .unwrap_or("")
        .to_string();
    let device_id = props.get("device.id").and_then(json_u32).map(|v| v as u64);
    let state = info.get("state").and_then(|v| v.as_str()).unwrap_or("unknown").to_string();
    let alsa_period = props.get("api.alsa.period-size").and_then(json_u32);
    let priority = props
        .get("priority.session")
        .and_then(|v| v.as_i64().or_else(|| v.as_str().and_then(|s| s.parse().ok())))
        .unwrap_or(0);
    Some(NodeEntry {
        node_name,
        class,
        channels,
        rates,
        formats,
        device_id,
        nick,
        description,
        profile_desc,
        state,
        current_rate,
        alsa_period,
        priority,
    })
}

/// Discover PipeWire audio nodes and merge sink/source pairs belonging to the
/// same PipeWire device into one logical [`AudioDevice`].
pub fn discover_with_clock(clock: Option<&PipeWireClockInfo>) -> (Vec<AudioDevice>, BackendInfo) {
    let pw_version = linked_version();
    if let Err(e) = sys::api() {
        return (
            Vec::new(),
            BackendInfo {
                backend: BackendKind::PipeWire,
                available: false,
                version: pw_version,
                summary: "libpipewire-0.3.so.0 is not available".to_string(),
                detail: Some(e),
            },
        );
    }
    let dump_text = match run_cmd("pw-dump", &[]) {
        Ok(t) => t,
        Err(e) => {
            return (
                Vec::new(),
                BackendInfo {
                    backend: BackendKind::PipeWire,
                    available: false,
                    version: pw_version,
                    summary: "PipeWire server is not reachable".to_string(),
                    detail: Some(e),
                },
            );
        }
    };
    let dump: Vec<Value> = match serde_json::from_str(&dump_text) {
        Ok(v) => v,
        Err(e) => {
            return (
                Vec::new(),
                BackendInfo {
                    backend: BackendKind::PipeWire,
                    available: false,
                    version: pw_version,
                    summary: "could not parse pw-dump output".to_string(),
                    detail: Some(e.to_string()),
                },
            );
        }
    };

    // Device properties by PipeWire object id.
    let mut device_props: BTreeMap<u64, Value> = BTreeMap::new();
    for obj in &dump {
        if obj.get("type").and_then(|v| v.as_str()) == Some("PipeWire:Interface:Device") {
            if let Some(id) = obj.get("id").and_then(|v| v.as_u64()) {
                if let Some(props) = obj.get("info").and_then(|i| i.get("props")) {
                    device_props.insert(id, props.clone());
                }
            }
        }
    }

    let mut entries: Vec<NodeEntry> = Vec::new();
    for obj in &dump {
        if obj.get("type").and_then(|v| v.as_str()) == Some("PipeWire:Interface:Node") {
            if let Some(entry) = parse_node(obj) {
                entries.push(entry);
            }
        }
    }

    // Group by owning PipeWire device, or by node name for standalone nodes.
    let mut groups: BTreeMap<String, (Option<NodeEntry>, Option<NodeEntry>, Option<u64>)> = BTreeMap::new();
    for e in entries {
        let key = match e.device_id {
            Some(id) => format!("device:{id}"),
            None => format!("node:{}", e.node_name),
        };
        let slot = groups.entry(key).or_insert((None, None, e.device_id));
        if e.class == "Audio/Sink" {
            let replace = match &slot.0 {
                Some(cur) => e.priority > cur.priority,
                None => true,
            };
            if replace {
                slot.0 = Some(e);
            }
        } else {
            let replace = match &slot.1 {
                Some(cur) => e.priority > cur.priority,
                None => true,
            };
            if replace {
                slot.1 = Some(e);
            }
        }
    }

    let default_sink = default_sink_name();
    let default_source = default_source_name();
    let min_q = clock.map(|c| c.min_quantum).unwrap_or(32);
    let max_q = clock.map(|c| c.max_quantum).unwrap_or(2048);
    let buffers: Vec<u32> = a4l_core::STANDARD_BUFFER_FRAMES
        .iter()
        .copied()
        .filter(|b| *b >= min_q && *b <= max_q)
        .collect();

    let mut devices = Vec::new();
    for (_, (sink, source, device_id)) in groups {
        let (Some(any), Some(dev_id)) = (sink.as_ref().or(source.as_ref()), device_id) else {
            // Standalone node (no owning device).
            let Some(node) = sink.or(source) else { continue };
            let is_sink = node.class == "Audio/Sink";
            let rates = node.rates.clone();
            let formats = node.formats.clone();
            let bufs = buffers.clone();
            let name = if node.profile_desc.is_empty() {
                node.nick.clone()
            } else {
                format!("{} · {}", node.nick, node.profile_desc)
            };
            devices.push(AudioDevice {
                id: format!("pipewire:{}", node.node_name),
                backend: BackendKind::PipeWire,
                kind: DeviceKind::Virtual,
                name,
                description: node.description.clone(),
                manufacturer: None,
                connection: "Virtual (PipeWire)".to_string(),
                bus_path: None,
                alsa_card: None,
                alsa_device: None,
                input_channels: if is_sink { 0 } else { node.channels },
                output_channels: if is_sink { node.channels } else { 0 },
                sample_rates: rates.clone(),
                input_sample_rates: if is_sink { vec![] } else { rates.clone() },
                output_sample_rates: if is_sink { rates.clone() } else { vec![] },
                formats: formats.clone(),
                input_formats: if is_sink { vec![] } else { formats.clone() },
                output_formats: if is_sink { formats.clone() } else { vec![] },
                buffer_sizes: bufs,
                status: if node.state == "error" { DeviceStatus::Unavailable } else { DeviceStatus::Available },
                status_detail: None,
                current_sample_rate: node.current_rate,
                current_buffer_frames: clock.map(|c| c.quantum),
                is_default: default_sink.as_deref() == Some(node.node_name.as_str())
                    || default_source.as_deref() == Some(node.node_name.as_str()),
                duplex: false,
                clock_domain: "pipewire:graph".to_string(),
                input_node: if is_sink { None } else { Some(node.node_name.clone()) },
                output_node: if is_sink { Some(node.node_name.clone()) } else { None },
                note: Some("Virtual PipeWire node".to_string()),
            });
            continue;
        };
        let dprops = device_props.get(&dev_id).cloned().unwrap_or(Value::Null);
        let str_prop = |key: &str| dprops.get(key).and_then(|v| v.as_str()).map(|s| s.to_string());
        let bus = str_prop("device.bus").unwrap_or_default();
        let vendor = str_prop("device.vendor.name");
        let dev_name = str_prop("device.name").unwrap_or_else(|| format!("device{dev_id}"));
        let dev_nick = str_prop("device.nick").or_else(|| str_prop("device.description"));
        let bus_path = str_prop("device.bus-path").or_else(|| str_prop("device.sysfs.path"));
        let device_desc = str_prop("device.description").unwrap_or_default();

        let in_channels = source.as_ref().map(|s| s.channels).unwrap_or(0);
        let out_channels = sink.as_ref().map(|s| s.channels).unwrap_or(0);
        let mut in_rates = source.as_ref().map(|s| s.rates.clone()).unwrap_or_default();
        let mut out_rates = sink.as_ref().map(|s| s.rates.clone()).unwrap_or_default();
        in_rates.sort_unstable();
        in_rates.dedup();
        out_rates.sort_unstable();
        out_rates.dedup();
        let mut all_rates: Vec<u32> = in_rates.iter().chain(out_rates.iter()).copied().collect();
        all_rates.sort_unstable();
        all_rates.dedup();
        let mut in_formats = source.as_ref().map(|s| s.formats.clone()).unwrap_or_default();
        let mut out_formats = sink.as_ref().map(|s| s.formats.clone()).unwrap_or_default();
        in_formats.sort();
        out_formats.sort();
        let mut all_formats: Vec<String> = in_formats.iter().chain(out_formats.iter()).cloned().collect();
        all_formats.sort();
        all_formats.dedup();

        let base_nick = dev_nick.unwrap_or_else(|| any.nick.clone());
        let profile_desc = any.profile_desc.clone();
        let name = if profile_desc.is_empty()
            || base_nick.to_ascii_lowercase().contains(&profile_desc.to_ascii_lowercase())
        {
            base_nick.clone()
        } else {
            format!("{base_nick} · {profile_desc}")
        };
        let lower = format!("{name} {} {profile_desc}", any.description).to_ascii_lowercase();
        let max_ch = in_channels.max(out_channels);
        let (kind, connection) = if bus.eq_ignore_ascii_case("bluetooth") || lower.contains("bluetooth") {
            (DeviceKind::Bluetooth, "Bluetooth".to_string())
        } else if lower.contains("hdmi") || lower.contains("displayport") {
            (DeviceKind::Hdmi, if bus.is_empty() { "HDMI".to_string() } else { "HDMI".to_string() })
        } else if bus.eq_ignore_ascii_case("usb") {
            let pro = max_ch > 2 || PRO_KEYWORDS.iter().any(|k| lower.contains(k));
            (if pro { DeviceKind::Professional } else { DeviceKind::Usb }, "USB".to_string())
        } else if bus.eq_ignore_ascii_case("pci") || bus.eq_ignore_ascii_case("platform") {
            (DeviceKind::Onboard, "PCIe (HDA)".to_string())
        } else if bus.is_empty() {
            (DeviceKind::Other, "PipeWire".to_string())
        } else {
            (DeviceKind::Other, bus.clone())
        };

        let sink_node_name = sink.as_ref().map(|s| s.node_name.clone());
        let source_node_name = source.as_ref().map(|s| s.node_name.clone());
        let is_default = sink_node_name
            .as_deref()
            .map(|n| default_sink.as_deref() == Some(n))
            .unwrap_or(false)
            || source_node_name
                .as_deref()
                .map(|n| default_source.as_deref() == Some(n))
                .unwrap_or(false);
        let state = any.state.as_str();
        let status = if state == "error" { DeviceStatus::Unavailable } else { DeviceStatus::Available };
        let alsa_card = dprops
            .get("api.alsa.card")
            .or_else(|| dprops.get("alsa.card"))
            .and_then(json_u32);
        let alsa_device = None;

        devices.push(AudioDevice {
            id: format!("pipewire:{dev_name}"),
            backend: BackendKind::PipeWire,
            kind,
            name,
            description: if device_desc.is_empty() { any.description.clone() } else { device_desc },
            manufacturer: vendor,
            connection,
            bus_path,
            alsa_card,
            alsa_device,
            input_channels: in_channels,
            output_channels: out_channels,
            sample_rates: all_rates,
            input_sample_rates: in_rates,
            output_sample_rates: out_rates,
            formats: all_formats,
            input_formats: in_formats,
            output_formats: out_formats,
            buffer_sizes: buffers.clone(),
            status,
            status_detail: if status == DeviceStatus::Unavailable {
                Some(format!("PipeWire node state: {state}"))
            } else {
                None
            },
            current_sample_rate: any.current_rate,
            current_buffer_frames: clock.map(|c| c.quantum),
            is_default,
            duplex: source.is_some() && sink.is_some(),
            clock_domain: "pipewire:graph".to_string(),
            input_node: source_node_name,
            output_node: sink_node_name,
            note: None,
        });
    }

    devices.sort_by(|a, b| b.is_default.cmp(&a.is_default).then_with(|| a.name.cmp(&b.name)));
    let version = server_version().or_else(|| pw_version.clone());
    let summary = match clock {
        Some(c) => format!(
            "PipeWire {} · graph {} Hz / quantum {} · {} audio device(s)",
            version.as_deref().unwrap_or("?"),
            c.rate,
            c.quantum,
            devices.len()
        ),
        None => format!(
            "PipeWire {} · {} audio device(s)",
            version.as_deref().unwrap_or("?"),
            devices.len()
        ),
    };
    let info = BackendInfo {
        backend: BackendKind::PipeWire,
        available: true,
        version,
        summary,
        detail: Some(
            "Native pw_stream I/O connected to PipeWire nodes. Shares the graph with desktop audio; graph rate and quantum are managed through PipeWire settings metadata while the engine runs."
                .to_string(),
        ),
    };
    (devices, info)
}

/// Default sink/source node names configured in PipeWire's PulseAudio layer.
pub fn default_nodes() -> (Option<String>, Option<String>) {
    (default_sink_name(), default_source_name())
}

/// Discover PipeWire devices using live clock metadata.
pub fn discover() -> (Vec<AudioDevice>, BackendInfo, Option<PipeWireClockInfo>) {
    let clock = clock_info();
    let (devices, info) = discover_with_clock(clock.as_ref());
    (devices, info, clock)
}

// ---------------------------------------------------------------------------
// Virtual PipeWire nodes (null sinks with monitor ports)
// ---------------------------------------------------------------------------

fn channel_positions(channels: u32) -> String {
    let list = match channels {
        1 => vec!["MONO".to_string()],
        2 => vec!["FL".into(), "FR".into()],
        3 => vec!["FL".into(), "FR".into(), "LFE".into()],
        4 => vec!["FL".into(), "FR".into(), "RL".into(), "RR".into()],
        5 => vec!["FL".into(), "FR".into(), "RL".into(), "RR".into(), "FC".into()],
        6 => vec!["FL".into(), "FR".into(), "FC".into(), "LFE".into(), "RL".into(), "RR".into()],
        7 => vec!["FL".into(), "FR".into(), "FC".into(), "LFE".into(), "RL".into(), "RR".into(), "SL".into()],
        8 => vec!["FL".into(), "FR".into(), "FC".into(), "LFE".into(), "RL".into(), "RR".into(), "SL".into(), "SR".into()],
        n => {
            let mut v = vec!["FL".to_string(), "FR".to_string()];
            for i in 2..n {
                v.push(format!("AUX{i}"));
            }
            v
        }
    };
    format!("[{}]", list.join(" "))
}

fn virtual_sink_args(vdev: &VirtualDevice) -> String {
    format!(
        "{{ factory.name=support.null-audio-sink node.name={} media.class=Audio/Sink node.description=\"{}\" audio.position={} object.linger=true node.driver=false priority.session=2000 monitor.channel-volumes=false }}",
        vdev.node_name(),
        vdev.node_description().replace('"', "'"),
        channel_positions(vdev.channels.clamp(1, 8))
    )
}

/// Find the global object id of a PipeWire node by its `node.name`.
pub fn find_node_id(node_name: &str) -> Option<u64> {
    let out = run_cmd("pw-dump", &[]).ok()?;
    let dump: Vec<Value> = serde_json::from_str(&out).ok()?;
    for obj in dump {
        if obj.get("type").and_then(|v| v.as_str()) == Some("PipeWire:Interface:Node") {
            let name = obj
                .get("info")
                .and_then(|i| i.get("props"))
                .and_then(|p| p.get("node.name"))
                .and_then(|v| v.as_str());
            if name == Some(node_name) {
                return obj.get("id").and_then(|v| v.as_u64());
            }
        }
    }
    None
}

/// Names of all ASIO4LINUX virtual null sinks currently present in the graph.
pub fn list_asio4linux_virtual_nodes() -> Vec<(u64, String)> {
    let Ok(out) = run_cmd("pw-dump", &[]) else {
        return Vec::new();
    };
    let Ok(dump) = serde_json::from_str::<Vec<Value>>(&out) else {
        return Vec::new();
    };
    let mut found = Vec::new();
    for obj in dump {
        if obj.get("type").and_then(|v| v.as_str()) == Some("PipeWire:Interface:Node") {
            if let Some(name) = obj
                .get("info")
                .and_then(|i| i.get("props"))
                .and_then(|p| p.get("node.name"))
                .and_then(|v| v.as_str())
            {
                if name.starts_with("a4l_v_") {
                    if let Some(id) = obj.get("id").and_then(|v| v.as_u64()) {
                        found.push((id, name.to_string()));
                    }
                }
            }
        }
    }
    found
}

/// Create the null sink backing a virtual device. The sink's monitor is the
/// "Virtual Input" source captured by the engine, or the sink applications
/// capture from for a "Virtual Output".
pub fn create_virtual_sink(vdev: &VirtualDevice) -> Result<(), String> {
    let args = virtual_sink_args(vdev);
    let _ = sys::api()?;
    run_cmd("pw-cli", &["create-node", "adapter", &args])?;
    Ok(())
}

/// Destroy a virtual sink by node name. Used on stop and for stale node cleanup.
pub fn destroy_virtual_sink(node_name: &str) -> Result<(), String> {
    let Some(id) = find_node_id(node_name) else {
        return Ok(());
    };
    run_cmd("pw-cli", &["destroy", &id.to_string()])?;
    Ok(())
}

/// Remove lingering `a4l_v_*` nodes left behind by a crashed daemon. Only
/// called once at daemon startup while no engine session is active.
pub fn cleanup_stale_virtual_nodes() -> usize {
    let nodes = list_asio4linux_virtual_nodes();
    let mut removed = 0;
    for (id, _name) in &nodes {
        if run_cmd("pw-cli", &["destroy", &id.to_string()]).is_ok() {
            removed += 1;
        }
    }
    removed
}

/// Force PipeWire's graph rate and quantum using the `settings` metadata.
/// This is a user-level runtime change (no root), applied only while an engine
/// session is running and only when the configuration enables clock management.
pub fn force_clock(rate: u32, quantum: u32) -> Result<(), String> {
    run_cmd("pw-metadata", &["-n", "settings", "0", "clock.force-rate", &rate.to_string()])?;
    run_cmd("pw-metadata", &["-n", "settings", "0", "clock.force-quantum", &quantum.to_string()])?;
    Ok(())
}

/// Restore forced clock values previously read from PipeWire metadata.
/// 0 means "not forced" in PipeWire.
pub fn restore_clock(forced_rate: u32, forced_quantum: u32) -> Result<(), String> {
    run_cmd("pw-metadata", &["-n", "settings", "0", "clock.force-rate", &forced_rate.to_string()])?;
    run_cmd("pw-metadata", &["-n", "settings", "0", "clock.force-quantum", &forced_quantum.to_string()])?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn channel_positions_shape() {
        assert_eq!(channel_positions(1), "[MONO]");
        assert_eq!(channel_positions(2), "[FL FR]");
        assert_eq!(channel_positions(6), "[FL FR FC LFE RL RR]");
        assert!(channel_positions(10).contains("AUX7"));
    }

    #[test]
    fn virtual_sink_args_are_well_formed() {
        let v = VirtualDevice {
            id: "desk mix".into(),
            name: "Desk Mix".into(),
            kind: crate::routing::VirtualKind::Input,
            channels: 2,
            enabled: true,
        };
        let args = virtual_sink_args(&v);
        assert!(args.contains("node.name=a4l_v_desk_mix"));
        assert!(args.contains("media.class=Audio/Sink"));
        assert!(args.contains("audio.position=[FL FR]"));
        assert!(args.contains("object.linger=true"));
    }

    #[test]
    fn discovery_handles_missing_server() {
        // Must never panic, even in a sandbox without PipeWire.
        let (devices, info, _clock) = discover();
        if !info.available {
            assert!(devices.is_empty());
        }
    }
}
