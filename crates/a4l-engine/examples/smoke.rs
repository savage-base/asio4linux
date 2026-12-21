//! Live smoke test for the engine: starts a real session with the default
//! PipeWire device (silent routing), prints telemetry, and stops cleanly.
//! Run: cargo run -p a4l-engine --example smoke

use a4l_engine::{config::EngineConfig, device::DeviceList, EngineController};

fn main() {
    let (devices, info, clock) = a4l_engine::pipewire::discover();
    println!("backend: {} devices={}", info.summary, devices.len());
    let list = DeviceList {
        devices,
        backends: vec![info],
        pipewire_clock: clock,
        ..Default::default()
    };
    let out = list.devices.iter().find(|d| d.output_channels > 0).cloned();
    let inp = list.devices.iter().find(|d| d.input_channels > 0).cloned();
    let mut cfg = EngineConfig::default();
    cfg.backend = a4l_engine::device::BackendKind::PipeWire;
    cfg.sample_rate = 48_000;
    cfg.buffer_frames = 256;
    cfg.periods = 2;
    if let Some(d) = out {
        println!("selected output: {} [{}]", d.name, d.id);
        cfg.output_devices.push(d.id.clone());
    }
    if let Some(d) = inp {
        if std::env::var("A4L_OUT_ONLY").is_err() {
            println!("selected input: {} [{}]", d.name, d.id);
            cfg.input_devices.push(d.id.clone());
        }
    }
    let ctl = EngineController::new();
    ctl.set_preview_config(&cfg, &list);
    println!("start: {:?}", ctl.start(&cfg, &list));
    std::thread::sleep(std::time::Duration::from_millis(2000));
    for ev in ctl.drain_rt_events() {
        println!("EVENT {:?} {} {}", ev.kind, ev.device_name.unwrap_or_default(), ev.message);
    }
    let t = ctl.snapshot();
    println!(
        "status={:?} health={:?} rate={:?} buf={:?} est_in={:?} est_out={:?} rep_in={:?} rep_out={:?} xr={} un={} ov={} dsp={:.2}% cpu={:.2}% rt={} {} {}",
        t.status, t.health, t.sample_rate, t.buffer_frames, t.estimated_input_latency_ms, t.estimated_output_latency_ms,
        t.reported_input_latency_ms, t.reported_output_latency_ms, t.xruns, t.underruns, t.overruns, t.dsp_load_percent,
        t.cpu_load_percent, t.realtime.active, t.realtime.policy, t.realtime.priority
    );
    println!("aggregation: {:?} locked={} notes={:?}", t.aggregation.mode, t.aggregation.locked, t.aggregation.notes);
    println!("warnings: {:?}", t.warnings);
    for c in &t.clocks {
        println!("CLOCK {} [{}] {:?} drift={:.2}ppm fill={:?} locked={} note={:?}", c.device_name, c.role, c.mode, c.drift_ppm, c.ring_fill_percent, c.locked, c.note);
    }
    for s in &t.streams {
        println!("STREAM {} {} master={} xr={} un={} ov={} fill={:.1}%", s.role, s.device_name, s.is_master, s.xruns, s.underruns, s.overruns, s.ring_fill_percent);
    }
    println!("stop: {:?}", ctl.stop());
    std::thread::sleep(std::time::Duration::from_millis(300));
}
