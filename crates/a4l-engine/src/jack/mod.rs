//! Native JACK backend: discovery of the JACK graph's physical ports and a
//! duplex JACK client that runs the routing engine from JACK's process callback.

pub mod sys;

use crate::device::{AudioDevice, BackendInfo, BackendKind, DeviceKind, DeviceStatus};
use crate::realtime::jack_realtime_status;
use crate::rt::processor::{RtEngine, RtShared, StreamRole};
use std::ffi::{c_char, c_int, c_ulong, c_void, CStr, CString};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Condvar, Mutex};
use std::thread::JoinHandle;
use sys::*;

fn open_client(api: &JackApi, name: &str, options: c_int) -> Result<(*mut JackClient, c_int), String> {
    let cname = CString::new(name).map_err(|_| "invalid JACK client name".to_string())?;
    let mut status: c_int = 0;
    // SAFETY: varargs list ends with a null pointer as required by JACK.
    let client = unsafe {
        (api.jack_client_open)(cname.as_ptr(), options, &mut status, std::ptr::null::<c_char>())
    };
    if client.is_null() {
        Err(format!("jack_client_open('{name}') failed: {}", status_description(status)))
    } else {
        Ok((client, status))
    }
}

/// Collect physical JACK ports: (capture sources, playback destinations).
/// "capture" ports are physical ports that produce audio (JackPortIsOutput);
/// "playback" ports are physical ports that accept audio (JackPortIsInput).
pub fn physical_ports(api: &JackApi, client: *mut JackClient) -> (Vec<String>, Vec<String>) {
    let audio = CString::new(JACK_DEFAULT_AUDIO_TYPE).unwrap();
    let collect = |flags: c_ulong| -> Vec<String> {
        let mut out = Vec::new();
        // SAFETY: jack_get_ports returns a null-terminated array owned by JACK,
        // released with jack_free.
        unsafe {
            let ports = (api.jack_get_ports)(client, std::ptr::null(), audio.as_ptr(), flags);
            if ports.is_null() {
                return out;
            }
            let mut i = 0isize;
            loop {
                let p = *ports.offset(i);
                if p.is_null() {
                    break;
                }
                out.push(CStr::from_ptr(p).to_string_lossy().to_string());
                i += 1;
            }
            (api.jack_free)(ports as *mut c_void);
        }
        out.sort();
        out
    };
    let captures = collect(JACK_PORT_IS_PHYSICAL | JACK_PORT_IS_OUTPUT);
    let playbacks = collect(JACK_PORT_IS_PHYSICAL | JACK_PORT_IS_INPUT);
    (captures, playbacks)
}

