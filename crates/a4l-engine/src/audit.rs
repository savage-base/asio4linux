//! Optional Linux audio optimisation assistant.
//!
//! The audit only *reads* system state and produces recommendations. System
//! level changes are never applied automatically: checks that need root carry
//! the exact command for the user to review and run. The only action the daemon
//! can apply itself is forcing PipeWire's runtime graph clock via user-level
//! metadata, and only after an explicit `audit.apply` request.

use crate::config::EngineConfig;
use crate::device::{BackendKind, DeviceList};
use crate::pipewire;
use crate::realtime::rtkit_available;
use crate::system::{AuditApplyResult, AuditCheck, AuditStatus, OptimizationAudit, Privilege};
use crate::telemetry::{now_rfc3339, EngineStatus, EngineTelemetry};
use std::fs;
use std::path::Path;

fn check(
    id: &str,
    title: &str,
    category: &str,
    status: AuditStatus,
    detail: impl Into<String>,
    recommendation: impl Into<String>,
    privilege: Privilege,
    weight: u32,
) -> AuditCheck {
    AuditCheck {
        id: id.to_string(),
        title: title.to_string(),
        category: category.to_string(),
        status,
        detail: detail.into(),
        recommendation: recommendation.into(),
        can_apply: false,
        apply_action: None,
        command: None,
        privilege,
        weight,
    }
}

fn first_line(path: &str) -> Option<String> {
    fs::read_to_string(path).ok().and_then(|s| s.lines().next().map(|l| l.trim().to_string()))
}

fn memlock_bytes() -> Option<u64> {
    let mut lim = libc::rlimit { rlim_cur: 0, rlim_max: 0 };
    // SAFETY: getrlimit writes into a valid struct.
    let rc = unsafe { libc::getrlimit(libc::RLIMIT_MEMLOCK, &mut lim) };
    if rc != 0 {
        return None;
    }
    if lim.rlim_cur == libc::RLIM_INFINITY {
        Some(u64::MAX)
    } else {
        Some(lim.rlim_cur as u64)
    }
}

fn rtprio_limit() -> Option<u64> {
    let mut lim = libc::rlimit { rlim_cur: 0, rlim_max: 0 };
    // RLIMIT_RTPRIO is Linux-specific; guard with cfg.
    #[cfg(target_os = "linux")]
    {
        let rc = unsafe { libc::getrlimit(libc::RLIMIT_RTPRIO, &mut lim) };
        if rc != 0 {
            return None;
        }
        if lim.rlim_cur == libc::RLIM_INFINITY {
            Some(u64::MAX)
        } else {
            Some(lim.rlim_cur as u64)
        }
    }
    #[cfg(not(target_os = "linux"))]
    {
        let _ = lim;
        None
    }
}

fn in_group(group: &str) -> bool {
    if let Ok(out) = std::process::Command::new("id").arg("-nG").output() {
        if let Ok(text) = String::from_utf8(out.stdout) {
            if text.split_whitespace().any(|g| g == group) {
                return true;
            }
        }
    }
    false
}

fn usb_audio_cards() -> Vec<(String, String, String)> {
    // (usb device name, power/control, sysfs usb device)
    let mut out = Vec::new();
    let Ok(entries) = fs::read_dir("/sys/class/sound") else {
        return out;
    };
    for entry in entries.flatten() {
        let name = entry.file_name().to_string_lossy().to_string();
        if !name.starts_with("card") || !name[4..].chars().all(|c| c.is_ascii_digit()) {
            continue;
        }
        let Ok(device) = fs::canonicalize(entry.path().join("device")) else {
            continue;
        };
        let mut cur = device.parent();
        for _ in 0..6 {
            let Some(path) = cur else { break };
            if path.join("idVendor").exists() {
                let control = first_line(&path.join("power/control").to_string_lossy()).unwrap_or_else(|| "unknown".to_string());
                let product = first_line(&path.join("product").to_string_lossy()).unwrap_or_else(|| path.file_name().unwrap_or_default().to_string_lossy().to_string());
                let dev_name = path.file_name().unwrap_or_default().to_string_lossy().to_string();
                out.push((format!("{product} ({dev_name})"), control, format!("/sys/bus/usb/devices/{dev_name}/power/control")));
                break;
            }
            cur = path.parent();
        }
    }
    out
}

