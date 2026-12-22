//! `pw_stream` worker threads for the PipeWire backend.
//!
//! Each worker owns a PipeWire main loop, context and stream. The process
//! callback is registered with `PW_STREAM_FLAG_RT_PROCESS`, so PipeWire calls
//! it directly from its real-time data loop. Depending on the mode the
//! callback either runs the routing engine (clock master) or shuttles audio
//! between the graph and a lock-free ring buffer (asynchronous stream).

use crate::pipewire::sys::{self, *};
use crate::rt::processor::{RtEngine, RtShared, StreamRole, FAILURE_STREAM};
use crate::rt::ring::{RingConsumer, RingProducer};
use std::ffi::{c_char, c_int, c_void, CString};
use std::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering};
use std::sync::mpsc::{self, Receiver, Sender};
use std::sync::Arc;
use std::thread::JoinHandle;

pub enum PwMode {
    /// Capture stream drives the routing engine (no physical output selected).
    MasterInput(RtEngine),
    /// Playback stream drives the routing engine (normal master clock).
    MasterOutput(RtEngine),
    AsyncInput { producer: RingProducer, stream_idx: usize },
    AsyncOutput { consumer: RingConsumer, stream_idx: usize, prefill_frames: usize },
    Idle,
}

pub struct PwStreamSpec {
    /// Target PipeWire node name (sink for playback, source/sink-monitor for capture).
    pub node_name: String,
    /// Unique short tag used for the PipeWire stream node name.
    pub stream_tag: String,
    /// True for capture (PW_DIRECTION_INPUT), false for playback.
    pub is_capture: bool,
    /// Capture the monitor of a sink (used for virtual input nodes).
    pub capture_sink: bool,
    pub sample_rate: u32,
    pub channels: u32,
    pub buffer_frames: u32,
    pub stream_idx: usize,
    pub mode: PwMode,
    pub shared: Arc<RtShared>,
}

/// Controller-side handle to a running PipeWire worker.
#[derive(Clone)]
pub struct PwControl {
    pub stop: Arc<AtomicBool>,
    /// Address of the worker's `pw_main_loop`, 0 until created / after destroy.
    pub main_loop: Arc<AtomicUsize>,
}

impl PwControl {
    /// Ask the worker to stop. Safe to call from any control thread.
    pub fn request_stop(&self) {
        self.stop.store(true, Ordering::Release);
        let ptr = self.main_loop.load(Ordering::Acquire);
        if ptr != 0 {
            if let Ok(api) = sys::api() {
                // SAFETY: the worker clears `main_loop` before destroying it,
                // and request_stop is only called on a live worker.
                unsafe { (api.pw_main_loop_quit)(ptr as *mut PwMainLoop) };
            }
        }
    }
}

struct PwWorkerCtx {
    api: &'static PwApi,
    events: PwStreamEvents,
    hook: SpaHook,
    startup_tx: Option<Sender<Result<(), String>>>,
    ready_sent: bool,
    mode: PwMode,
    stream_idx: usize,
    shared: Arc<RtShared>,
    stop: Arc<AtomicBool>,
    main_loop: *mut PwMainLoop,
    current_stream: *mut PwStream,
    channels: usize,
    sample_rate: u32,
    is_capture: bool,
    role: StreamRole,
    // --- accessed only from the process callback ---
    observed_sched: bool,
    latency_counter: u32,
    ready_outputs: AtomicU64,
}

impl PwWorkerCtx {
    #[allow(clippy::too_many_arguments)]
    fn new(
        api: &'static PwApi,
        tx: Sender<Result<(), String>>,
        spec: PwStreamSpec,
        stop: Arc<AtomicBool>,
        main_loop: *mut PwMainLoop,
        role: StreamRole,
    ) -> Box<Self> {
        let events = PwStreamEvents::new(on_state_changed, on_process);
        Box::new(Self {
            api,
            events,
            hook: SpaHook::zeroed(),
            startup_tx: Some(tx),
            ready_sent: false,
            mode: spec.mode,
            stream_idx: spec.stream_idx,
            shared: spec.shared,
            stop,
            main_loop,
            current_stream: std::ptr::null_mut(),
            channels: spec.channels as usize,
            sample_rate: spec.sample_rate,
            is_capture: spec.is_capture,
            role,
            observed_sched: false,
            latency_counter: 0,
            ready_outputs: AtomicU64::new(0),
        })
    }
}

