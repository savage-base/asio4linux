//! Native ALSA backend: device discovery, capability probing and direct
//! hardware PCM access through `libasound.so.2` (loaded at runtime).

pub mod sys;

use crate::device::{AudioDevice, BackendInfo, BackendKind, DeviceKind, DeviceStatus};
use crate::telemetry::XrunKind;
use std::ffi::{c_int, c_uint, c_void, CString};
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};
use sys::*;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum SampleFormat {
    F32,
    S32,
    S16,
}

impl SampleFormat {
    pub fn alsa_id(self) -> c_int {
        match self {
            SampleFormat::F32 => SND_PCM_FORMAT_FLOAT_LE,
            SampleFormat::S32 => SND_PCM_FORMAT_S32_LE,
            SampleFormat::S16 => SND_PCM_FORMAT_S16_LE,
        }
    }

    pub fn bytes(self) -> usize {
        match self {
            SampleFormat::F32 | SampleFormat::S32 => 4,
            SampleFormat::S16 => 2,
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            SampleFormat::F32 => "F32_LE",
            SampleFormat::S32 => "S32_LE",
            SampleFormat::S16 => "S16_LE",
        }
    }
}

#[derive(Debug, Clone)]
pub struct DirectionCaps {
    pub channels_min: u32,
    pub channels_max: u32,
    pub formats: Vec<SampleFormat>,
    pub rates: Vec<u32>,
    pub period_sizes: Vec<u32>,
}

enum ProbeResult {
    Caps(DirectionCaps),
    Busy,
    Error(String),
}

#[derive(Debug, Clone)]
struct CardInfo {
    index: u32,
    id: String,
    driver: String,
    name: String,
    description: String,
    #[allow(dead_code)]
    usb: bool,
    #[allow(dead_code)]
    manufacturer: Option<String>,
}

fn parse_cards() -> Vec<CardInfo> {
    let mut raw: Vec<(u32, String, String, String)> = Vec::new();
    let Ok(content) = std::fs::read_to_string("/proc/asound/cards") else {
        return Vec::new();
    };
    let lines: Vec<&str> = content.lines().collect();
    let mut i = 0;
    while i < lines.len() {
        let line = lines[i];
        let trimmed = line.trim_start();
        if trimmed.as_bytes().first().map(|c| c.is_ascii_digit()).unwrap_or(false) && trimmed.contains('[') && trimmed.contains("]:") {
            let lb = trimmed.find('[').unwrap();
            let rb = trimmed.find(']').unwrap();
            let index = trimmed[..lb].trim().parse::<u32>().unwrap_or(0);
            let id = trimmed[lb + 1..rb].trim().to_string();
            let after = trimmed[rb + 2..].trim();
            let (driver, name) = after
                .split_once(" - ")
                .map(|(d, n)| (d.trim().to_string(), n.trim().to_string()))
                .unwrap_or_else(|| (after.to_string(), after.to_string()));
            let description = lines.get(i + 1).map(|l| l.trim().to_string()).unwrap_or_default();
            raw.push((index, id, driver, name));
            // Store description separately by replacing the last entry later;
            // simpler: use a parallel vector.
            let _ = description;
            i += 2;
            continue;
        }
        i += 1;
    }
    // Second pass to associate the description line with each card.
    let mut cards = Vec::new();
    let mut line_idx = 0usize;
    let mut card_pos = 0usize;
    while line_idx < lines.len() {
        let trimmed = lines[line_idx].trim_start();
        if trimmed.as_bytes().first().map(|c| c.is_ascii_digit()).unwrap_or(false) && trimmed.contains('[') && trimmed.contains("]:") {
            if let Some((index, id, driver, name)) = raw.get(card_pos) {
                let description = lines.get(line_idx + 1).map(|l| l.trim().to_string()).unwrap_or_default();
                let sysfs = format!("/sys/class/sound/card{index}/device");
                let canonical = std::fs::canonicalize(&sysfs).unwrap_or_default();
                let usb = std::path::Path::new(&format!("/proc/asound/card{index}/usbid")).exists()
                    || canonical.to_string_lossy().contains("/usb")
                    || driver.to_ascii_lowercase().contains("usb");
                let manufacturer = read_usb_manufacturer(&canonical);
                cards.push(CardInfo {
                    index: *index,
                    id: id.clone(),
                    driver: driver.clone(),
                    name: name.clone(),
                    description,
                    usb,
                    manufacturer,
                });
                card_pos += 1;
            }
            line_idx += 2;
        } else {
            line_idx += 1;
        }
    }
    cards
}

