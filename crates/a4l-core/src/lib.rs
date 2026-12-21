//! ASIO4LINUX shared core.
//!
//! This crate is deliberately free of hardware access and async runtimes. It
//! defines the data model shared by the Rust audio engine daemon and every
//! control client (currently the Tauri desktop application).

pub mod config;
pub mod device;
pub mod diagnostics;
pub mod paths;
pub mod profile;
pub mod protocol;
pub mod routing;
pub mod system;
pub mod telemetry;
pub mod validation;

pub use config::*;
pub use device::*;
pub use diagnostics::*;
pub use paths::*;
pub use profile::*;
pub use protocol::*;
pub use routing::*;
pub use system::*;
pub use telemetry::*;
pub use validation::*;

/// Human readable application version.
pub const APP_NAME: &str = "ASIO4LINUX";
pub const APP_VERSION: &str = env!("CARGO_PKG_VERSION");
/// Wire protocol version. Bumped only on breaking protocol changes.
pub const PROTOCOL_VERSION: u32 = 1;
/// All standard sample rates offered by the engine.
pub const STANDARD_SAMPLE_RATES: [u32; 6] = [44_100, 48_000, 88_200, 96_000, 176_400, 192_000];
/// All standard processing block sizes offered by the engine.
pub const STANDARD_BUFFER_FRAMES: [u32; 8] = [16, 32, 64, 128, 256, 512, 1024, 2048];
/// Standard number of hardware periods selectable by the user.
pub const STANDARD_PERIODS: [u32; 3] = [2, 3, 4];
