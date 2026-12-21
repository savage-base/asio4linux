//! Host information, optimisation audit and diagnostic report models.

use crate::config::{EngineConfig, Preferences};
use crate::device::{BackendInfo, DeviceList};
use crate::telemetry::{EngineTelemetry, XrunEvent};
use crate::validation::ValidationReport;
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct ComponentStatus {
    pub name: String,
    pub installed: bool,
    pub version: Option<String>,
    pub running: bool,
    pub detail: Option<String>,
}

/// Static daemon and host information.
#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct SystemOverview {
    pub app_name: String,
    pub app_version: String,
    pub protocol_version: u32,
    pub daemon_pid: u32,
    pub daemon_started_at: String,
    pub hostname: String,
    pub os_name: String,
    pub os_version: String,
    pub os_id: String,
    pub os_like: String,
    pub kernel_version: String,
    pub kernel_release: String,
    pub architecture: String,
    pub config_dir: String,
    pub profiles_dir: String,
    pub exports_dir: String,
    pub socket_path: String,
    pub backends: Vec<BackendInfo>,
    pub pipewire: ComponentStatus,
    pub alsa: ComponentStatus,
    pub jack: ComponentStatus,
    pub rtkit: ComponentStatus,
    pub init_system: String,
    pub systemd_user: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AuditStatus {
    Pass,
    Warn,
    Fail,
    Info,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Privilege {
    None,
    User,
    Root,
}

/// One recommendation produced by the optimisation assistant.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AuditCheck {
    pub id: String,
    pub title: String,
    pub category: String,
    pub status: AuditStatus,
    pub detail: String,
    pub recommendation: String,
    /// True when the ASIO4LINUX daemon can apply the change itself, at user
    /// privilege, without touching system-wide configuration.
    pub can_apply: bool,
    /// Action identifier understood by the `audit.apply` RPC method.
    pub apply_action: Option<String>,
    /// Command a user can run manually for changes that need root. The daemon
    /// never executes these automatically.
    pub command: Option<String>,
    pub privilege: Privilege,
    /// Contribution to the optimisation score (0 = informational only).
    pub weight: u32,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct OptimizationAudit {
    pub generated_at: String,
    /// 0-100 score over all weighted checks.
    pub score: u32,
    pub checks: Vec<AuditCheck>,
    pub summary: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AuditApplyResult {
    pub ok: bool,
    pub action: String,
    pub message: String,
}

/// Exportable diagnostic report.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DiagnosticReport {
    pub generated_at: String,
    pub overview: SystemOverview,
    pub devices: DeviceList,
    pub telemetry: EngineTelemetry,
    pub config: EngineConfig,
    pub validation: ValidationReport,
    pub audit: OptimizationAudit,
    pub xruns: Vec<XrunEvent>,
    pub engine_errors: Vec<String>,
    pub preferences: Preferences,
    /// Human readable Markdown rendering of the full report.
    pub markdown: String,
}
