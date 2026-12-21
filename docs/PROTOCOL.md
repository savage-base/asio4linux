# Engine ↔ Client Protocol

The desktop app, the CLI and scripts control the audio engine through a private Unix domain socket. An optional D-Bus service exposes a subset of the same operations.

## Transport

| Item | Value |
| --- | --- |
| Socket | `$XDG_RUNTIME_DIR/asio4linux/engine.sock` (fallback `/tmp/asio4linux-<uid>/engine.sock`) |
| Override | `A4L_RUNTIME_DIR` points directly at the runtime directory |
| Permissions | Runtime directory `0700`, socket `0600`, single-instance `flock` on `engine.lock` |
| Framing | One UTF-8 JSON object per line (`\n`), maximum frame 8 MiB |
| Protocol version | `1` (reported by `system.overview` and `version`) |

Responses preserve the numeric `id` of the request. Events are only sent on connections that have subscribed.

## Messages

```jsonc
// Request
{"type":"request","id":1,"method":"engine.start","params":{}}

// Success
{"type":"response","id":1,"ok":true,"result":{ /* telemetry */ }}

// Error
{"type":"response","id":1,"ok":false,"error":{"code":"validation_failed","message":"…","data":{"report":{…}}}}

// Event (server-initiated)
{"type":"event","event":"telemetry","data":{ /* EngineTelemetry */ }}
```

Errors are objects with `code`, `message` and optional `data`. Validation failures carry `data.report` (`ValidationReport`) and sometimes `data.profile_id`.

### Error codes

`bad_request`, `unknown_method`, `validation_failed`, `not_found`, `backend_error`, `engine_not_running`, `unsupported`, `io_error`, `internal`.

## Subscriptions and events

`subscribe` marks the connection as an event subscriber; `unsubscribe` stops events without closing the connection.

| Event | Payload |
| --- | --- |
| `telemetry` | Full `EngineTelemetry` snapshot, pushed at `preferences.telemetry_interval_ms` (20–1000 ms, default 50 ms). |
| `devices.changed` | Complete `DeviceList` after a signature change (connect/disconnect/capability/default/clock change). |
| `xrun` | A single `XrunEvent` (`seq`, `timestamp`, `kind`, `device_id`, `device_name`, `message`, `engine_time_secs`). |
| `notice` | `{ "level": "info" | "success" | "warning" | "error", "message": "…" }` for toasts/automation. |

If a subscriber lags and the broadcast buffer overflows, it receives a `notice` warning about skipped telemetry rather than a silent gap.

## Methods

All fields are serialized `snake_case` (matching the Rust models in `a4l-core`). `params` defaults to `{}`.

### System and devices

| Method | Params | Result |
| --- | --- | --- |
| `ping` | — | `{ "pong": true, "time": "<RFC3339>" }` |
| `system.overview` | — | `SystemOverview` (OS, kernel, daemon, paths, component versions/states, backends) |
| `devices.list` | — | `DeviceList` (cached snapshot) |
| `devices.refresh` | — | `DeviceList` (forces a full ALSA/PipeWire/JACK scan; broadcasts `devices.changed` if changed) |

### Engine control

| Method | Params | Result |
| --- | --- | --- |
| `engine.status` | — | `EngineTelemetry` |
| `engine.start` | — | `EngineTelemetry`; validates and starts with the persisted configuration |
| `engine.stop` | — | `EngineTelemetry` |
| `engine.configure` | `{ "config": EngineConfig }` | `{ "telemetry", "config", "restarted" }`. Validates, persists, updates the idle preview, and restarts the engine if it was running. Invalid configs return `validation_failed` with `data.report` and are not saved. |
| `engine.xruns` | — | `XrunEvent[]` history (bounded by `preferences.xrun_history_limit`) |
| `config.get` | — | `EngineConfig` |
| `preferences.get` | — | `Preferences` |
| `preferences.set` | `Preferences` object | Sanitised, persisted `Preferences` |

