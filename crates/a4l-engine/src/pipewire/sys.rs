//! Minimal native PipeWire client FFI, loaded at runtime with `dlopen`.
//!
//! Only the stable public `pw_*` streaming API is used. SPA POD format objects
//! are built in `build_audio_format_pod` (the byte layout is verified against
//! `spa_format_audio_raw_build` for the audio/raw F32_LE format we negotiate).

#![allow(non_snake_case, dead_code)]

use std::ffi::{c_char, c_int, c_uint, c_void, CStr, CString};
use std::sync::OnceLock;

pub const PW_DIRECTION_INPUT: c_int = 0; // capture / consume
pub const PW_DIRECTION_OUTPUT: c_int = 1; // playback / produce
pub const PW_ID_ANY: u32 = 0xffff_ffff;

pub const PW_STREAM_STATE_ERROR: c_int = -1;
pub const PW_STREAM_STATE_UNCONNECTED: c_int = 0;
pub const PW_STREAM_STATE_CONNECTING: c_int = 1;
pub const PW_STREAM_STATE_PAUSED: c_int = 2;
pub const PW_STREAM_STATE_STREAMING: c_int = 3;

pub const PW_STREAM_FLAG_AUTOCONNECT: u32 = 1 << 0;
pub const PW_STREAM_FLAG_MAP_BUFFERS: u32 = 1 << 2;
pub const PW_STREAM_FLAG_RT_PROCESS: u32 = 1 << 4;
pub const PW_STREAM_FLAG_NO_CONVERT: u32 = 1 << 5;

pub const PW_VERSION_STREAM_EVENTS: u32 = 2;

pub type PwMainLoop = c_void;
pub type PwContext = c_void;
pub type PwCore = c_void;
pub type PwStream = c_void;
pub type PwProperties = c_void;
pub type SpaPod = c_void;

pub type PwStreamStateChanged =
    unsafe extern "C" fn(data: *mut c_void, old: c_int, state: c_int, error: *const c_char);
pub type PwStreamProcess = unsafe extern "C" fn(data: *mut c_void);

/// Opaque SPA hook storage. `sizeof(struct spa_hook) == 48` on 64-bit Linux.
#[repr(C, align(8))]
pub struct SpaHook {
    pub _opaque: [u64; 6],
}

impl SpaHook {
    pub const fn zeroed() -> Self {
        Self { _opaque: [0; 6] }
    }
}

/// `struct pw_stream_events` (ABI version 2, 96 bytes on 64-bit Linux).
#[repr(C)]
pub struct PwStreamEvents {
    pub version: u32,
    pub destroy: Option<unsafe extern "C" fn(*mut c_void)>,
    pub state_changed: Option<PwStreamStateChanged>,
    pub control_info: Option<unsafe extern "C" fn()>,
    pub io_changed: Option<unsafe extern "C" fn()>,
    pub param_changed: Option<unsafe extern "C" fn()>,
    pub add_buffer: Option<unsafe extern "C" fn()>,
    pub remove_buffer: Option<unsafe extern "C" fn()>,
    pub process: Option<PwStreamProcess>,
    pub drained: Option<unsafe extern "C" fn()>,
    pub command: Option<unsafe extern "C" fn()>,
    pub trigger_done: Option<unsafe extern "C" fn()>,
}

impl PwStreamEvents {
    pub const fn new(state_changed: PwStreamStateChanged, process: PwStreamProcess) -> Self {
        Self {
            version: PW_VERSION_STREAM_EVENTS,
            destroy: None,
            state_changed: Some(state_changed),
            control_info: None,
            io_changed: None,
            param_changed: None,
            add_buffer: None,
            remove_buffer: None,
            process: Some(process),
            drained: None,
            command: None,
            trigger_done: None,
        }
    }
}

#[repr(C)]
#[derive(Debug, Clone, Copy, Default)]
pub struct SpaFraction {
    pub num: u32,
    pub den: u32,
}

