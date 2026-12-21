//! Session construction: turns a validated [`EngineConfig`] into a running set
//! of backend workers, lock-free rings and a real-time routing engine.

use super::{Session, WorkerControl};
use crate::alsa::AlsaPcm;
use crate::backend_workers::{
    spawn_alsa_worker, spawn_timer_master, AlsaWorkerMode, AlsaWorkerSpec,
};
use crate::config::EngineConfig;
use crate::device::{AudioDevice, BackendKind, DeviceList};
use crate::telemetry::DeviceRef;
use crate::jack::{self, JackControl, JackWorkerSpec};
use crate::pipewire::{self, worker::{PwControl, PwMode, PwStreamSpec}};
use crate::realtime::rtkit_available;
use crate::routing::{
    derive_channels, ChannelInfo, ChannelLayout, VirtualDevice, VirtualKind,
};
use crate::rt::processor::{
    make_async_ring_with, AsyncInputSpec, AsyncOutputSpec, CompiledRoute, MasterInputSpec,
    MasterOutputSpec, RtEngine, RtPlan, RtShared, RtStreamMeta, RtTopology, StreamRole,
};
use crate::rt::ring::{RingConsumer, RingProbe, RingProducer};
use crate::telemetry::{AggregationMode, AggregationStatus, EngineTelemetry, XrunKind};
use std::sync::atomic::Ordering;
use std::sync::mpsc::Receiver;
use std::sync::Arc;
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

#[derive(Clone)]
pub(crate) struct SessionSummary {
    pub backend: BackendKind,
    pub active_input_devices: Vec<DeviceRef>,
    pub active_output_devices: Vec<DeviceRef>,
    pub input_channels: u32,
    pub output_channels: u32,
    pub total_sources: u32,
    pub total_destinations: u32,
    pub active_routes: u32,
    pub sample_rate: u32,
    pub buffer_frames: u32,
    pub periods: u32,
    pub estimated_block_ms: f64,
    pub estimated_input_latency_ms: Option<f64>,
    pub estimated_output_latency_ms: Option<f64>,
    pub estimated_roundtrip_latency_ms: Option<f64>,
    pub aggregation: AggregationStatus,
    pub backend_detail: Option<String>,
    pub warnings: Vec<String>,
    pub source_channels: Vec<ChannelInfo>,
    pub dest_channels: Vec<ChannelInfo>,
}

impl SessionSummary {
    /// Fill the configuration-derived fields of a stopped telemetry snapshot.
    pub fn apply_to(&self, t: &mut EngineTelemetry) {
        t.backend = Some(self.backend);
        t.total_sources = self.total_sources;
        t.total_destinations = self.total_destinations;
        t.active_routes = self.active_routes;
        t.sample_rate = Some(self.sample_rate);
        t.buffer_frames = Some(self.buffer_frames);
        t.periods = Some(self.periods);
        t.estimated_block_ms = Some(self.estimated_block_ms);
        t.estimated_input_latency_ms = self.estimated_input_latency_ms;
        t.estimated_output_latency_ms = self.estimated_output_latency_ms;
        t.estimated_roundtrip_latency_ms = self.estimated_roundtrip_latency_ms;
        t.aggregation = self.aggregation.clone();
        t.backend_detail = self.backend_detail.clone();
        t.warnings = self.warnings.clone();
    }

    pub fn zero_meters(&self) -> (Vec<crate::telemetry::ChannelMeter>, Vec<crate::telemetry::ChannelMeter>) {
        let mk = |channels: &[ChannelInfo]| {
            channels
                .iter()
                .map(|c| crate::telemetry::ChannelMeter {
                    id: c.id.clone(),
                    name: c.name.clone(),
                    device_name: c.device_name.clone(),
                    peak: 0.0,
                    rms: 0.0,
                    peak_hold: 0.0,
                    clipping: false,
                })
                .collect::<Vec<_>>()
        };
        (mk(&self.source_channels), mk(&self.dest_channels))
    }
}

fn sinc_delay_frames(q: crate::config::ResamplerQuality) -> f64 {
    use crate::config::ResamplerQuality::*;
    match q {
        Fast => 32.0,
        Balanced => 64.0,
        High => 128.0,
    }
}

fn compute_latency_estimates(
    config: &EngineConfig,
    has_input_stream: bool,
    has_output_stream: bool,
    async_inputs: &[(RingProbe, bool)],
    async_outputs: &[(RingProbe, bool)],
) -> (Option<f64>, Option<f64>, Option<f64>) {
    compute_latency_estimates_with(config, has_input_stream, has_output_stream, async_inputs, async_outputs, None)
}

fn compute_latency_estimates_with(
    config: &EngineConfig,
    has_input_stream: bool,
    has_output_stream: bool,
    async_inputs: &[(RingProbe, bool)],
    async_outputs: &[(RingProbe, bool)],
    input_fill_fraction: Option<f64>,
) -> (Option<f64>, Option<f64>, Option<f64>) {
    let rate = config.sample_rate as f64;
    let base = config.buffer_frames as f64 * config.periods as f64 / rate * 1000.0;
    let target_fraction = config.sync.target_fill_percent as f64 / 100.0;
    let input_fraction = input_fill_fraction.unwrap_or(target_fraction);
    let sinc_ms = sinc_delay_frames(config.sync.resampler_quality) / rate * 1000.0;

    let extra_input = async_inputs
        .iter()
        .map(|(probe, resampled)| {
            let ring_ms = probe.capacity_frames() as f64 * input_fraction / rate * 1000.0;
            ring_ms + if *resampled { sinc_ms } else { 0.0 }
        })
        .fold(0.0_f64, f64::max);
    let extra_output = async_outputs
        .iter()
        .map(|(probe, resampled)| {
            let ring_ms = probe.capacity_frames() as f64 * target_fraction / rate * 1000.0;
            ring_ms + if *resampled { sinc_ms } else { 0.0 }
        })
        .fold(0.0_f64, f64::max);

    let input_est = if has_input_stream { Some(base + extra_input) } else { None };
    let output_est = if has_output_stream { Some(base + extra_output) } else { None };
    let roundtrip = if input_est.is_none() && output_est.is_none() {
        None
    } else {
        Some(input_est.unwrap_or(0.0) + output_est.unwrap_or(0.0))
    };
    (input_est, output_est, roundtrip)
}

fn max_block_frames(config: &EngineConfig) -> usize {
    ((config.buffer_frames as usize).saturating_mul(2)).max(8192)
}

fn device_refs(config: &EngineConfig, devices: &DeviceList) -> (Vec<DeviceRef>, Vec<DeviceRef>, u32, u32) {
    let to_ref = |id: &String| DeviceRef {
        id: id.clone(),
        name: devices.find(id).map(|d| d.name.clone()).unwrap_or_else(|| id.clone()),
    };
    let input_refs: Vec<DeviceRef> = config.input_devices.iter().map(to_ref).collect();
    let output_refs: Vec<DeviceRef> = config.output_devices.iter().map(to_ref).collect();
    let input_channels: u32 = config
        .input_devices
        .iter()
        .filter_map(|id| devices.find(id))
        .map(|d| d.input_channels)
        .sum();
    let output_channels: u32 = config
        .output_devices
        .iter()
        .filter_map(|id| devices.find(id))
        .map(|d| d.output_channels)
        .sum();
    (input_refs, output_refs, input_channels, output_channels)
}