fn read_usb_manufacturer(canonical: &Path) -> Option<String> {
    let mut cur = Some(canonical);
    for _ in 0..6 {
        let path = cur?;
        let mf = path.join("manufacturer");
        if let Ok(text) = std::fs::read_to_string(&mf) {
            let s = text.trim().to_string();
            if !s.is_empty() {
                return Some(s);
            }
        }
        cur = path.parent();
    }
    None
}

unsafe fn close_pcm(api: &AlsaApi, pcm: *mut SndPcm) {
    if !pcm.is_null() {
        (api.snd_pcm_close)(pcm);
    }
}

fn probe_direction(api: &AlsaApi, open_name: &str, stream: c_int) -> ProbeResult {
    let cname = match CString::new(open_name) {
        Ok(c) => c,
        Err(_) => return ProbeResult::Error("invalid device name".to_string()),
    };
    let mut pcm: *mut SndPcm = std::ptr::null_mut();
    // SAFETY: valid C strings and out pointers; handle checked below.
    let rc = unsafe { (api.snd_pcm_open)(&mut pcm, cname.as_ptr(), stream, SND_PCM_NONBLOCK) };
    if rc < 0 {
        let errno = -rc;
        return if errno == libc::EBUSY {
            ProbeResult::Busy
        } else {
            ProbeResult::Error(api.err_str(rc))
        };
    }

    let mut hwp: *mut SndPcmHwParams = std::ptr::null_mut();
    // SAFETY: ALSA allocates an opaque hw_params; every path frees it.
    let result = unsafe {
        if (api.snd_pcm_hw_params_malloc)(&mut hwp) < 0 {
            ProbeResult::Error("hw_params_malloc failed".to_string())
        } else if (api.snd_pcm_hw_params_any)(pcm, hwp) < 0 {
            let e = api.err_str(-1);
            ProbeResult::Error(format!("hw_params_any failed: {e}"))
        } else {
            (api.snd_pcm_hw_params_set_access)(pcm, hwp, SND_PCM_ACCESS_RW_INTERLEAVED);
            let mut cmin: c_uint = 0;
            let mut cmax: c_uint = 0;
            (api.snd_pcm_hw_params_get_channels_min)(hwp, &mut cmin);
            (api.snd_pcm_hw_params_get_channels_max)(hwp, &mut cmax);
            let formats: Vec<SampleFormat> = [SampleFormat::F32, SampleFormat::S32, SampleFormat::S16]
                .into_iter()
                .filter(|f| (api.snd_pcm_hw_params_test_format)(pcm, hwp, f.alsa_id()) == 0)
                .collect();
            let rates: Vec<u32> = a4l_core::STANDARD_SAMPLE_RATES
                .iter()
                .copied()
                .filter(|r| (api.snd_pcm_hw_params_test_rate)(pcm, hwp, *r, 0) == 0)
                .collect();
            let period_sizes: Vec<u32> = a4l_core::STANDARD_BUFFER_FRAMES
                .iter()
                .copied()
                .filter(|p| (api.snd_pcm_hw_params_test_period_size)(pcm, hwp, *p as SndPcmUframes, 0) == 0)
                .collect();
            if cmax == 0 && cmin == 0 {
                ProbeResult::Error("device reports no channels".to_string())
            } else {
                ProbeResult::Caps(DirectionCaps {
                    channels_min: cmin,
                    channels_max: cmax,
                    formats,
                    rates,
                    period_sizes,
                })
            }
        }
    };
    unsafe {
        if !hwp.is_null() {
            (api.snd_pcm_hw_params_free)(hwp);
        }
        close_pcm(api, pcm);
    }
    result
}

fn sysfs_bus(card_index: u32) -> (bool, String) {
    let sysfs = format!("/sys/class/sound/card{card_index}/device");
    let canonical = std::fs::canonicalize(&sysfs).unwrap_or_default();
    let text = canonical.to_string_lossy().to_string();
    let usb = text.contains("/usb") || Path::new(&format!("/proc/asound/card{card_index}/usbid")).exists();
    (usb, text)
}