`engine.configure` result note: if the configuration validates but the backend then fails to start, the RPC returns `backend_error`; the configuration remains persisted and telemetry reports the error state.

### Profiles

| Method | Params | Result |
| --- | --- | --- |
| `profiles.list` | — | `Profile[]` (built-ins first, then custom sorted by name) |
| `profiles.validate` | `{ "config": EngineConfig }` | `ValidationReport` |
| `profiles.save` | `{ "name", "description"?, "config", "id"? }` | Created/updated custom `Profile`. Supplying an existing custom `id` updates it; built-in IDs are rejected. |
| `profiles.duplicate` | `{ "id" }` | New custom `Profile` named `"<name> Copy"` |
| `profiles.rename` | `{ "id", "name" }` | Updated custom `Profile` |
| `profiles.delete` | `{ "id" }` | `{ "deleted": "<id>" }` |
| `profiles.apply` | `{ "id", "start"?: true, "override_config"?: EngineConfig }` | `{ "profile", "telemetry", "report", "config" }`. `override_config` is used by the missing-device resolution flow. Validation errors return `validation_failed` with `data.report` and `data.profile_id`. |
| `profiles.export` | `{ "id", "path"? }` | `{ "path", "content", "filename" }` — TOML `ProfileFile`; default directory is the exports directory. |
| `profiles.import` | `{ "content"? , "path"? }` | New custom `Profile`. Accepts `ProfileFile`, bare `Profile`, or raw `EngineConfig` TOML; always stored as a new profile. |

### Diagnostics and optimisation

| Method | Params | Result |
| --- | --- | --- |
| `diagnostics.report` | — | `DiagnosticReport` (includes generated `markdown`) |
| `diagnostics.export` | `{ "path"? }` | `{ "path", "content", "filename", "report" }` |
| `audit.run` | — | `OptimizationAudit` (`score`, `checks[]`, `summary`) |
| `audit.apply` | `{ "action": "pipewire_clock" | "pipewire_clock_reset" }` | `{ "ok", "action", "message" }`. Other actions are rejected; privileged suggestions are never executed by the daemon. |

## D-Bus service

When a session bus is available the daemon requests `org.asio4linux.Engine` and exports `/org/asio4linux/Engine` with interface `org.asio4linux.Engine1`:

| Method | Result |
| --- | --- |
| `GetVersion()` | `"ASIO4LINUX <version>"` |
| `GetStatus()` | JSON `EngineTelemetry` |
| `GetOverview()` | JSON `SystemOverview` |
| `ListDevices()` | JSON `DeviceList` |
| `GetXruns()` | JSON `XrunEvent[]` |
| `Start()` | JSON telemetry, or a D-Bus `Failed` error containing `[code] message` |
| `Stop()` | JSON telemetry |
| `RunAudit()` | JSON `OptimizationAudit` |

Example:

```bash
gdbus call --session --dest org.asio4linux.Engine \
  --object-path /org/asio4linux/Engine \
  --method org.asio4linux.Engine1.GetStatus
```

The D-Bus service is optional: if it cannot be registered the daemon continues with the socket API.

## Core JSON models

### `EngineConfig`

```jsonc
{
  "backend": "pipewire",                 // "pipewire" | "alsa" | "jack"
  "input_devices": ["pipewire:alsa_card…"],
  "output_devices": ["pipewire:alsa_card…"],
  "sample_rate": 48000,
  "buffer_frames": 256,                  // processing period / quantum
  "periods": 2,                          // ALSA hardware ring depth
  "channel_names": { "vin:desktop_playback:0": "Desktop Left" },
  "routing": { "connections": [
    { "source": "vin:desktop_playback:0", "destination": "out:…:0", "gain_db": 0.0, "enabled": true }
  ]},
  "virtual_devices": [
    { "id": "desktop_playback", "name": "Desktop Playback", "kind": "input", "channels": 2, "enabled": true }
  ],
  "sync": {
    "allow_async_aggregation": true,
    "drift_compensation": true,
    "max_drift_ppm": 1000,
    "target_fill_percent": 50,
    "resampler_quality": "balanced"      // "fast" | "balanced" | "high"
  },
  "pipewire": { "manage_clock": true },
  "realtime": { "request_rtkit": true, "priority": 75 }
}
```