#[repr(C)]
#[derive(Debug, Clone, Copy, Default)]
pub struct PwTime {
    pub now: i64,
    pub rate: SpaFraction,
    pub ticks: u64,
    pub delay: i64,
    pub queued: u64,
    pub buffered: u64,
    pub queued_buffers: u32,
    pub avail_buffers: u32,
    pub size: u64,
}

#[repr(C)]
#[derive(Debug, Clone, Copy)]
pub struct SpaChunk {
    pub offset: u32,
    pub length: u32,
    pub stride: i32,
    pub flags: i32,
}

#[repr(C)]
#[derive(Debug, Clone, Copy)]
pub struct SpaData {
    pub data_type: u32,
    pub flags: u32,
    pub fd: i64,
    pub mapoffset: u32,
    pub maxsize: u32,
    pub data: *mut c_void,
    pub chunk: *mut SpaChunk,
}

#[repr(C)]
#[derive(Debug, Clone, Copy)]
pub struct SpaBuffer {
    pub n_metas: u32,
    pub n_datas: u32,
    pub metas: *mut c_void,
    pub datas: *mut SpaData,
}

#[repr(C)]
#[derive(Debug, Clone, Copy)]
pub struct PwBuffer {
    pub buffer: *mut SpaBuffer,
    pub user_data: *mut c_void,
    pub size: u64,
    pub requested: u64,
    /// Cycle time in nanoseconds when a capture buffer was queued (PipeWire >= 1.0.5).
    pub time: u64,
}

pub struct PwApi {
    pub pw_init: unsafe extern "C" fn(*mut c_int, *mut *mut *mut c_char),
    pub pw_main_loop_new: unsafe extern "C" fn(*const PwProperties) -> *mut PwMainLoop,
    pub pw_main_loop_get_loop: unsafe extern "C" fn(*mut PwMainLoop) -> *mut c_void,
    pub pw_main_loop_run: unsafe extern "C" fn(*mut PwMainLoop) -> c_int,
    pub pw_main_loop_quit: unsafe extern "C" fn(*mut PwMainLoop),
    pub pw_main_loop_destroy: unsafe extern "C" fn(*mut PwMainLoop),
    pub pw_context_new:
        unsafe extern "C" fn(*mut c_void, *mut PwProperties, usize) -> *mut PwContext,
    pub pw_context_connect:
        unsafe extern "C" fn(*mut PwContext, *mut PwProperties, usize) -> *mut PwCore,
    pub pw_context_destroy: unsafe extern "C" fn(*mut PwContext),
    pub pw_properties_new: unsafe extern "C" fn(*const c_char, ...) -> *mut PwProperties,
    pub pw_properties_set:
        unsafe extern "C" fn(*mut PwProperties, *const c_char, *const c_char) -> c_int,
    pub pw_properties_free: unsafe extern "C" fn(*mut PwProperties),
    pub pw_stream_new: unsafe extern "C" fn(
        *mut PwCore,
        *const c_char,
        *mut PwProperties,
    ) -> *mut PwStream,
    pub pw_stream_new_simple: unsafe extern "C" fn(
        *mut c_void,
        *const c_char,
        *mut PwProperties,
        *const PwStreamEvents,
        *mut c_void,
    ) -> *mut PwStream,
    pub pw_stream_destroy: unsafe extern "C" fn(*mut PwStream),
    pub pw_stream_add_listener: unsafe extern "C" fn(
        *mut PwStream,
        *mut SpaHook,
        *const PwStreamEvents,
        *mut c_void,
    ),
    pub pw_stream_connect: unsafe extern "C" fn(
        *mut PwStream,
        c_int,
        u32,
        u32,
        *const *const SpaPod,
        u32,
    ) -> c_int,
    pub pw_stream_dequeue_buffer: unsafe extern "C" fn(*mut PwStream) -> *mut PwBuffer,
    pub pw_stream_queue_buffer: unsafe extern "C" fn(*mut PwStream, *mut PwBuffer) -> c_int,
    pub pw_stream_get_time_n: unsafe extern "C" fn(*mut PwStream, *mut PwTime, usize) -> c_int,
    pub pw_stream_get_nsec: unsafe extern "C" fn(*mut PwStream) -> u64,
    pub pw_stream_set_active: unsafe extern "C" fn(*mut PwStream, bool) -> c_int,
    pub pw_stream_get_state: unsafe extern "C" fn(*mut PwStream, *mut *const c_char) -> c_int,
}

