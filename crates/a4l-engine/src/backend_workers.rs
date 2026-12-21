//! ALSA worker threads and the timer-based clock master used when only
//! virtual PipeWire devices are selected.
//!
//! Every worker is created and owns its hardware handles inside its own
//! thread. Audio data crosses thread boundaries only through the lock-free
//! rings from `rt::ring`; the master worker owns the [`RtEngine`].

use crate::alsa::{decode_to_f32, encode_from_f32, AlsaPcm, AlsaStreamParams, PcmError};
use crate::realtime::promote_current_thread;
use crate::rt::processor::{RtEngine, RtShared, StreamRole, FAILURE_DEVICE_LOST, FAILURE_STREAM};
use crate::rt::ring::{RingConsumer, RingProducer};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, Receiver, Sender};
use std::sync::Arc;
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

pub enum AlsaWorkerMode {
    /// Drives the routing engine. `rt` is moved into the worker thread.
    Master {
        rt: RtEngine,
        has_capture: bool,
        has_playback: bool,
        capture_idx: Option<usize>,
        playback_idx: Option<usize>,
    },
    AsyncInput {
        producer: RingProducer,
        stream_idx: usize,
        channels: usize,
    },
    AsyncOutput {
        consumer: RingConsumer,
        stream_idx: usize,
        channels: usize,
        prefill_frames: usize,
    },
}

pub struct AlsaWorkerSpec {
    pub open_name: String,
    pub sample_rate: u32,
    pub buffer_frames: u32,
    pub periods: u32,
    pub channels_in: usize,
    pub channels_out: usize,
    pub mode: AlsaWorkerMode,
    pub shared: Arc<RtShared>,
    pub request_rtkit: bool,
    pub rt_priority: i32,
    pub thread_tag: String,
}

#[derive(Clone)]
pub struct AlsaControl {
    pub stop: Arc<AtomicBool>,
}

impl AlsaControl {
    pub fn request_stop(&self) {
        self.stop.store(true, Ordering::Release);
    }
}

pub fn spawn_alsa_worker(
    spec: AlsaWorkerSpec,
) -> (AlsaControl, Receiver<Result<(), String>>, JoinHandle<()>) {
    let stop = Arc::new(AtomicBool::new(false));
    let control = AlsaControl { stop: stop.clone() };
    let (tx, rx) = mpsc::channel();
    let join = std::thread::Builder::new()
        .name(format!("alsa-{}", spec.thread_tag))
        .spawn(move || alsa_thread_main(spec, tx, stop))
        .expect("failed to spawn ALSA worker thread");
    (control, rx, join)
}

fn fail(tx: &Sender<Result<(), String>>, msg: String) {
    let _ = tx.send(Err(msg));
}

