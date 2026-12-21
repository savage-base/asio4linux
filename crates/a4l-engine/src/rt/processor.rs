//! The real-time routing processor.
//!
//! [`RtEngine`] is created once on the control thread with every buffer it
//! will ever need. It is then moved into the clock-master worker thread and
//! `process_block` is called from that backend's audio callback. Other device
//! workers exchange audio with it through the lock-free rings in `rt::ring`.
//!
//! Real-time constraints upheld by this file:
//! * no heap allocation after construction,
//! * no blocking mutexes on the audio path,
//! * no file, disk, D-Bus or logging calls from `process_block`,
//! * bounded loops only; event reporting uses a pre-allocated lock-free queue.

use crate::config::ResamplerQuality;
use crate::rt::resampler::{DriftController, InputResampler, OutputResampler};
use crate::rt::ring::{ring, RingConsumer, RingProbe, RingProducer};
use crate::telemetry::{RealtimeStatus, XrunKind};
use crate::routing::ChannelInfo;
use crossbeam_queue::ArrayQueue;
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Instant;

pub const FAILURE_NONE: u32 = 0;
pub const FAILURE_STREAM: u32 = 1;
pub const FAILURE_DEVICE_LOST: u32 = 2;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StreamRole {
    Input,
    Output,
}

impl StreamRole {
    pub fn as_str(self) -> &'static str {
        match self {
            StreamRole::Input => "input",
            StreamRole::Output => "output",
        }
    }
}

/// Static description of a backend stream (one capture or playback endpoint).
#[derive(Debug, Clone)]
pub struct RtStreamMeta {
    pub idx: usize,
    pub role: StreamRole,
    pub device_id: String,
    pub device_name: String,
    pub clock_domain: String,
    pub channels: u32,
    pub is_master: bool,
    /// Async to the engine clock (ring-buffer path).
    pub async_clock: bool,
    /// Adaptive Rubato resampling enabled for this stream.
    pub resampled: bool,
    pub node_name: Option<String>,
    /// For master / direct streams: device channel -> graph channel index.
    pub channel_map: Vec<Option<usize>>,
}

/// Static topology shared with telemetry readers.
#[derive(Debug, Clone)]
pub struct RtTopology {
    pub backend: crate::device::BackendKind,
    pub sample_rate: u32,
    pub buffer_frames: u32,
    pub periods: u32,
    pub max_block_frames: usize,
    pub sources: Vec<ChannelInfo>,
    pub destinations: Vec<ChannelInfo>,
    pub streams: Vec<RtStreamMeta>,
    pub active_routes: u32,
    pub notes: Vec<String>,
}

#[derive(Debug, Clone)]
pub struct RawRtEvent {
    pub kind: XrunKind,
    pub stream_idx: usize,
    pub engine_time_ms: u64,
}

pub struct RtCounters {
    pub xruns: AtomicU64,
    pub underruns: AtomicU64,
    pub overruns: AtomicU64,
    /// Latest ring fill (frames) / capacity.
    pub ring_fill: AtomicU32,
    pub ring_capacity: AtomicU32,
    /// Drift estimate in ppm, stored as `f32` bits.
    pub drift_ppm_bits: AtomicU32,
    pub locked: AtomicBool,
    pub unstable: AtomicBool,
    /// Set by an asynchronous output worker once it has started consuming
    /// from the ring. Overruns during prefill are harmless and not reported.
    pub primed: AtomicBool,
}

impl Default for RtCounters {
    fn default() -> Self {
        Self {
            xruns: AtomicU64::new(0),
            underruns: AtomicU64::new(0),
            overruns: AtomicU64::new(0),
            ring_fill: AtomicU32::new(0),
            ring_capacity: AtomicU32::new(0),
            drift_ppm_bits: AtomicU32::new(0.0f32.to_bits()),
            locked: AtomicBool::new(false),
            unstable: AtomicBool::new(false),
            primed: AtomicBool::new(false),
        }
    }
}

/// State shared between the RT threads, the controller and telemetry readers.
pub struct RtShared {
    pub topology: RtTopology,
    pub counters: Vec<RtCounters>,
    pub dsp_load_bits: AtomicU32,
    reported_input_ms_bits: AtomicU32,
    reported_output_ms_bits: AtomicU32,
    /// Master workers produce silence until the controller flips this after
    /// asynchronous input rings are prefilled.
    pub started: AtomicBool,
    /// Non-zero on unrecoverable stream/device failure; see FAILURE_*.
    pub failure_code: AtomicU32,
    pub failure_stream: AtomicUsize,
    pub events: ArrayQueue<RawRtEvent>,
    pub start_instant: Instant,
    /// Control-plane only. Never touched from a real-time callback.
    pub rt_status: Mutex<RealtimeStatus>,
    /// Lock-free observation of the actual PipeWire data-loop thread policy,
    /// recorded by the stream callback itself (plain syscalls, no locks).
    pub cb_sched_observed: AtomicBool,
    pub cb_sched_policy: AtomicU32,
    pub cb_sched_priority: AtomicU32,
    /// Meter arrays (sources then destinations handled separately).
    pub source_peak: Vec<AtomicU32>,
    pub source_rms: Vec<AtomicU32>,
    pub source_hold: Vec<AtomicU32>,
    pub dest_peak: Vec<AtomicU32>,
    pub dest_rms: Vec<AtomicU32>,
    pub dest_hold: Vec<AtomicU32>,
    pub block_count: AtomicU64,
}