fn enabled_route_count(config: &EngineConfig, layout: &ChannelLayout) -> u32 {
    config
        .routing
        .connections
        .iter()
        .filter(|r| r.enabled && r.gain_db.is_finite())
        .filter(|r| layout.source_index(&r.source).is_some() && layout.dest_index(&r.destination).is_some())
        .count() as u32
}

fn compile_routes(config: &EngineConfig, layout: &ChannelLayout) -> Vec<CompiledRoute> {
    let mut routes = Vec::new();
    for r in &config.routing.connections {
        if !r.enabled || !r.gain_db.is_finite() {
            continue;
        }
        let (Some(s), Some(d)) = (layout.source_index(&r.source), layout.dest_index(&r.destination)) else {
            continue;
        };
        routes.push(CompiledRoute { source: s, destination: d, gain: r.linear_gain() });
    }
    routes
}

/// Summary for a configuration that is not currently running (displayed on the
/// dashboard while the engine is stopped).
pub(crate) fn build_idle_summary(config: &EngineConfig, devices: &DeviceList) -> SessionSummary {
    let layout = derive_channels(config, &devices.devices);
    let (input_refs, output_refs, input_channels, output_channels) = device_refs(config, devices);
    let has_in = layout.sources.iter().any(|c| !matches!(c.kind, crate::routing::ChannelKind::VirtualInput));
    let has_out = layout.destinations.iter().any(|c| !matches!(c.kind, crate::routing::ChannelKind::VirtualOutput));
    let has_any_in = !layout.sources.is_empty();
    let has_any_out = !layout.destinations.is_empty();
    let (in_est, out_est, rt_est) = if config.backend == BackendKind::PipeWire {
        // Virtual-only setups still have graph-clock latency; physical streams
        // use the same configuration estimate as a running session.
        compute_latency_estimates(config, has_any_in || has_in, has_any_out || has_out, &[], &[])
    } else {
        compute_latency_estimates(config, input_channels > 0 || has_in, output_channels > 0 || has_out, &[], &[])
    };
    let aggregation = idle_aggregation(config, devices);
    SessionSummary {
        backend: config.backend,
        active_input_devices: input_refs,
        active_output_devices: output_refs,
        input_channels,
        output_channels,
        total_sources: layout.sources.len() as u32,
        total_destinations: layout.destinations.len() as u32,
        active_routes: enabled_route_count(config, &layout),
        sample_rate: config.sample_rate,
        buffer_frames: config.buffer_frames,
        periods: config.periods,
        estimated_block_ms: config.buffer_frames as f64 / config.sample_rate as f64 * 1000.0,
        estimated_input_latency_ms: in_est,
        estimated_output_latency_ms: out_est,
        estimated_roundtrip_latency_ms: rt_est,
        aggregation,
        backend_detail: devices.backend_info(config.backend).map(|b| b.summary.clone()),
        warnings: Vec::new(),
        source_channels: layout.sources,
        dest_channels: layout.destinations,
    }
}

fn idle_aggregation(config: &EngineConfig, devices: &DeviceList) -> AggregationStatus {
    let mut mode = match config.backend {
        BackendKind::Jack => AggregationMode::JackGraph,
        BackendKind::PipeWire => {
            if config.is_aggregated() || config.virtual_devices.iter().any(|v| v.enabled) {
                AggregationMode::PipeWireGraph
            } else {
                AggregationMode::Single
            }
        }
        BackendKind::Alsa => {
            let mut domains: Vec<String> = Vec::new();
            for id in config.input_devices.iter().chain(config.output_devices.iter()) {
                if let Some(d) = devices.find(id) {
                    if !domains.contains(&d.clock_domain) {
                        domains.push(d.clock_domain.clone());
                    }
                }
            }
            if domains.len() > 1 {
                AggregationMode::AsyncResampled
            } else if config.input_devices.len() + config.output_devices.len() > 2 {
                AggregationMode::SharedClock
            } else {
                AggregationMode::Single
            }
        }
    };
    if matches!(mode, AggregationMode::Single) && config.input_devices.len().max(config.output_devices.len()) > 1 {
        mode = AggregationMode::AsyncResampled;
    }
    let notes = match mode {
        AggregationMode::AsyncResampled => vec![
            "Devices on independent hardware clocks are resampled adaptively by the engine while running.".to_string(),
        ],
        AggregationMode::PipeWireGraph => {
            vec!["All streams share the PipeWire graph clock; devices with independent clocks are resampled by PipeWire's graph.".to_string()]
        }
        _ => Vec::new(),
    };
    AggregationStatus { mode, locked: false, notes }
}

// ---------------------------------------------------------------------------
// Plan builder shared by the backends
// ---------------------------------------------------------------------------

struct PlanBuilder<'a> {
    layout: &'a ChannelLayout,
    streams: Vec<RtStreamMeta>,
    master_inputs: Vec<MasterInputSpec>,
    master_outputs: Vec<MasterOutputSpec>,
    async_inputs: Vec<AsyncInputSpec>,
    async_outputs: Vec<AsyncOutputSpec>,
    routes: Vec<CompiledRoute>,
}

impl<'a> PlanBuilder<'a> {
    fn new(config: &EngineConfig, layout: &'a ChannelLayout) -> Self {
        Self {
            layout,
            streams: Vec::new(),
            master_inputs: Vec::new(),
            master_outputs: Vec::new(),
            async_inputs: Vec::new(),
            async_outputs: Vec::new(),
            routes: compile_routes(config, layout),
        }
    }

    fn physical_map(&self, role: StreamRole, device: &AudioDevice, channels: usize) -> Vec<Option<usize>> {
        (0..channels)
            .map(|c| match role {
                StreamRole::Input => self.layout.source_index(&crate::routing::physical_input_id(&device.id, c as u32)),
                StreamRole::Output => self.layout.dest_index(&crate::routing::physical_output_id(&device.id, c as u32)),
            })
            .collect()
    }

    fn virtual_map(&self, kind: VirtualKind, vdev: &VirtualDevice, channels: usize) -> Vec<Option<usize>> {
        (0..channels)
            .map(|c| match kind {
                VirtualKind::Input => self
                    .layout
                    .source_index(&crate::routing::virtual_input_id(&vdev.id, c as u32)),
                VirtualKind::Output => self
                    .layout
                    .dest_index(&crate::routing::virtual_output_id(&vdev.id, c as u32)),
            })
            .collect()
    }

    #[allow(clippy::too_many_arguments)]
    fn push_meta(
        &mut self,
        role: StreamRole,
        device_id: &str,
        device_name: &str,
        clock_domain: &str,
        channels: usize,
        is_master: bool,
        async_clock: bool,
        resampled: bool,
        node_name: Option<String>,
        channel_map: Vec<Option<usize>>,
    ) -> usize {
        let idx = self.streams.len();
        self.streams.push(RtStreamMeta {
            idx,
            role,
            device_id: device_id.to_string(),
            device_name: device_name.to_string(),
            clock_domain: clock_domain.to_string(),
            channels: channels as u32,
            is_master,
            async_clock,
            resampled,
            node_name,
            channel_map,
        });
        idx
    }

    fn add_master_input(&mut self, stream_idx: usize, channel_map: Vec<Option<usize>>) {
        self.master_inputs.push(MasterInputSpec {
            stream_idx,
            channels: channel_map.len(),
            channel_map,
        });
    }