/// Discover the JACK system device. If no JACK server (including PipeWire's
/// JACK implementation) is reachable, returns no devices and marks the backend
/// unavailable with the reported reason.
pub fn discover() -> (Vec<AudioDevice>, BackendInfo) {
    let api = match api() {
        Ok(a) => a,
        Err(e) => {
            return (
                Vec::new(),
                BackendInfo {
                    backend: BackendKind::Jack,
                    available: false,
                    version: None,
                    summary: "libjack.so.0 is not available".to_string(),
                    detail: Some(e),
                },
            );
        }
    };
    let probe_name = format!("a4l-probe-{}", std::process::id());
    let (client, _status) = match open_client(api, &probe_name, JACK_NO_START_SERVER) {
        Ok(c) => c,
        Err(e) => {
            return (
                Vec::new(),
                BackendInfo {
                    backend: BackendKind::Jack,
                    available: false,
                    version: None,
                    summary: "JACK server is not running".to_string(),
                    detail: Some(e),
                },
            );
        }
    };
    // SAFETY: client is a valid handle from jack_client_open.
    let (captures, playbacks) = physical_ports(api, client);
    let sample_rate = unsafe { (api.jack_get_sample_rate)(client) };
    let buffer_size = unsafe { (api.jack_get_buffer_size)(client) };
    let client_name = unsafe {
        let p = (api.jack_get_client_name)(client);
        if p.is_null() { probe_name.clone() } else { CStr::from_ptr(p).to_string_lossy().to_string() }
    };
    let realtime = unsafe { (api.jack_is_realtime)(client) } != 0;
    // SAFETY: closing the probe client releases its resources.
    unsafe {
        (api.jack_client_close)(client);
    }
    let _ = client_name;

    let in_ch = captures.len() as u32;
    let out_ch = playbacks.len() as u32;
    let mut devices = Vec::new();
    if in_ch > 0 || out_ch > 0 {
        let note = format!(
            "JACK graph rate {} Hz, period {} frames (set by the JACK server). Physical ports: {} capture, {} playback. Realtime: {}.",
            sample_rate,
            buffer_size,
            in_ch,
            out_ch,
            if realtime { "yes" } else { "no" }
        );
        devices.push(AudioDevice {
            id: "jack:system".to_string(),
            backend: BackendKind::Jack,
            kind: DeviceKind::Other,
            name: "JACK Audio Server (system)".to_string(),
            description: "The JACK graph as a single duplex device. ASIO4LINUX registers its own ports and connects them to the physical system ports.".to_string(),
            manufacturer: None,
            connection: "JACK graph".to_string(),
            bus_path: None,
            alsa_card: None,
            alsa_device: None,
            input_channels: in_ch,
            output_channels: out_ch,
            sample_rates: vec![sample_rate],
            input_sample_rates: if in_ch > 0 { vec![sample_rate] } else { vec![] },
            output_sample_rates: if out_ch > 0 { vec![sample_rate] } else { vec![] },
            formats: vec!["F32_LE".to_string()],
            input_formats: if in_ch > 0 { vec!["F32_LE".to_string()] } else { vec![] },
            output_formats: if out_ch > 0 { vec!["F32_LE".to_string()] } else { vec![] },
            buffer_sizes: vec![buffer_size],
            status: DeviceStatus::Available,
            status_detail: None,
            current_sample_rate: Some(sample_rate),
            current_buffer_frames: Some(buffer_size),
            is_default: false,
            duplex: in_ch > 0 && out_ch > 0,
            clock_domain: "jack:graph".to_string(),
            input_node: None,
            output_node: None,
            note: Some(note),
        });
    }
    let info = BackendInfo {
        backend: BackendKind::Jack,
        available: true,
        version: None,
        summary: format!(
            "JACK server reachable · {} Hz / {} frames · {} capture / {} playback system ports",
            sample_rate, buffer_size, in_ch, out_ch
        ),
        detail: Some(
            "Native JACK client using libjack. The JACK server owns device access, clocking and buffer size; PipeWire's JACK implementation is supported."
                .to_string(),
        ),
    };
    (devices, info)
}

struct StdSync {
    signal: Mutex<u64>,
    condvar: Condvar,
}

impl StdSync {
    fn signal(&self) {
        let mut g = self.signal.lock().unwrap_or_else(|e| e.into_inner());
        *g = g.wrapping_add(1);
        self.condvar.notify_all();
    }
    fn wait_timeout(&self, dur: std::time::Duration) {
        let g = self.signal.lock().unwrap_or_else(|e| e.into_inner());
        let _ = self.condvar.wait_timeout(g, dur);
    }
}

struct JackRtCtx {
    rt: RtEngine,
    api: &'static JackApi,
    shared: Arc<RtShared>,
    in_ports: Vec<*mut JackPort>,
    out_ports: Vec<*mut JackPort>,
    channels_in: usize,
    channels_out: usize,
    sample_rate: u32,
    scratch_in: Vec<f32>,
    counter: u64,
}

// SAFETY: the context is accessed only from the JACK process callback while
// the client is active. Shutdown only touches the separate `notify` primitive.
unsafe impl Send for JackRtCtx {}