fn classify(
    name: &str,
    driver: &str,
    usb: bool,
    channels: u32,
) -> (DeviceKind, String) {
    let lower_name = name.to_ascii_lowercase();
    let lower_driver = driver.to_ascii_lowercase();
    if lower_name.contains("hdmi") || lower_name.contains("displayport") {
        return (DeviceKind::Hdmi, "HDMI".to_string());
    }
    if lower_name.contains("bluetooth") {
        return (DeviceKind::Bluetooth, "Bluetooth".to_string());
    }
    if usb || lower_driver.contains("usb") {
        let pro_keywords = [
            "scarlett", "clarett", "motu", "rme", "fireface", "behringer", "umc", "focusrite",
            "audient", "presonus", "studio", "interface", "mixer", "mix", "qudelix", "topping",
            "fiio", "smsl", "steinberg", "ur22", "komplete", "arturia", "minifuse", "native instruments",
        ];
        let pro = channels > 2 || pro_keywords.iter().any(|k| lower_name.contains(k));
        return (
            if pro { DeviceKind::Professional } else { DeviceKind::Usb },
            "USB".to_string(),
        );
    }
    if lower_driver.contains("hda") || lower_name.contains("hda") || lower_name.contains("intel") && lower_name.contains("pch") {
        return (DeviceKind::Onboard, "PCIe (HDA)".to_string());
    }
    (DeviceKind::Other, "Internal".to_string())
}

fn read_hw_params_state(card: u32, device: u32, capture: bool) -> (Option<u32>, Option<u32>) {
    let dir = if capture { 'c' } else { 'p' };
    let path = format!("/proc/asound/card{card}/pcm{device}{dir}/sub0/hw_params");
    let Ok(text) = std::fs::read_to_string(path) else {
        return (None, None);
    };
    if text.trim() == "closed" {
        return (None, None);
    }
    let mut rate = None;
    let mut period = None;
    for line in text.lines() {
        if let Some(rest) = line.strip_prefix("rate:") {
            if let Some(tok) = rest.split_whitespace().next() {
                if let Ok(v) = tok.parse::<u32>() {
                    rate = Some(v);
                }
            }
        }
        if let Some(rest) = line.strip_prefix("period_size:") {
            if let Some(tok) = rest.split_whitespace().next() {
                if let Ok(v) = tok.parse::<u32>() {
                    period = Some(v);
                }
            }
        }
    }
    (rate, period)
}

fn momentary_rate_from_stream(card: u32) -> Option<u32> {
    let text = std::fs::read_to_string(format!("/proc/asound/card{card}/stream0")).ok()?;
    for line in text.lines() {
        if let Some(idx) = line.find("Momentary freq =") {
            let rest = &line[idx + "Momentary freq =".len()..];
            if let Some(tok) = rest.split_whitespace().next() {
                if let Ok(v) = tok.parse::<u32>() {
                    return Some(v);
                }
            }
        }
    }
    None
}