    fn add_master_output(&mut self, stream_idx: usize, channel_map: Vec<Option<usize>>) {
        self.master_outputs.push(MasterOutputSpec {
            stream_idx,
            channels: channel_map.len(),
            channel_map,
        });
    }

    /// Create an async input ring. Returns the producer (worker side) and probe.
    fn add_async_input(
        &mut self,
        config: &EngineConfig,
        stream_idx: usize,
        channel_map: Vec<Option<usize>>,
        resampled: bool,
    ) -> (RingProducer, RingProbe) {
        let channels = channel_map.len().max(1);
        let (periods, min_frames) = if config.backend == BackendKind::PipeWire { (6, 768) } else { (4, 512) };
        let (producer, consumer, probe) = make_async_ring_with(config.buffer_frames, channels as u32, periods, min_frames);
        self.async_inputs.push(AsyncInputSpec {
            stream_idx,
            channels,
            channel_map,
            consumer,
            probe: probe.clone(),
            resampled,
        });
        (producer, probe)
    }

    /// Create an async output ring. Returns the consumer (worker side) and probe.
    fn add_async_output(
        &mut self,
        config: &EngineConfig,
        stream_idx: usize,
        channel_map: Vec<Option<usize>>,
        resampled: bool,
    ) -> (RingConsumer, RingProbe) {
        let channels = channel_map.len().max(1);
        let (periods, min_frames) = if config.backend == BackendKind::PipeWire { (6, 768) } else { (4, 512) };
        let (producer, consumer, probe) = make_async_ring_with(config.buffer_frames, channels as u32, periods, min_frames);
        self.async_outputs.push(AsyncOutputSpec {
            stream_idx,
            channels,
            channel_map,
            producer,
            probe: probe.clone(),
            resampled,
        });
        (consumer, probe)
    }
}

// ---------------------------------------------------------------------------
// Worker set management
// ---------------------------------------------------------------------------

pub(crate) struct WorkerSet {
    pub controls: Vec<WorkerControl>,
    pub threads: Vec<JoinHandle<()>>,
    pub rxs: Vec<Receiver<Result<(), String>>>,
}

impl WorkerSet {
    fn new() -> Self {
        Self { controls: Vec::new(), threads: Vec::new(), rxs: Vec::new() }
    }

    fn push(&mut self, control: WorkerControl, rx: Receiver<Result<(), String>>, thread: JoinHandle<()>) {
        self.controls.push(control);
        self.rxs.push(rx);
        self.threads.push(thread);
    }

    /// Wait until every worker reports that its streams are open/streaming.
    /// On failure or timeout all workers are stopped and joined.
    pub(crate) fn wait_ready(&mut self, timeout: Duration) -> Result<(), String> {
        let mut error: Option<String> = None;
        for (i, rx) in self.rxs.iter().enumerate() {
            match rx.recv_timeout(timeout) {
                Ok(Ok(())) => {}
                Ok(Err(e)) => {
                    error = Some(e);
                    break;
                }
                Err(std::sync::mpsc::RecvTimeoutError::Timeout) => {
                    error = Some(format!("timed out after {:?} waiting for audio worker #{i} to start", timeout));
                    break;
                }
                Err(std::sync::mpsc::RecvTimeoutError::Disconnected) => {
                    error = Some(format!("audio worker #{i} exited before reporting ready"));
                    break;
                }
            }
        }
        match error {
            Some(e) => {
                self.abort();
                Err(e)
            }
            None => {
                self.rxs.clear();
                Ok(())
            }
        }
    }

    pub(crate) fn abort(&mut self) {
        for c in &self.controls {
            c.request_stop();
        }
        let threads = std::mem::take(&mut self.threads);
        join_threads_with_timeout(threads, Duration::from_secs(3));
        self.controls.clear();
        self.rxs.clear();
    }

    pub(crate) fn stop_and_join(mut self) -> Vec<String> {
        let mut errors = Vec::new();
        for c in &self.controls {
            c.request_stop();
        }
        let threads = std::mem::take(&mut self.threads);
        if let Some(err) = join_threads_with_timeout(threads, Duration::from_secs(3)) {
            errors.push(err);
        }
        errors
    }
}

/// Join worker threads without ever blocking the control plane forever.
pub(crate) fn join_threads_with_timeout(threads: Vec<JoinHandle<()>>, timeout: Duration) -> Option<String> {
    if threads.is_empty() {
        return None;
    }
    let (tx, rx) = std::sync::mpsc::channel();
    let helper = std::thread::Builder::new()
        .name("a4l-reaper".to_string())
        .spawn(move || {
            let mut panicked = false;
            for t in threads {
                if t.join().is_err() {
                    panicked = true;
                }
            }
            let _ = tx.send(panicked);
        })
        .ok()?;
    match rx.recv_timeout(timeout) {
        Ok(panicked) => {
            let _ = helper.join();
            if panicked { Some("an audio worker thread panicked".to_string()) } else { None }
        }
        Err(_) => Some("timed out waiting for audio worker threads to stop".to_string()),
    }
}

// ---------------------------------------------------------------------------
// ALSA session
// ---------------------------------------------------------------------------

enum PendingAlsa {
    Master {
        open_name: String,
        channels_in: usize,
        channels_out: usize,
        has_capture: bool,
        has_playback: bool,
        capture_idx: Option<usize>,
        playback_idx: Option<usize>,
    },
    AsyncInput {
        open_name: String,
        channels: usize,
        producer: RingProducer,
        probe: RingProbe,
        stream_idx: usize,
    },
    AsyncOutput {
        open_name: String,
        channels: usize,
        consumer: RingConsumer,
        stream_idx: usize,
        prefill_frames: usize,
    },
}

fn alsa_open_name(device: &AudioDevice) -> String {
    device.id.strip_prefix("alsa:").unwrap_or(&device.id).to_string()
}