/// Run the complete optimisation audit.
pub fn run_audit(config: &EngineConfig, devices: &DeviceList, telemetry: &EngineTelemetry) -> OptimizationAudit {
    let mut checks: Vec<AuditCheck> = Vec::new();
    let running = telemetry.status == EngineStatus::Running;
    let rtkit = rtkit_available();
    let rtprio = rtprio_limit();

    // ---- Real-time scheduling ------------------------------------------------
    if running {
        let rt = &telemetry.realtime;
        if rt.active {
            let mut c = check(
                "realtime_scheduling",
                "Real-time scheduling",
                "Latency",
                AuditStatus::Pass,
                format!("Audio callback is running with {} priority {} via {}.", rt.policy, rt.priority, rt.method),
                "No action needed.",
                Privilege::None,
                25,
            );
            c.id = "realtime_scheduling".into();
            checks.push(c);
        } else {
            let note = rt.note.clone().unwrap_or_else(|| "The audio callback is not running with real-time priority.".to_string());
            let mut c = check(
                "realtime_scheduling",
                "Real-time scheduling",
                "Latency",
                AuditStatus::Fail,
                note,
                "Install and enable RTKit (recommended) or grant your user an RLIMIT_RTPRIO allowance, then restart the engine. Without real-time scheduling small buffers are prone to dropouts.",
                Privilege::Root,
                25,
            );
            c.command = Some("sudo apt install rtkit && sudo systemctl enable --now rtkit-daemon".to_string());
            checks.push(c);
        }
    } else {
        if rtkit {
            let mut c = check(
                "realtime_scheduling",
                "Real-time scheduling",
                "Latency",
                AuditStatus::Pass,
                "RTKit is available on the system bus. Start the engine to verify that the audio callback actually receives real-time priority.",
                "No action needed.",
                Privilege::None,
                25,
            );
            c.id = "realtime_scheduling".into();
            checks.push(c);
        } else {
            let mut c = check(
                "realtime_scheduling",
                "Real-time scheduling",
                "Latency",
                AuditStatus::Fail,
                "RTKit is not available on the system bus. Only manual SCHED_FIFO permission (RLIMIT_RTPRIO) can promote audio threads.",
                "Install and enable RTKit so the engine can request real-time priority without root. RTKit is the standard mechanism on Ubuntu, Debian, Mint, Zorin and MX Linux.",
                Privilege::Root,
                25,
            );
            c.command = Some("sudo apt install rtkit && sudo systemctl enable --now rtkit-daemon".to_string());
            checks.push(c);
        }
    }

    // ---- RLIMIT_RTPRIO -------------------------------------------------------
    match rtprio {
        Some(v) if v == u64::MAX || v >= 1 => {
            checks.push(check(
                "rtprio_limit",
                "Realtime priority allowance",
                "Permissions",
                AuditStatus::Pass,
                if v == u64::MAX { "RLIMIT_RTPRIO is unlimited.".to_string() } else { format!("RLIMIT_RTPRIO allows priority up to {v}.") },
                "No action needed.",
                Privilege::None,
                8,
            ));
        }
        _ => {
            let mut c = check(
                "rtprio_limit",
                "Realtime priority allowance",
                "Permissions",
                AuditStatus::Warn,
                if rtkit {
                    "RLIMIT_RTPRIO is 0, which is fine while RTKit works because RTKit manages real-time priority itself.".to_string()
                } else {
                    "RLIMIT_RTPRIO is 0 and RTKit is unavailable, so audio threads cannot be promoted to SCHED_FIFO.".to_string()
                },
                "Optional fallback: allow real-time priority and unlimited locked memory for the audio group in /etc/security/limits.d/99-asio4linux.conf, then log out and back in.",
                Privilege::Root,
                8,
            );
            c.command = Some("printf '@audio - rtprio 95\\n@audio - memlock unlimited\\n' | sudo tee /etc/security/limits.d/99-asio4linux.conf".to_string());
            checks.push(c);
        }
    }

    // ---- Locked memory -------------------------------------------------------
    match memlock_bytes() {
        Some(v) if v == u64::MAX || v >= 64 * 1024 * 1024 => {
            checks.push(check(
                "memlock",
                "Locked memory limit",
                "Permissions",
                AuditStatus::Pass,
                if v == u64::MAX { "RLIMIT_MEMLOCK is unlimited.".to_string() } else { format!("RLIMIT_MEMLOCK is {} MiB.", v / (1024 * 1024)) },
                "No action needed.",
                Privilege::None,
                6,
            ));
        }
        Some(v) => {
            let mut c = check(
                "memlock",
                "Locked memory limit",
                "Permissions",
                AuditStatus::Warn,
                format!("RLIMIT_MEMLOCK is only {} KiB. The engine does not lock its ring buffers, but very small locked-memory limits are a common cause of audio application failures.", v / 1024),
                "Raise the locked-memory limit for the audio group in /etc/security/limits.d/99-asio4linux.conf, then log out and back in.",
                Privilege::Root,
                6,
            );
            c.command = Some("printf '@audio - rtprio 95\\n@audio - memlock unlimited\\n' | sudo tee /etc/security/limits.d/99-asio4linux.conf".to_string());
            checks.push(c);
        }
        None => checks.push(check(
            "memlock",
            "Locked memory limit",
            "Permissions",
            AuditStatus::Info,
            "RLIMIT_MEMLOCK could not be read on this platform.",
            "No action needed.",
            Privilege::None,
            0,
        )),
    }

    // ---- CPU governor --------------------------------------------------------
    match first_line("/sys/devices/system/cpu/cpu0/cpufreq/scaling_governor") {
        Some(g) if g == "performance" => {
            checks.push(check(
                "cpu_governor",
                "CPU frequency governor",
                "Latency",
                AuditStatus::Pass,
                "CPU governor is set to 'performance'.",
                "No action needed.",
                Privilege::None,
                12,
            ));
        }
        Some(g) => {
            let mut c = check(
                "cpu_governor",
                "CPU frequency governor",
                "Latency",
                AuditStatus::Warn,
                format!("CPU governor is '{g}'. Frequency scaling can add wake-up latency and jitter, especially at 16-128 frame periods."),
                "Switch to the 'performance' governor while producing or performing, or use a latency-focused tuned/power profile. On laptops this increases power consumption.",
                Privilege::Root,
                12,
            );
            c.command = Some("echo performance | sudo tee /sys/devices/system/cpu/cpu*/cpufreq/scaling_governor".to_string());
            checks.push(c);
        }
        None => checks.push(check(
            "cpu_governor",
            "CPU frequency governor",
            "Latency",
            AuditStatus::Info,
            "No cpufreq scaling governor is exposed (common in virtual machines or when the CPU is already fixed-frequency).",
            "No action needed.",
            Privilege::None,
            0,
        )),
    }

    // ---- PipeWire graph clock ------------------------------------------------
    match (pipewire::clock_info(), devices.backend_info(BackendKind::PipeWire).map(|b| b.available).unwrap_or(false)) {
        (Some(clock), _) => {
            let eff_rate = if clock.forced_rate > 0 { clock.forced_rate } else { clock.rate };
            let eff_quantum = if clock.forced_quantum > 0 { clock.forced_quantum } else { clock.quantum };
            let matches = eff_rate == config.sample_rate && eff_quantum == config.buffer_frames;
            let detail = format!(
                "Graph clock is {} Hz with quantum {} (configured minimum {}, maximum {}; forced rate {}, forced quantum {}). Selected configuration: {} Hz, {}-frame period.",
                eff_rate, eff_quantum, clock.min_quantum, clock.max_quantum, clock.forced_rate, clock.forced_quantum, config.sample_rate, config.buffer_frames
            );
            let mut c = if matches {
                check(
                    "pipewire_clock",
                    "PipeWire graph clock",
                    "PipeWire",
                    AuditStatus::Pass,
                    detail,
                    "No action needed.",
                    Privilege::None,
                    10,
                )
            } else {
                check(
                    "pipewire_clock",
                    "PipeWire graph clock",
                    "PipeWire",
                    AuditStatus::Warn,
                    format!("{detail} The graph is not currently using the buffer size selected in ASIO4LINUX. The engine normally applies this automatically while running when 'Manage PipeWire graph clock' is enabled."),
                    "Apply the selected quantum/rate to PipeWire's running graph now (user-level metadata, reverted by the engine when it stops), or enable graph clock management in Engine Settings.",
                    Privilege::User,
                    10,
                )
            };
            if config.buffer_frames >= clock.min_quantum && config.buffer_frames <= clock.max_quantum && pipewire::server_version().is_some() {
                c.can_apply = !matches;
                c.apply_action = if matches { None } else { Some("pipewire_clock".to_string()) };
            }
            checks.push(c);
        }
        (None, _) => checks.push(check(
            "pipewire_clock",
            "PipeWire graph clock",
            "PipeWire",
            AuditStatus::Info,
            "PipeWire settings metadata is not readable (PipeWire is probably not running).",
            "Start PipeWire to use the PipeWire backend.",
            Privilege::None,
            0,
        )),
    }

    // ---- Audio group ---------------------------------------------------------
    if in_group("audio") || in_group("pipewire") {
        checks.push(check(
            "audio_group",
            "Audio group membership",
            "Permissions",
            AuditStatus::Pass,
            "Your user is a member of the audio group (or pipewire group), which is needed for device access on minimal installations.",
            "No action needed.",
            Privilege::None,
            4,
        ));
    } else {
        let mut c = check(
            "audio_group",
            "Audio group membership",
            "Permissions",
            AuditStatus::Warn,
            "Your user is not listed in the 'audio' group. Desktop sessions often grant access through ACLs instead, but some tools and ALSA devices require the group.",
            "Add your user to the audio group, then log out and back in for the change to take effect.",
            Privilege::Root,
            4,
        );
        c.command = Some("sudo usermod -aG audio \"$USER\"".to_string());
        checks.push(c);
    }

    // ---- Audio backends ------------------------------------------------------
    let pw_ok = pipewire::server_version().is_some() && pipewire::sys::api().is_ok();
    let alsa_ok = crate::alsa::sys::api().is_ok();
    let jack_ok = devices.backend_info(BackendKind::Jack).map(|b| b.available).unwrap_or(false);
    let mut c = check(
        "audio_backends",
        "Audio backends",
        "Audio stack",
        if pw_ok && alsa_ok { AuditStatus::Pass } else { AuditStatus::Fail },
        format!(
            "PipeWire: {} · ALSA (libasound): {} · JACK (libjack, including pipewire-jack): {}",
            if pw_ok { "running" } else { "unavailable" },
            if alsa_ok { "available" } else { "unavailable" },
            if jack_ok { "server reachable" } else { "server not running / library unavailable" }
        ),
        if pw_ok && alsa_ok {
            "No action needed. JACK is optional: PipeWire's JACK implementation is used when present."
        } else {
            "Install PipeWire with its session manager and ALSA utilities. JACK support is optional if PipeWire is installed."
        },
        Privilege::Root,
        8,
    );
    if !(pw_ok && alsa_ok) {
        c.command = Some("sudo apt install pipewire pipewire-pulse wireplumber alsa-utils".to_string());
    }
    checks.push(c);

    // ---- Kernel preemption ---------------------------------------------------
    let kernel_release = first_line("/proc/sys/kernel/osrelease").unwrap_or_else(|| "unknown".to_string());
    let kernel_version = first_line("/proc/sys/kernel/version").unwrap_or_default();
    let kv_upper = kernel_version.to_ascii_uppercase();
    let (status, detail, rec) = if kv_upper.contains("PREEMPT_RT") {
        (AuditStatus::Pass, format!("Kernel {kernel_release} is a PREEMPT_RT real-time kernel."), "No action needed.")
    } else if kv_upper.contains("PREEMPT_DYNAMIC") {
        (
            AuditStatus::Pass,
            format!("Kernel {kernel_release} uses PREEMPT_DYNAMIC (low-latency capable; the preemption model can be selected at boot with preempt=full)."),
            "No action needed for most systems. If you need the lowest possible latency, test booting with preempt=full and measure XRUNs.",
        )
    } else if kv_upper.contains("PREEMPT") {
        (AuditStatus::Pass, format!("Kernel {kernel_release} is a low-latency preemptible kernel."), "No action needed.")
    } else {
        (
            AuditStatus::Warn,
            format!("Kernel {kernel_release} ({kernel_version}) does not advertise a low-latency preemption model."),
            "Consider a low-latency (PREEMPT_DYNAMIC/full) or PREEMPT_RT kernel if you experience XRUNs at small buffers. This is a distribution/kernel choice and is never changed automatically.",
        )
    };
    checks.push(check("kernel_preemption", "Kernel preemption", "Kernel", status, detail, rec, Privilege::Root, 8));

    // ---- USB audio power management -----------------------------------------
    let usb_cards = usb_audio_cards();
    if usb_cards.is_empty() {
        checks.push(check(
            "usb_audio",
            "USB audio power management",
            "Devices",
            AuditStatus::Info,
            "No USB audio device is currently connected.",
            "No action needed.",
            Privilege::None,
            0,
        ));
    } else {
        let auto: Vec<_> = usb_cards.iter().filter(|(_, ctrl, _)| ctrl != "on").collect();
        if auto.is_empty() {
            checks.push(check(
                "usb_audio",
                "USB audio power management",
                "Devices",
                AuditStatus::Pass,
                format!("{} USB audio device(s) connected with autosuspend disabled.", usb_cards.len()),
                "No action needed.",
                Privilege::None,
                6,
            ));
        } else {
            let names = auto.iter().map(|(n, c, _)| format!("{n}: {c}")).collect::<Vec<_>>().join("; ");
            let mut c = check(
                "usb_audio",
                "USB audio power management",
                "Devices",
                AuditStatus::Warn,
                format!("USB audio device power control is not 'on' ({names}). USB autosuspend can cause latency spikes, clicks or the interface disappearing under load."),
                "Disable autosuspend for audio interfaces (set power/control to 'on' now, or add a udev rule so it persists across replugs).",
                Privilege::Root,
                6,
            );
            c.command = Some(format!("echo on | sudo tee {}", auto[0].2));
            checks.push(c);
        }
    }

    // ---- systemd user service ------------------------------------------------
    let home = std::env::var("HOME").unwrap_or_default();
    let service_installed = Path::new(&home).join(".config/systemd/user/asio4linux-engine.service").exists();
    let systemd = Path::new("/run/systemd/system").exists();
    if service_installed && systemd {
        checks.push(check(
            "systemd_service",
            "systemd user service",
            "Integration",
            AuditStatus::Pass,
            "The ASIO4LINUX engine systemd user service is installed.",
            "No action needed.",
            Privilege::None,
            4,
        ));
    } else {
        checks.push(check(
            "systemd_service",
            "systemd user service",
            "Integration",
            if systemd { AuditStatus::Warn } else { AuditStatus::Info },
            if !systemd {
                "systemd is not the init system of this session, so the user service cannot be evaluated here.".to_string()
            } else if !service_installed {
                "The ASIO4LINUX engine systemd user service is not installed; the engine daemon has to be started manually or by the desktop app.".to_string()
            } else {
                "Service file found but systemd user session state could not be confirmed.".to_string()
            },
            "Run ./scripts/install.sh --user to install and enable the user service, or let the desktop application start the daemon on demand.",
            Privilege::User,
            4,
        ));
    }

    // ---- Live XRUN health ----------------------------------------------------
    if running {
        let drops = telemetry.dropouts;
        let (status, rec) = if drops == 0 {
            (AuditStatus::Pass, "No action needed.")
        } else if drops <= 10 {
            (AuditStatus::Warn, "A few dropouts were detected. Try a larger buffer, enable real-time scheduling, or close CPU-heavy background tasks. Validate in the Performance Monitor.")
        } else {
            (AuditStatus::Fail, "Many dropouts were detected. Increase the buffer size first, then review real-time scheduling, CPU governor and the selected devices. Use the Low-latency assistant in Engine Settings.")
        };
        checks.push(check(
            "xrun_health",
            "Live session stability",
            "Stability",
            status,
            format!(
                "Current session: {} XRUN(s), {} underrun(s), {} overrun(s) in {:.0} s. DSP load {:.1}%.",
                telemetry.xruns, telemetry.underruns, telemetry.overruns, telemetry.uptime_secs, telemetry.dsp_load_percent
            ),
            rec,
            Privilege::None,
            15,
        ));
    } else {
        checks.push(check(
            "xrun_health",
            "Live session stability",
            "Stability",
            AuditStatus::Info,
            "The engine is not running, so live XRUN statistics are not available.",
            "Start the engine, then run the audit again to evaluate the live session.",
            Privilege::None,
            0,
        ));
    }

    let mut total = 0u32;
    let mut earned = 0u32;
    for c in &checks {
        if c.weight == 0 || c.status == AuditStatus::Info {
            continue;
        }
        total += c.weight;
        earned += match c.status {
            AuditStatus::Pass => c.weight,
            AuditStatus::Warn => c.weight / 2,
            _ => 0,
        };
    }
    let score = if total == 0 { 100 } else { ((earned as f64 / total as f64) * 100.0).round() as u32 };
    let summary = match score {
        90..=100 => "Excellent: the system is well configured for low-latency audio.".to_string(),
        70..=89 => "Good: a few improvements can reduce the risk of dropouts at small buffers.".to_string(),
        50..=69 => "Fair: several settings limit low-latency reliability. Review the warnings below.".to_string(),
        _ => "Needs attention: important real-time or audio-stack prerequisites are missing.".to_string(),
    };
    OptimizationAudit { generated_at: now_rfc3339(), score, checks, summary }
}

