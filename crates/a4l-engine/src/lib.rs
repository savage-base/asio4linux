//! ASIO4LINUX engine library: backend discovery, native audio engines, the
//! real-time routing core and the daemon control plane.

pub use a4l_core::{config, device, paths, profile, protocol, routing, system, telemetry, validation};

pub mod alsa;
pub mod audit;
pub mod backend_workers;
pub mod client;
pub mod daemon;
pub mod dbus;
pub mod diagnostics;
pub mod engine;
pub mod jack;
pub mod pipewire;
pub mod profiles;
pub mod realtime;
pub mod rt;
pub mod server;

pub use engine::{EngineController, EngineError};