impl RtShared {
    pub fn new(topology: RtTopology) -> Arc<Self> {
        let stream_count = topology.streams.len();
        let src = topology.sources.len();
        let dst = topology.destinations.len();
        let mk = |n: usize| (0..n).map(|_| AtomicU32::new(0)).collect::<Vec<_>>();
        Arc::new(Self {
            topology,
            counters: (0..stream_count).map(|_| RtCounters::default()).collect(),
            dsp_load_bits: AtomicU32::new(0),
            reported_input_ms_bits: AtomicU32::new(f32::NAN.to_bits()),
            reported_output_ms_bits: AtomicU32::new(f32::NAN.to_bits()),
            started: AtomicBool::new(false),
            failure_code: AtomicU32::new(FAILURE_NONE),
            failure_stream: AtomicUsize::new(usize::MAX),
            events: ArrayQueue::new(256),
            start_instant: Instant::now(),
            rt_status: Mutex::new(RealtimeStatus::default()),
            cb_sched_observed: AtomicBool::new(false),
            cb_sched_policy: AtomicU32::new(0),
            cb_sched_priority: AtomicU32::new(0),
            source_peak: mk(src),
            source_rms: mk(src),
            source_hold: mk(src),
            dest_peak: mk(dst),
            dest_rms: mk(dst),
            dest_hold: mk(dst),
            block_count: AtomicU64::new(0),
        })
    }

    #[inline]
    pub fn engine_time_ms(&self) -> u64 {
        self.start_instant.elapsed().as_millis() as u64
    }

    #[inline]
    pub fn emit(&self, kind: XrunKind, stream_idx: usize) {
        let _ = self.events.push(RawRtEvent {
            kind,
            stream_idx,
            engine_time_ms: self.engine_time_ms(),
        });
    }

    #[inline]
    pub fn report_underrun(&self, stream_idx: usize) {
        if let Some(c) = self.counters.get(stream_idx) {
            c.underruns.fetch_add(1, Ordering::Relaxed);
        }
        self.emit(XrunKind::Underrun, stream_idx);
    }

    #[inline]
    pub fn report_overrun(&self, stream_idx: usize) {
        if let Some(c) = self.counters.get(stream_idx) {
            c.overruns.fetch_add(1, Ordering::Relaxed);
        }
        self.emit(XrunKind::Overrun, stream_idx);
    }

    #[inline]
    pub fn report_xrun(&self, stream_idx: usize) {
        if let Some(c) = self.counters.get(stream_idx) {
            c.xruns.fetch_add(1, Ordering::Relaxed);
        }
        self.emit(XrunKind::Xrun, stream_idx);
    }

    pub fn report_dropout(&self, stream_idx: usize, message_kind: XrunKind) {
        self.emit(message_kind, stream_idx);
    }

    /// Record an unrecoverable failure. Safe to call from any worker thread;
    /// the first failure wins.
    pub fn report_fatal(&self, code: u32, stream_idx: usize) {
        if self
            .failure_code
            .compare_exchange(FAILURE_NONE, code, Ordering::AcqRel, Ordering::Relaxed)
            .is_ok()
        {
            self.failure_stream.store(stream_idx, Ordering::Release);
            self.emit(XrunKind::Disconnect, stream_idx);
        }
    }

    pub fn set_rt_status(&self, status: RealtimeStatus) {
        if let Ok(mut guard) = self.rt_status.lock() {
            *guard = status;
        }
    }

    pub fn rt_status(&self) -> RealtimeStatus {
        self.rt_status.lock().map(|g| g.clone()).unwrap_or_default()
    }

    /// Record the scheduling policy of the calling audio callback thread using
    /// plain, non-blocking syscalls. Called once from the PipeWire data loop.
    #[inline]
    pub fn observe_callback_scheduling(&self) {
        let policy = unsafe { libc::sched_getscheduler(0) } & !0x4000_0000;
        let mut param = libc::sched_param { sched_priority: 0 };
        let rc = unsafe { libc::sched_getparam(0, &mut param) };
        self.cb_sched_policy.store(policy as u32, Ordering::Relaxed);
        self.cb_sched_priority
            .store(if rc == 0 { param.sched_priority.max(0) as u32 } else { 0 }, Ordering::Relaxed);
        self.cb_sched_observed.store(true, Ordering::Release);
    }

    pub fn set_reported_latency(&self, role: StreamRole, ms: Option<f64>) {
        let bits = ms.filter(|v| v.is_finite() && *v >= 0.0).map(|v| (v as f32).to_bits()).unwrap_or(f32::NAN.to_bits());
        match role {
            StreamRole::Input => self.reported_input_ms_bits.store(bits, Ordering::Relaxed),
            StreamRole::Output => self.reported_output_ms_bits.store(bits, Ordering::Relaxed),
        }
    }

    pub fn reported_latency_ms(&self, role: StreamRole) -> Option<f64> {
        let bits = match role {
            StreamRole::Input => self.reported_input_ms_bits.load(Ordering::Relaxed),
            StreamRole::Output => self.reported_output_ms_bits.load(Ordering::Relaxed),
        };
        let v = f32::from_bits(bits) as f64;
        if v.is_finite() && v >= 0.0 {
            Some(v)
        } else {
            None
        }
    }