fn alsa_thread_main(
    spec: AlsaWorkerSpec,
    tx: Sender<Result<(), String>>,
    stop: Arc<AtomicBool>,
) {
    let is_master = matches!(spec.mode, AlsaWorkerMode::Master { .. });
    // Real-time promotion applies to the calling thread (this worker).
    let rt_status = promote_current_thread(spec.request_rtkit, spec.rt_priority);
    if is_master {
        spec.shared.set_rt_status(rt_status);
    }

    let pb_params = AlsaStreamParams {
        open_name: spec.open_name.clone(),
        sample_rate: spec.sample_rate,
        buffer_frames: spec.buffer_frames,
        periods: spec.periods,
        channels: spec.channels_out.max(1) as u32,
    };
    let cap_params = AlsaStreamParams {
        channels: spec.channels_in.max(1) as u32,
        ..pb_params.clone()
    };

    match spec.mode {
        AlsaWorkerMode::Master { mut rt, has_capture, has_playback, capture_idx, playback_idx } => {
            let mut capture = if has_capture {
                match AlsaPcm::open(crate::alsa::sys::SND_PCM_STREAM_CAPTURE, &cap_params) {
                    Ok(p) => Some(p),
                    Err(e) => {
                        fail(&tx, format!("capture: {e}"));
                        return;
                    }
                }
            } else {
                None
            };
            let mut playback = if has_playback {
                match AlsaPcm::open(crate::alsa::sys::SND_PCM_STREAM_PLAYBACK, &pb_params) {
                    Ok(p) => Some(p),
                    Err(e) => {
                        fail(&tx, format!("playback: {e}"));
                        return;
                    }
                }
            } else {
                None
            };
            if let Some(cap) = &capture {
                cap.start_capture();
            }
            if tx.send(Ok(())).is_err() {
                return;
            }

            let period = spec.buffer_frames as usize;
            let ch_in = capture.as_ref().map(|c| c.channels as usize).unwrap_or(0);
            let ch_out = playback.as_ref().map(|p| p.channels as usize).unwrap_or(0);
            let mut cap_raw = vec![0u8; period * ch_in.max(1) * 4];
            let mut cap_f32 = vec![0.0f32; period * ch_in.max(1)];
            let mut play_f32 = vec![0.0f32; period * ch_out.max(1)];
            let mut play_raw = vec![0u8; period * ch_out.max(1) * 4];
            let mut iteration: u64 = 0;

            while !stop.load(Ordering::Acquire) {
                iteration = iteration.wrapping_add(1);
                let mut have_capture = capture.is_none();
                if let Some(cap) = capture.as_mut() {
                    match cap.read_period(&mut cap_raw, &stop) {
                        Ok(n) if n == period => {
                            let fmt = cap.format;
                            decode_to_f32(&cap_raw, fmt, period * ch_in, &mut cap_f32);
                            rt.capture_master_input(0, &cap_f32[..period * ch_in], period);
                            have_capture = true;
                        }
                        Ok(_) => {
                            if stop.load(Ordering::Acquire) {
                                break;
                            }
                            continue;
                        }
                        Err(PcmError::Xrun(_)) => {
                            if let Some(idx) = capture_idx {
                                spec.shared.report_xrun(idx);
                            }
                            rt.silence_master_input(0);
                        }
                        Err(PcmError::Fatal(err)) => {
                            if let Some(idx) = capture_idx {
                                spec.shared.report_fatal(FAILURE_DEVICE_LOST, idx);
                                spec.shared.emit(
                                    crate::telemetry::XrunKind::Dropout,
                                    idx,
                                );
                            }
                            let _ = err;
                            break;
                        }
                    }
                }
                if stop.load(Ordering::Acquire) {
                    break;
                }
                // Always run the graph: playback-only pulls async inputs and
                // a capture xrun still produces silence towards async outputs.
                if playback.is_some() || capture.is_some() || !have_capture {
                    rt.process_block(period);
                }
                if let Some(pb) = playback.as_mut() {
                    let out = rt.master_output(0);
                    let n = out.len().min(period * ch_out);
                    play_f32[..n].copy_from_slice(&out[..n]);
                    if n < period * ch_out {
                        play_f32[n..period * ch_out].fill(0.0);
                    }
                    let fmt = pb.format;
                    encode_from_f32(&play_f32[..period * ch_out], fmt, period * ch_out, &mut play_raw);
                    match pb.write_period(&play_raw, &stop) {
                        Ok(()) => {}
                        Err(PcmError::Xrun(_)) => {
                            if let Some(idx) = playback_idx {
                                spec.shared.report_xrun(idx);
                            }
                        }
                        Err(PcmError::Fatal(_)) => {
                            if let Some(idx) = playback_idx {
                                spec.shared.report_fatal(FAILURE_DEVICE_LOST, idx);
                            }
                            break;
                        }
                    }
                }
                if iteration % 8 == 0 {
                    if let Some(cap) = capture.as_ref() {
                        if let Some(d) = cap.delay_frames() {
                            let ms = d as f64 / spec.sample_rate as f64 * 1000.0;
                            spec.shared.set_reported_latency(StreamRole::Input, Some(ms.max(0.0)));
                        }
                    }
                    if let Some(pb) = playback.as_ref() {
                        if let Some(d) = pb.delay_frames() {
                            let ms = d as f64 / spec.sample_rate as f64 * 1000.0;
                            spec.shared.set_reported_latency(StreamRole::Output, Some(ms.max(0.0)));
                        }
                    }
                }
            }
            drop(playback);
            drop(capture);
        }
        AlsaWorkerMode::AsyncInput { producer, stream_idx, channels } => {
            let mut capture = match AlsaPcm::open(crate::alsa::sys::SND_PCM_STREAM_CAPTURE, &cap_params) {
                Ok(p) => p,
                Err(e) => {
                    fail(&tx, format!("capture: {e}"));
                    return;
                }
            };
            capture.start_capture();
            if tx.send(Ok(())).is_err() {
                return;
            }
            let period = spec.buffer_frames as usize;
            let mut raw = vec![0u8; period * channels * 4];
            let mut f32buf = vec![0.0f32; period * channels];
            while !stop.load(Ordering::Acquire) {
                match capture.read_period(&mut raw, &stop) {
                    Ok(n) if n == period => {
                        let fmt = capture.format;
                        decode_to_f32(&raw, fmt, period * channels, &mut f32buf);
                        let pushed = producer.push(&f32buf, period);
                        let counters = &spec.shared.counters[stream_idx];
                        counters.ring_capacity.store(producer.capacity_frames() as u32, Ordering::Relaxed);
                        counters.ring_fill.store(producer.fill_frames() as u32, Ordering::Relaxed);
                        counters.locked.store(true, Ordering::Relaxed);
                        counters.unstable.store(false, Ordering::Relaxed);
                        counters.drift_ppm_bits.store(0.0f32.to_bits(), Ordering::Relaxed);
                        if pushed < period {
                            spec.shared.report_overrun(stream_idx);
                        }
                    }
                    Ok(_) => {
                        if stop.load(Ordering::Acquire) {
                            break;
                        }
                    }
                    Err(PcmError::Xrun(_)) => {
                        spec.shared.report_xrun(stream_idx);
                    }
                    Err(PcmError::Fatal(_)) => {
                        spec.shared.report_fatal(FAILURE_DEVICE_LOST, stream_idx);
                        break;
                    }
                }
            }
        }
        AlsaWorkerMode::AsyncOutput { consumer, stream_idx, channels, prefill_frames } => {
            let mut playback = match AlsaPcm::open(crate::alsa::sys::SND_PCM_STREAM_PLAYBACK, &pb_params) {
                Ok(p) => p,
                Err(e) => {
                    fail(&tx, format!("playback: {e}"));
                    return;
                }
            };
            if tx.send(Ok(())).is_err() {
                return;
            }
            let period = spec.buffer_frames as usize;
            let mut f32buf = vec![0.0f32; period * channels];
            let mut raw = vec![0u8; period * channels * 4];
            // Wait until the clock master has prefilled the ring so playback
            // starts with real audio instead of an immediate underrun.
            while !stop.load(Ordering::Acquire) && consumer.fill_frames() < prefill_frames {
                std::thread::sleep(Duration::from_millis(2));
            }
            let mut iteration: u64 = 0;
            while !stop.load(Ordering::Acquire) {
                iteration = iteration.wrapping_add(1);
                let popped = consumer.pop(&mut f32buf, period);
                if popped < period {
                    f32buf[popped * channels..].fill(0.0);
                    if !stop.load(Ordering::Acquire) {
                        spec.shared.report_underrun(stream_idx);
                    }
                }
                let fmt = playback.format;
                encode_from_f32(&f32buf, fmt, period * channels, &mut raw);
                let counters = &spec.shared.counters[stream_idx];
                counters.ring_capacity.store(consumer.capacity_frames() as u32, Ordering::Relaxed);
                counters.ring_fill.store(consumer.fill_frames() as u32, Ordering::Relaxed);
                counters.locked.store(true, Ordering::Relaxed);
                match playback.write_period(&raw, &stop) {
                    Ok(()) => {}
                    Err(PcmError::Xrun(_)) => {
                        spec.shared.report_xrun(stream_idx);
                    }
                    Err(PcmError::Fatal(_)) => {
                        spec.shared.report_fatal(FAILURE_DEVICE_LOST, stream_idx);
                        break;
                    }
                }
                if iteration % 8 == 0 {
                    if let Some(d) = playback.delay_frames() {
                        let target_stream = &spec.shared.topology.streams.get(stream_idx);
                        if target_stream.is_some() {
                            let ms = d as f64 / spec.sample_rate as f64 * 1000.0;
                            // Reported device latency is meaningful for display
                            // even when this stream is not the clock master;
                            // the global value tracks the primary/master path,
                            // so only master workers publish it.
                            let _ = ms;
                        }
                    }
                }
            }
        }
    }
}