/// Apply one of the explicitly supported user-level actions.
pub fn apply_action(action: &str, config: &EngineConfig) -> AuditApplyResult {
    match action {
        "pipewire_clock" => match pipewire::force_clock(config.sample_rate, config.buffer_frames) {
            Ok(()) => match pipewire::clock_info() {
                Some(c) => {
                    let eff_rate = if c.forced_rate > 0 { c.forced_rate } else { c.rate };
                    let eff_quantum = if c.forced_quantum > 0 { c.forced_quantum } else { c.quantum };
                    if eff_rate == config.sample_rate && eff_quantum == config.buffer_frames {
                        AuditApplyResult {
                            ok: true,
                            action: action.to_string(),
                            message: format!(
                                "PipeWire graph clock set to {} Hz / quantum {}. This user-level runtime setting is restored by ASIO4LINUX when the engine stops.",
                                config.sample_rate, config.buffer_frames
                            ),
                        }
                    } else {
                        AuditApplyResult {
                            ok: false,
                            action: action.to_string(),
                            message: format!(
                                "PipeWire accepted the request but reports {} Hz / quantum {} instead of {} Hz / {}.",
                                eff_rate, eff_quantum, config.sample_rate, config.buffer_frames
                            ),
                        }
                    }
                }
                None => AuditApplyResult {
                    ok: false,
                    action: action.to_string(),
                    message: "PipeWire clock metadata could not be read after applying the change.".to_string(),
                },
            },
            Err(e) => AuditApplyResult {
                ok: false,
                action: action.to_string(),
                message: format!("Could not change PipeWire's runtime graph clock: {e}"),
            },
        },
        "pipewire_clock_reset" => match pipewire::restore_clock(0, 0) {
            Ok(()) => AuditApplyResult {
                ok: true,
                action: action.to_string(),
                message: "Cleared PipeWire forced rate and quantum; the graph returned to its configured defaults.".to_string(),
            },
            Err(e) => AuditApplyResult {
                ok: false,
                action: action.to_string(),
                message: format!("Could not reset PipeWire forced clock values: {e}"),
            },
        },
        other => AuditApplyResult {
            ok: false,
            action: other.to_string(),
            message: "This action is not available. System-level changes must be run manually by the user with the displayed command.".to_string(),
        },
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn audit_is_well_formed_and_never_auto_applies_privileged_actions() {
        let devices = DeviceList::default();
        let cfg = EngineConfig::default();
        let telemetry = EngineTelemetry::default();
        let audit = run_audit(&cfg, &devices, &telemetry);
        assert!(!audit.checks.is_empty());
        assert!(audit.score <= 100);
        for c in &audit.checks {
            if c.can_apply {
                assert_eq!(c.privilege, Privilege::User, "only user-level actions may be applied by the daemon: {}", c.id);
                assert!(c.apply_action.is_some());
            }
            if c.status != AuditStatus::Pass {
                assert!(!c.recommendation.is_empty());
            }
        }
    }

    #[test]
    fn unsupported_action_fails_cleanly() {
        let r = apply_action("rm_rf_slash", &EngineConfig::default());
        assert!(!r.ok);
    }
}