unsafe extern "C" fn on_state_changed(
    data: *mut c_void,
    _old: c_int,
    state: c_int,
    error: *const c_char,
) {
    let ctx = data as *mut PwWorkerCtx;
    if ctx.is_null() {
        return;
    }
    match state {
        PW_STREAM_STATE_STREAMING => {
            if !(*ctx).ready_sent {
                (*ctx).ready_sent = true;
                if let Some(tx) = (*ctx).startup_tx.take() {
                    let _ = tx.send(Ok(()));
                }
            }
        }
        PW_STREAM_STATE_ERROR => {
            let msg = cstr_opt(error).unwrap_or_else(|| "unknown PipeWire stream error".to_string());
            if !(*ctx).ready_sent {
                (*ctx).ready_sent = true;
                if let Some(tx) = (*ctx).startup_tx.take() {
                    let _ = tx.send(Err(msg));
                }
            } else if !(*ctx).stop.load(Ordering::Relaxed) {
                let shared = &(*ctx).shared;
                shared.report_fatal(FAILURE_STREAM, (*ctx).stream_idx);
            }
            let api = (*ctx).api;
            let main_loop = (*ctx).main_loop;
            // Safe here: the main loop is alive until thread_main destroys it
            // after pw_main_loop_run returns.
            (api.pw_main_loop_quit)(main_loop);
        }
        _ => {}
    }
}

#[inline]
unsafe fn update_latency(ctx: *mut PwWorkerCtx, stream: *mut PwStream) {
    (*ctx).latency_counter = (*ctx).latency_counter.wrapping_add(1);
    if (*ctx).latency_counter % 16 != 1 {
        return;
    }
    let api = (*ctx).api;
    let mut time = PwTime::default();
    let rc = (api.pw_stream_get_time_n)(stream, &mut time, std::mem::size_of::<PwTime>());
    if rc < 0 || time.rate.den == 0 {
        return;
    }
    let ticks_per_frame = time.rate.num as f64 / time.rate.den as f64;
    let mut ticks = time.delay.max(0) as i64;
    if (*ctx).role == StreamRole::Input {
        ticks += time.buffered as i64;
    } else {
        ticks += time.queued as i64 + time.buffered as i64;
    }
    let ms = ticks.max(0) as f64 * ticks_per_frame * 1000.0;
    (*ctx).shared.set_reported_latency((*ctx).role, Some(ms));
}

