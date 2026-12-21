//! JACK backend smoke test (uses PipeWire's JACK implementation when present).
use a4l_engine::{config::EngineConfig, device::{BackendKind, DeviceList}, EngineController};

fn main() {
    let (devs, info) = a4l_engine::jack::discover();
    let list = DeviceList { devices: devs.clone(), backends: vec![info], ..Default::default() };
    let Some(dev) = list.find("jack:system").cloned() else { println!("JACK not available"); return; };
    println!("JACK device: {} in={} out={} rate={:?} buf={:?} note={:?}", dev.name, dev.input_channels, dev.output_channels, dev.sample_rates, dev.buffer_sizes, dev.note);
    let rate = dev.sample_rates[0];
    let buf = dev.buffer_sizes[0];
    let mut cfg = EngineConfig::default();
    cfg.backend = BackendKind::Jack;
    cfg.sample_rate = rate;
    cfg.buffer_frames = buf;
    cfg.input_devices = vec!["jack:system".into()];
    cfg.output_devices = vec!["jack:system".into()];
    let ctl = EngineController::new();
    ctl.set_preview_config(&cfg, &list);
    println!("start: {:?}", ctl.start(&cfg, &list));
    std::thread::sleep(std::time::Duration::from_millis(1500));
    for ev in ctl.drain_rt_events() { println!("EVENT {:?} {}", ev.kind, ev.message); }
    let t = ctl.snapshot();
    println!("status={:?} health={:?} est_in={:?} est_out={:?} rep_in={:?} rep_out={:?} xr={} un={} ov={} dsp={:.2}% rt={} {} {} note={:?}", t.status, t.health, t.estimated_input_latency_ms, t.estimated_output_latency_ms, t.reported_input_latency_ms, t.reported_output_latency_ms, t.xruns, t.underruns, t.overruns, t.dsp_load_percent, t.realtime.active, t.realtime.policy, t.realtime.priority, t.realtime.note);
    println!("clocks: {:?}", t.clocks.iter().map(|c| (c.role.clone(), c.mode, c.locked, c.drift_ppm)).collect::<Vec<_>>());
    println!("warnings: {:?} err={:?}", t.warnings, t.last_error);
    println!("stop: {:?}", ctl.stop());
}
