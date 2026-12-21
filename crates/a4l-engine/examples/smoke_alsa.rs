//! ALSA direct smoke test on the onboard device (must be idle; PipeWire must
//! not own it). Silent routing, prints telemetry and stops.
//! Run: cargo run -p a4l-engine --example smoke_alsa

use a4l_engine::{config::EngineConfig, device::{BackendKind, DeviceList}, EngineController};

fn main() {
    let (devs, info) = a4l_engine::alsa::discover();
    let list = DeviceList { devices: devs, backends: vec![info], ..Default::default() };
    let Some(dev) = list
        .devices
        .iter()
        .find(|d| d.id.contains("CARD=PCH,DEV=0"))
        .cloned()
    else {
        println!("no onboard device");
        return;
    };
    println!("device: {} in={} out={} rates={:?} bufs={:?} status={:?} in_fmt={:?} out_fmt={:?}", dev.name, dev.input_channels, dev.output_channels, dev.sample_rates, dev.buffer_sizes, dev.status, dev.input_formats, dev.output_formats);
    let mut cfg = EngineConfig::default();
    cfg.backend = BackendKind::Alsa;
    cfg.sample_rate = 48_000;
    cfg.buffer_frames = 256;
    cfg.periods = 2;
    cfg.input_devices = vec![dev.id.clone()];
    cfg.output_devices = vec![dev.id.clone()];
    if let Ok(b) = std::env::var("A4L_BUFFER") {
        if let Ok(n) = b.parse::<u32>() { cfg.buffer_frames = n; }
    }
    let ctl = EngineController::new();
    ctl.set_preview_config(&cfg, &list);
    println!("start: {:?}", ctl.start(&cfg, &list));
    std::thread::sleep(std::time::Duration::from_millis(1500));
    for ev in ctl.drain_rt_events() {
        println!("EVENT {:?} {} {}", ev.kind, ev.device_name.unwrap_or_default(), ev.message);
    }
    let t = ctl.snapshot();
    println!(
        "status={:?} health={:?} est_in={:?} est_out={:?} rep_in={:?} rep_out={:?} xr={} un={} ov={} dsp={:.2}% rt={} {} {} note={:?}",
        t.status, t.health, t.estimated_input_latency_ms, t.estimated_output_latency_ms, t.reported_input_latency_ms, t.reported_output_latency_ms, t.xruns, t.underruns, t.overruns, t.dsp_load_percent, t.realtime.active, t.realtime.policy, t.realtime.priority, t.realtime.note
    );
    println!("clocks: {:?}", t.clocks.iter().map(|c| (c.role.clone(), c.mode, c.locked, c.ring_fill_percent)).collect::<Vec<_>>());
    println!("warnings: {:?} err={:?}", t.warnings, t.last_error);
    println!("stop: {:?}", ctl.stop());
}