unsafe extern "C" fn on_process(data: *mut c_void) {
    let ctx = data as *mut PwWorkerCtx;
    if ctx.is_null() {
        return;
    }
    if !(*ctx).observed_sched {
        (*ctx).observed_sched = true;
        (*ctx).shared.observe_callback_scheduling();
    }
    let api = (*ctx).api;
    let stream = (*ctx).current_stream;
    let channels = (*ctx).channels;
    let is_capture = (*ctx).is_capture;
    let max_block = (&(*ctx).shared).topology.max_block_frames;

    let b = (api.pw_stream_dequeue_buffer)(stream);
    if b.is_null() {
        return;
    }
    let buf = (*b).buffer;
    if buf.is_null() || (*buf).n_datas == 0 || (*buf).datas.is_null() {
        let _ = (api.pw_stream_queue_buffer)(stream, b);
        return;
    }
    let d = &mut *(*buf).datas;
    if d.data.is_null() || d.chunk.is_null() {
        let _ = (api.pw_stream_queue_buffer)(stream, b);
        return;
    }
    let chunk = &mut *d.chunk;
    let stride = channels * std::mem::size_of::<f32>();
    if stride == 0 || d.maxsize < stride as u32 {
        chunk.offset = 0;
        chunk.length = 0;
        chunk.stride = stride as i32;
        let _ = (api.pw_stream_queue_buffer)(stream, b);
        return;
    }

    // Raw field projections below are deliberately disjoint: `shared`,
    // `mode` and `ready_outputs` are never aliased by the same access.
    let shared: &RtShared = &(*ctx).shared;
    let mode = &mut (*ctx).mode;

    if is_capture {
        let data_ptr = d.data as *mut u8;
        let chunk_stride = if chunk.stride > 0 { chunk.stride as usize } else { stride };
        let offset = chunk.offset as usize;
        let size = chunk.length as usize;
        if chunk_stride != stride || size == 0 || offset.saturating_add(size) > d.maxsize as usize {
            let _ = (api.pw_stream_queue_buffer)(stream, b);
            return;
        }
        let frames = (size / stride).min(max_block.max(1));
        if frames == 0 {
            let _ = (api.pw_stream_queue_buffer)(stream, b);
            return;
        }
        let samples = frames * channels;
        let src = std::slice::from_raw_parts(data_ptr.add(offset) as *const f32, samples);

        match mode {
            PwMode::MasterInput(rt) => {
                rt.capture_master_input(0, src, frames);
                rt.process_block(frames);
            }
            PwMode::AsyncInput { producer, stream_idx } => {
                let idx = *stream_idx;
                let pushed = producer.push(src, frames);
                let counters = &shared.counters[idx];
                counters.ring_capacity.store(producer.capacity_frames() as u32, Ordering::Relaxed);
                counters.ring_fill.store(producer.fill_frames() as u32, Ordering::Relaxed);
                counters.locked.store(true, Ordering::Relaxed);
                if pushed < frames && shared.started.load(Ordering::Acquire) {
                    // Misses while the controller is still acquiring drift
                    // lock are startup transients, not session dropouts.
                    let c = &shared.counters[idx];
                    if c.locked.load(Ordering::Relaxed) || c.unstable.load(Ordering::Relaxed) {
                        shared.report_overrun(idx);
                    }
                }
            }
            _ => {}
        }
        let _ = (api.pw_stream_queue_buffer)(stream, b);
        update_latency(ctx, stream);
        return;
    }

    // Playback stream: honour `requested` frames when PipeWire provides it,
    // otherwise process exactly the configured graph period. Never use the
    // whole buffer capacity (`maxsize`), which is much larger than the quantum.
    let max_frames = d.maxsize as usize / stride;
    let graph_frames = (&(*ctx).shared).topology.buffer_frames as usize;
    let requested = (*b).requested as usize;
    let mut frames = if requested > 0 { requested } else { graph_frames };
    frames = frames.min(max_frames).min(max_block);
    if frames == 0 {
        chunk.offset = 0;
        chunk.length = 0;
        chunk.stride = stride as i32;
        let _ = (api.pw_stream_queue_buffer)(stream, b);
        return;
    }
    let dst = std::slice::from_raw_parts_mut(d.data as *mut f32, frames * channels);

    match mode {
        PwMode::MasterOutput(rt) => {
            rt.process_block(frames);
            let out = rt.master_output(0);
            let n = out.len().min(dst.len());
            dst[..n].copy_from_slice(&out[..n]);
            if n < dst.len() {
                dst[n..].fill(0.0);
            }
        }
        PwMode::AsyncOutput { consumer, stream_idx, prefill_frames } => {
            let idx = *stream_idx;
            let bit = 1u64 << (idx & 63);
            let mut ready = (*ctx).ready_outputs.load(Ordering::Relaxed);
            if ready & bit == 0 {
                if consumer.fill_frames() >= *prefill_frames {
                    ready |= bit;
                    (*ctx).ready_outputs.store(ready, Ordering::Relaxed);
                } else {
                    // Not prefilled yet: output silence and do not consume.
                    dst.fill(0.0);
                    chunk.offset = 0;
                    chunk.stride = stride as i32;
                    chunk.length = (frames * stride) as u32;
                    (*b).size = frames as u64;
                    let _ = (api.pw_stream_queue_buffer)(stream, b);
                    return;
                }
            }
            let popped = consumer.pop(dst, frames);
            if popped < frames {
                dst[popped * channels..].fill(0.0);
                shared.report_underrun(idx);
            }
            let counters = &shared.counters[idx];
            counters.ring_capacity.store(consumer.capacity_frames() as u32, Ordering::Relaxed);
            counters.ring_fill.store(consumer.fill_frames() as u32, Ordering::Relaxed);
            if popped > 0 {
                counters.primed.store(true, Ordering::Relaxed);
            }
        }
        _ => {
            dst.fill(0.0);
        }
    }
    chunk.offset = 0;
    chunk.stride = stride as i32;
    chunk.length = (frames * stride) as u32;
    (*b).size = frames as u64;
    let _ = (api.pw_stream_queue_buffer)(stream, b);
    update_latency(ctx, stream);
}

/// Spawn a PipeWire stream worker thread.
pub fn spawn(spec: PwStreamSpec) -> (PwControl, Receiver<Result<(), String>>, JoinHandle<()>) {
    let stop = Arc::new(AtomicBool::new(false));
    let main_loop_atomic = Arc::new(AtomicUsize::new(0));
    let control = PwControl {
        stop: stop.clone(),
        main_loop: main_loop_atomic.clone(),
    };
    let (tx, rx) = mpsc::channel();
    let role = if spec.is_capture { StreamRole::Input } else { StreamRole::Output };
    let join = std::thread::Builder::new()
        .name(format!("pw-{}", spec.stream_tag))
        .spawn(move || {
            thread_main(spec, role, tx, stop, main_loop_atomic);
        })
        .expect("failed to spawn PipeWire worker thread");
    (control, rx, join)
}