fn build_alsa_session(config: &EngineConfig, devices: &DeviceList) -> Result<Session, String> {
    let layout = derive_channels(config, &devices.devices);
    let inputs: Vec<&AudioDevice> = config.input_devices.iter().filter_map(|id| devices.find(id)).collect();
    let outputs: Vec<&AudioDevice> = config.output_devices.iter().filter_map(|id| devices.find(id)).collect();
    let master_out = outputs.first().copied();
    let master_in = inputs.first().copied();
    let direct_duplex = matches!((master_out, master_in), (Some(o), Some(i)) if o.id == i.id);
    let master_domain = master_out
        .map(|d| d.clock_domain.clone())
        .or_else(|| master_in.map(|d| d.clock_domain.clone()))
        .unwrap_or_default();

    let mut pb = PlanBuilder::new(config, &layout);
    let mut pending: Vec<PendingAlsa> = Vec::new();
    let mut async_in_probes: Vec<(RingProbe, bool)> = Vec::new();
    let mut async_out_probes: Vec<(RingProbe, bool)> = Vec::new();
    let mut notes: Vec<String> = Vec::new();
    let mut mode = AggregationMode::Single;
    let target_fraction = config.sync.target_fill_percent as f64 / 100.0;

    let mut have_async_resampled = false;
    let mut have_shared_async = false;

    if let Some(mo) = master_out {
        // Primary output exists: it is the clock master.
        let map = pb.physical_map(StreamRole::Output, mo, mo.output_channels as usize);
        let idx = pb.push_meta(
            StreamRole::Output,
            &mo.id,
            &mo.name,
            &mo.clock_domain,
            mo.output_channels as usize,
            true,
            false,
            false,
            None,
            map.clone(),
        );
        pb.add_master_output(idx, map);
        if direct_duplex {
            let mi = master_in.expect("direct duplex requires primary input");
            let imap = pb.physical_map(StreamRole::Input, mi, mi.input_channels as usize);
            let iidx = pb.push_meta(
                StreamRole::Input,
                &mi.id,
                &mi.name,
                &mi.clock_domain,
                mi.input_channels as usize,
                true,
                false,
                false,
                None,
                imap.clone(),
            );
            pb.add_master_input(iidx, imap);
            pending.push(PendingAlsa::Master {
                open_name: alsa_open_name(mo),
                channels_in: mi.input_channels as usize,
                channels_out: mo.output_channels as usize,
                has_capture: true,
                has_playback: true,
                capture_idx: Some(iidx),
                playback_idx: Some(idx),
            });
        } else {
            pending.push(PendingAlsa::Master {
                open_name: alsa_open_name(mo),
                channels_in: 0,
                channels_out: mo.output_channels as usize,
                has_capture: false,
                has_playback: true,
                capture_idx: None,
                playback_idx: Some(idx),
            });
        }
    } else if let Some(mi) = master_in {
        // Only inputs selected: the primary input drives the engine.
        let imap = pb.physical_map(StreamRole::Input, mi, mi.input_channels as usize);
        let iidx = pb.push_meta(
            StreamRole::Input,
            &mi.id,
            &mi.name,
            &mi.clock_domain,
            mi.input_channels as usize,
            true,
            false,
            false,
            None,
            imap.clone(),
        );
        pb.add_master_input(iidx, imap);
        pending.push(PendingAlsa::Master {
            open_name: alsa_open_name(mi),
            channels_in: mi.input_channels as usize,
            channels_out: 0,
            has_capture: true,
            has_playback: false,
            capture_idx: Some(iidx),
            playback_idx: None,
        });
    } else {
        return Err("ALSA session requires at least one input or output device".to_string());
    }

    // Remaining inputs become asynchronous streams.
    for dev in &inputs {
        if direct_duplex && Some(dev.id.as_str()) == master_in.map(|d| d.id.as_str()) {
            continue;
        }
        if master_out.is_none() && Some(dev.id.as_str()) == master_in.map(|d| d.id.as_str()) {
            continue;
        }
        let same_domain = dev.clock_domain == master_domain;
        let resampled = !same_domain;
        if same_domain {
            have_shared_async = true;
        } else {
            have_async_resampled = true;
        }
        let channels = dev.input_channels as usize;
        let map = pb.physical_map(StreamRole::Input, dev, channels);
        let idx = pb.push_meta(
            StreamRole::Input,
            &dev.id,
            &dev.name,
            &dev.clock_domain,
            channels,
            false,
            !same_domain,
            resampled,
            None,
            map.clone(),
        );
        let (producer, probe) = pb.add_async_input(config, idx, map, resampled);
        async_in_probes.push((probe.clone(), resampled));
        pending.push(PendingAlsa::AsyncInput {
            open_name: alsa_open_name(dev),
            channels,
            producer,
            probe: probe.clone(),
            stream_idx: idx,
        });
        if !same_domain {
            notes.push(format!(
                "{} runs on an independent hardware clock ({}) and is adaptively resampled to the {} clock domain.",
                dev.name, dev.clock_domain, master_domain
            ));
        }
    }

    // Remaining outputs become asynchronous streams.
    for dev in outputs.iter().skip(1) {
        let same_domain = dev.clock_domain == master_domain;
        let resampled = !same_domain;
        if same_domain {
            have_shared_async = true;
        } else {
            have_async_resampled = true;
        }
        let channels = dev.output_channels as usize;
        let map = pb.physical_map(StreamRole::Output, dev, channels);
        let idx = pb.push_meta(
            StreamRole::Output,
            &dev.id,
            &dev.name,
            &dev.clock_domain,
            channels,
            false,
            !same_domain,
            resampled,
            None,
            map.clone(),
        );
        let (consumer, probe) = pb.add_async_output(config, idx, map, resampled);
        let prefill_frames = (probe.capacity_frames() as f64 * target_fraction) as usize;
        async_out_probes.push((probe, resampled));
        pending.push(PendingAlsa::AsyncOutput {
            open_name: alsa_open_name(dev),
            channels,
            consumer,
            stream_idx: idx,
            prefill_frames,
        });
        if !same_domain {
            notes.push(format!(
                "{} runs on an independent hardware clock ({}) and is adaptively resampled from the {} clock domain.",
                dev.name, dev.clock_domain, master_domain
            ));
        }
    }

    if have_async_resampled {
        mode = AggregationMode::AsyncResampled;
    } else if have_shared_async {
        mode = AggregationMode::SharedClock;
    }
    if !notes.is_empty() && mode == AggregationMode::Single {
        mode = AggregationMode::AsyncResampled;
    }

    let has_input_stream = !pb.streams.iter().all(|s| s.role != StreamRole::Input);
    let has_output_stream = !pb.streams.iter().all(|s| s.role != StreamRole::Output);
    let (in_est, out_est, rt_est) = compute_latency_estimates(
        config,
        has_input_stream,
        has_output_stream,
        &async_in_probes,
        &async_out_probes,
    );

    let topology = RtTopology {
        backend: BackendKind::Alsa,
        sample_rate: config.sample_rate,
        buffer_frames: config.buffer_frames,
        periods: config.periods,
        max_block_frames: max_block_frames(config),
        sources: layout.sources.clone(),
        destinations: layout.destinations.clone(),
        streams: pb.streams.clone(),
        active_routes: pb.routes.len() as u32,
        notes: notes.clone(),
    };
    let shared = RtShared::new(topology);
    let plan = RtPlan {
        routes: pb.routes,
        master_inputs: pb.master_inputs,
        master_outputs: pb.master_outputs,
        async_inputs: pb.async_inputs,
        async_outputs: pb.async_outputs,
        max_drift_ppm: config.sync.max_drift_ppm,
        target_fill_percent: config.sync.target_fill_percent,
        resampler_quality: config.sync.resampler_quality,
    };
    let rt = RtEngine::new(plan, shared.clone())?;

    // Spawn master first (optionally timer if no pending master — not possible
    // for ALSA), then asynchronous workers.
    let mut workers = WorkerSet::new();
    let mut rt_opt = Some(rt);
    for (i, p) in pending.into_iter().enumerate() {
        let tag = format!("{i}");
        let spec = match p {
            PendingAlsa::Master { open_name, channels_in, channels_out, has_capture, has_playback, capture_idx, playback_idx } => {
                let rt = rt_opt.take().ok_or_else(|| "internal error: missing RtEngine for ALSA master".to_string())?;
                AlsaWorkerSpec {
                    open_name,
                    sample_rate: config.sample_rate,
                    buffer_frames: config.buffer_frames,
                    periods: config.periods,
                    channels_in,
                    channels_out,
                    mode: AlsaWorkerMode::Master { rt, has_capture, has_playback, capture_idx, playback_idx },
                    shared: shared.clone(),
                    request_rtkit: config.realtime.request_rtkit,
                    rt_priority: config.realtime.priority,
                    thread_tag: tag,
                }
            }
            PendingAlsa::AsyncInput { open_name, channels, producer, probe: _probe, stream_idx } => {
                AlsaWorkerSpec {
                    open_name,
                    sample_rate: config.sample_rate,
                    buffer_frames: config.buffer_frames,
                    periods: config.periods,
                    channels_in: channels,
                    channels_out: 0,
                    mode: AlsaWorkerMode::AsyncInput { producer, stream_idx, channels },
                    shared: shared.clone(),
                    request_rtkit: config.realtime.request_rtkit,
                    rt_priority: config.realtime.priority,
                    thread_tag: tag,
                }
            }
            PendingAlsa::AsyncOutput { open_name, channels, consumer, stream_idx, prefill_frames } => AlsaWorkerSpec {
                open_name,
                sample_rate: config.sample_rate,
                buffer_frames: config.buffer_frames,
                periods: config.periods,
                channels_in: 0,
                channels_out: channels,
                mode: AlsaWorkerMode::AsyncOutput { consumer, stream_idx, channels, prefill_frames },
                shared: shared.clone(),
                request_rtkit: config.realtime.request_rtkit,
                rt_priority: config.realtime.priority,
                thread_tag: tag,
            },
        };
        let (control, rx, join) = spawn_alsa_worker(spec);
        workers.push(WorkerControl::Alsa(control), rx, join);
    }
    drop(rt_opt);

    workers.wait_ready(Duration::from_secs(5))?;

    // Prefill asynchronous input rings before the master starts consuming.
    let mut warnings: Vec<String> = Vec::new();
    wait_prefill(&async_in_probes, config, config.sync.target_fill_percent, &mut warnings, &shared);

    shared.started.store(true, Ordering::Release);

    let (input_refs, output_refs, input_channels, output_channels) = device_refs(config, devices);
    let aggregation = AggregationStatus { mode, locked: false, notes };
    let summary = SessionSummary {
        backend: BackendKind::Alsa,
        active_input_devices: input_refs,
        active_output_devices: output_refs,
        input_channels,
        output_channels,
        total_sources: layout.sources.len() as u32,
        total_destinations: layout.destinations.len() as u32,
        active_routes: shared.topology.active_routes,
        sample_rate: config.sample_rate,
        buffer_frames: config.buffer_frames,
        periods: config.periods,
        estimated_block_ms: config.buffer_frames as f64 / config.sample_rate as f64 * 1000.0,
        estimated_input_latency_ms: in_est,
        estimated_output_latency_ms: out_est,
        estimated_roundtrip_latency_ms: rt_est,
        aggregation,
        backend_detail: devices.backend_info(BackendKind::Alsa).map(|b| b.summary.clone()),
        warnings,
        source_channels: layout.sources,
        dest_channels: layout.destinations,
    };
    Ok(Session {
        shared,
        workers,
        config: config.clone(),
        summary,
        started_at: crate::telemetry::now_rfc3339(),
        started_instant: Instant::now(),
        pw_clock_prev: None,
        virtual_nodes: Vec::new(),
    })
}

