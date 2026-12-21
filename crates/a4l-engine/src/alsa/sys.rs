//! Minimal ALSA (libasound) FFI loaded at runtime with `dlopen`.
//!
//! ASIO4LINUX does not need ALSA development headers or `pkg-config` at build
//! time. The runtime library (`libasound.so.2`, present on every supported
//! distribution) is opened once and the required C functions are resolved by
//! name. All constants below match ALSA's stable public ABI (`alsa/pcm.h`).

#![allow(non_snake_case, dead_code)]

use std::ffi::{c_char, c_int, c_uint, c_ulong, c_void, CStr, CString};
use std::sync::OnceLock;

pub const SND_PCM_STREAM_PLAYBACK: c_int = 0;
pub const SND_PCM_STREAM_CAPTURE: c_int = 1;
pub const SND_PCM_ACCESS_RW_INTERLEAVED: c_int = 3;
pub const SND_PCM_FORMAT_S16_LE: c_int = 2;
pub const SND_PCM_FORMAT_S24_LE: c_int = 6;
pub const SND_PCM_FORMAT_S32_LE: c_int = 10;
pub const SND_PCM_FORMAT_FLOAT_LE: c_int = 14;
pub const SND_PCM_NONBLOCK: c_int = 1;

pub const SND_PCM_STATE_OPEN: c_int = 0;
pub const SND_PCM_STATE_SETUP: c_int = 1;
pub const SND_PCM_STATE_PREPARED: c_int = 2;
pub const SND_PCM_STATE_RUNNING: c_int = 3;
pub const SND_PCM_STATE_XRUN: c_int = 4;
pub const SND_PCM_STATE_SUSPENDED: c_int = 7;
pub const SND_PCM_STATE_DISCONNECTED: c_int = 8;

pub type SndPcm = c_void;
pub type SndPcmHwParams = c_void;
pub type SndPcmSwParams = c_void;
pub type SndPcmUframes = c_ulong;
pub type SndPcmSframes = libc::c_long;

// The API struct is written out explicitly: it is long but mechanical, and the
// loader fails cleanly with the missing symbol name if an ABI ever changes.
pub struct AlsaApi {
    pub snd_strerror: unsafe extern "C" fn(c_int) -> *const c_char,
    pub snd_asoundlib_version: unsafe extern "C" fn() -> *const c_char,
    pub snd_device_name_hint: unsafe extern "C" fn(c_int, *const c_char, *mut *mut *mut c_void) -> c_int,
    pub snd_device_name_get_hint: unsafe extern "C" fn(*const c_void, *const c_char) -> *mut c_char,
    pub snd_device_name_free_hint: unsafe extern "C" fn(*mut *mut c_void) -> c_int,

    pub snd_pcm_open: unsafe extern "C" fn(*mut *mut SndPcm, *const c_char, c_int, c_int) -> c_int,
    pub snd_pcm_close: unsafe extern "C" fn(*mut SndPcm) -> c_int,
    pub snd_pcm_hw_params_malloc: unsafe extern "C" fn(*mut *mut SndPcmHwParams) -> c_int,
    pub snd_pcm_hw_params_free: unsafe extern "C" fn(*mut SndPcmHwParams) -> c_void,
    pub snd_pcm_hw_params_any: unsafe extern "C" fn(*mut SndPcm, *mut SndPcmHwParams) -> c_int,
    pub snd_pcm_hw_params_set_access: unsafe extern "C" fn(*mut SndPcm, *mut SndPcmHwParams, c_int) -> c_int,
    pub snd_pcm_hw_params_test_format: unsafe extern "C" fn(*mut SndPcm, *mut SndPcmHwParams, c_int) -> c_int,
    pub snd_pcm_hw_params_set_format: unsafe extern "C" fn(*mut SndPcm, *mut SndPcmHwParams, c_int) -> c_int,
    pub snd_pcm_hw_params_set_channels: unsafe extern "C" fn(*mut SndPcm, *mut SndPcmHwParams, c_uint) -> c_int,
    pub snd_pcm_hw_params_get_channels_min: unsafe extern "C" fn(*const SndPcmHwParams, *mut c_uint) -> c_int,
    pub snd_pcm_hw_params_get_channels_max: unsafe extern "C" fn(*const SndPcmHwParams, *mut c_uint) -> c_int,
    pub snd_pcm_hw_params_test_rate: unsafe extern "C" fn(*mut SndPcm, *mut SndPcmHwParams, c_uint, c_int) -> c_int,
    pub snd_pcm_hw_params_set_rate: unsafe extern "C" fn(*mut SndPcm, *mut SndPcmHwParams, c_uint, c_int) -> c_int,
    pub snd_pcm_hw_params_get_rate: unsafe extern "C" fn(*const SndPcmHwParams, *mut c_uint, *mut c_int) -> c_int,
    pub snd_pcm_hw_params_test_period_size: unsafe extern "C" fn(*mut SndPcm, *mut SndPcmHwParams, SndPcmUframes, c_int) -> c_int,
    pub snd_pcm_hw_params_set_period_size: unsafe extern "C" fn(*mut SndPcm, *mut SndPcmHwParams, SndPcmUframes, c_int) -> c_int,
    pub snd_pcm_hw_params_get_period_size: unsafe extern "C" fn(*const SndPcmHwParams, *mut SndPcmUframes, *mut c_int) -> c_int,
    pub snd_pcm_hw_params_set_periods: unsafe extern "C" fn(*mut SndPcm, *mut SndPcmHwParams, c_uint, c_int) -> c_int,
    pub snd_pcm_hw_params_get_periods: unsafe extern "C" fn(*const SndPcmHwParams, *mut c_uint, *mut c_int) -> c_int,
    pub snd_pcm_hw_params_set_buffer_size: unsafe extern "C" fn(*mut SndPcm, *mut SndPcmHwParams, SndPcmUframes) -> c_int,
    pub snd_pcm_hw_params_get_buffer_size: unsafe extern "C" fn(*const SndPcmHwParams, *mut SndPcmUframes) -> c_int,
    pub snd_pcm_hw_params: unsafe extern "C" fn(*mut SndPcm, *mut SndPcmHwParams) -> c_int,
    pub snd_pcm_hw_params_current: unsafe extern "C" fn(*mut SndPcm, *mut SndPcmHwParams) -> c_int,