/// Discover direct ALSA hardware devices and probe their real capabilities.
/// Returns the parsed devices plus backend availability information.
pub fn discover() -> (Vec<AudioDevice>, BackendInfo) {
    let api = match api() {
        Ok(a) => a,
        Err(e) => {
            return (
                Vec::new(),
                BackendInfo {
                    backend: BackendKind::Alsa,
                    available: false,
                    version: None,
                    summary: "libasound.so.2 is not available".to_string(),
                    detail: Some(e),
                },
            );
        }
    };

    let mut devices = Vec::new();
    let cards = parse_cards();

    // Collect candidates from ALSA's own PCM name hints, keeping only direct
    // hardware devices (`hw:CARD=...,DEV=...`). Plugin names such as `default`,
    // `pipewire` or `plughw:` are intentionally excluded: this backend talks to
    // the kernel hardware directly without hidden conversions.
    let mut candidates: Vec<(String, String, String)> = Vec::new(); // (open_name, card_id, pcm_label)
    unsafe {
        let key_pcm = CString::new("pcm").unwrap();
        let key_name = CString::new("NAME").unwrap();
        let key_desc = CString::new("DESC").unwrap();
        let mut hints: *mut *mut c_void = std::ptr::null_mut();
        if (api.snd_device_name_hint)(-1, key_pcm.as_ptr(), &mut hints) == 0 && !hints.is_null() {
            let mut i = 0isize;
            loop {
                let hint = *hints.offset(i);
                if hint.is_null() {
                    break;
                }
                if let Some(name) = api.hint_string(hint, key_name.as_bytes()) {
                    if let Some(rest) = name.strip_prefix("hw:") {
                        if let Some(card_part) = rest.split(',').find(|p| p.starts_with("CARD=")) {
                            let mut card_id = card_part.trim_start_matches("CARD=").to_string();
                            // strip any trailing modifiers like "CARD=PCH"
                            if let Some(pos) = card_id.find(|c: char| c == ',' || c == ' ') {
                                card_id.truncate(pos);
                            }
                            let desc = api.hint_string(hint, key_desc.as_bytes()).unwrap_or_default();
                            let first_line = desc.lines().next().unwrap_or("").trim().to_string();
                            let pcm_label = first_line
                                .split_once(',')
                                .map(|(_, r)| r.trim().to_string())
                                .unwrap_or_default();
                            if candidates.iter().all(|(n, _, _)| n != &name) {
                                candidates.push((name, card_id, pcm_label));
                            }
                        }
                    }
                }
                i += 1;
            }
            (api.snd_device_name_free_hint)(hints);
        }
    }

    let mut seen = std::collections::HashSet::new();
    for (open_name, card_id, pcm_label) in candidates {
        let card = cards.iter().find(|c| c.id == card_id);
        let Some(card) = card else { continue };
        let dev_num = open_name
            .split(',')
            .find_map(|p| p.strip_prefix("DEV="))
            .and_then(|v| v.parse::<u32>().ok())
            .unwrap_or(0);
        if !seen.insert((card.index, dev_num)) {
            continue;
        }

        let pb = probe_direction(api, &open_name, SND_PCM_STREAM_PLAYBACK);
        let cap = probe_direction(api, &open_name, SND_PCM_STREAM_CAPTURE);

        let busy = matches!(pb, ProbeResult::Busy) || matches!(cap, ProbeResult::Busy);
        let out_caps = match &pb { ProbeResult::Caps(c) => Some(c.clone()), _ => None };
        let in_caps = match &cap { ProbeResult::Caps(c) => Some(c.clone()), _ => None };

        let out_channels = out_caps.as_ref().map(|c| c.channels_max).unwrap_or(0);
        let in_channels = in_caps.as_ref().map(|c| c.channels_max).unwrap_or(0);
        let mut out_rates = out_caps.as_ref().map(|c| c.rates.clone()).unwrap_or_default();
        let mut in_rates = in_caps.as_ref().map(|c| c.rates.clone()).unwrap_or_default();
        out_rates.sort_unstable();
        in_rates.sort_unstable();
        let mut all_rates: Vec<u32> = out_rates.iter().chain(in_rates.iter()).copied().collect();
        all_rates.sort_unstable();
        all_rates.dedup();
        let mut all_periods: Vec<u32> = out_caps
            .as_ref()
            .map(|c| c.period_sizes.clone())
            .unwrap_or_default()
            .into_iter()
            .chain(in_caps.as_ref().map(|c| c.period_sizes.clone()).unwrap_or_default())
            .collect();
        all_periods.sort_unstable();
        all_periods.dedup();
        let fmt = |c: &Option<DirectionCaps>| -> Vec<String> {
            c.as_ref()
                .map(|c| c.formats.iter().map(|f| f.label().to_string()).collect())
                .unwrap_or_default()
        };
        let out_formats = fmt(&out_caps);
        let in_formats = fmt(&in_caps);
        let mut all_formats: Vec<String> = out_formats.iter().chain(in_formats.iter()).cloned().collect();
        all_formats.sort();
        all_formats.dedup();

        let (usb_sysfs, bus_path) = sysfs_bus(card.index);
        let usb = card.usb || usb_sysfs;
        let max_channels = in_channels.max(out_channels);

        let display_name = if pcm_label.is_empty()
            || pcm_label.eq_ignore_ascii_case(&card.name)
            || card.name.to_ascii_lowercase().contains(&pcm_label.to_ascii_lowercase())
        {
            card.name.clone()
        } else {
            format!("{} · {}", card.name, pcm_label)
        };
        let description = if card.description.is_empty() {
            format!("{} {}", card.driver, display_name)
        } else {
            card.description.clone()
        };
        let (kind, connection) = classify(&display_name, &card.driver, usb, max_channels);

        let status = if in_caps.is_some() || out_caps.is_some() {
            DeviceStatus::Available
        } else if busy {
            DeviceStatus::Busy
        } else {
            DeviceStatus::Unavailable
        };
        let status_detail = match (&pb, &cap, status) {
            (_, _, DeviceStatus::Busy) => Some(
                "In use by another audio server (for example PipeWire). Direct ALSA access is exclusive; stop or release the device there, or use the PipeWire backend."
                    .to_string(),
            ),
            (ProbeResult::Error(e), ProbeResult::Error(e2), DeviceStatus::Unavailable) => {
                Some(format!("playback: {e}; capture: {e2}"))
            }
            _ => None,
        };
        let (mut cur_rate, mut cur_period) = read_hw_params_state(card.index, dev_num, false);
        if cur_rate.is_none() {
            let (r, p) = read_hw_params_state(card.index, dev_num, true);
            cur_rate = r.or_else(|| momentary_rate_from_stream(card.index));
            cur_period = cur_period.or(p);
        }

        devices.push(AudioDevice {
            id: format!("alsa:{open_name}"),
            backend: BackendKind::Alsa,
            kind,
            name: display_name,
            description,
            manufacturer: card.manufacturer.clone(),
            connection,
            bus_path: if bus_path.is_empty() { None } else { Some(bus_path) },
            alsa_card: Some(card.index),
            alsa_device: Some(dev_num),
            input_channels: in_channels,
            output_channels: out_channels,
            sample_rates: all_rates,
            input_sample_rates: in_rates,
            output_sample_rates: out_rates,
            formats: all_formats,
            input_formats: in_formats,
            output_formats: out_formats,
            buffer_sizes: all_periods,
            status,
            status_detail,
            current_sample_rate: cur_rate,
            current_buffer_frames: cur_period,
            is_default: false,
            duplex: in_caps.is_some() && out_caps.is_some(),
            clock_domain: format!("alsa:card{}", card.index),
            input_node: None,
            output_node: None,
            note: None,
        });
    }

    devices.sort_by(|a, b| {
        (a.alsa_card, a.alsa_device, &a.name).cmp(&(b.alsa_card, b.alsa_device, &b.name))
    });

    let version = api.version();
    let info = BackendInfo {
        backend: BackendKind::Alsa,
        available: true,
        version: Some(version.clone()),
        summary: format!(
            "libasound {version} · {} direct hardware device(s)",
            devices.len()
        ),
        detail: Some(
            "Direct kernel PCM access via hw: devices. Exclusive while the engine is running; no hidden format or rate conversion."
                .to_string(),
        ),
    };
    (devices, info)
}