// SAFETY: only plain function pointers to a thread-safe system library.
unsafe impl Send for PwApi {}
unsafe impl Sync for PwApi {}

static API: OnceLock<Result<PwApi, String>> = OnceLock::new();

pub fn api() -> Result<&'static PwApi, String> {
    API.get_or_init(load).as_ref().map_err(|e| e.clone())
}

unsafe fn sym<T: Copy>(handle: *mut c_void, name: &str) -> Result<T, String> {
    let cname = CString::new(name).unwrap();
    let ptr = libc::dlsym(handle, cname.as_ptr());
    if ptr.is_null() {
        return Err(format!("PipeWire symbol {name} not found"));
    }
    Ok(std::mem::transmute_copy(&ptr))
}

fn load() -> Result<PwApi, String> {
    let name = CString::new("libpipewire-0.3.so.0").unwrap();
    // SAFETY: dlopen of a system library; handle is checked for null.
    let handle = unsafe { libc::dlopen(name.as_ptr(), libc::RTLD_NOW | libc::RTLD_LOCAL) };
    if handle.is_null() {
        return Err("libpipewire-0.3.so.0 could not be loaded (is PipeWire installed?)".to_string());
    }
    macro_rules! load {
        ($field:ident) => {
            unsafe { sym(handle, stringify!($field)) }?
        };
    }
    Ok(PwApi {
        pw_init: load!(pw_init),
        pw_main_loop_new: load!(pw_main_loop_new),
        pw_main_loop_get_loop: load!(pw_main_loop_get_loop),
        pw_main_loop_run: load!(pw_main_loop_run),
        pw_main_loop_quit: load!(pw_main_loop_quit),
        pw_main_loop_destroy: load!(pw_main_loop_destroy),
        pw_context_new: load!(pw_context_new),
        pw_context_connect: load!(pw_context_connect),
        pw_context_destroy: load!(pw_context_destroy),
        pw_properties_new: load!(pw_properties_new),
        pw_properties_set: load!(pw_properties_set),
        pw_properties_free: load!(pw_properties_free),
        pw_stream_new: load!(pw_stream_new),
        pw_stream_new_simple: load!(pw_stream_new_simple),
        pw_stream_destroy: load!(pw_stream_destroy),
        pw_stream_add_listener: load!(pw_stream_add_listener),
        pw_stream_connect: load!(pw_stream_connect),
        pw_stream_dequeue_buffer: load!(pw_stream_dequeue_buffer),
        pw_stream_queue_buffer: load!(pw_stream_queue_buffer),
        pw_stream_get_time_n: load!(pw_stream_get_time_n),
        pw_stream_get_nsec: load!(pw_stream_get_nsec),
        pw_stream_set_active: load!(pw_stream_set_active),
        pw_stream_get_state: load!(pw_stream_get_state),
    })
}

// Initialise PipeWire's global state once. `pw_init` is safe to call multiple
// times and is required before any other pw_* call.
pub fn init() -> Result<&'static PwApi, String> {
    let api = api()?;
    static INIT: OnceLock<()> = OnceLock::new();
    INIT.get_or_init(|| unsafe {
        let mut argc: c_int = 0;
        let mut argv: *mut *mut c_char = std::ptr::null_mut();
        (api.pw_init)(&mut argc, &mut argv);
    });
    Ok(api)
}

/// Create a `pw_properties` object from key/value pairs. Ownership is
/// transferred to the function receiving the returned pointer.
pub fn make_properties(api: &PwApi, pairs: &[(&str, &str)]) -> *mut PwProperties {
    unsafe {
        let props = (api.pw_properties_new)(std::ptr::null::<c_char>());
        if props.is_null() {
            return props;
        }
        for (k, v) in pairs {
            let ck = CString::new(*k).unwrap();
            let cv = CString::new(*v).unwrap_or_else(|_| CString::new("").unwrap());
            (api.pw_properties_set)(props, ck.as_ptr(), cv.as_ptr());
        }
        props
    }
}

