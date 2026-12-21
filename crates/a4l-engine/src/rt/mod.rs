//! Real-time safe building blocks: lock-free ring buffers, Rubato-based
//! adaptive resampling and the routing processor.
//!
//! Everything reachable from an audio callback is allocated and prepared when
//! the engine starts. The callback path performs no heap allocation, no file
//! or disk access and takes no blocking locks.

pub mod processor;
pub mod resampler;
pub mod ring;

pub use processor::*;
pub use resampler::*;
pub use ring::*;