// ---------------------------------------------------------------------------
// PCM stream access
// ---------------------------------------------------------------------------

#[derive(Debug, Clone)]
pub struct AlsaStreamParams {
    pub open_name: String,
    pub sample_rate: u32,
    pub buffer_frames: u32,
    pub periods: u32,
    pub channels: u32,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PcmError {
    /// Recoverable XRUN (EPIPE) or suspend (ESTRPIPE); engine already recovered.
    Xrun(c_int),
    /// Unrecoverable error (device unplugged, invalid state, ...).
    Fatal(c_int),
}

impl PcmError {
    pub fn describe(self, api: &AlsaApi) -> String {
        match self {
            PcmError::Xrun(e) => format!("XRUN recovered ({})", api.err_str(e)),
            PcmError::Fatal(e) => format!("fatal PCM error: {}", api.err_str(e)),
        }
    }
}

pub struct AlsaPcm {
    api: &'static AlsaApi,
    pcm: *mut SndPcm,
    stream: c_int,
    pub format: SampleFormat,
    pub channels: u32,
    pub period_frames: u32,
    pub buffer_frames: u32,
    pub periods: u32,
    pub sample_rate: u32,
}

// The handle is created inside, and exclusively used by, one worker thread.
unsafe impl Send for AlsaPcm {}

impl AlsaPcm {
    /// Open and configure a direct hardware PCM with exact parameters. Fails
    /// cleanly if the hardware cannot provide the requested rate, period,
    /// period count, channel count, or a supported sample format.
    pub fn open(stream: c_int, params: &AlsaStreamParams) -> Result<Self, String> {
        let api = api()?;
        let cname = CString::new(params.open_name.as_str()).map_err(|_| "invalid ALSA device name".to_string())?;
        let mut pcm: *mut SndPcm = std::ptr::null_mut();
        // Blocking mode is used for the audio workers: on several HDA and USB
        // drivers non-blocking I/O combined with poll() causes spurious EPIPEs.
        // Workers wait with `snd_pcm_wait(..., 50)` before each I/O so they can
        // observe the stop flag within ~50 ms without sacrificing stability.
        let rc = unsafe { (api.snd_pcm_open)(&mut pcm, cname.as_ptr(), stream, 0) };
        if rc < 0 {
            return Err(format!(
                "cannot open {} ({}): {}",
                params.open_name,
                if stream == SND_PCM_STREAM_PLAYBACK { "playback" } else { "capture" },
                api.err_str(rc)
            ));
        }
        let fail = |api: &AlsaApi, pcm: *mut SndPcm, msg: String| -> Result<AlsaPcm, String> {
            unsafe { close_pcm(api, pcm) };
            Err(msg)
        };

        let mut hwp: *mut SndPcmHwParams = std::ptr::null_mut();
        let mut swp: *mut SndPcmSwParams = std::ptr::null_mut();
        macro_rules! chk {
            ($rc:expr, $what:expr) => {{
                let r = $rc;
                if r < 0 {
                    unsafe {
                        if !hwp.is_null() { (api.snd_pcm_hw_params_free)(hwp); }
                        if !swp.is_null() { (api.snd_pcm_sw_params_free)(swp); }
                    }
                    return fail(&api, pcm, format!("{}: {}", $what, api.err_str(r)));
                }
            }};
        }
        unsafe {
            chk!((api.snd_pcm_hw_params_malloc)(&mut hwp), "hw_params_malloc");
            chk!((api.snd_pcm_hw_params_any)(pcm, hwp), "hw_params_any");
            chk!(
                (api.snd_pcm_hw_params_set_access)(pcm, hwp, SND_PCM_ACCESS_RW_INTERLEAVED),
                "set_access(RW_INTERLEAVED)"
            );
            // Prefer float (no conversion), then 32-bit and 16-bit integer.
            let mut chosen = None;
            for f in [SampleFormat::F32, SampleFormat::S32, SampleFormat::S16] {
                if (api.snd_pcm_hw_params_test_format)(pcm, hwp, f.alsa_id()) == 0 {
                    if (api.snd_pcm_hw_params_set_format)(pcm, hwp, f.alsa_id()) == 0 {
                        chosen = Some(f);
                        break;
                    }
                }
            }
            let Some(format) = chosen else {
                unsafe {
                    (api.snd_pcm_hw_params_free)(hwp);
                }
                return fail(
                    &api,
                    pcm,
                    format!(
                        "{} does not support F32_LE, S32_LE or S16_LE interleaved samples",
                        params.open_name
                    ),
                );
            };
            chk!(
                (api.snd_pcm_hw_params_set_channels)(pcm, hwp, params.channels as c_uint),
                "set_channels"
            );
            chk!(
                (api.snd_pcm_hw_params_set_rate)(pcm, hwp, params.sample_rate as c_uint, 0),
                "set_rate"
            );
            let mut dir: c_int = 0;
            chk!(
                (api.snd_pcm_hw_params_set_period_size)(pcm, hwp, params.buffer_frames as SndPcmUframes, dir),
                "set_period_size"
            );
            dir = 0;
            chk!(
                (api.snd_pcm_hw_params_set_periods)(pcm, hwp, params.periods as c_uint, dir),
                "set_periods"
            );
            chk!((api.snd_pcm_hw_params)(pcm, hwp), "hw_params");

            let mut actual_rate: c_uint = 0;
            let mut actual_periods: c_uint = 0;
            let mut actual_period: SndPcmUframes = 0;
            let mut actual_buffer: SndPcmUframes = 0;
            dir = 0;
            (api.snd_pcm_hw_params_get_rate)(hwp, &mut actual_rate, &mut dir);
            (api.snd_pcm_hw_params_get_periods)(hwp, &mut actual_periods, &mut dir);
            let _ = (api.snd_pcm_hw_params_get_period_size)(hwp, &mut actual_period, &mut dir);
            let _ = (api.snd_pcm_hw_params_get_buffer_size)(hwp, &mut actual_buffer);

            if actual_period as u32 != params.buffer_frames {
                unsafe {
                    (api.snd_pcm_hw_params_free)(hwp);
                }
                return fail(
                    &api,
                    pcm,
                    format!(
                        "{} rounded the period size to {} frames (requested {})",
                        params.open_name, actual_period, params.buffer_frames
                    ),
                );
            }
            if actual_buffer as usize != params.buffer_frames as usize * params.periods as usize
                || actual_periods != params.periods as c_uint
            {
                unsafe {
                    (api.snd_pcm_hw_params_free)(hwp);
                }
                return fail(
                    &api,
                    pcm,
                    format!(
                        "{} cannot use exactly {} periods of {} frames (hardware gave {} periods / {} frames)",
                        params.open_name, params.periods, params.buffer_frames, actual_periods, actual_buffer
                    ),
                );
            }
            if actual_rate != params.sample_rate as c_uint {
                unsafe {
                    (api.snd_pcm_hw_params_free)(hwp);
                }
                return fail(
                    &api,
                    pcm,
                    format!(
                        "{} runs at {} Hz instead of requested {} Hz",
                        params.open_name, actual_rate, params.sample_rate
                    ),
                );
            }

            chk!((api.snd_pcm_sw_params_malloc)(&mut swp), "sw_params_malloc");
            chk!((api.snd_pcm_sw_params_current)(pcm, swp), "sw_params_current");
            chk!(
                (api.snd_pcm_sw_params_set_start_threshold)(pcm, swp, actual_buffer),
                "sw_params_set_start_threshold"
            );
            chk!(
                (api.snd_pcm_sw_params_set_avail_min)(pcm, swp, actual_period),
                "sw_params_set_avail_min"
            );
            chk!((api.snd_pcm_sw_params)(pcm, swp), "sw_params");
            chk!((api.snd_pcm_prepare)(pcm), "prepare");
            (api.snd_pcm_hw_params_free)(hwp);
            (api.snd_pcm_sw_params_free)(swp);

            Ok(Self {
                api,
                pcm,
                stream,
                format,
                channels: params.channels,
                period_frames: params.buffer_frames,
                buffer_frames: actual_buffer as u32,
                periods: actual_periods,
                sample_rate: actual_rate,
            })
        }
    }