    pub fn dsp_load_percent(&self) -> f64 {
        f32::from_bits(self.dsp_load_bits.load(Ordering::Relaxed)) as f64
    }

    /// Drain the lock-free RT event queue (control-plane caller only).
    pub fn drain_events(&self) -> Vec<RawRtEvent> {
        let mut out = Vec::new();
        while let Some(ev) = self.events.pop() {
            out.push(ev);
            if out.len() >= 64 {
                break;
            }
        }
        out
    }

    /// Read and clear accumulated meter peaks. Only the telemetry collector
    /// should call this, otherwise peaks could be missed by the UI.
    pub fn read_meters(&self) -> MeterSnapshot {
        let read = |peaks: &[AtomicU32], rms: &[AtomicU32], holds: &[AtomicU32]| {
            let mut out = Vec::with_capacity(peaks.len());
            for i in 0..peaks.len() {
                let p = f32::from_bits(peaks[i].swap(0, Ordering::Relaxed));
                let r = f32::from_bits(rms[i].load(Ordering::Relaxed));
                let h = f32::from_bits(holds[i].load(Ordering::Relaxed));
                out.push((p, r, h));
            }
            out
        };
        MeterSnapshot {
            sources: read(&self.source_peak, &self.source_rms, &self.source_hold),
            destinations: read(&self.dest_peak, &self.dest_rms, &self.dest_hold),
        }
    }

    /// Total dropouts across all streams (XRUN + underrun + overrun).
    pub fn total_xruns(&self) -> u64 {
        self.counters.iter().map(|c| c.xruns.load(Ordering::Relaxed)).sum()
    }
    pub fn total_underruns(&self) -> u64 {
        self.counters.iter().map(|c| c.underruns.load(Ordering::Relaxed)).sum()
    }
    pub fn total_overruns(&self) -> u64 {
        self.counters.iter().map(|c| c.overruns.load(Ordering::Relaxed)).sum()
    }
}

#[derive(Debug, Clone, Default)]
pub struct MeterSnapshot {
    /// (peak, rms, hold) per channel
    pub sources: Vec<(f32, f32, f32)>,
    pub destinations: Vec<(f32, f32, f32)>,
}

#[derive(Debug, Clone, Copy)]
pub struct CompiledRoute {
    pub source: usize,
    pub destination: usize,
    pub gain: f32,
}

#[derive(Debug, Clone)]
pub struct MasterInputSpec {
    pub stream_idx: usize,
    pub channels: usize,
    pub channel_map: Vec<Option<usize>>,
}

#[derive(Debug, Clone)]
pub struct MasterOutputSpec {
    pub stream_idx: usize,
    pub channels: usize,
    pub channel_map: Vec<Option<usize>>,
}

pub struct AsyncInputSpec {
    pub stream_idx: usize,
    pub channels: usize,
    pub channel_map: Vec<Option<usize>>,
    pub consumer: RingConsumer,
    pub probe: RingProbe,
    pub resampled: bool,
}

pub struct AsyncOutputSpec {
    pub stream_idx: usize,
    pub channels: usize,
    pub channel_map: Vec<Option<usize>>,
    pub producer: RingProducer,
    pub probe: RingProbe,
    pub resampled: bool,
}

/// Complete description of an engine session handed to [`RtEngine::new`].
pub struct RtPlan {
    pub routes: Vec<CompiledRoute>,
    pub master_inputs: Vec<MasterInputSpec>,
    pub master_outputs: Vec<MasterOutputSpec>,
    pub async_inputs: Vec<AsyncInputSpec>,
    pub async_outputs: Vec<AsyncOutputSpec>,
    pub max_drift_ppm: u32,
    pub target_fill_percent: u32,
    pub resampler_quality: ResamplerQuality,
}

struct MasterInputRt {
    spec: MasterInputSpec,
    buffer: Vec<f32>,
    loaded: bool,
    loaded_frames: usize,
}

struct MasterOutputRt {
    spec: MasterOutputSpec,
    buffer: Vec<f32>,
    last_frames: usize,
}

struct AsyncInputRt {
    spec: AsyncInputSpec,
    resampler: Option<InputResampler>,
    drift: Option<DriftController>,
    /// Interleaved device-channel scratch for one block.
    device_buf: Vec<f32>,
}

struct AsyncOutputRt {
    spec: AsyncOutputSpec,
    resampler: Option<OutputResampler>,
    drift: Option<DriftController>,
    planar_src: Vec<Vec<f32>>,
    direct_buf: Vec<f32>,
}

/// The real-time processing core. See module docs for the RT contract.
pub struct RtEngine {
    shared: Arc<RtShared>,
    routes: Vec<CompiledRoute>,
    master_inputs: Vec<MasterInputRt>,
    master_outputs: Vec<MasterOutputRt>,
    async_inputs: Vec<AsyncInputRt>,
    async_outputs: Vec<AsyncOutputRt>,
    /// Interleaved graph scratch: `[frame * channels + channel]`.
    graph_in: Vec<f32>,
    graph_out: Vec<f32>,
    hold_src: Vec<f32>,
    hold_dst: Vec<f32>,
    started: bool,
    last_dsp_report: u64,
}

