//! Configuration profiles.

use crate::config::EngineConfig;
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Profile {
    pub id: String,
    pub name: String,
    #[serde(default)]
    pub description: String,
    /// Built-in profiles are generated from templates and cannot be edited or
    /// deleted, but can be applied, exported or duplicated.
    #[serde(default)]
    pub builtin: bool,
    /// RFC 3339 timestamps.
    #[serde(default)]
    pub created_at: String,
    #[serde(default)]
    pub updated_at: String,
    pub config: EngineConfig,
}

/// Portable wrapper used for export / import. `format_version` allows future
/// migrations while keeping old files readable.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ProfileFile {
    pub format: String,
    pub format_version: u32,
    pub profile: Profile,
}

pub const PROFILE_FORMAT: &str = "asio4linux-profile";
pub const PROFILE_FORMAT_VERSION: u32 = 1;

impl ProfileFile {
    pub fn new(profile: Profile) -> Self {
        Self {
            format: PROFILE_FORMAT.to_string(),
            format_version: PROFILE_FORMAT_VERSION,
            profile,
        }
    }
}