    pub fn start_capture(&self) {
        if self.stream == SND_PCM_STREAM_CAPTURE {
            unsafe {
                let _ = (self.api.snd_pcm_start)(self.pcm);
            }
        }
    }

    fn recover(&mut self, err: c_int) -> Result<(), PcmError> {
        // SAFETY: pcm handle is valid and owned by this object.
        let rc = unsafe { (self.api.snd_pcm_recover)(self.pcm, err, 1) };
        if rc < 0 {
            Err(PcmError::Fatal(rc))
        } else {
            if self.stream == SND_PCM_STREAM_CAPTURE {
                unsafe {
                    let _ = (self.api.snd_pcm_start)(self.pcm);
                }
            }
            Ok(())
        }
    }

    /// Wait up to 50 ms for the PCM to become ready, then perform one blocking
    /// period of I/O. Returns when `stop` is observed so workers shut down
    /// promptly without calling ALSA from another thread.
    fn wait_ready(&mut self, stop: &AtomicBool) -> Result<bool, PcmError> {
        loop {
            if stop.load(Ordering::Relaxed) {
                return Ok(false);
            }
            let rc = unsafe { (self.api.snd_pcm_wait)(self.pcm, 50) };
            if rc > 0 {
                return Ok(true);
            }
            if rc == 0 {
                return Ok(false); // timeout: caller re-checks stop and retries
            }
            if rc == -libc::EINTR {
                continue;
            }
            if rc == -libc::EPIPE || rc == -libc::ESTRPIPE {
                self.recover(rc)?;
                return Err(PcmError::Xrun(rc));
            }
            return Err(PcmError::Fatal(rc));
        }
    }

