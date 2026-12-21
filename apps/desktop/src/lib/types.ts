// TypeScript mirror of the ASIO4LINUX wire protocol (a4l-core serde models).
// Field names are snake_case because the Rust models serialize without renaming.

export type Backend = "pipewire" | "alsa" | "jack";
export type DeviceKind = "usb" | "onboard" | "hdmi" | "bluetooth" | "professional" | "virtual" | "other";
export type DeviceStatus = "available" | "busy" | "unavailable" | "disconnected";

export interface BackendInfo {
  backend: Backend;
  available: boolean;
  version: string | null;
  summary: string;
  detail: string | null;
}

export interface PipeWireClockInfo {
  rate: number;
  quantum: number;
  min_quantum: number;
  max_quantum: number;
  allowed_rates: number[];
  forced_rate: number;
  forced_quantum: number;
}

export interface AudioDevice {
  id: string;
  backend: Backend;
  kind: DeviceKind;
  name: string;
  description: string;
  manufacturer: string | null;
  connection: string;
  bus_path: string | null;
  alsa_card: number | null;
  alsa_device: number | null;
  input_channels: number;
  output_channels: number;
  sample_rates: number[];
  input_sample_rates: number[];
  output_sample_rates: number[];
  formats: string[];
  input_formats: string[];
  output_formats: string[];
  buffer_sizes: number[];
  status: DeviceStatus;
  status_detail: string | null;
  current_sample_rate: number | null;
  current_buffer_frames: number | null;
  is_default: boolean;
  duplex: boolean;
  clock_domain: string;
  input_node: string | null;
  output_node: string | null;
  note: string | null;
}

export interface DeviceList {
  devices: AudioDevice[];
  backends: BackendInfo[];
  refreshed_at: string;
  pipewire_clock: PipeWireClockInfo | null;
  default_sink: string | null;
  default_source: string | null;
}

export type VirtualKind = "input" | "output";

export interface VirtualDevice {
  id: string;
  name: string;
  kind: VirtualKind;
  channels: number;
  enabled: boolean;
}

export interface RouteConnection {
  source: string;
  destination: string;
  gain_db: number;
  enabled: boolean;
}

export interface SyncSettings {
  allow_async_aggregation: boolean;
  drift_compensation: boolean;
  max_drift_ppm: number;
  target_fill_percent: number;
  resampler_quality: "fast" | "balanced" | "high";
}

export interface PipeWireSettings {
  manage_clock: boolean;
}

export interface RealtimeSettings {
  request_rtkit: boolean;
  priority: number;
}

export interface EngineConfig {
  backend: Backend;
  input_devices: string[];
  output_devices: string[];
  sample_rate: number;
  buffer_frames: number;
  periods: number;
  channel_names: Record<string, string>;
  routing: { connections: RouteConnection[] };
  virtual_devices: VirtualDevice[];
  sync: SyncSettings;
  pipewire: PipeWireSettings;
  realtime: RealtimeSettings;
}

export interface Preferences {
  auto_start_engine: boolean;
  auto_recover: boolean;
  telemetry_interval_ms: number;
  confirm_restart: boolean;
  xrun_history_limit: number;
}

export interface Profile {
  id: string;
  name: string;
  description: string;
  builtin: boolean;
  created_at: string;
  updated_at: string;
  config: EngineConfig;
}

export type EngineStatus = "stopped" | "starting" | "running" | "stopping" | "error";
export type HealthStatus = "idle" | "healthy" | "degraded" | "critical";

export interface RealtimeStatus {
  rtkit_available: boolean;
  active: boolean;
  priority: number;
  policy: string;
  method: string;
  note: string | null;
}

export type ClockMode = "master" | "async_resampled" | "shared_clock" | "pipewire_graph" | "jack_graph";
export type AggregationMode = "single" | "shared_clock" | "pipewire_graph" | "jack_graph" | "async_resampled" | "timer";

export interface ClockStatus {
  device_id: string;
  device_name: string;
  role: string;
  clock_domain: string;
  mode: ClockMode;
  drift_ppm: number;
  ring_fill_percent: number | null;
  locked: boolean;
  note: string | null;
}

export interface AggregationStatus {
  mode: AggregationMode;
  locked: boolean;
  notes: string[];
}