fn thread_main(
    spec: PwStreamSpec,
    role: StreamRole,
    tx: Sender<Result<(), String>>,
    stop: Arc<AtomicBool>,
    main_loop_atomic: Arc<AtomicUsize>,
) {
    let api = match sys::init() {
        Ok(a) => a,
        Err(e) => {
            let _ = tx.send(Err(e));
            return;
        }
    };
    let target_name = spec.node_name.clone();
    let sample_rate = spec.sample_rate;
    let channels = spec.channels;
    let buffer_frames = spec.buffer_frames;
    let is_capture = spec.is_capture;
    let capture_sink = spec.capture_sink;
    let stream_tag = spec.stream_tag.clone();

    // SAFETY: every raw handle is checked for null and released in reverse
    // order on every exit path below.
    unsafe {
        let ml = (api.pw_main_loop_new)(std::ptr::null());
        if ml.is_null() {
            let _ = tx.send(Err("pw_main_loop_new failed".to_string()));
            return;
        }
        main_loop_atomic.store(ml as usize, Ordering::Release);
        if stop.load(Ordering::Acquire) {
            main_loop_atomic.store(0, Ordering::Release);
            (api.pw_main_loop_destroy)(ml);
            return;
        }
        let event_loop = (api.pw_main_loop_get_loop)(ml);
        let node_name = format!("a4l_stream_{stream_tag}");
        let latency = format!("{buffer_frames}/{sample_rate}");
        let channels_str = channels.to_string();
        // `target.object` accepts the stable PipeWire node name. Names are
        // preferable to transient global ids/serials, which can be reused or
        // resolve to a different object by the time the link is created.
        let target_object = target_name.clone();
        let mut props_pairs: Vec<(&str, &str)> = vec![
            ("media.type", "Audio"),
            ("media.category", if is_capture { "Capture" } else { "Playback" }),
            ("media.role", "Production"),
            ("application.name", "ASIO4LINUX"),
            ("application.process.binary", "a4l-engine"),
            ("node.name", &node_name),
            ("node.description", "ASIO4LINUX Engine Stream"),
            ("node.latency", &latency),
            ("node.always-process", "true"),
            ("node.dont-reconnect", "true"),
            ("target.object", &target_object),
            ("audio.channels", &channels_str),
            ("priority.session", "2500"),
        ];
        if is_capture && capture_sink {
            props_pairs.push(("stream.capture.sink", "true"));
        }
        let props = make_properties(api, &props_pairs);
        if props.is_null() {
            let _ = tx.send(Err("pw_properties_new failed".to_string()));
            main_loop_atomic.store(0, Ordering::Release);
            (api.pw_main_loop_destroy)(ml);
            return;
        }

        let mut ctx = PwWorkerCtx::new(api, tx, spec, stop, ml, role);
        let ctx_ptr: *mut PwWorkerCtx = &mut *ctx;
        let cname = CString::new("ASIO4LINUX").unwrap();
        let stream = (api.pw_stream_new_simple)(
            event_loop,
            cname.as_ptr(),
            props,
            &(*ctx_ptr).events,
            ctx_ptr as *mut c_void,
        );
        if stream.is_null() {
            if let Some(tx) = (*ctx_ptr).startup_tx.take() {
                let _ = tx.send(Err("pw_stream_new_simple failed".to_string()));
            }
            main_loop_atomic.store(0, Ordering::Release);
            (api.pw_main_loop_destroy)(ml);
            drop(ctx);
            return;
        }
        (*ctx_ptr).current_stream = stream;

        let pod_words = build_audio_format_pod(sample_rate, channels);
        let params: [*const SpaPod; 1] = [pod_words.as_ptr() as *const SpaPod];
        let direction = if is_capture { PW_DIRECTION_INPUT } else { PW_DIRECTION_OUTPUT };
        let flags = PW_STREAM_FLAG_AUTOCONNECT | PW_STREAM_FLAG_MAP_BUFFERS | PW_STREAM_FLAG_RT_PROCESS;
        let connect_rc = (api.pw_stream_connect)(stream, direction, PW_ID_ANY, flags, params.as_ptr(), 1);
        if connect_rc < 0 {
            let msg = format!(
                "could not connect stream to PipeWire node '{target_name}': {}",
                std::io::Error::from_raw_os_error(-connect_rc)
            );
            if !(*ctx_ptr).ready_sent {
                (*ctx_ptr).ready_sent = true;
                if let Some(tx) = (*ctx_ptr).startup_tx.take() {
                    let _ = tx.send(Err(msg));
                }
            }
        } else {
            (api.pw_main_loop_run)(ml);
            if !(*ctx_ptr).ready_sent && !(*ctx_ptr).stop.load(Ordering::Relaxed) {
                (*ctx_ptr).ready_sent = true;
                if let Some(tx) = (*ctx_ptr).startup_tx.take() {
                    let _ = tx.send(Err(
                        "PipeWire stream ended before reaching the streaming state".to_string(),
                    ));
                }
            }
        }

        main_loop_atomic.store(0, Ordering::Release);
        (api.pw_stream_destroy)(stream);
        (api.pw_main_loop_destroy)(ml);
        drop(ctx);
    }
}