impl RtEngine {
    /// Allocate every buffer up front. Returns an error string on invalid
    /// plans or resampler construction failure (control thread, not RT).
    pub fn new(plan: RtPlan, shared: Arc<RtShared>) -> Result<Self, String> {
        let max_block = shared.topology.max_block_frames;
        let nsrc = shared.topology.sources.len();
        let ndst = shared.topology.destinations.len();
        let block_secs = shared.topology.buffer_frames as f64 / shared.topology.sample_rate as f64;
        let max_rel = 1.0 + (plan.max_drift_ppm as f64 * 1e-6 * 6.0).max(0.006) + 0.0005;

        let master_inputs = plan
            .master_inputs
            .into_iter()
            .map(|spec| MasterInputRt {
                buffer: vec![0.0; max_block * spec.channels],
                spec,
                loaded: false,
                loaded_frames: 0,
            })
            .collect();

        let master_outputs = plan
            .master_outputs
            .into_iter()
            .map(|spec| MasterOutputRt {
                buffer: vec![0.0; max_block * spec.channels],
                spec,
                last_frames: 0,
            })
            .collect();

        let mut async_inputs = Vec::with_capacity(plan.async_inputs.len());
        for spec in plan.async_inputs {
            let channels = spec.channels;
            let resampler = if spec.resampled {
                Some(InputResampler::new(
                    plan.resampler_quality,
                    channels,
                    shared.topology.buffer_frames as usize,
                    max_rel,
                )?)
            } else {
                None
            };
            let drift = if spec.resampled {
                let target = spec.probe.capacity_frames() as f64 * plan.target_fill_percent as f64 / 100.0;
                Some(DriftController::new(target, plan.max_drift_ppm, block_secs))
            } else {
                None
            };
            async_inputs.push(AsyncInputRt {
                device_buf: vec![0.0; channels * max_block],
                spec,
                resampler,
                drift,
            });
        }

        let mut async_outputs = Vec::with_capacity(plan.async_outputs.len());
        for spec in plan.async_outputs {
            let channels = spec.channels;
            let resampler = if spec.resampled {
                Some(OutputResampler::new(
                    plan.resampler_quality,
                    channels,
                    shared.topology.buffer_frames as usize,
                    max_rel,
                )?)
            } else {
                None
            };
            let drift = if spec.resampled {
                let desired = spec.probe.capacity_frames() as f64 * plan.target_fill_percent as f64 / 100.0;
                // Output fill is sampled before pushing the new block, i.e.
                // just after the device worker consumed its period. In steady
                // state this sawtooth is centred half a block below the
                // desired fill, so shift the control target accordingly.
                let target = (desired - shared.topology.buffer_frames as f64 * 0.5).max(1.0);
                Some(DriftController::new(target, plan.max_drift_ppm, block_secs))
            } else {
                None
            };
            async_outputs.push(AsyncOutputRt {
                planar_src: vec![vec![0.0; shared.topology.buffer_frames as usize]; channels],
                direct_buf: vec![0.0; channels * max_block],
                spec,
                resampler,
                drift,
            });
        }

        // Validate route indices once so the RT loop needs no bounds checks
        // beyond slice indexing (which remains panic-free in practice).
        let routes: Vec<CompiledRoute> = plan
            .routes
            .into_iter()
            .filter(|r| r.source < nsrc && r.destination < ndst && r.gain.is_finite())
            .collect();

        Ok(Self {
            shared,
            routes,
            master_inputs,
            master_outputs,
            async_inputs,
            async_outputs,
            graph_in: vec![0.0; nsrc * max_block],
            graph_out: vec![0.0; ndst * max_block],
            hold_src: vec![0.0; nsrc],
            hold_dst: vec![0.0; ndst],
            started: false,
            last_dsp_report: 0,
        })
    }

    pub fn shared(&self) -> &Arc<RtShared> {
        &self.shared
    }

    pub fn master_input_count(&self) -> usize {
        self.master_inputs.len()
    }

    pub fn master_output_count(&self) -> usize {
        self.master_outputs.len()
    }

    pub fn master_input_channels(&self, idx: usize) -> usize {
        self.master_inputs.get(idx).map(|m| m.spec.channels).unwrap_or(0)
    }

    pub fn master_output_channels(&self, idx: usize) -> usize {
        self.master_outputs.get(idx).map(|m| m.spec.channels).unwrap_or(0)
    }

    /// Load captured interleaved frames into a master input endpoint.
    /// Must be called by the master worker before `process_block`.
    pub fn capture_master_input(&mut self, idx: usize, data: &[f32], frames: usize) {
        let Some(mi) = self.master_inputs.get_mut(idx) else {
            return;
        };
        let ch = mi.spec.channels;
        let n = frames.min(self.shared.topology.max_block_frames).min(data.len() / ch.max(1));
        let samples = n * ch;
        mi.buffer[..samples].copy_from_slice(&data[..samples]);
        mi.loaded = true;
        mi.loaded_frames = n;
    }

    /// Fill a master input endpoint with silence for this block.
    pub fn silence_master_input(&mut self, idx: usize) {
        if let Some(mi) = self.master_inputs.get_mut(idx) {
            mi.loaded = false;
            mi.loaded_frames = 0;
        }
    }