export interface ChannelMeter {
  id: string;
  name: string;
  device_name: string;
  peak: number;
  rms: number;
  peak_hold: number;
  clipping: boolean;
}

export interface DeviceRef {
  id: string;
  name: string;
}

export interface StreamStatus {
  role: string;
  device_id: string;
  device_name: string;
  channels: number;
  sample_rate: number;
  buffer_frames: number;
  is_master: boolean;
  async_clock: boolean;
  resampled: boolean;
  drift_ppm: number;
  ring_fill_percent: number;
  xruns: number;
  underruns: number;
  overruns: number;
  node_name: string | null;
}

export interface EngineTelemetry {
  status: EngineStatus;
  health: HealthStatus;
  backend: Backend | null;
  active_input_devices: DeviceRef[];
  active_output_devices: DeviceRef[];
  input_channels: number;
  output_channels: number;
  total_sources: number;
  total_destinations: number;
  active_routes: number;
  sample_rate: number | null;
  buffer_frames: number | null;
  periods: number | null;
  estimated_block_ms: number | null;
  estimated_input_latency_ms: number | null;
  estimated_output_latency_ms: number | null;
  estimated_roundtrip_latency_ms: number | null;
  reported_input_latency_ms: number | null;
  reported_output_latency_ms: number | null;
  xruns: number;
  underruns: number;
  overruns: number;
  dropouts: number;
  dsp_load_percent: number;
  cpu_load_percent: number;
  realtime: RealtimeStatus;
  clocks: ClockStatus[];
  aggregation: AggregationStatus;
  input_meters: ChannelMeter[];
  output_meters: ChannelMeter[];
  streams: StreamStatus[];
  last_error: string | null;
  warnings: string[];
  started_at: string | null;
  uptime_secs: number;
  recovering: boolean;
  recovery_attempt: number;
  backend_detail: string | null;
}

export type XrunKind = "xrun" | "underrun" | "overrun" | "dropout" | "disconnect" | "recovery" | "startup" | "engine" | "clock";

export interface XrunEvent {
  seq: number;
  timestamp: string;
  kind: XrunKind;
  device_id: string | null;
  device_name: string | null;
  message: string;
  engine_time_secs: number | null;
}

export type IssueSeverity = "error" | "warning" | "info";

export interface ValidationIssue {
  severity: IssueSeverity;
  code: string;
  message: string;
  field: string | null;
  device_id: string | null;
}

export interface ValidationReport {
  valid: boolean;
  issues: ValidationIssue[];
  error_count: number;
  warning_count: number;
}

export interface ComponentStatus {
  name: string;
  installed: boolean;
  version: string | null;
  running: boolean;
  detail: string | null;
}

export interface SystemOverview {
  app_name: string;
  app_version: string;
  protocol_version: number;
  daemon_pid: number;
  daemon_started_at: string;
  hostname: string;
  os_name: string;
  os_version: string;
  os_id: string;
  os_like: string;
  kernel_version: string;
  kernel_release: string;
  architecture: string;
  config_dir: string;
  profiles_dir: string;
  exports_dir: string;
  socket_path: string;
  backends: BackendInfo[];
  pipewire: ComponentStatus;
  alsa: ComponentStatus;
  jack: ComponentStatus;
  rtkit: ComponentStatus;
  init_system: string;
  systemd_user: boolean;
}

export type AuditStatus = "pass" | "warn" | "fail" | "info";
export type Privilege = "none" | "user" | "root";

export interface AuditCheck {
  id: string;
  title: string;
  category: string;
  status: AuditStatus;
  detail: string;
  recommendation: string;
  can_apply: boolean;
  apply_action: string | null;
  command: string | null;
  privilege: Privilege;
  weight: number;
}

export interface OptimizationAudit {
  generated_at: string;
  score: number;
  checks: AuditCheck[];
  summary: string;
}

export interface AuditApplyResult {
  ok: boolean;
  action: string;
  message: string;
}

export interface DiagnosticReport {
  generated_at: string;
  overview: SystemOverview;
  devices: DeviceList;
  telemetry: EngineTelemetry;
  config: EngineConfig;
  validation: ValidationReport;
  audit: OptimizationAudit;
  xruns: XrunEvent[];
  engine_errors: string[];
  preferences: Preferences;
  markdown: string;
}

export interface RpcErrorShape {
  code: string;
  message: string;
  data?: unknown;
}
