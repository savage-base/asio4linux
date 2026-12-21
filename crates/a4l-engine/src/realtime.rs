//! Real-time scheduling helpers: RTKit over D-Bus, with a direct
//! `sched_setscheduler(SCHED_FIFO)` fallback. The engine never requires root.

use crate::telemetry::RealtimeStatus;

const RTKIT_DEST: &str = "org.freedesktop.RealtimeKit1";
const RTKIT_PATH: &str = "/org/freedesktop/RealtimeKit1";
const RTKIT_IFACE: &str = "org.freedesktop.RealtimeKit1";

/// Ask RTKit whether it owns its well-known system bus name. The blocking
/// D-Bus call runs on a short-lived helper thread so this function is safe to
/// call from inside a Tokio runtime as well as from worker threads.
pub fn rtkit_available() -> bool {
    std::thread::Builder::new()
        .name("a4l-rtkit-probe".to_string())
        .spawn(rtkit_available_blocking)
        .ok()
        .and_then(|h| h.join().ok())
        .unwrap_or(false)
}

fn rtkit_available_blocking() -> bool {
    let Ok(conn) = zbus::blocking::Connection::system() else {
        return false;
    };
    let reply = conn.call_method(
        Some("org.freedesktop.DBus"),
        "/org/freedesktop/DBus",
        Some("org.freedesktop.DBus"),
        "NameHasOwner",
        &(RTKIT_DEST,),
    );
    match reply {
        Ok(msg) => msg.body().deserialize::<bool>().unwrap_or(false),
        Err(_) => false,
    }
}

/// Ask RTKit to promote the *calling thread* to SCHED_FIFO. Must be called
/// from the thread that will run the audio callback, because RTKit operates on
/// the Linux TID passed in the request.
fn call_rtkit(priority: i32) -> Result<(), String> {
    let tid = unsafe { libc::syscall(libc::SYS_gettid) };
    if tid <= 0 {
        return Err("could not determine thread id".to_string());
    }
    let conn = zbus::blocking::Connection::system().map_err(|e| format!("system bus unavailable: {e}"))?;
    let reply = conn.call_method(Some(RTKIT_DEST), RTKIT_PATH, Some(RTKIT_IFACE), "MakeThreadRealtime", &(tid as u64, priority.clamp(1, 99) as u32));
    match reply {
        Ok(msg) => {
            // An empty reply body on success; a D-Bus error is returned as Err.
            let _ = msg.body().deserialize::<()>();
            Ok(())
        }
        Err(e) => Err(e.to_string()),
    }
}

fn direct_setscheduler(priority: i32) -> Result<(), String> {
    let param = libc::sched_param {
        sched_priority: priority.clamp(1, 99),
    };
    // SAFETY: sched_setscheduler(0, ...) affects the calling thread on Linux
    // when pid == 0, which is exactly what we want.
    let rc = unsafe { libc::sched_setscheduler(0, libc::SCHED_FIFO, &param) };
    if rc == 0 {
        Ok(())
    } else {
        Err(std::io::Error::last_os_error().to_string())
    }
}

fn current_policy() -> (String, i32) {
    // SAFETY: plain libc queries on the calling thread.
    let policy = unsafe { libc::sched_getscheduler(0) } & !0x4000_0000;
    let mut param = libc::sched_param { sched_priority: 0 };
    let rc = unsafe { libc::sched_getparam(0, &mut param) };
    let name = match policy {
        libc::SCHED_FIFO => "SCHED_FIFO",
        libc::SCHED_RR => "SCHED_RR",
        libc::SCHED_OTHER => "SCHED_OTHER",
        libc::SCHED_BATCH => "SCHED_BATCH",
        libc::SCHED_IDLE => "SCHED_IDLE",
        _ => "UNKNOWN",
    };
    (name.to_string(), if rc == 0 { param.sched_priority } else { 0 })
}

/// Promote the calling thread and return a complete, honest status report.
///
/// Order of attempts:
/// 1. RTKit (`MakeThreadRealtime`) when `request_rtkit` is true,
/// 2. direct `SCHED_FIFO` (works when the user has CAP_SYS_NICE or an
///    RLIMIT_RTPRIO allowance, e.g. via limits.conf),
/// 3. stay on the standard scheduler and explain why.
pub fn promote_current_thread(request_rtkit: bool, priority: i32) -> RealtimeStatus {
    let priority = priority.clamp(1, 99);
    let rtkit = rtkit_available();
    let mut notes: Vec<String> = Vec::new();

    if request_rtkit {
        if rtkit {
            match call_rtkit(priority) {
                Ok(()) => {
                    let (policy, prio) = current_policy();
                    return RealtimeStatus {
                        rtkit_available: true,
                        active: prio > 0,
                        priority: prio,
                        policy,
                        method: "rtkit".to_string(),
                        note: Some("Promoted via RTKit MakeThreadRealtime".to_string()),
                    };
                }
                Err(e) => notes.push(format!("RTKit request failed: {e}")),
            }
        } else {
            notes.push("RTKit is not available on the system bus".to_string());
        }
    }

    match direct_setscheduler(priority) {
        Ok(()) => {
            let (policy, prio) = current_policy();
            let mut note = "Promoted with sched_setscheduler(SCHED_FIFO)".to_string();
            if !notes.is_empty() {
                note.push_str("; ");
                note.push_str(&notes.join("; "));
            }
            RealtimeStatus {
                rtkit_available: rtkit,
                active: policy == "SCHED_FIFO" || policy == "SCHED_RR",
                priority: prio,
                policy,
                method: "sched_setscheduler".to_string(),
                note: Some(note),
            }
        }
        Err(e) => {
            notes.push(format!("sched_setscheduler failed: {e}"));
            let (policy, prio) = current_policy();
            RealtimeStatus {
                rtkit_available: rtkit,
                active: false,
                priority: prio,
                policy,
                method: "none".to_string(),
                note: Some(format!(
                    "Running without real-time priority ({}). Install/enable RTKit or raise RLIMIT_RTPRIO to reduce dropout risk at small buffers.",
                    notes.join("; ")
                )),
            }
        }
    }
}

/// Status for the JACK backend, whose callback thread scheduling is owned by
/// the JACK server. `jack_is_realtime` reports whether the server granted it.
pub fn jack_realtime_status(jack_is_realtime: bool, priority: i32) -> RealtimeStatus {
    RealtimeStatus {
        rtkit_available: rtkit_available(),
        active: jack_is_realtime,
        priority: if jack_is_realtime { priority } else { 0 },
        policy: if jack_is_realtime { "JACK realtime".to_string() } else { "SCHED_OTHER".to_string() },
        method: "jack".to_string(),
        note: Some(if jack_is_realtime {
            "JACK server granted real-time scheduling to the process callback".to_string()
        } else {
            "JACK server did not grant real-time scheduling; check JACK/PipeWire real-time permissions".to_string()
        }),
    }
}