fn wait_prefill(
    probes: &[(RingProbe, bool)],
    config: &EngineConfig,
    target_percent: u32,
    warnings: &mut Vec<String>,
    shared: &Arc<RtShared>,
) {
    let _ = config;
    let target_fraction = target_percent as f64 / 100.0;
    let deadline = Instant::now() + Duration::from_millis(2000);
    for (probe, _resampled) in probes {
        let target = (probe.capacity_frames() as f64 * target_fraction) as usize;
        while probe.fill_frames() < target && Instant::now() < deadline {
            std::thread::sleep(Duration::from_millis(2));
        }
        if probe.fill_frames() < target {
            warnings.push(format!(
                "Asynchronous input ring only reached {} of {} target frames before start; the first blocks may contain silence.",
                probe.fill_frames(),
                target
            ));
            shared.emit(XrunKind::Startup, 0);
        }
    }
}

// ---------------------------------------------------------------------------
// PipeWire session
// ---------------------------------------------------------------------------

#[derive(Clone, Copy, PartialEq, Eq)]
enum EpRole {
    Input,
    Output,
}

struct PwEndpoint {
    role: EpRole,
    device_id: String,
    device_name: String,
    target: String,
    capture_sink: bool,
    channels: usize,
    map: Vec<Option<usize>>,
    physical: bool,
}

enum PendingPwMode {
    AsyncInput { producer: RingProducer, stream_idx: usize },
    AsyncOutput { consumer: RingConsumer, stream_idx: usize, prefill_frames: usize },
}

enum PendingPw {
    MasterInput { ep_index: usize, meta_idx: usize },
    MasterOutput { ep_index: usize, meta_idx: usize },
    Timer,
    Stream { ep_index: usize, meta_idx: usize, mode: PendingPwMode },
}

fn pw_cleanup(nodes: &[String], clock_prev: Option<(u32, u32)>) {
    for n in nodes {
        let _ = pipewire::destroy_virtual_sink(n);
    }
    if let Some((r, q)) = clock_prev {
        let _ = pipewire::restore_clock(r, q);
    }
}

