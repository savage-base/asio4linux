//! Minimal libjack FFI loaded at runtime with `dlopen`.
//!
//! Uses the standard JACK 1 C API (`libjack.so.0`), which on modern Linux
//! desktops is normally PipeWire's JACK implementation. No JACK development
//! headers are required to build ASIO4LINUX.

#![allow(non_snake_case, dead_code)]

use std::ffi::{c_char, c_int, c_ulong, c_void, CString};
use std::sync::OnceLock;

pub const JACK_NULL_OPTION: c_int = 0x00;
pub const JACK_NO_START_SERVER: c_int = 0x01;
pub const JACK_USE_EXACT_NAME: c_int = 0x02;

pub const JACK_PORT_IS_INPUT: c_ulong = 0x1;
pub const JACK_PORT_IS_OUTPUT: c_ulong = 0x2;
pub const JACK_PORT_IS_PHYSICAL: c_ulong = 0x4;

pub const JACK_CAPTURE_LATENCY: c_int = 0;
pub const JACK_PLAYBACK_LATENCY: c_int = 1;

pub const JACK_DEFAULT_AUDIO_TYPE: &str = "32 bit float mono audio";

pub type JackClient = c_void;
pub type JackPort = c_void;

#[repr(C)]
#[derive(Debug, Clone, Copy, Default)]
pub struct JackLatencyRange {
    pub min: u32,
    pub max: u32,
}

pub type JackProcessCallback =
    unsafe extern "C" fn(nframes: u32, arg: *mut c_void) -> c_int;
pub type JackShutdownCallback = unsafe extern "C" fn(arg: *mut c_void);
pub type JackXrunCallback = unsafe extern "C" fn(arg: *mut c_void) -> c_int;

pub struct JackApi {
    pub jack_client_open: unsafe extern "C" fn(*const c_char, c_int, *mut c_int, ...) -> *mut JackClient,
    pub jack_client_close: unsafe extern "C" fn(*mut JackClient) -> c_int,
    pub jack_get_client_name: unsafe extern "C" fn(*mut JackClient) -> *mut c_char,
    pub jack_activate: unsafe extern "C" fn(*mut JackClient) -> c_int,
    pub jack_deactivate: unsafe extern "C" fn(*mut JackClient) -> c_int,
    pub jack_get_sample_rate: unsafe extern "C" fn(*mut JackClient) -> u32,
    pub jack_get_buffer_size: unsafe extern "C" fn(*mut JackClient) -> u32,
    pub jack_is_realtime: unsafe extern "C" fn(*mut JackClient) -> c_int,
    pub jack_set_process_callback:
        unsafe extern "C" fn(*mut JackClient, JackProcessCallback, *mut c_void) -> c_int,
    pub jack_set_xrun_callback:
        unsafe extern "C" fn(*mut JackClient, JackXrunCallback, *mut c_void) -> c_int,
    pub jack_on_shutdown:
        unsafe extern "C" fn(*mut JackClient, JackShutdownCallback, *mut c_void),
    pub jack_port_register: unsafe extern "C" fn(
        *mut JackClient,
        *const c_char,
        *const c_char,
        c_ulong,
        c_ulong,
    ) -> *mut JackPort,
    pub jack_port_unregister: unsafe extern "C" fn(*mut JackClient, *mut JackPort) -> c_void,
    pub jack_port_get_buffer: unsafe extern "C" fn(*mut JackPort, u32) -> *mut c_void,
    pub jack_port_get_latency_range:
        unsafe extern "C" fn(*mut JackPort, c_int, *mut JackLatencyRange),
    pub jack_connect: unsafe extern "C" fn(*mut JackClient, *const c_char, *const c_char) -> c_int,
    pub jack_disconnect: unsafe extern "C" fn(*mut JackClient, *const c_char, *const c_char) -> c_int,
    pub jack_get_ports: unsafe extern "C" fn(
        *mut JackClient,
        *const c_char,
        *const c_char,
        c_ulong,
    ) -> *mut *mut c_char,
    pub jack_free: unsafe extern "C" fn(*mut c_void),
}

// SAFETY: the struct only contains plain function pointers.
unsafe impl Send for JackApi {}
unsafe impl Sync for JackApi {}

static API: OnceLock<Result<JackApi, String>> = OnceLock::new();

pub fn api() -> Result<&'static JackApi, String> {
    API.get_or_init(load).as_ref().map_err(|e| e.clone())
}