unsafe extern "C" fn jack_process(nframes: u32, arg: *mut c_void) -> c_int {
    let ctx = &mut *(arg as *mut JackRtCtx);
    let frames = nframes as usize;
    let max_block = (&ctx.shared).topology.max_block_frames;
    if !(&ctx.shared).started.load(Ordering::Acquire) || frames == 0 || frames > max_block {
        for p in &ctx.out_ports {
            let buf = (ctx.api.jack_port_get_buffer)(*p, nframes) as *mut f32;
            if !buf.is_null() {
                std::ptr::write_bytes(buf, 0, frames);
            }
        }
        return 0;
    }
    // Deinterleave input ports into the engine's interleaved master input.
    for (c, p) in ctx.in_ports.iter().enumerate() {
        let buf = (ctx.api.jack_port_get_buffer)(*p, nframes) as *const f32;
        if buf.is_null() {
            continue;
        }
        let src = std::slice::from_raw_parts(buf, frames);
        for (f, &v) in src.iter().enumerate() {
            ctx.scratch_in[f * ctx.channels_in + c] = v;
        }
    }
    ctx.rt.capture_master_input(0, &ctx.scratch_in[..frames * ctx.channels_in], frames);
    ctx.rt.process_block(frames);
    let out = ctx.rt.master_output(0);
    let out_ch = ctx.channels_out;
    for (c, p) in ctx.out_ports.iter().enumerate() {
        let buf = (ctx.api.jack_port_get_buffer)(*p, nframes) as *mut f32;
        if buf.is_null() {
            continue;
        }
        let dst = std::slice::from_raw_parts_mut(buf, frames);
        for f in 0..frames {
            dst[f] = *out.get(f * out_ch + c).unwrap_or(&0.0);
        }
    }
    // Latency reported by JACK for our ports (capture + playback scope).
    ctx.counter = ctx.counter.wrapping_add(1);
    if ctx.counter % 64 == 1 {
        let mut in_max = 0u32;
        for p in &ctx.in_ports {
            let mut r = JackLatencyRange::default();
            (ctx.api.jack_port_get_latency_range)(*p, JACK_CAPTURE_LATENCY, &mut r);
            in_max = in_max.max(r.max);
        }
        let mut out_max = 0u32;
        for p in &ctx.out_ports {
            let mut r = JackLatencyRange::default();
            (ctx.api.jack_port_get_latency_range)(*p, JACK_PLAYBACK_LATENCY, &mut r);
            out_max = out_max.max(r.max);
        }
        let ms = |frames: u32| frames as f64 / ctx.sample_rate as f64 * 1000.0;
        if !ctx.in_ports.is_empty() {
            (&ctx.shared).set_reported_latency(StreamRole::Input, Some(ms(in_max)));
        }
        if !ctx.out_ports.is_empty() {
            (&ctx.shared).set_reported_latency(StreamRole::Output, Some(ms(out_max)));
        }
    }
    0
}

unsafe extern "C" fn jack_shutdown(arg: *mut c_void) {
    let ctx = &*(arg as *const JackRunCtx);
    (&ctx.shared).report_fatal(crate::rt::processor::FAILURE_DEVICE_LOST, ctx.stream_idx);
    ctx.sync.signal();
}

unsafe extern "C" fn jack_xrun(arg: *mut c_void) -> c_int {
    let ctx = &*(arg as *const JackRunCtx);
    (&ctx.shared).report_xrun(ctx.stream_idx);
    ctx.sync.signal();
    0
}

struct JackRunCtx {
    sync: Arc<StdSync>,
    shared: Arc<RtShared>,
    stream_idx: usize,
}

pub struct JackWorkerSpec {
    pub sample_rate: u32,
    pub buffer_frames: u32,
    pub channels_in: usize,
    pub channels_out: usize,
    pub stream_idx: usize,
    pub rt: RtEngine,
    pub shared: Arc<RtShared>,
}

pub struct JackControl {
    pub stop: Arc<AtomicBool>,
    sync: Arc<StdSync>,
}

impl JackControl {
    pub fn request_stop(&self) {
        self.stop.store(true, Ordering::Release);
        self.sync.signal();
    }
}