fn build_pipewire_session(config: &EngineConfig, devices: &DeviceList) -> Result<Session, String> {
    let layout = derive_channels(config, &devices.devices);
    let inputs: Vec<&AudioDevice> = config.input_devices.iter().filter_map(|id| devices.find(id)).collect();
    let outputs: Vec<&AudioDevice> = config.output_devices.iter().filter_map(|id| devices.find(id)).collect();
    let mut notes: Vec<String> = Vec::new();
    let mut warnings: Vec<String> = Vec::new();
    let mut created_nodes: Vec<String> = Vec::new();
    let mut clock_prev: Option<(u32, u32)> = None;

    // This closure-like helper cleans up on any early error.
    macro_rules! bail {
        ($msg:expr) => {{
            pw_cleanup(&created_nodes, clock_prev);
            return Err($msg);
        }};
    }

    // Remove stale virtual sinks from a previous crashed daemon before
    // creating the requested ones. No other engine can be running (daemon lock).
    let stale = pipewire::cleanup_stale_virtual_nodes();
    if stale > 0 {
        warnings.push(format!("Removed {stale} stale ASIO4LINUX virtual PipeWire node(s) from a previous run."));
    }

    // Ensure PipeWire is reachable before changing anything.
    if pipewire::server_version().is_none() {
        bail!("PipeWire server is not reachable; cannot start the PipeWire backend".to_string());
    }

    // Apply/verify graph clock settings first so streams negotiate the right
    // quantum from the start.
    let before_clock = pipewire::clock_info();
    if config.pipewire.manage_clock {
        let Some(before) = before_clock.clone() else {
            bail!("Cannot manage the PipeWire graph clock: PipeWire settings metadata is unavailable.".to_string());
        };
        clock_prev = Some((before.forced_rate, before.forced_quantum));
        if let Err(e) = pipewire::force_clock(config.sample_rate, config.buffer_frames) {
            bail!(format!("Failed to apply PipeWire graph clock ({} Hz / quantum {}): {e}", config.sample_rate, config.buffer_frames));
        }
        let mut applied = false;
        let mut last = None;
        for _ in 0..20 {
            std::thread::sleep(Duration::from_millis(50));
            last = pipewire::clock_info();
            if let Some(c) = &last {
                let eff_rate = if c.forced_rate > 0 { c.forced_rate } else { c.rate };
                let eff_quantum = if c.forced_quantum > 0 { c.forced_quantum } else { c.quantum };
                if eff_rate == config.sample_rate && eff_quantum == config.buffer_frames {
                    applied = true;
                    break;
                }
            }
        }
        if !applied {
            let c = last.unwrap_or_default();
            bail!(format!(
                "PipeWire did not accept the requested graph clock. Requested {} Hz / quantum {}; PipeWire reports {} Hz / quantum {} (forced {} Hz / {}).",
                config.sample_rate, config.buffer_frames, c.rate, c.quantum, c.forced_rate, c.forced_quantum
            ));
        }
    } else if let Some(c) = &before_clock {
        let eff_rate = if c.forced_rate > 0 { c.forced_rate } else { c.rate };
        let eff_quantum = if c.forced_quantum > 0 { c.forced_quantum } else { c.quantum };
        if eff_rate != config.sample_rate || eff_quantum != config.buffer_frames {
            bail!(format!(
                "PipeWire graph is running at {} Hz / quantum {}, but the configuration requests {} Hz / {} frames and graph clock management is disabled. Enable 'Manage PipeWire graph clock' or match the graph settings.",
                eff_rate, eff_quantum, config.sample_rate, config.buffer_frames
            ));
        }
    } else {
        warnings.push("PipeWire clock metadata is unavailable; using the graph's current clock settings.".to_string());
    }

    // Create virtual sink nodes for enabled virtual devices.
    for vdev in config.virtual_devices.iter().filter(|v| v.enabled) {
        let node_name = vdev.node_name();
        if let Err(e) = pipewire::create_virtual_sink(vdev) {
            bail!(format!("Failed to create virtual device '{}': {e}", vdev.name));
        }
        created_nodes.push(node_name.clone());
        // Wait briefly for the node to appear in the graph.
        let deadline = Instant::now() + Duration::from_millis(1500);
        while pipewire::find_node_id(&node_name).is_none() && Instant::now() < deadline {
            std::thread::sleep(Duration::from_millis(25));
        }
        if pipewire::find_node_id(&node_name).is_none() {
            bail!(format!("Virtual device node '{}' did not appear in the PipeWire graph", node_name));
        }
    }
    if config.buffer_frames < 32 {
        // PipeWire's default min-quantum is 32; discovery filters this out, so
        // validation should already have rejected 16-frame requests.
        warnings.push("The PipeWire graph may clamp very small quantum requests to clock.min-quantum.".to_string());
    }

    // Build endpoints: physical inputs, virtual inputs, physical outputs,
    // virtual outputs.
    let mut endpoints: Vec<PwEndpoint> = Vec::new();
    for dev in &inputs {
        let target = match &dev.input_node {
            Some(n) => n.clone(),
            None => bail!(format!("PipeWire capture node for '{}' is not available", dev.name)),
        };
        endpoints.push(PwEndpoint {
            role: EpRole::Input,
            device_id: dev.id.clone(),
            device_name: dev.name.clone(),
            target,
            capture_sink: false,
            channels: dev.input_channels as usize,
            map: (0..dev.input_channels)
                .map(|c| layout.source_index(&crate::routing::physical_input_id(&dev.id, c)))
                .collect(),
            physical: true,
        });
    }
    for vdev in config.virtual_devices.iter().filter(|v| v.enabled && v.kind == VirtualKind::Input) {
        let channels = vdev.channels.clamp(1, 8) as usize;
        endpoints.push(PwEndpoint {
            role: EpRole::Input,
            device_id: vdev.id.clone(),
            device_name: vdev.name.clone(),
            target: vdev.node_name(),
            capture_sink: true,
            channels,
            map: (0..channels)
                .map(|c| layout.source_index(&crate::routing::virtual_input_id(&vdev.id, c as u32)))
                .collect(),
            physical: false,
        });
    }
    for dev in &outputs {
        let target = match &dev.output_node {
            Some(n) => n.clone(),
            None => bail!(format!("PipeWire playback node for '{}' is not available", dev.name)),
        };
        endpoints.push(PwEndpoint {
            role: EpRole::Output,
            device_id: dev.id.clone(),
            device_name: dev.name.clone(),
            target,
            capture_sink: false,
            channels: dev.output_channels as usize,
            map: (0..dev.output_channels)
                .map(|c| layout.dest_index(&crate::routing::physical_output_id(&dev.id, c)))
                .collect(),
            physical: true,
        });
    }
    for vdev in config.virtual_devices.iter().filter(|v| v.enabled && v.kind == VirtualKind::Output) {
        let channels = vdev.channels.clamp(1, 8) as usize;
        endpoints.push(PwEndpoint {
            role: EpRole::Output,
            device_id: vdev.id.clone(),
            device_name: vdev.name.clone(),
            target: vdev.node_name(),
            capture_sink: false,
            channels,
            map: (0..channels)
                .map(|c| layout.dest_index(&crate::routing::virtual_output_id(&vdev.id, c as u32)))
                .collect(),
            physical: false,
        });
    }
    if endpoints.is_empty() {
        bail!("PipeWire session has no input, output or enabled virtual device to open.".to_string());
    }

    // Choose the clock master: first physical output, else first physical
    // input, else a timer-driven virtual clock.
    let master_out_idx = endpoints
        .iter()
        .position(|e| e.role == EpRole::Output && e.physical);
    let master_in_idx = if master_out_idx.is_some() {
        None
    } else {
        endpoints.iter().position(|e| e.role == EpRole::Input && e.physical)
    };

    let mut pb = PlanBuilder::new(config, &layout);
    let mut pending: Vec<PendingPw> = Vec::new();
    let mut async_in_probes: Vec<(RingProbe, bool)> = Vec::new();
    let mut async_out_probes: Vec<(RingProbe, bool)> = Vec::new();
    let target_fraction = config.sync.target_fill_percent as f64 / 100.0;

    // Reserve the master engine slot; we move the RtEngine in after creation.
    let master_endpoint_index: Option<usize> = master_out_idx.or(master_in_idx);
    let mut master_pending_pos: Option<usize> = None;

    for (ep_index, ep) in endpoints.iter().enumerate() {
        let role = match ep.role {
            EpRole::Input => StreamRole::Input,
            EpRole::Output => StreamRole::Output,
        };
        let is_master = Some(ep_index) == master_endpoint_index;
        // PipeWire graph segments (hardware drivers, software null sinks and
        // timers) can run on independent clocks. Non-master streams therefore
        // always use the asynchronous path with adaptive Rubato resampling;
        // when the clocks already match, the resampler simply stays at ratio 1.
        let idx = pb.push_meta(
            role,
            &ep.device_id,
            &ep.device_name,
            "pipewire:graph",
            ep.channels,
            is_master,
            !is_master,
            !is_master,
            Some(ep.target.clone()),
            ep.map.clone(),
        );
        if is_master {
            if role == StreamRole::Output {
                pb.add_master_output(idx, ep.map.clone());
                master_pending_pos = Some(pending.len());
                pending.push(PendingPw::MasterOutput { ep_index, meta_idx: idx });
            } else {
                pb.add_master_input(idx, ep.map.clone());
                master_pending_pos = Some(pending.len());
                pending.push(PendingPw::MasterInput { ep_index, meta_idx: idx });
            }
            continue;
        }
        match role {
            StreamRole::Input => {
                let (producer, probe) = pb.add_async_input(config, idx, ep.map.clone(), true);
                async_in_probes.push((probe, true));
                pending.push(PendingPw::Stream {
                    ep_index,
                    meta_idx: idx,
                    mode: PendingPwMode::AsyncInput { producer, stream_idx: idx },
                });
            }
            StreamRole::Output => {
                let (consumer, probe) = pb.add_async_output(config, idx, ep.map.clone(), true);
                let prefill_frames = (probe.capacity_frames() as f64 * target_fraction) as usize;
                async_out_probes.push((probe, true));
                pending.push(PendingPw::Stream {
                    ep_index,
                    meta_idx: idx,
                    mode: PendingPwMode::AsyncOutput { consumer, stream_idx: idx, prefill_frames },
                });
            }
        }
    }
    if master_endpoint_index.is_none() {
        master_pending_pos = Some(pending.len());
        pending.push(PendingPw::Timer);
    }

    let has_input_stream = pb.streams.iter().any(|s| s.role == StreamRole::Input);
    let has_output_stream = pb.streams.iter().any(|s| s.role == StreamRole::Output);
    // PipeWire input rings are prefilled to 75 % of their configured target
    // margin for cross-subgraph scheduling cushion; include that in the
    // estimate so it is not optimistic.
    let (in_est, out_est, rt_est) = compute_latency_estimates_with(
        config,
        has_input_stream,
        has_output_stream,
        &async_in_probes,
        &async_out_probes,
        Some(config.sync.target_fill_percent as f64 / 100.0 * 1.5),
    );

    let aggregation_mode = if config.is_aggregated() || master_endpoint_index.is_none() || !config.virtual_devices.iter().all(|v| !v.enabled) {
        AggregationMode::PipeWireGraph
    } else {
        AggregationMode::Single
    };
    notes.push(format!(
        "All streams are clocked by the PipeWire graph ({} Hz, quantum {}).",
        config.sample_rate, config.buffer_frames
    ));
    if endpoints.iter().filter(|e| e.role == EpRole::Output && e.physical).count() > 1
        || endpoints.iter().filter(|e| e.role == EpRole::Input && e.physical).count() > 1
    {
        notes.push("Multiple physical devices are linked through the PipeWire graph; PipeWire's graph clock keeps them synchronous, converting device clocks where needed.".to_string());
    }

    let topology = RtTopology {
        backend: BackendKind::PipeWire,
        sample_rate: config.sample_rate,
        buffer_frames: config.buffer_frames,
        periods: config.periods,
        max_block_frames: max_block_frames(config),
        sources: layout.sources.clone(),
        destinations: layout.destinations.clone(),
        streams: pb.streams.clone(),
        active_routes: pb.routes.len() as u32,
        notes: notes.clone(),
    };
    let shared = RtShared::new(topology);
    let plan = RtPlan {
        routes: pb.routes,
        master_inputs: pb.master_inputs,
        master_outputs: pb.master_outputs,
        async_inputs: pb.async_inputs,
        async_outputs: pb.async_outputs,
        max_drift_ppm: config.sync.max_drift_ppm,
        target_fill_percent: config.sync.target_fill_percent,
        resampler_quality: config.sync.resampler_quality,
    };
    let rt = match RtEngine::new(plan, shared.clone()) {
        Ok(rt) => rt,
        Err(e) => bail!(e),
    };

    let mut workers = WorkerSet::new();
    let mut rt_opt = Some(rt);

    for (pos, p) in pending.into_iter().enumerate() {
        let _ = pos;
        let spec = match p {
            PendingPw::MasterOutput { ep_index, meta_idx } => {
                let rt = rt_opt.take().expect("RtEngine already moved");
                let ep = &endpoints[ep_index];
                PwStreamSpec {
                    node_name: ep.target.clone(),
                    stream_tag: format!("master_out_{ep_index}"),
                    is_capture: false,
                    capture_sink: false,
                    sample_rate: config.sample_rate,
                    channels: ep.channels as u32,
                    buffer_frames: config.buffer_frames,
                    stream_idx: meta_idx,
                    mode: PwMode::MasterOutput(rt),
                    shared: shared.clone(),
                }
            }
            PendingPw::MasterInput { ep_index, meta_idx } => {
                let rt = rt_opt.take().expect("RtEngine already moved");
                let ep = &endpoints[ep_index];
                PwStreamSpec {
                    node_name: ep.target.clone(),
                    stream_tag: format!("master_in_{ep_index}"),
                    is_capture: true,
                    capture_sink: false,
                    sample_rate: config.sample_rate,
                    channels: ep.channels as u32,
                    buffer_frames: config.buffer_frames,
                    stream_idx: meta_idx,
                    mode: PwMode::MasterInput(rt),
                    shared: shared.clone(),
                }
            }
            PendingPw::Timer => {
                let rt = rt_opt.take().expect("RtEngine already moved");
                let (control, rx, join) = spawn_timer_master(
                    rt,
                    shared.clone(),
                    config.buffer_frames,
                    config.sample_rate,
                    config.realtime.request_rtkit,
                    config.realtime.priority,
                );
                workers.push(WorkerControl::Alsa(control), rx, join);
                continue;
            }
            PendingPw::Stream { ep_index, meta_idx, mode } => {
                let ep = &endpoints[ep_index];
                let (mode, tag) = match mode {
                    PendingPwMode::AsyncInput { producer, stream_idx } => (
                        PwMode::AsyncInput { producer, stream_idx },
                        format!("in_{ep_index}"),
                    ),
                    PendingPwMode::AsyncOutput { consumer, stream_idx, prefill_frames } => (
                        PwMode::AsyncOutput { consumer, stream_idx, prefill_frames },
                        format!("out_{ep_index}"),
                    ),
                };
                PwStreamSpec {
                    node_name: ep.target.clone(),
                    stream_tag: tag,
                    is_capture: ep.role == EpRole::Input,
                    capture_sink: ep.capture_sink,
                    sample_rate: config.sample_rate,
                    channels: ep.channels as u32,
                    buffer_frames: config.buffer_frames,
                    stream_idx: meta_idx,
                    mode,
                    shared: shared.clone(),
                }
            }
        };
        let (control, rx, join) = pipewire::worker::spawn(spec);
        workers.push(WorkerControl::Pw(control), rx, join);
    }
    drop(rt_opt);

    if let Err(e) = workers.wait_ready(Duration::from_secs(5)) {
        pw_cleanup(&created_nodes, clock_prev);
        return Err(e);
    }

    // Prefill asynchronous input rings before releasing the master. Because
    // PipeWire callbacks may start at slightly different moments, prefill to
    // at least 75 % so the adaptive resampler has a healthy starting error
    // signal and enough cushion during the first graph cycles.
    let pw_prefill = 95;
    wait_prefill(&async_in_probes, config, pw_prefill, &mut warnings, &shared);
    shared.started.store(true, Ordering::Release);

    // Give PipeWire a moment to move the graph to the forced quantum/rate and
    // confirm the effective settings. If the graph did not settle we still run
    // (streams report their real callback size), but the difference is surfaced.
    if let Some(c) = pipewire::clock_info() {
        let eff_rate = if c.forced_rate > 0 { c.forced_rate } else { c.rate };
        let eff_quantum = if c.forced_quantum > 0 { c.forced_quantum } else { c.quantum };
        if eff_rate != config.sample_rate || eff_quantum != config.buffer_frames {
            warnings.push(format!(
                "PipeWire metadata reports {} Hz / quantum {} after start (requested {} Hz / {}). Streams still process at the graph quantum reported by the backend.",
                eff_rate, eff_quantum, config.sample_rate, config.buffer_frames
            ));
        }
    }

    let (input_refs, output_refs, input_channels, output_channels) = device_refs(config, devices);
    let aggregation = AggregationStatus { mode: aggregation_mode, locked: false, notes };
    let summary = SessionSummary {
        backend: BackendKind::PipeWire,
        active_input_devices: input_refs,
        active_output_devices: output_refs,
        input_channels,
        output_channels,
        total_sources: layout.sources.len() as u32,
        total_destinations: layout.destinations.len() as u32,
        active_routes: shared.topology.active_routes,
        sample_rate: config.sample_rate,
        buffer_frames: config.buffer_frames,
        periods: config.periods,
        estimated_block_ms: config.buffer_frames as f64 / config.sample_rate as f64 * 1000.0,
        estimated_input_latency_ms: in_est,
        estimated_output_latency_ms: out_est,
        estimated_roundtrip_latency_ms: rt_est,
        aggregation,
        backend_detail: devices.backend_info(BackendKind::PipeWire).map(|b| b.summary.clone()),
        warnings,
        source_channels: layout.sources,
        dest_channels: layout.destinations,
    };
    let _ = master_pending_pos;
    Ok(Session {
        shared,
        workers,
        config: config.clone(),
        summary,
        started_at: crate::telemetry::now_rfc3339(),
        started_instant: Instant::now(),
        pw_clock_prev: clock_prev,
        virtual_nodes: created_nodes,
    })
}