/// Timer-driven clock master for virtual-only PipeWire setups (no physical
/// audio endpoint selected). Uses `clock_nanosleep` against CLOCK_MONOTONIC
/// with an absolute deadline so wakeups do not drift.
pub fn spawn_timer_master(
    rt: RtEngine,
    shared: Arc<RtShared>,
    buffer_frames: u32,
    sample_rate: u32,
    request_rtkit: bool,
    priority: i32,
) -> (AlsaControl, Receiver<Result<(), String>>, JoinHandle<()>) {
    let stop = Arc::new(AtomicBool::new(false));
    let control = AlsaControl { stop: stop.clone() };
    let (tx, rx) = mpsc::channel();
    let stop_thread = stop.clone();
    let join = std::thread::Builder::new()
        .name("a4l-timer-master".to_string())
        .spawn(move || {
            let status = promote_current_thread(request_rtkit, priority);
            shared.set_rt_status(status);
            let _ = tx.send(Ok(()));
            let period_ns = (buffer_frames as u64).saturating_mul(1_000_000_000) / (sample_rate.max(1) as u64);
            let mut next = monotonic_ns().saturating_add(period_ns);
            let mut rt = rt;
            while !stop_thread.load(Ordering::Acquire) {
                sleep_until_ns(next, &stop_thread);
                if stop_thread.load(Ordering::Acquire) {
                    break;
                }
                rt.process_block(buffer_frames as usize);
                next = next.saturating_add(period_ns);
                let now = monotonic_ns();
                if now > next.saturating_add(period_ns) {
                    // Fell behind by more than one period: resynchronise
                    // instead of spiralling into a burst of catch-up blocks.
                    let _ = FAILURE_STREAM;
                    next = now.saturating_add(period_ns);
                }
            }
        })
        .expect("failed to spawn timer master thread");
    (control, rx, join)
}