    pub snd_pcm_sw_params_malloc: unsafe extern "C" fn(*mut *mut SndPcmSwParams) -> c_int,
    pub snd_pcm_sw_params_free: unsafe extern "C" fn(*mut SndPcmSwParams) -> c_void,
    pub snd_pcm_sw_params_current: unsafe extern "C" fn(*mut SndPcm, *mut SndPcmSwParams) -> c_int,
    pub snd_pcm_sw_params_set_start_threshold: unsafe extern "C" fn(*mut SndPcm, *mut SndPcmSwParams, SndPcmUframes) -> c_int,
    pub snd_pcm_sw_params_set_avail_min: unsafe extern "C" fn(*mut SndPcm, *mut SndPcmSwParams, SndPcmUframes) -> c_int,
    pub snd_pcm_sw_params: unsafe extern "C" fn(*mut SndPcm, *mut SndPcmSwParams) -> c_int,

    pub snd_pcm_prepare: unsafe extern "C" fn(*mut SndPcm) -> c_int,
    pub snd_pcm_start: unsafe extern "C" fn(*mut SndPcm) -> c_int,
    pub snd_pcm_drop: unsafe extern "C" fn(*mut SndPcm) -> c_int,
    pub snd_pcm_delay: unsafe extern "C" fn(*mut SndPcm, *mut SndPcmSframes) -> c_int,
    pub snd_pcm_avail_update: unsafe extern "C" fn(*mut SndPcm) -> SndPcmSframes,
    pub snd_pcm_writei: unsafe extern "C" fn(*mut SndPcm, *const c_void, SndPcmUframes) -> SndPcmSframes,
    pub snd_pcm_readi: unsafe extern "C" fn(*mut SndPcm, *mut c_void, SndPcmUframes) -> SndPcmSframes,
    pub snd_pcm_wait: unsafe extern "C" fn(*mut SndPcm, c_int) -> c_int,
    pub snd_pcm_recover: unsafe extern "C" fn(*mut SndPcm, c_int, c_int) -> c_int,
    pub snd_pcm_state: unsafe extern "C" fn(*mut SndPcm) -> c_int,
}

// SAFETY: the struct only contains plain function pointers into a thread-safe
// system C library.
unsafe impl Send for AlsaApi {}
unsafe impl Sync for AlsaApi {}

static API: OnceLock<Result<AlsaApi, String>> = OnceLock::new();

/// Load libasound once. Returns a static reference or the dlopen/dlsym error.
pub fn api() -> Result<&'static AlsaApi, String> {
    API.get_or_init(load)
        .as_ref()
        .map_err(|e| e.clone())
}

unsafe fn sym<T: Copy>(handle: *mut c_void, name: &[u8]) -> Result<T, String> {
    let ptr = libc::dlsym(handle, name.as_ptr() as *const c_char);
    if ptr.is_null() {
        let err = libc::dlerror();
        let msg = if err.is_null() {
            format!("symbol {} not found", String::from_utf8_lossy(&name[..name.len() - 1]))
        } else {
            CStr::from_ptr(err).to_string_lossy().to_string()
        };
        return Err(msg);
    }
    Ok(std::mem::transmute_copy(&ptr))
}