// ---------------------------------------------------------------------------
// JACK session
// ---------------------------------------------------------------------------

fn build_jack_session(config: &EngineConfig, devices: &DeviceList) -> Result<Session, String> {
    let device = devices
        .find("jack:system")
        .ok_or_else(|| "JACK system device is not available".to_string())?;
    let channels_in = if config.input_devices.iter().any(|id| id == "jack:system") {
        device.input_channels as usize
    } else {
        0
    };
    let channels_out = if config.output_devices.iter().any(|id| id == "jack:system") {
        device.output_channels as usize
    } else {
        0
    };
    let layout = derive_channels(config, &devices.devices);
    let mut pb = PlanBuilder::new(config, &layout);
    let mut in_idx = None;
    let mut out_idx = None;
    if channels_in > 0 {
        let map = pb.physical_map(StreamRole::Input, device, channels_in);
        let idx = pb.push_meta(
            StreamRole::Input,
            &device.id,
            &device.name,
            "jack:graph",
            channels_in,
            true,
            false,
            false,
            None,
            map.clone(),
        );
        pb.add_master_input(idx, map);
        in_idx = Some(idx);
    }
    if channels_out > 0 {
        let map = pb.physical_map(StreamRole::Output, device, channels_out);
        let idx = pb.push_meta(
            StreamRole::Output,
            &device.id,
            &device.name,
            "jack:graph",
            channels_out,
            true,
            false,
            false,
            None,
            map.clone(),
        );
        pb.add_master_output(idx, map);
        out_idx = Some(idx);
    }
    let (in_est, out_est, rt_est) = compute_latency_estimates(
        config,
        channels_in > 0,
        channels_out > 0,
        &[],
        &[],
    );
    let notes = vec![format!(
        "JACK server graph: {} Hz, {} frames. Sample rate and buffer size are owned by the JACK server.",
        config.sample_rate, config.buffer_frames
    )];
    let topology = RtTopology {
        backend: BackendKind::Jack,
        sample_rate: config.sample_rate,
        buffer_frames: config.buffer_frames,
        periods: config.periods,
        max_block_frames: max_block_frames(config),
        sources: layout.sources.clone(),
        destinations: layout.destinations.clone(),
        streams: pb.streams.clone(),
        active_routes: pb.routes.len() as u32,
        notes: notes.clone(),
    };
    let shared = RtShared::new(topology);
    let plan = RtPlan {
        routes: pb.routes,
        master_inputs: pb.master_inputs,
        master_outputs: pb.master_outputs,
        async_inputs: Vec::new(),
        async_outputs: Vec::new(),
        max_drift_ppm: config.sync.max_drift_ppm,
        target_fill_percent: config.sync.target_fill_percent,
        resampler_quality: config.sync.resampler_quality,
    };
    let rt = RtEngine::new(plan, shared.clone())?;
    let stream_idx = out_idx.or(in_idx).unwrap_or(0);
    let (control, rx, join) = jack::spawn_worker(JackWorkerSpec {
        sample_rate: config.sample_rate,
        buffer_frames: config.buffer_frames,
        channels_in,
        channels_out,
        stream_idx,
        rt,
        shared: shared.clone(),
    });
    let mut workers = WorkerSet::new();
    workers.push(WorkerControl::Jack(control), rx, join);
    workers.wait_ready(Duration::from_secs(5))?;
    shared.started.store(true, Ordering::Release);

    let (input_refs, output_refs, input_channels, output_channels) = device_refs(config, devices);
    let aggregation = AggregationStatus { mode: AggregationMode::JackGraph, locked: false, notes };
    let summary = SessionSummary {
        backend: BackendKind::Jack,
        active_input_devices: input_refs,
        active_output_devices: output_refs,
        input_channels,
        output_channels,
        total_sources: layout.sources.len() as u32,
        total_destinations: layout.destinations.len() as u32,
        active_routes: shared.topology.active_routes,
        sample_rate: config.sample_rate,
        buffer_frames: config.buffer_frames,
        periods: config.periods,
        estimated_block_ms: config.buffer_frames as f64 / config.sample_rate as f64 * 1000.0,
        estimated_input_latency_ms: in_est,
        estimated_output_latency_ms: out_est,
        estimated_roundtrip_latency_ms: rt_est,
        aggregation,
        backend_detail: devices.backend_info(BackendKind::Jack).map(|b| b.summary.clone()),
        warnings: Vec::new(),
        source_channels: layout.sources,
        dest_channels: layout.destinations,
    };
    Ok(Session {
        shared,
        workers,
        config: config.clone(),
        summary,
        started_at: crate::telemetry::now_rfc3339(),
        started_instant: Instant::now(),
        pw_clock_prev: None,
        virtual_nodes: Vec::new(),
    })
}

/// Build and start a complete audio session for `config`.
pub(crate) fn build_session(config: &EngineConfig, devices: &DeviceList) -> Result<Session, String> {
    match config.backend {
        BackendKind::Alsa => build_alsa_session(config, devices),
        BackendKind::PipeWire => build_pipewire_session(config, devices),
        BackendKind::Jack => build_jack_session(config, devices),
    }
}

// Keep some imports referenced for diagnostics builds.
#[allow(dead_code)]
fn _unused(_: Option<AlsaPcm>, _: Option<JackControl>, _: Option<PwControl>) {}

const _: fn() = || {
    let _ = rtkit_available;
};