    /// Output produced by the last `process_block` for a master output endpoint.
    pub fn master_output(&self, idx: usize) -> &[f32] {
        match self.master_outputs.get(idx) {
            Some(mo) => {
                let samples = mo.last_frames * mo.spec.channels;
                &mo.buffer[..samples]
            }
            None => &[],
        }
    }

    #[inline]
    fn scatter(
        dst: &mut [f32],
        dst_channels: usize,
        src: &[f32],
        src_channels: usize,
        frames: usize,
        map: &[Option<usize>],
    ) {
        let n = map.len().min(src_channels);
        for c in 0..n {
            if let Some(d) = map[c] {
                if d < dst_channels {
                    for f in 0..frames {
                        dst[f * dst_channels + d] += src[f * src_channels + c];
                    }
                }
            }
        }
    }

    /// Process one block. `frames` must not exceed `max_block_frames`.
    /// `frames` must equal the configured buffer size whenever an adaptive
    /// resampler is active (guaranteed by the ALSA direct aggregation path).
    pub fn process_block(&mut self, frames: usize) {
        let max_block = self.shared.topology.max_block_frames;
        if frames == 0 || frames > max_block {
            return;
        }
        let t0 = Instant::now();
        if !self.shared.started.load(Ordering::Acquire) && !self.started {
            // Master callback arrived before the controller finished prefill.
            // Output silence and do not consume async inputs yet.
            for mo in &mut self.master_outputs {
                mo.last_frames = frames.min(max_block);
                let samples = mo.last_frames * mo.spec.channels;
                mo.buffer[..samples].fill(0.0);
            }
            return;
        }
        self.started = true;

        let nsrc = self.shared.topology.sources.len();
        let ndst = self.shared.topology.destinations.len();
        let sample_rate = self.shared.topology.sample_rate as f64;
        let block_secs = frames as f64 / sample_rate;

        // 1. Clear graph input.
        self.graph_in[..nsrc * frames].fill(0.0);

        // 2. Gather master inputs (direct hardware capture, no ring).
        for mi in &mut self.master_inputs {
            let ch = mi.spec.channels;
            if mi.loaded && mi.loaded_frames > 0 {
                let n = mi.loaded_frames.min(frames);
                Self::scatter(
                    &mut self.graph_in,
                    nsrc,
                    &mi.buffer,
                    ch,
                    n,
                    &mi.spec.channel_map,
                );
            }
            mi.loaded = false;
            mi.loaded_frames = 0;
        }

        // 3. Pull asynchronous inputs through ring buffers.
        for ai in &mut self.async_inputs {
            let idx = ai.spec.stream_idx;
            let ch = ai.spec.channels;
            let probe = ai.spec.probe.clone();
            let capacity = probe.capacity_frames().max(1);
            let mut underrun = false;

            if let Some(resampler) = ai.resampler.as_mut() {
                // Adaptive resampling path (chunk size == buffer_frames).
                // Use the ratio computed from the previous block's post-pop
                // fill, then update the controller with the new fill. Sampling
                // after the pop removes the producer-period sawtooth bias.
                let ratio = ai.drift.as_ref().map(|d| d.ratio()).unwrap_or(1.0);
                let out = &mut ai.device_buf[..ch * frames];
                if resampler.chunk_size() == frames {
                    let missing = resampler.process(ratio, &ai.spec.consumer, out);
                    underrun = missing > 0;
                } else {
                    // Invariant broken: never panic in RT; output silence and
                    // flag as underrun so the condition is visible.
                    out.fill(0.0);
                    underrun = true;
                }
                let fill_post = probe.fill_frames();
                if let Some(drift) = ai.drift.as_mut() {
                    drift.update(fill_post, block_secs);
                    let counters = &self.shared.counters[idx];
                    let drift_ppm = (1.0 - drift.ratio()) * 1e6; // input: positive = device faster
                    counters
                        .drift_ppm_bits
                        .store((drift_ppm as f32).to_bits(), Ordering::Relaxed);
                    counters.locked.store(drift.locked(), Ordering::Relaxed);
                    counters.unstable.store(drift.unstable(), Ordering::Relaxed);
                }
            } else {
                // Direct (graph-clocked / shared-clock) ring path.
                let out = &mut ai.device_buf[..ch * frames];
                out.fill(0.0);
                let popped = ai.spec.consumer.pop(out, frames);
                underrun = popped < frames;
                let counters = &self.shared.counters[idx];
                counters.drift_ppm_bits.store(0.0f32.to_bits(), Ordering::Relaxed);
                counters.locked.store(true, Ordering::Relaxed);
                counters.unstable.store(false, Ordering::Relaxed);
            }

            Self::scatter(
                &mut self.graph_in,
                nsrc,
                &ai.device_buf,
                ch,
                frames,
                &ai.spec.channel_map,
            );

            let fill_after = probe.fill_frames();
            let counters = &self.shared.counters[idx];
            counters.ring_fill.store(fill_after as u32, Ordering::Relaxed);
            counters.ring_capacity.store(capacity as u32, Ordering::Relaxed);
            if underrun {
                let c = &self.shared.counters[idx];
                // Transient misses while a drift controller is still acquiring
                // lock are startup artefacts; once locked (or flagged unstable)
                // every miss is reported.
                if !ai.spec.resampled || c.locked.load(Ordering::Relaxed) || c.unstable.load(Ordering::Relaxed) {
                    self.shared.report_underrun(idx);
                }
            }
        }

        // 4. Source meters.
        let decay = (-block_secs / 1.5).exp() as f32;
        for c in 0..nsrc {
            let mut peak = 0.0f32;
            let mut sum_sq = 0.0f64;
            for f in 0..frames {
                let v = self.graph_in[f * nsrc + c];
                let a = v.abs();
                if a > peak {
                    peak = a;
                }
                sum_sq += (v as f64) * (v as f64);
            }
            let rms = (sum_sq / frames as f64).sqrt() as f32;
            let hold = peak.max(self.hold_src[c] * decay);
            self.hold_src[c] = hold;
            self.shared.source_peak[c].fetch_max(peak.to_bits(), Ordering::Relaxed);
            self.shared.source_rms[c].store(rms.to_bits(), Ordering::Relaxed);
            self.shared.source_hold[c].store(hold.to_bits(), Ordering::Relaxed);
        }

        // 5. Mix graph: destination = sum(source * gain), then safety clamp.
        self.graph_out[..ndst * frames].fill(0.0);
        for r in &self.routes {
            let s = r.source;
            let d = r.destination;
            let g = r.gain;
            for f in 0..frames {
                self.graph_out[f * ndst + d] += self.graph_in[f * nsrc + s] * g;
            }
        }
        for c in 0..ndst {
            let mut peak = 0.0f32;
            let mut sum_sq = 0.0f64;
            for f in 0..frames {
                let i = f * ndst + c;
                let v = self.graph_out[i].clamp(-1.0, 1.0);
                self.graph_out[i] = v;
                let a = v.abs();
                if a > peak {
                    peak = a;
                }
                sum_sq += (v as f64) * (v as f64);
            }
            let rms = (sum_sq / frames as f64).sqrt() as f32;
            let hold = peak.max(self.hold_dst[c] * decay);
            self.hold_dst[c] = hold;
            self.shared.dest_peak[c].fetch_max(peak.to_bits(), Ordering::Relaxed);
            self.shared.dest_rms[c].store(rms.to_bits(), Ordering::Relaxed);
            self.shared.dest_hold[c].store(hold.to_bits(), Ordering::Relaxed);
        }

        // 6. Scatter master outputs (direct hardware playback).
        for mo in &mut self.master_outputs {
            let ch = mo.spec.channels;
            let n = frames.min(max_block);
            mo.last_frames = n;
            mo.buffer[..n * ch].fill(0.0);
            for c in 0..mo.spec.channel_map.len().min(ch) {
                if let Some(s) = mo.spec.channel_map[c] {
                    if s < ndst {
                        for f in 0..n {
                            mo.buffer[f * ch + c] = self.graph_out[f * ndst + s];
                        }
                    }
                }
            }
        }

        // 7. Feed asynchronous outputs.
        for ao in &mut self.async_outputs {
            let idx = ao.spec.stream_idx;
            let ch = ao.spec.channels;
            let produc = &ao.spec.producer;
            let probe = &ao.spec.probe;
            let fill_before = probe.fill_frames();
            let capacity = probe.capacity_frames().max(1);

            if let (Some(resampler), Some(drift)) = (ao.resampler.as_mut(), ao.drift.as_mut()) {
                let ratio = drift.update(fill_before, block_secs);
                for c in 0..ch {
                    let src_idx = ao.spec.channel_map.get(c).copied().flatten();
                    let dst = &mut ao.planar_src[c];
                    match src_idx {
                        Some(s) if s < ndst => {
                            for f in 0..frames.min(dst.len()) {
                                dst[f] = self.graph_out[f * ndst + s];
                            }
                        }
                        _ => dst.fill(0.0),
                    }
                }
                let produced = resampler.process(ratio, &ao.planar_src);
                let out_frames = produced.len() / ch.max(1);
                let pushed = produc.push(produced, out_frames);
                let counters = &self.shared.counters[idx];
                // output: positive physical drift = device faster = ratio > 1.
                let drift_ppm = (ratio - 1.0) * 1e6;
                counters
                    .drift_ppm_bits
                    .store((drift_ppm as f32).to_bits(), Ordering::Relaxed);
                counters.locked.store(drift.locked(), Ordering::Relaxed);
                counters.unstable.store(drift.unstable(), Ordering::Relaxed);
                if pushed < out_frames
                    && counters.primed.load(Ordering::Relaxed)
                    && (counters.locked.load(Ordering::Relaxed) || counters.unstable.load(Ordering::Relaxed))
                {
                    self.shared.report_overrun(idx);
                }
            } else {
                ao.direct_buf[..ch * frames].fill(0.0);
                for c in 0..ch {
                    let src_idx = ao.spec.channel_map.get(c).copied().flatten();
                    if let Some(s) = src_idx {
                        if s < ndst {
                            for f in 0..frames {
                                ao.direct_buf[f * ch + c] = self.graph_out[f * ndst + s];
                            }
                        }
                    }
                }
                let pushed = produc.push(&ao.direct_buf[..ch * frames], frames);
                let counters = &self.shared.counters[idx];
                if pushed < frames && counters.primed.load(Ordering::Relaxed) {
                    self.shared.report_overrun(idx);
                }
                counters.drift_ppm_bits.store(0.0f32.to_bits(), Ordering::Relaxed);
                counters.locked.store(true, Ordering::Relaxed);
                counters.unstable.store(false, Ordering::Relaxed);
            }

            let fill_after = probe.fill_frames();
            let counters = &self.shared.counters[idx];
            counters.ring_fill.store(fill_after as u32, Ordering::Relaxed);
            counters.ring_capacity.store(capacity as u32, Ordering::Relaxed);
        }

        // 8. DSP load (time spent inside the routing/resampling path relative
        // to the block duration), exponentially smoothed.
        let elapsed = t0.elapsed().as_secs_f64();
        let load = (elapsed / block_secs * 100.0).clamp(0.0, 999.0) as f32;
        let prev = f32::from_bits(self.shared.dsp_load_bits.load(Ordering::Relaxed));
        let smoothed = if prev <= 0.0 || !prev.is_finite() { load } else { prev * 0.85 + load * 0.15 };
        self.shared.dsp_load_bits.store(smoothed.to_bits(), Ordering::Relaxed);
        self.shared.block_count.fetch_add(1, Ordering::Relaxed);
        self.last_dsp_report = self.last_dsp_report.wrapping_add(1);
    }
}