Channel identifiers used by routing and `channel_names`:

- physical input: `in:<device_id>:<zero_based_channel>`
- physical output: `out:<device_id>:<zero_based_channel>`
- virtual input source: `vin:<virtual_id>:<channel>`
- virtual output destination: `vout:<virtual_id>:<channel>`

### `EngineTelemetry` (selected fields)

- `status`: `stopped | starting | running | stopping | error`; `health`: `idle | healthy | degraded | critical`
- `backend`, `sample_rate`, `buffer_frames`, `periods`, `estimated_block_ms`
- `estimated_input_latency_ms`, `estimated_output_latency_ms`, `estimated_roundtrip_latency_ms` — derived from period × periods plus asynchronous ring targets and resampler delay
- `reported_input_latency_ms`, `reported_output_latency_ms` — actual backend delay (ALSA `snd_pcm_delay`, PipeWire `pw_time`, JACK port latency) or `null`
- `xruns`, `underruns`, `overruns`, `dropouts` (sum)
- `dsp_load_percent`, `cpu_load_percent`
- `realtime`: `{ rtkit_available, active, priority, policy, method, note }`
- `clocks[]`: per-stream `{ device_id, device_name, role, clock_domain, mode, drift_ppm, ring_fill_percent, locked, note }`; `mode` is `master | async_resampled | shared_clock | pipewire_graph | jack_graph`
- `aggregation`: `{ mode: single | shared_clock | pipewire_graph | jack_graph | async_resampled | timer, locked, notes[] }`
- `input_meters[]`, `output_meters[]`: `{ id, name, device_name, peak, rms, peak_hold, clipping }` in linear full-scale units
- `streams[]`: `{ role, device_id, device_name, channels, sample_rate, buffer_frames, is_master, async_clock, resampled, drift_ppm, ring_fill_percent, xruns, underruns, overruns, node_name }`
- `warnings[]`, `last_error`, `started_at`, `uptime_secs`, `recovering`, `recovery_attempt`

### `ValidationReport`

```jsonc
{
  "valid": true,
  "error_count": 0,
  "warning_count": 1,
  "issues": [
    { "severity": "info", "code": "async_clock_aggregation", "message": "…", "field": "sync", "device_id": null }
  ]
}
```

Notable error codes: `missing_input_device`, `missing_output_device`, `wrong_backend_input_device`, `wrong_backend_output_device`, `unsupported_sample_rate`, `unsupported_buffer_size`, `device_lacks_direction`, `backend_unavailable`, `async_aggregation_disabled`, `drift_compensation_required`, `virtual_devices_require_pipewire`, `invalid_virtual_device`, `duplicate_virtual_device`, `jack_single_device`, `unknown_route_source`, `unknown_route_destination`, `duplicate_route`, `invalid_route_gain`, `no_audio_device`.

### `OptimizationAudit`

`checks[]` entries contain `{ id, title, category, status: pass|warn|fail|info, detail, recommendation, can_apply, apply_action, command, privilege: none|user|root, weight }`. `can_apply` is only ever true for user-level actions implemented by the daemon (currently `pipewire_clock`).

## Client notes

- Requests are synchronous per connection, but multiple connections are independent. The desktop app uses short-lived connections per RPC and one persistent subscribed connection.
- Clients must tolerate unknown event names and unknown response fields for forward compatibility.
- The protocol is local-only and relies on filesystem permissions for authentication. Do not expose the socket over the network.