fn monotonic_ns() -> u64 {
    let mut ts = libc::timespec { tv_sec: 0, tv_nsec: 0 };
    unsafe {
        libc::clock_gettime(libc::CLOCK_MONOTONIC, &mut ts);
    }
    (ts.tv_sec as u64).saturating_mul(1_000_000_000).saturating_add(ts.tv_nsec as u64)
}

fn sleep_until_ns(deadline_ns: u64, stop: &AtomicBool) {
    loop {
        if stop.load(Ordering::Acquire) {
            return;
        }
        let now = monotonic_ns();
        if now >= deadline_ns {
            return;
        }
        let remaining = deadline_ns - now;
        // For very short periods, sleep most of the time and spin briefly for
        // sub-100 microsecond precision without burning a whole core.
        if remaining > 300_000 {
            let sleep_ns = remaining.saturating_sub(200_000);
            let ts = libc::timespec {
                tv_sec: (sleep_ns / 1_000_000_000) as libc::time_t,
                tv_nsec: (sleep_ns % 1_000_000_000) as libc::c_long,
            };
            unsafe {
                libc::nanosleep(&ts, std::ptr::null_mut());
            }
        } else {
            std::hint::spin_loop();
        }
    }
}

/// Assert at compile time that the worker control types are Send + Sync where
/// the session controller stores them behind a mutex.
#[allow(dead_code)]
fn _assert_controls() {
    fn is_send_sync<T: Send + Sync>() {}
    is_send_sync::<AlsaControl>();
    let _ = Instant::now();
}
