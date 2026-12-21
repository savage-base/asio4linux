//! Host overview, diagnostic report assembly and Markdown export.

use crate::alsa;
use crate::config::{EngineConfig, Preferences};
use a4l_core::diagnostics::render_diagnostic_markdown;
use crate::device::DeviceList;
use crate::jack;
use crate::paths;
use crate::pipewire;
use crate::realtime::rtkit_available;
use crate::system::{ComponentStatus, DiagnosticReport, OptimizationAudit, SystemOverview};
use crate::telemetry::{now_rfc3339, EngineTelemetry, XrunEvent};
use crate::validation::validate_config;
use std::collections::BTreeMap;
use std::fs;
use std::path::PathBuf;

fn parse_os_release() -> BTreeMap<String, String> {
    let mut map = BTreeMap::new();
    let Ok(text) = fs::read_to_string("/etc/os-release") else {
        return map;
    };
    for line in text.lines() {
        let line = line.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        if let Some((k, v)) = line.split_once('=') {
            map.insert(k.trim().to_string(), v.trim().trim_matches('"').to_string());
        }
    }
    map
}

fn uname_strings() -> (String, String, String) {
    // SAFETY: uname fills a plain-old-data struct; strings are NUL terminated.
    unsafe {
        let mut uts: libc::utsname = std::mem::zeroed();
        if libc::uname(&mut uts) != 0 {
            return ("unknown".to_string(), "unknown".to_string(), "unknown".to_string());
        }
        let c = |arr: &[libc::c_char]| {
            std::ffi::CStr::from_ptr(arr.as_ptr())
                .to_string_lossy()
                .to_string()
        };
        (
            c(&uts.sysname),
            c(&uts.release),
            c(&uts.version),
        )
    }
}

fn hostname() -> String {
    let mut buf = [0u8; 256];
    // SAFETY: gethostname writes at most buf.len() bytes.
    let rc = unsafe { libc::gethostname(buf.as_mut_ptr() as *mut libc::c_char, buf.len() - 1) };
    if rc == 0 {
        let end = buf.iter().position(|b| *b == 0).unwrap_or(buf.len());
        String::from_utf8_lossy(&buf[..end]).to_string()
    } else {
        "unknown".to_string()
    }
}

fn trim_version(s: &str) -> String {
    s.trim().trim_start_matches("v").to_string()
}

/// Build the static host and audio stack overview.
pub fn build_overview(devices: &DeviceList, daemon_started_at: &str) -> SystemOverview {
    let os = parse_os_release();
    let (_sysname, release, version) = uname_strings();
    let systemd = std::path::Path::new("/run/systemd/system").exists();
    let pw_version = pipewire::server_version().or_else(pipewire::linked_version);
    let pw_running = pipewire::server_version().is_some();

    let (alsa_installed, alsa_version) = match alsa::sys::api() {
        Ok(api) => (true, Some(api.version())),
        Err(_) => (false, None),
    };
    let jack_lib = jack::library_available();
    let jack_running = devices.backend_info(crate::device::BackendKind::Jack).map(|b| b.available).unwrap_or(false);
    let rtkit = rtkit_available();

    SystemOverview {
        app_name: a4l_core::APP_NAME.to_string(),
        app_version: a4l_core::APP_VERSION.to_string(),
        protocol_version: a4l_core::PROTOCOL_VERSION,
        daemon_pid: std::process::id(),
        daemon_started_at: daemon_started_at.to_string(),
        hostname: hostname(),
        os_name: os.get("PRETTY_NAME").or_else(|| os.get("NAME")).cloned().unwrap_or_else(|| "Linux".to_string()),
        os_version: os.get("VERSION_ID").or_else(|| os.get("VERSION")).cloned().unwrap_or_default(),
        os_id: os.get("ID").cloned().unwrap_or_else(|| "linux".to_string()),
        os_like: os.get("ID_LIKE").cloned().unwrap_or_default(),
        kernel_version: version,
        kernel_release: release,
        architecture: std::env::consts::ARCH.to_string(),
        config_dir: paths::config_dir().to_string_lossy().to_string(),
        profiles_dir: paths::profiles_dir().to_string_lossy().to_string(),
        exports_dir: paths::exports_dir().to_string_lossy().to_string(),
        socket_path: paths::socket_path().to_string_lossy().to_string(),
        backends: devices.backends.clone(),
        pipewire: ComponentStatus {
            name: "PipeWire".to_string(),
            installed: pw_version.is_some(),
            version: pw_version.map(|v| trim_version(&v)),
            running: pw_running,
            detail: Some(if pw_running {
                "PipeWire server is reachable; graph clock metadata is available.".to_string()
            } else {
                "PipeWire server is not reachable on the user session bus.".to_string()
            }),
        },
        alsa: ComponentStatus {
            name: "ALSA (libasound)".to_string(),
            installed: alsa_installed,
            version: alsa_version.map(|v| trim_version(&v)),
            running: alsa_installed,
            detail: Some("Runtime library loaded with dlopen; no ALSA development package is required.".to_string()),
        },
        jack: ComponentStatus {
            name: "JACK".to_string(),
            installed: jack_lib,
            version: None,
            running: jack_running,
            detail: Some(if jack_running {
                "JACK server reachable. PipeWire's JACK client library is preferred so JACK clients share the PipeWire graph.".to_string()
            } else {
                "No JACK server (including PipeWire's JACK implementation) is reachable.".to_string()
            }),
        },
        rtkit: ComponentStatus {
            name: "RTKit".to_string(),
            installed: rtkit,
            version: None,
            running: rtkit,
            detail: Some(if rtkit {
                "org.freedesktop.RealtimeKit1 is available on the system bus.".to_string()
            } else {
                "RTKit is not available; audio threads can only get SCHED_FIFO through RLIMIT_RTPRIO/CAP_SYS_NICE.".to_string()
            }),
        },
        init_system: if systemd { "systemd".to_string() } else { "non-systemd or container session".to_string() },
        systemd_user: systemd,
    }
}