/// Spawn the JACK client worker. `ready_rx` resolves once the client is
/// activated and connected to all system ports.
pub fn spawn_worker(spec: JackWorkerSpec) -> (JackControl, std::sync::mpsc::Receiver<Result<(), String>>, JoinHandle<()>) {
    let stop = Arc::new(AtomicBool::new(false));
    let sync = Arc::new(StdSync {
        signal: Mutex::new(0),
        condvar: Condvar::new(),
    });
    let control = JackControl { stop: stop.clone(), sync: sync.clone() };
    let (tx, rx) = std::sync::mpsc::channel();
    let join = std::thread::Builder::new()
        .name("jack-client".to_string())
        .spawn(move || jack_thread_main(spec, tx, stop, sync))
        .expect("failed to spawn JACK worker thread");
    (control, rx, join)
}

fn jack_thread_main(
    spec: JackWorkerSpec,
    tx: std::sync::mpsc::Sender<Result<(), String>>,
    stop: Arc<AtomicBool>,
    sync: Arc<StdSync>,
) {
    let api = match api() {
        Ok(a) => a,
        Err(e) => {
            let _ = tx.send(Err(e));
            return;
        }
    };
    let (client, _status) = match open_client(api, "asio4linux", JACK_NO_START_SERVER | JACK_USE_EXACT_NAME) {
        Ok(c) => c,
        Err(e) => {
            let _ = tx.send(Err(e));
            return;
        }
    };
    let fail = |msg: String| {
        unsafe { (api.jack_client_close)(client) };
        let _ = msg;
    };

    // SAFETY: client is valid; JACK guarantees callbacks stop after deactivate.
    unsafe {
        let server_rate = (api.jack_get_sample_rate)(client);
        let server_buffer = (api.jack_get_buffer_size)(client);
        if server_rate != spec.sample_rate || server_buffer != spec.buffer_frames {
            let msg = format!(
                "JACK server runs at {} Hz / {} frames, but the engine is configured for {} Hz / {} frames. Change the PipeWire/JACK clock settings to match.",
                server_rate, server_buffer, spec.sample_rate, spec.buffer_frames
            );
            fail(msg.clone());
            let _ = tx.send(Err(msg));
            return;
        }
        let audio = CString::new(JACK_DEFAULT_AUDIO_TYPE).unwrap();
        // Discover the actual system ports before activation.
        let (captures, playbacks) = physical_ports(api, client);
        if captures.len() < spec.channels_in || playbacks.len() < spec.channels_out {
            let msg = format!(
                "JACK system has {} capture / {} playback physical ports, but {} / {} are required.",
                captures.len(), playbacks.len(), spec.channels_in, spec.channels_out
            );
            fail(msg.clone());
            let _ = tx.send(Err(msg));
            return;
        }
        let mut in_ports: Vec<*mut JackPort> = Vec::with_capacity(spec.channels_in);
        let mut out_ports: Vec<*mut JackPort> = Vec::with_capacity(spec.channels_out);
        for i in 0..spec.channels_in {
            let pname = CString::new(format!("a4l_in_{}", i + 1)).unwrap();
            let p = (api.jack_port_register)(
                client,
                pname.as_ptr(),
                audio.as_ptr(),
                JACK_PORT_IS_INPUT,
                0,
            );
            if p.is_null() {
                let msg = format!("jack_port_register failed for input port {}", i + 1);
                for p in &in_ports { let _ = (api.jack_port_unregister)(client, *p); }
                fail(msg.clone());
                let _ = tx.send(Err(msg));
                return;
            }
            in_ports.push(p);
        }
        for i in 0..spec.channels_out {
            let pname = CString::new(format!("a4l_out_{}", i + 1)).unwrap();
            let p = (api.jack_port_register)(
                client,
                pname.as_ptr(),
                audio.as_ptr(),
                JACK_PORT_IS_OUTPUT,
                0,
            );
            if p.is_null() {
                let msg = format!("jack_port_register failed for output port {}", i + 1);
                for p in &out_ports { let _ = (api.jack_port_unregister)(client, *p); }
                fail(msg.clone());
                let _ = tx.send(Err(msg));
                return;
            }
            out_ports.push(p);
        }

        let max_block = (&spec.shared).topology.max_block_frames;
        let mut ctx = Box::new(JackRtCtx {
            rt: spec.rt,
            api,
            shared: spec.shared.clone(),
            in_ports,
            out_ports,
            channels_in: spec.channels_in,
            channels_out: spec.channels_out,
            sample_rate: spec.sample_rate,
            scratch_in: vec![0.0; spec.channels_in.max(1) * max_block],
            counter: 0,
        });
        let ctx_ptr: *mut JackRtCtx = &mut *ctx;
        (api.jack_set_process_callback)(client, jack_process, ctx_ptr as *mut c_void);
        let run_ctx = Box::new(JackRunCtx {
            sync: sync.clone(),
            shared: spec.shared.clone(),
            stream_idx: spec.stream_idx,
        });
        let run_ctx_ptr: *mut JackRunCtx = Box::into_raw(run_ctx);
        (api.jack_set_xrun_callback)(client, jack_xrun, run_ctx_ptr as *mut c_void);
        (api.jack_on_shutdown)(client, jack_shutdown, run_ctx_ptr as *mut c_void);

        let arc = (api.jack_activate)(client);
        if arc != 0 {
            let msg = format!("jack_activate failed: {}", std::io::Error::from_raw_os_error(arc));
            drop(Box::from_raw(run_ctx_ptr));
            drop(ctx);
            fail(msg.clone());
            let _ = tx.send(Err(msg));
            return;
        }

        // Connect our ports to the physical system ports.
        let mut connect_error: Option<String> = None;
        for i in 0..spec.channels_in {
            let src = CString::new(captures[i].as_str()).unwrap();
            let dst = CString::new(format!("asio4linux:a4l_in_{}", i + 1)).unwrap();
            let rc = (api.jack_connect)(client, src.as_ptr(), dst.as_ptr());
            if rc != 0 && rc != libc::EEXIST {
                connect_error = Some(format!(
                    "jack_connect {} -> asio4linux:a4l_in_{} failed: {}",
                    captures[i], i + 1, std::io::Error::from_raw_os_error(rc)
                ));
                break;
            }
        }
        if connect_error.is_none() {
            for i in 0..spec.channels_out {
                let src = CString::new(format!("asio4linux:a4l_out_{}", i + 1)).unwrap();
                let dst = CString::new(playbacks[i].as_str()).unwrap();
                let rc = (api.jack_connect)(client, src.as_ptr(), dst.as_ptr());
                if rc != 0 && rc != libc::EEXIST {
                    connect_error = Some(format!(
                        "jack_connect asio4linux:a4l_out_{} -> {} failed: {}",
                        i + 1, playbacks[i], std::io::Error::from_raw_os_error(rc)
                    ));
                    break;
                }
            }
        }
        if let Some(msg) = connect_error {
            (api.jack_deactivate)(client);
            let _ = (api.jack_client_close)(client);
            drop(Box::from_raw(run_ctx_ptr));
            drop(ctx);
            let _ = tx.send(Err(msg));
            return;
        }

        let realtime = (api.jack_is_realtime)(client) != 0;
        (&spec.shared).set_rt_status(jack_realtime_status(realtime, 0));
        let _ = tx.send(Ok(()));

        // Wait until stopped, shut down by the server, or a fatal condition.
        while !stop.load(Ordering::Acquire) && (&spec.shared).failure_code.load(Ordering::Acquire) == 0 {
            sync.wait_timeout(std::time::Duration::from_millis(100));
        }

        (api.jack_deactivate)(client);
        let _ = (api.jack_client_close)(client);
        // After deactivate/close JACK guarantees the process callback is no
        // longer running, so the context can be dropped safely.
        drop(Box::from_raw(run_ctx_ptr));
        drop(ctx);
    }
}

/// Helper used by diagnostics: true when libjack is loadable.
pub fn library_available() -> bool {
    api().is_ok()
}