    /// Read exactly one period into `raw` (bytes). May return fewer frames
    /// (including 0) when `stop` is set. The caller decodes with `self.format`.
    pub fn read_period(&mut self, raw: &mut [u8], stop: &AtomicBool) -> Result<usize, PcmError> {
        let period = self.period_frames as usize;
        let ch = self.channels as usize;
        let width = self.format.bytes();
        let mut got = 0usize;
        while got < period {
            if !self.wait_ready(stop)? {
                if stop.load(Ordering::Relaxed) {
                    return Ok(got);
                }
                continue;
            }
            if stop.load(Ordering::Relaxed) {
                return Ok(got);
            }
            let ptr = unsafe { raw.as_mut_ptr().add(got * ch * width) } as *mut c_void;
            let n = unsafe { (self.api.snd_pcm_readi)(self.pcm, ptr, (period - got) as SndPcmUframes) };
            if n > 0 {
                got += n as usize;
                continue;
            }
            if n == 0 {
                continue;
            }
            let err = n as c_int;
            if err == -libc::EINTR || err == -libc::EAGAIN {
                continue;
            }
            if err == -libc::EPIPE || err == -libc::ESTRPIPE {
                self.recover(err)?;
                return Err(PcmError::Xrun(err));
            }
            return Err(PcmError::Fatal(err));
        }
        Ok(got)
    }

    /// Write exactly one period from `raw` (bytes). Returns early on stop.
    pub fn write_period(&mut self, raw: &[u8], stop: &AtomicBool) -> Result<(), PcmError> {
        let period = self.period_frames as usize;
        let ch = self.channels as usize;
        let width = self.format.bytes();
        let mut sent = 0usize;
        while sent < period {
            if !self.wait_ready(stop)? {
                if stop.load(Ordering::Relaxed) {
                    return Ok(());
                }
                continue;
            }
            if stop.load(Ordering::Relaxed) {
                return Ok(());
            }
            let ptr = unsafe { raw.as_ptr().add(sent * ch * width) } as *const c_void;
            let n = unsafe { (self.api.snd_pcm_writei)(self.pcm, ptr, (period - sent) as SndPcmUframes) };
            if n > 0 {
                sent += n as usize;
                continue;
            }
            if n == 0 {
                continue;
            }
            let err = n as c_int;
            if err == -libc::EINTR || err == -libc::EAGAIN {
                continue;
            }
            if err == -libc::EPIPE || err == -libc::ESTRPIPE {
                self.recover(err)?;
                return Err(PcmError::Xrun(err));
            }
            return Err(PcmError::Fatal(err));
        }
        Ok(())
    }