fn load() -> Result<AlsaApi, String> {
    let name = CString::new("libasound.so.2").unwrap();
    // SAFETY: dlopen of a system library; handle is checked for null.
    let handle = unsafe { libc::dlopen(name.as_ptr(), libc::RTLD_NOW | libc::RTLD_LOCAL) };
    if handle.is_null() {
        return Err("libasound.so.2 could not be loaded (is ALSA installed?)".to_string());
    }
    macro_rules! load {
        ($field:ident) => {
            unsafe { sym(handle, concat!(stringify!($field), "\0").as_bytes()) }?
        };
    }
    Ok(AlsaApi {
        snd_strerror: load!(snd_strerror),
        snd_asoundlib_version: load!(snd_asoundlib_version),
        snd_device_name_hint: load!(snd_device_name_hint),
        snd_device_name_get_hint: load!(snd_device_name_get_hint),
        snd_device_name_free_hint: load!(snd_device_name_free_hint),
        snd_pcm_open: load!(snd_pcm_open),
        snd_pcm_close: load!(snd_pcm_close),
        snd_pcm_hw_params_malloc: load!(snd_pcm_hw_params_malloc),
        snd_pcm_hw_params_free: load!(snd_pcm_hw_params_free),
        snd_pcm_hw_params_any: load!(snd_pcm_hw_params_any),
        snd_pcm_hw_params_set_access: load!(snd_pcm_hw_params_set_access),
        snd_pcm_hw_params_test_format: load!(snd_pcm_hw_params_test_format),
        snd_pcm_hw_params_set_format: load!(snd_pcm_hw_params_set_format),
        snd_pcm_hw_params_set_channels: load!(snd_pcm_hw_params_set_channels),
        snd_pcm_hw_params_get_channels_min: load!(snd_pcm_hw_params_get_channels_min),
        snd_pcm_hw_params_get_channels_max: load!(snd_pcm_hw_params_get_channels_max),
        snd_pcm_hw_params_test_rate: load!(snd_pcm_hw_params_test_rate),
        snd_pcm_hw_params_set_rate: load!(snd_pcm_hw_params_set_rate),
        snd_pcm_hw_params_get_rate: load!(snd_pcm_hw_params_get_rate),
        snd_pcm_hw_params_test_period_size: load!(snd_pcm_hw_params_test_period_size),
        snd_pcm_hw_params_set_period_size: load!(snd_pcm_hw_params_set_period_size),
        snd_pcm_hw_params_get_period_size: load!(snd_pcm_hw_params_get_period_size),
        snd_pcm_hw_params_set_periods: load!(snd_pcm_hw_params_set_periods),
        snd_pcm_hw_params_get_periods: load!(snd_pcm_hw_params_get_periods),
        snd_pcm_hw_params_set_buffer_size: load!(snd_pcm_hw_params_set_buffer_size),
        snd_pcm_hw_params_get_buffer_size: load!(snd_pcm_hw_params_get_buffer_size),
        snd_pcm_hw_params: load!(snd_pcm_hw_params),
        snd_pcm_hw_params_current: load!(snd_pcm_hw_params_current),
        snd_pcm_sw_params_malloc: load!(snd_pcm_sw_params_malloc),
        snd_pcm_sw_params_free: load!(snd_pcm_sw_params_free),
        snd_pcm_sw_params_current: load!(snd_pcm_sw_params_current),
        snd_pcm_sw_params_set_start_threshold: load!(snd_pcm_sw_params_set_start_threshold),
        snd_pcm_sw_params_set_avail_min: load!(snd_pcm_sw_params_set_avail_min),
        snd_pcm_sw_params: load!(snd_pcm_sw_params),
        snd_pcm_prepare: load!(snd_pcm_prepare),
        snd_pcm_start: load!(snd_pcm_start),
        snd_pcm_drop: load!(snd_pcm_drop),
        snd_pcm_delay: load!(snd_pcm_delay),
        snd_pcm_avail_update: load!(snd_pcm_avail_update),
        snd_pcm_writei: load!(snd_pcm_writei),
        snd_pcm_readi: load!(snd_pcm_readi),
        snd_pcm_wait: load!(snd_pcm_wait),
        snd_pcm_recover: load!(snd_pcm_recover),
        snd_pcm_state: load!(snd_pcm_state),
    })
}

impl AlsaApi {
    pub fn err_str(&self, code: c_int) -> String {
        // SAFETY: snd_strerror returns a static string for any int.
        unsafe {
            let p = (self.snd_strerror)(code);
            if p.is_null() {
                format!("ALSA error {code}")
            } else {
                CStr::from_ptr(p).to_string_lossy().to_string()
            }
        }
    }

    pub fn version(&self) -> String {
        // SAFETY: static string from libasound.
        unsafe {
            let p = (self.snd_asoundlib_version)();
            if p.is_null() {
                "unknown".to_string()
            } else {
                CStr::from_ptr(p).to_string_lossy().to_string()
            }
        }
    }

    /// Query a device hint string ("NAME", "DESC", "IOID"). Caller must free
    /// the returned string with libc::free.
    pub unsafe fn hint_string(&self, hint: *const c_void, key: &[u8]) -> Option<String> {
        let p = (self.snd_device_name_get_hint)(hint, key.as_ptr() as *const c_char);
        if p.is_null() {
            return None;
        }
        let s = CStr::from_ptr(p).to_string_lossy().to_string();
        libc::free(p as *mut c_void);
        Some(s)
    }
}