pub fn stream_state_name(state: c_int) -> &'static str {
    match state {
        PW_STREAM_STATE_ERROR => "error",
        PW_STREAM_STATE_UNCONNECTED => "unconnected",
        PW_STREAM_STATE_CONNECTING => "connecting",
        PW_STREAM_STATE_PAUSED => "paused",
        PW_STREAM_STATE_STREAMING => "streaming",
        _ => "unknown",
    }
}

// ---------------------------------------------------------------------------
// SPA POD builders (audio/raw F32_LE, interleaved)
// ---------------------------------------------------------------------------

fn push_u32(buf: &mut Vec<u8>, v: u32) {
    buf.extend_from_slice(&v.to_le_bytes());
}

fn pad_to_8(buf: &mut Vec<u8>) {
    while buf.len() % 8 != 0 {
        buf.push(0);
    }
}

fn push_pod_id(buf: &mut Vec<u8>, value: u32) {
    // struct spa_pod_id { pod{4, SPA_TYPE_Id}, value, pad }
    push_u32(buf, 4); // body size
    push_u32(buf, 3); // SPA_TYPE_Id
    push_u32(buf, value);
    push_u32(buf, 0);
}

fn push_pod_int(buf: &mut Vec<u8>, value: i32) {
    push_u32(buf, 4);
    push_u32(buf, 4); // SPA_TYPE_Int
    push_u32(buf, value as u32);
    push_u32(buf, 0);
}

fn push_prop_id(buf: &mut Vec<u8>, key: u32, value: u32) {
    push_u32(buf, key);
    push_u32(buf, 0);
    push_pod_id(buf, value);
}

fn push_prop_int(buf: &mut Vec<u8>, key: u32, value: i32) {
    push_u32(buf, key);
    push_u32(buf, 0);
    push_pod_int(buf, value);
}

fn push_prop_position(buf: &mut Vec<u8>, key: u32, positions: &[u32]) {
    push_u32(buf, key);
    push_u32(buf, 0);
    // Array pod: pod header, child pod {4, SPA_TYPE_Id}, values, pad
    let body = 8 + positions.len() * 4;
    push_u32(buf, body as u32);
    push_u32(buf, 13); // SPA_TYPE_Array
    push_u32(buf, 4); // child size
    push_u32(buf, 3); // child type SPA_TYPE_Id
    for p in positions {
        push_u32(buf, *p);
    }
    pad_to_8(buf);
}

/// Build an `EnumFormat` SPA POD for interleaved 32-bit float audio at the
/// given rate and channel count. The returned vector is 8-byte aligned and
/// valid for the lifetime of the borrow passed to `pw_stream_connect`.
pub fn build_audio_format_pod(rate: u32, channels: u32) -> Vec<u64> {
    // Audio channel positions (spa_audio_channel values).
    const FL: u32 = 3;
    const FR: u32 = 4;
    const FC: u32 = 5;
    const LFE: u32 = 6;
    const SL: u32 = 7;
    const SR: u32 = 8;
    const RL: u32 = 12;
    const RR: u32 = 13;
    const MONO: u32 = 2;
    const AUX0: u32 = 4096;

    let mut props: Vec<u8> = Vec::new();
    push_prop_id(&mut props, 1, 1); // mediaType = audio
    push_prop_id(&mut props, 2, 1); // mediaSubtype = raw
    push_prop_id(&mut props, 0x10001, 283); // AUDIO_format = F32_LE
    push_prop_int(&mut props, 0x10003, rate as i32); // AUDIO_rate
    push_prop_int(&mut props, 0x10004, channels as i32); // AUDIO_channels

    let mut positions: Vec<u32> = match channels {
        1 => vec![MONO],
        2 => vec![FL, FR],
        3 => vec![FL, FR, LFE],
        4 => vec![FL, FR, RL, RR],
        5 => vec![FL, FR, RL, RR, FC],
        6 => vec![FL, FR, FC, LFE, RL, RR],
        7 => vec![FL, FR, FC, LFE, RL, RR, SL],
        8 => vec![FL, FR, FC, LFE, RL, RR, SL, SR],
        n => {
            let mut v = vec![FL, FR];
            for i in 2..n {
                v.push(AUX0 + (i - 2));
            }
            v
        }
    };
    positions.truncate(channels as usize);
    push_prop_position(&mut props, 0x10005, &positions); // AUDIO_position

    let mut bytes: Vec<u8> = Vec::with_capacity(16 + props.len());
    // Outer pod: size = 8 (object body) + props, type = SPA_TYPE_Object (15)
    push_u32(&mut bytes, (8 + props.len()) as u32);
    push_u32(&mut bytes, 15);
    // Object body: type = SPA_TYPE_OBJECT_Format (0x40003), id = SPA_PARAM_EnumFormat (3)
    push_u32(&mut bytes, 0x0004_0003);
    push_u32(&mut bytes, 3);
    bytes.extend_from_slice(&props);
    while bytes.len() % 8 != 0 {
        bytes.push(0);
    }
    let mut words = vec![0u64; bytes.len() / 8];
    // SAFETY: lengths are multiples of 8 and the destination is aligned.
    unsafe {
        std::ptr::copy_nonoverlapping(bytes.as_ptr(), words.as_mut_ptr() as *mut u8, bytes.len());
    }
    words
}

