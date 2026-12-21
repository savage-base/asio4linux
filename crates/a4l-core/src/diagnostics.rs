//! Rendering of [`crate::system::DiagnosticReport`] as Markdown.

use crate::device::ChannelDirection;
use crate::system::{AuditStatus, DiagnosticReport, Privilege};

pub fn render_diagnostic_markdown(report: &DiagnosticReport) -> String {
    use std::fmt::Write;
    let mut out = String::new();
    let o = &report.overview;
    let _ = writeln!(out, "# ASIO4LINUX Diagnostic Report");
    let _ = writeln!(out);
    let _ = writeln!(out, "Generated: {}", report.generated_at);
    let _ = writeln!(out, "Application: {} {}", o.app_name, o.app_version);
    let _ = writeln!(out, "Protocol version: {}", o.protocol_version);
    let _ = writeln!(out);

    let _ = writeln!(out, "## System");
    let _ = writeln!(out);
    let _ = writeln!(out, "| Item | Value |");
    let _ = writeln!(out, "| --- | --- |");
    let _ = writeln!(out, "| Distribution | {} {} ({}) |", o.os_name, o.os_version, o.os_id);
    let _ = writeln!(out, "| Kernel | {} ({}) |", o.kernel_release, o.kernel_version);
    let _ = writeln!(out, "| Architecture | {} |", o.architecture);
    let _ = writeln!(out, "| Hostname | {} |", o.hostname);
    let _ = writeln!(out, "| Init system | {} |", o.init_system);
    let _ = writeln!(out, "| Daemon PID | {} |", o.daemon_pid);
    let _ = writeln!(out, "| Daemon started | {} |", o.daemon_started_at);
    let _ = writeln!(out, "| Configuration directory | `{}` |", o.config_dir);
    let _ = writeln!(out, "| Control socket | `{}` |", o.socket_path);
    let _ = writeln!(out);

    let _ = writeln!(out, "## Audio stack");
    let _ = writeln!(out);
    for c in [&o.pipewire, &o.alsa, &o.jack, &o.rtkit] {
        let _ = writeln!(
            out,
            "- **{}**: {}{}{}",
            c.name,
            if c.installed { "installed" } else { "not found" },
            c.version.as_ref().map(|v| format!(", version {v}")).unwrap_or_default(),
            if c.running { ", running" } else { "" }
        );
    }
    for b in &o.backends {
        let _ = writeln!(
            out,
            "- **Backend {}**: {} — {}",
            b.backend.label(),
            if b.available { "available" } else { "unavailable" },
            b.summary
        );
    }
    let _ = writeln!(out);

    let _ = writeln!(out, "## Audio engine");
    let _ = writeln!(out);
    let t = &report.telemetry;
    let _ = writeln!(out, "- Status: {:?}", t.status);
    let _ = writeln!(out, "- Health: {:?}", t.health);
    let _ = writeln!(out, "- Backend: {}", t.backend.map(|b| b.label()).unwrap_or("—"));
    let _ = writeln!(
        out,
        "- Sample rate: {}",
        t.sample_rate.map(|r| format!("{r} Hz")).unwrap_or_else(|| "—".into())
    );
    let _ = writeln!(
        out,
        "- Buffer: {} frames, {} periods",
        t.buffer_frames.map(|b| b.to_string()).unwrap_or_else(|| "—".into()),
        t.periods.map(|p| p.to_string()).unwrap_or_else(|| "—".into())
    );
    let _ = writeln!(
        out,
        "- Estimated latency: in {} ms / out {} ms / round trip {} ms (configuration estimate)",
        fmt_opt(t.estimated_input_latency_ms),
        fmt_opt(t.estimated_output_latency_ms),
        fmt_opt(t.estimated_roundtrip_latency_ms)
    );
    let _ = writeln!(
        out,
        "- Backend reported latency: in {} ms / out {} ms",
        fmt_opt(t.reported_input_latency_ms),
        fmt_opt(t.reported_output_latency_ms)
    );
    let _ = writeln!(
        out,
        "- XRUNs: {}, underruns: {}, overruns: {}, dropouts: {}",
        t.xruns, t.underruns, t.overruns, t.dropouts
    );
    let _ = writeln!(out, "- DSP load: {:.1}% · Process CPU: {:.1}%", t.dsp_load_percent, t.cpu_load_percent);
    let _ = writeln!(
        out,
        "- Real-time scheduling: {} (policy {}, priority {}, method {})",
        if t.realtime.active { "active" } else { "inactive" },
        t.realtime.policy,
        t.realtime.priority,
        t.realtime.method
    );
    let _ = writeln!(out, "- Aggregation: {}", t.aggregation.mode.label());
    for c in &t.clocks {
        let _ = writeln!(
            out,
            "  - {} [{}] {}: {} · drift {:.1} ppm{}",
            c.device_name,
            c.role,
            c.mode.label(),
            if c.locked { "locked" } else { "not locked" },
            c.drift_ppm,
            c.ring_fill_percent
                .map(|f| format!(" · ring fill {f:.0}%"))
                .unwrap_or_default()
        );
    }
    if let Some(err) = &t.last_error {
        let _ = writeln!(out, "- Last error: {err}");
    }
    for w in &t.warnings {
        let _ = writeln!(out, "- Warning: {w}");
    }
    let _ = writeln!(out);

    let _ = writeln!(out, "## Connected audio devices");
    let _ = writeln!(out);
    let _ = writeln!(out, "| Device | Backend | Type | Connection | In | Out | Rates (Hz) | Buffers | Status |");
    let _ = writeln!(out, "| --- | --- | --- | --- | --- | --- | --- | --- | --- |");
    for d in &report.devices.devices {
        let rates = d.sample_rates.iter().map(|r| r.to_string()).collect::<Vec<_>>().join(", ");
        let buffers = d.buffer_sizes.iter().map(|b| b.to_string()).collect::<Vec<_>>().join(", ");
        let _ = writeln!(
            out,
            "| {} | {} | {} | {} | {} | {} | {} | {} | {} |",
            d.name,
            d.backend.label(),
            d.kind.label(),
            d.connection,
            if d.input_channels > 0 { format!("{}", d.input_channels) } else { "—".into() },
            if d.output_channels > 0 { format!("{}", d.output_channels) } else { "—".into() },
            rates,
            buffers,
            d.status.label()
        );
    }
    let _ = writeln!(out);
    for d in &report.devices.devices {
        let _ = writeln!(out, "### {}", d.name);
        let _ = writeln!(out, "- ID: `{}`", d.id);
        let _ = writeln!(out, "- Manufacturer: {}", d.manufacturer.as_deref().unwrap_or("not reported"));
        let _ = writeln!(out, "- Input: {} ch, formats: {}", d.input_channels, join_or_dash(&d.input_formats));
        let _ = writeln!(out, "- Output: {} ch, formats: {}", d.output_channels, join_or_dash(&d.output_formats));
        let _ = writeln!(out, "- Clock domain: `{}`", d.clock_domain);
        if let Some(detail) = &d.status_detail {
            let _ = writeln!(out, "- Status detail: {detail}");
        }
        let _ = writeln!(out);
    }

    let _ = writeln!(out, "## Configuration validation");
    let _ = writeln!(out);
    if report.validation.issues.is_empty() {
        let _ = writeln!(out, "No issues reported.");
    } else {
        for i in &report.validation.issues {
            let _ = writeln!(out, "- **{:?}** `{}`: {}", i.severity, i.code, i.message);
        }
    }
    let _ = writeln!(out);

    let _ = writeln!(out, "## Optimisation audit (score {}/100)", report.audit.score);
    let _ = writeln!(out);
    for c in &report.audit.checks {
        let mark = match c.status {
            AuditStatus::Pass => "PASS",
            AuditStatus::Warn => "WARN",
            AuditStatus::Fail => "FAIL",
            AuditStatus::Info => "INFO",
        };
        let _ = writeln!(out, "- **{mark} — {}**: {}", c.title, c.detail);
        if c.status != AuditStatus::Pass {
            let _ = writeln!(out, "  - Recommendation: {}", c.recommendation);
            if let Some(cmd) = &c.command {
                let _ = writeln!(
                    out,
                    "  - Manual command ({}): `{}`",
                    match c.privilege {
                        Privilege::Root => "requires root",
                        Privilege::User => "user",
                        Privilege::None => "no privileges",
                    },
                    cmd
                );
            }
        }
    }
    let _ = writeln!(out);

    let _ = writeln!(out, "## XRUN history ({} entries)", report.xruns.len());
    let _ = writeln!(out);
    if report.xruns.is_empty() {
        let _ = writeln!(out, "No XRUNs or dropouts recorded since the daemon started.");
    } else {
        for e in &report.xruns {
            let _ = writeln!(
                out,
                "- `{}` **{}** {}: {}",
                e.timestamp,
                e.kind.label(),
                e.device_name.as_deref().unwrap_or("engine"),
                e.message
            );
        }
    }
    let _ = writeln!(out);

    let _ = writeln!(out, "## Engine errors and log");
    let _ = writeln!(out);
    if report.engine_errors.is_empty() {
        let _ = writeln!(out, "No engine errors recorded.");
    } else {
        for e in &report.engine_errors {
            let _ = writeln!(out, "- {e}");
        }
    }
    let _ = writeln!(out);

    let _ = writeln!(out, "## Current configuration");
    let _ = writeln!(out);
    let _ = writeln!(out, "```toml");
    let _ = writeln!(out, "{}", toml::to_string_pretty(&report.config).unwrap_or_default());
    let _ = writeln!(out, "```");
    let _ = writeln!(out);

    // Mention per-direction data that the table above intentionally folds.
    let _ = writeln!(out, "## Notes");
    let _ = writeln!(out);
    let _ = writeln!(
        out,
        "Latency estimates are derived from sample rate, period size and period count; they are not measurements of converter or driver latency. Backend reported latency is shown only when the backend provides it. Device capabilities marked unavailable could not be queried (for example because another server currently owns the ALSA device)."
    );
    let _ = writeln!(out);
    let _ = writeln!(
        out,
        "Input channels selected: {} · Output channels selected: {}",
        report.config.input_devices.iter().filter(|id| report.devices.devices.iter().any(|d| &&d.id == id && d.channels_for(ChannelDirection::Input) > 0)).count(),
        report.config.output_devices.iter().filter(|id| report.devices.devices.iter().any(|d| &&d.id == id && d.channels_for(ChannelDirection::Output) > 0)).count()
    );
    out
}

fn fmt_opt(v: Option<f64>) -> String {
    v.map(|x| format!("{x:.2}")).unwrap_or_else(|| "—".into())
}

fn join_or_dash(items: &[String]) -> String {
    if items.is_empty() {
        "—".to_string()
    } else {
        items.join(", ")
    }
}