#[allow(clippy::too_many_arguments)]
pub fn build_report(
    overview: &SystemOverview,
    devices: &DeviceList,
    telemetry: &EngineTelemetry,
    config: &EngineConfig,
    audit: &OptimizationAudit,
    xruns: &[XrunEvent],
    engine_errors: &[String],
    preferences: &Preferences,
) -> DiagnosticReport {
    let validation = validate_config(config, devices);
    let mut report = DiagnosticReport {
        generated_at: now_rfc3339(),
        overview: overview.clone(),
        devices: devices.clone(),
        telemetry: telemetry.clone(),
        config: config.clone(),
        validation,
        audit: audit.clone(),
        xruns: xruns.to_vec(),
        engine_errors: engine_errors.to_vec(),
        preferences: preferences.clone(),
        markdown: String::new(),
    };
    report.markdown = render_diagnostic_markdown(&report);
    report
}

/// Write a Markdown report to `path` or to the default exports directory.
/// Returns `(written_path, content, suggested_filename)`.
pub fn export_markdown(report: &DiagnosticReport, path: Option<&str>) -> Result<(String, String, String), String> {
    let stamp = chrono::Local::now().format("%Y%m%d-%H%M%S").to_string();
    let filename = format!("asio4linux-diagnostics-{stamp}.md");
    let target: PathBuf = match path {
        Some(p) if !p.trim().is_empty() => PathBuf::from(p),
        _ => paths::exports_dir().join(&filename),
    };
    if let Some(parent) = target.parent() {
        fs::create_dir_all(parent).map_err(|e| format!("cannot create {}: {e}", parent.display()))?;
    }
    fs::write(&target, &report.markdown).map_err(|e| format!("cannot write {}: {e}", target.display()))?;
    Ok((target.to_string_lossy().to_string(), report.markdown.clone(), filename))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn overview_and_report_render_on_any_host() {
        let devices = DeviceList::default();
        let overview = build_overview(&devices, "test-start");
        assert_eq!(overview.app_name, "ASIO4LINUX");
        assert!(!overview.kernel_release.is_empty());
        let cfg = EngineConfig::default();
        let telemetry = EngineTelemetry::default();
        let audit = crate::audit::run_audit(&cfg, &devices, &telemetry);
        let report = build_report(&overview, &devices, &telemetry, &cfg, &audit, &[], &[], &Preferences::default());
        assert!(report.markdown.contains("# ASIO4LINUX Diagnostic Report"));
        assert!(report.markdown.contains("## Optimisation audit"));
    }
}