/// Get a C string's lossy copy from a nullable pointer (for callbacks).
pub unsafe fn cstr_opt(p: *const c_char) -> Option<String> {
    if p.is_null() {
        None
    } else {
        Some(CStr::from_ptr(p).to_string_lossy().to_string())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ffi_struct_layouts_match_c_abi() {
        assert_eq!(std::mem::size_of::<PwStreamEvents>(), 96);
        assert_eq!(std::mem::offset_of!(PwStreamEvents, version), 0);
        assert_eq!(std::mem::offset_of!(PwStreamEvents, destroy), 8);
        assert_eq!(std::mem::offset_of!(PwStreamEvents, state_changed), 16);
        assert_eq!(std::mem::offset_of!(PwStreamEvents, process), 64);
        assert_eq!(std::mem::offset_of!(PwStreamEvents, trigger_done), 88);
        assert_eq!(std::mem::size_of::<SpaHook>(), 48);
        assert_eq!(std::mem::size_of::<PwTime>(), 64);
        assert_eq!(std::mem::size_of::<PwBuffer>(), 40);
        assert_eq!(std::mem::offset_of!(PwBuffer, requested), 24);
        assert_eq!(std::mem::size_of::<SpaBuffer>(), 24);
        assert_eq!(std::mem::size_of::<SpaData>(), 40);
        assert_eq!(std::mem::size_of::<SpaChunk>(), 16);
    }

    #[test]
    fn format_pod_matches_spa_layout_for_stereo_48k() {
        let words = build_audio_format_pod(48_000, 2);
        let mut bytes = Vec::new();
        for w in &words {
            bytes.extend_from_slice(&w.to_le_bytes());
        }
        let hex: Vec<String> = bytes.iter().map(|b| format!("{b:02x}")).collect();
        let expected = "a0 00 00 00 0f 00 00 00 03 00 04 00 03 00 00 00 01 00 00 00 00 00 00 00 04 00 00 00 03 00 00 00 01 00 00 00 00 00 00 00 02 00 00 00 00 00 00 00 04 00 00 00 03 00 00 00 01 00 00 00 00 00 00 00 01 00 01 00 00 00 00 00 04 00 00 00 03 00 00 00 1b 01 00 00 00 00 00 00 03 00 01 00 00 00 00 00 04 00 00 00 04 00 00 00 80 bb 00 00 00 00 00 00 04 00 01 00 00 00 00 00 04 00 00 00 04 00 00 00 02 00 00 00 00 00 00 00 05 00 01 00 00 00 00 00 10 00 00 00 0d 00 00 00 04 00 00 00 03 00 00 00 03 00 00 00 04 00 00 00";
        assert_eq!(hex.join(" "), expected);
    }
}