    pub fn state(&self) -> c_int {
        unsafe { (self.api.snd_pcm_state)(self.pcm) }
    }

    /// Device-reported delay in frames (`snd_pcm_delay`), if the kernel gives
    /// a non-negative value.
    pub fn delay_frames(&self) -> Option<i64> {
        let mut frames: SndPcmSframes = 0;
        let rc = unsafe { (self.api.snd_pcm_delay)(self.pcm, &mut frames) };
        if rc == 0 && frames >= 0 {
            Some(frames as i64)
        } else {
            None
        }
    }
}

impl Drop for AlsaPcm {
    fn drop(&mut self) {
        if !self.pcm.is_null() {
            unsafe {
                (self.api.snd_pcm_drop)(self.pcm);
                (self.api.snd_pcm_close)(self.pcm);
            }
            self.pcm = std::ptr::null_mut();
        }
    }
}

// ---------------------------------------------------------------------------
// Sample conversion (allocation-free, called only from worker threads)
// ---------------------------------------------------------------------------

/// Convert interleaved hardware samples in `raw` to `f32` in `out`.
pub fn decode_to_f32(raw: &[u8], format: SampleFormat, samples: usize, out: &mut [f32]) {
    let n = samples.min(out.len());
    match format {
        SampleFormat::F32 => {
            for (i, b) in raw[..n * 4].chunks_exact(4).enumerate().take(n) {
                out[i] = f32::from_le_bytes([b[0], b[1], b[2], b[3]]);
            }
        }
        SampleFormat::S32 => {
            for (i, b) in raw[..n * 4].chunks_exact(4).enumerate().take(n) {
                let v = i32::from_le_bytes([b[0], b[1], b[2], b[3]]);
                out[i] = v as f32 / 2_147_483_648.0;
            }
        }
        SampleFormat::S16 => {
            for (i, b) in raw[..n * 2].chunks_exact(2).enumerate().take(n) {
                let v = i16::from_le_bytes([b[0], b[1]]);
                out[i] = v as f32 / 32_768.0;
            }
        }
    }
}

/// Convert interleaved `f32` samples in `inp` to hardware format in `raw`.
pub fn encode_from_f32(inp: &[f32], format: SampleFormat, samples: usize, raw: &mut [u8]) {
    let n = samples.min(inp.len());
    match format {
        SampleFormat::F32 => {
            for i in 0..n {
                raw[i * 4..i * 4 + 4].copy_from_slice(&inp[i].to_le_bytes());
            }
        }
        SampleFormat::S32 => {
            for i in 0..n {
                let v = (inp[i].clamp(-1.0, 1.0) as f64 * 2_147_483_647.0) as i32;
                raw[i * 4..i * 4 + 4].copy_from_slice(&v.to_le_bytes());
            }
        }
        SampleFormat::S16 => {
            for i in 0..n {
                let v = (inp[i].clamp(-1.0, 1.0) as f64 * 32_767.0) as i16;
                raw[i * 2..i * 2 + 2].copy_from_slice(&v.to_le_bytes());
            }
        }
    }
}

/// Convenience used by diagnostics/tests; returns XrunKind label for an ALSA
/// error if it is an XRUN.
pub fn xrun_kind_for(err: c_int) -> Option<XrunKind> {
    if err == -libc::EPIPE || err == -libc::ESTRPIPE {
        Some(XrunKind::Xrun)
    } else {
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sample_roundtrip_conversions() {
        let src = [0.0f32, 0.5, -0.5, 1.0, -1.0];
        for fmt in [SampleFormat::F32, SampleFormat::S32, SampleFormat::S16] {
            let mut raw = vec![0u8; src.len() * fmt.bytes()];
            encode_from_f32(&src, fmt, src.len(), &mut raw);
            let mut out = [0.0f32; 5];
            decode_to_f32(&raw, fmt, src.len(), &mut out);
            for (a, b) in src.iter().zip(out.iter()) {
                let tol = if fmt == SampleFormat::S16 { 1e-4 } else { 1e-6 };
                assert!((a - b).abs() <= tol, "{fmt:?}: {a} vs {b}");
            }
        }
    }

    #[test]
    fn libasound_loads_and_reports_version() {
        // On systems without ALSA this test is skipped rather than failing.
        if let Ok(api) = api() {
            assert!(!api.version().is_empty());
        }
    }

    #[test]
    fn discovery_does_not_panic() {
        let (_devices, info) = discover();
        if info.available {
            for d in _devices {
                assert!(d.id.starts_with("alsa:hw:"));
                assert!(d.clock_domain.starts_with("alsa:card"));
            }
        }
    }
}