/// Create the ring buffer sized for an asynchronous stream and return its
/// endpoints plus a probe for prefill checks. Capacity is 4 periods with a
/// minimum of 512 frames, so the target fill (50% by default) costs at least
/// 256 frames of buffering. Frame count is power-of-two rounded.
pub fn make_async_ring(buffer_frames: u32, channels: u32) -> (RingProducer, RingConsumer, RingProbe) {
    make_async_ring_with(buffer_frames, channels, 4, 512)
}

/// Create an asynchronous ring with an explicit period multiple and minimum
/// capacity in frames. PipeWire graphs use a deeper ring to absorb scheduling
/// jitter between independent capture and playback callbacks; ALSA uses a
/// tighter four-period ring.
pub fn make_async_ring_with(
    buffer_frames: u32,
    channels: u32,
    periods: usize,
    min_frames: usize,
) -> (RingProducer, RingConsumer, RingProbe) {
    let wanted = (buffer_frames as usize).saturating_mul(periods.max(2)).max(min_frames);
    ring(wanted, channels.max(1) as usize)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::ResamplerQuality;
    use crate::routing::{ChannelInfo, ChannelKind, ChannelSide};

    fn chan(id: &str, side: ChannelSide) -> ChannelInfo {
        ChannelInfo {
            id: id.into(),
            name: id.into(),
            default_name: id.into(),
            side,
            kind: ChannelKind::PhysicalInput,
            device_id: Some("dev".into()),
            device_name: "Test".into(),
            channel_index: 0,
            channel_count: 2,
            paired_with: None,
        }
    }

    fn topology(streams: Vec<RtStreamMeta>) -> RtTopology {
        RtTopology {
            backend: crate::device::BackendKind::Alsa,
            sample_rate: 48_000,
            buffer_frames: 64,
            periods: 2,
            max_block_frames: 1024,
            sources: vec![chan("s0", ChannelSide::Source), chan("s1", ChannelSide::Source)],
            destinations: vec![
                ChannelInfo { kind: ChannelKind::PhysicalOutput, ..chan("d0", ChannelSide::Destination) },
                ChannelInfo { kind: ChannelKind::PhysicalOutput, ..chan("d1", ChannelSide::Destination) },
            ],
            streams,
            active_routes: 2,
            notes: vec![],
        }
    }

    fn meta(idx: usize, role: StreamRole, is_master: bool, map: Vec<Option<usize>>) -> RtStreamMeta {
        RtStreamMeta {
            idx,
            role,
            device_id: "dev".into(),
            device_name: "Test".into(),
            clock_domain: "test:clock".into(),
            channels: map.len() as u32,
            is_master,
            async_clock: !is_master,
            resampled: false,
            node_name: None,
            channel_map: map,
        }
    }

    #[test]
    fn direct_duplex_mixes_routes_without_allocating_semantics() {
        let streams = vec![
            meta(0, StreamRole::Input, true, vec![Some(0), Some(1)]),
            meta(1, StreamRole::Output, true, vec![Some(0), Some(1)]),
        ];
        let shared = RtShared::new(topology(streams));
        let plan = RtPlan {
            routes: vec![
                CompiledRoute { source: 0, destination: 0, gain: 0.5 },
                CompiledRoute { source: 1, destination: 1, gain: 0.25 },
                // one-to-many: source 0 also feeds destination 1 at 0.1
                CompiledRoute { source: 0, destination: 1, gain: 0.1 },
            ],
            master_inputs: vec![MasterInputSpec { stream_idx: 0, channels: 2, channel_map: vec![Some(0), Some(1)] }],
            master_outputs: vec![MasterOutputSpec { stream_idx: 1, channels: 2, channel_map: vec![Some(0), Some(1)] }],
            async_inputs: vec![],
            async_outputs: vec![],
            max_drift_ppm: 1000,
            target_fill_percent: 50,
            resampler_quality: ResamplerQuality::Fast,
        };
        let mut rt = RtEngine::new(plan, shared.clone()).unwrap();
        let frames = 64usize;
        let mut input = vec![0.0f32; frames * 2];
        for f in 0..frames {
            input[f * 2] = 0.8;
            input[f * 2 + 1] = -0.4;
        }
        // Before `started` the engine outputs silence.
        rt.process_block(frames);
        assert!(rt.master_output(0).iter().all(|s| *s == 0.0));

        shared.started.store(true, Ordering::Release);
        rt.capture_master_input(0, &input, frames);
        rt.process_block(frames);
        let out = rt.master_output(0);
        assert_eq!(out.len(), frames * 2);
        for f in 0..frames {
            assert!((out[f * 2] - 0.4).abs() < 1e-5, "left {}", out[f * 2]);
            // -0.4*0.25 + 0.8*0.1 = -0.02
            assert!((out[f * 2 + 1] - (-0.02)).abs() < 1e-5, "right {}", out[f * 2 + 1]);
        }
        let meters = shared.read_meters();
        assert!((meters.sources[0].0 - 0.8).abs() < 1e-3);
        assert!((meters.destinations[0].0 - 0.4).abs() < 1e-3);
        assert!(shared.dsp_load_percent() >= 0.0);

        // Second block without new capture must be silent, not repeat old data.
        rt.process_block(frames);
        assert!(rt.master_output(0).iter().all(|s| *s == 0.0));
    }

    #[test]
    fn async_input_underflow_is_counted_and_silence_used() {
        let (prod, cons, probe) = make_async_ring(64, 2);
        let streams = vec![
            meta(0, StreamRole::Input, false, vec![Some(0), Some(1)]),
            meta(1, StreamRole::Output, true, vec![Some(0), Some(1)]),
        ];
        let shared = RtShared::new(topology(streams));
        shared.started.store(true, Ordering::Release);
        let plan = RtPlan {
            routes: vec![CompiledRoute { source: 0, destination: 0, gain: 1.0 }],
            master_inputs: vec![],
            master_outputs: vec![MasterOutputSpec { stream_idx: 1, channels: 2, channel_map: vec![Some(0), Some(1)] }],
            async_inputs: vec![AsyncInputSpec {
                stream_idx: 0,
                channels: 2,
                channel_map: vec![Some(0), Some(1)],
                consumer: cons,
                probe,
                resampled: false,
            }],
            async_outputs: vec![],
            max_drift_ppm: 1000,
            target_fill_percent: 50,
            resampler_quality: ResamplerQuality::Fast,
        };
        let mut rt = RtEngine::new(plan, shared.clone()).unwrap();
        // No data pushed yet -> underflow, silence, counted.
        rt.process_block(64);
        assert_eq!(shared.total_underruns(), 1);
        assert!(rt.master_output(0).iter().all(|s| *s == 0.0));
        let evs = shared.drain_events();
        assert_eq!(evs.len(), 1);
        let _ = prod;
    }

    #[test]
    fn async_resampled_input_drives_destination() {
        let (prod, cons, probe) = make_async_ring(64, 1);
        let streams = vec![
            RtStreamMeta {
                role: StreamRole::Input,
                channels: 1,
                node_name: None,
                ..meta(0, StreamRole::Input, false, vec![Some(0)])
            },
            RtStreamMeta {
                role: StreamRole::Output,
                channels: 1,
                node_name: None,
                ..meta(1, StreamRole::Output, true, vec![Some(0)])
            },
        ];
        let shared = RtShared::new(RtTopology {
            sources: vec![chan("s0", ChannelSide::Source)],
            destinations: vec![ChannelInfo { kind: ChannelKind::PhysicalOutput, ..chan("d0", ChannelSide::Destination) }],
            ..topology(streams)
        });
        shared.started.store(true, Ordering::Release);
        let plan = RtPlan {
            routes: vec![CompiledRoute { source: 0, destination: 0, gain: 1.0 }],
            master_inputs: vec![],
            master_outputs: vec![MasterOutputSpec { stream_idx: 1, channels: 1, channel_map: vec![Some(0)] }],
            async_inputs: vec![AsyncInputSpec {
                stream_idx: 0,
                channels: 1,
                channel_map: vec![Some(0)],
                consumer: cons,
                probe: probe.clone(),
                resampled: true,
            }],
            async_outputs: vec![],
            max_drift_ppm: 1000,
            target_fill_percent: 50,
            resampler_quality: ResamplerQuality::Fast,
        };
        let mut rt = RtEngine::new(plan, shared.clone()).unwrap();
        // Prefill the ring to its 50% target with a constant 0.25 signal, then
        // emulate the capture worker delivering one period per block.
        let cap = probe.capacity_frames();
        let prefill = vec![0.25f32; cap / 2];
        prod.push(&prefill, cap / 2);
        let block_data = vec![0.25f32; 64];
        let mut peak_out = 0.0f32;
        for _ in 0..1200 {
            prod.push(&block_data, 64);
            rt.process_block(64);
            for &s in rt.master_output(0) {
                peak_out = peak_out.max(s.abs());
            }
        }
        assert!(peak_out > 0.15 && peak_out <= 0.3, "unexpected resampled level {peak_out}");
        assert_eq!(shared.total_underruns(), 0);
        let c = &shared.counters[0];
        assert!(c.locked.load(Ordering::Relaxed) || c.unstable.load(Ordering::Relaxed));
    }
}