unsafe fn sym<T: Copy>(handle: *mut c_void, name: &str) -> Result<T, String> {
    let cname = CString::new(name).unwrap();
    let ptr = libc::dlsym(handle, cname.as_ptr());
    if ptr.is_null() {
        return Err(format!("JACK symbol {name} not found"));
    }
    Ok(std::mem::transmute_copy(&ptr))
}

/// Load libjack. PipeWire ships a JACK-compatible client library in its own
/// directory (`/usr/lib/<multiarch>/pipewire-0.3/jack/`) and distributions keep
/// the jackd2 library in the default linker path. ASIO4LINUX prefers PipeWire's
/// JACK implementation because it connects to the same PipeWire graph used by
/// the rest of the application (equivalent to launching with `pw-jack`), and
/// falls back to the default `libjack.so.0` otherwise. `A4L_JACK_LIBRARY`
/// overrides the search.
fn load() -> Result<JackApi, String> {
    let mut candidates: Vec<String> = Vec::new();
    if let Ok(explicit) = std::env::var("A4L_JACK_LIBRARY") {
        if !explicit.trim().is_empty() {
            candidates.push(explicit);
        }
    }
    candidates.extend([
        "/usr/lib/x86_64-linux-gnu/pipewire-0.3/jack/libjack.so.0".to_string(),
        "/usr/lib/aarch64-linux-gnu/pipewire-0.3/jack/libjack.so.0".to_string(),
        "/usr/lib64/pipewire-0.3/jack/libjack.so.0".to_string(),
        "/usr/lib/pipewire-0.3/jack/libjack.so.0".to_string(),
        "libjack.so.0".to_string(),
    ]);
    let mut handle = std::ptr::null_mut();
    let mut last_error = String::new();
    for candidate in &candidates {
        let Ok(cname) = CString::new(candidate.as_str()) else { continue };
        // SAFETY: dlopen of a library path; handle checked for null.
        let h = unsafe { libc::dlopen(cname.as_ptr(), libc::RTLD_NOW | libc::RTLD_LOCAL) };
        if !h.is_null() {
            handle = h;
            break;
        }
        last_error = format!("{candidate}: dlopen failed");
    }
    if handle.is_null() {
        return Err(format!(
            "no JACK client library could be loaded (looked for PipeWire's JACK library and libjack.so.0; {last_error}). Is JACK / pipewire-jack installed?"
        ));
    }
    macro_rules! load {
        ($field:ident) => {
            unsafe { sym(handle, stringify!($field)) }?
        };
    }
    Ok(JackApi {
        jack_client_open: load!(jack_client_open),
        jack_client_close: load!(jack_client_close),
        jack_get_client_name: load!(jack_get_client_name),
        jack_activate: load!(jack_activate),
        jack_deactivate: load!(jack_deactivate),
        jack_get_sample_rate: load!(jack_get_sample_rate),
        jack_get_buffer_size: load!(jack_get_buffer_size),
        jack_is_realtime: load!(jack_is_realtime),
        jack_set_process_callback: load!(jack_set_process_callback),
        jack_set_xrun_callback: load!(jack_set_xrun_callback),
        jack_on_shutdown: load!(jack_on_shutdown),
        jack_port_register: load!(jack_port_register),
        jack_port_unregister: load!(jack_port_unregister),
        jack_port_get_buffer: load!(jack_port_get_buffer),
        jack_port_get_latency_range: load!(jack_port_get_latency_range),
        jack_connect: load!(jack_connect),
        jack_disconnect: load!(jack_disconnect),
        jack_get_ports: load!(jack_get_ports),
        jack_free: load!(jack_free),
    })
}

pub fn status_description(status: c_int) -> String {
    let mut parts = Vec::new();
    if status == 0 {
        return "ok".to_string();
    }
    if status & 0x01 != 0 { parts.push("failure"); }
    if status & 0x02 != 0 { parts.push("invalid option"); }
    if status & 0x04 != 0 { parts.push("name not unique"); }
    if status & 0x08 != 0 { parts.push("server failed to start"); }
    if status & 0x10 != 0 { parts.push("server error"); }
    if status & 0x20 != 0 { parts.push("no such client"); }
    if status & 0x80 != 0 { parts.push("init failure"); }
    if status & 0x100 != 0 { parts.push("shared memory failure"); }
    if status & 0x200 != 0 { parts.push("version error"); }
    if status & 0x400 != 0 { parts.push("backend error"); }
    if status & 0x800 != 0 { parts.push("client zombie"); }
    parts.join(", ")
}
