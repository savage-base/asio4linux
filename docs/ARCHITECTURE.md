# ASIO4LINUX Architecture

## 1. Goals and principles

ASIO4LINUX is a native Linux low-latency audio engine and control centre. It deliberately does **not** emulate Windows ASIO or implement a fake ASIO driver. It uses the Linux audio infrastructure directly:

- **PipeWire** for desktop-sharing audio, graph clocking, virtual devices and JACK compatibility.
- **ALSA** direct `hw:` PCM devices for the lowest-level, exclusive hardware path.
- **JACK** (including PipeWire's JACK implementation) for JACK graph integration.

Design rules:

1. The audio engine (`a4l-engine`) is an independent user-level daemon. The desktop UI is only a client.
2. Real-time callbacks never allocate, never take blocking locks, never touch files/disk, and never make D-Bus or logging calls.
3. No operation requires root. Real-time priority is requested from RTKit (or `RLIMIT_RTPRIO`), and results are reported honestly.
4. Device capabilities, latencies and clock relationships are measured or derived from real data; nothing is fabricated.
5. Configuration is validated against probed capabilities before the engine starts.

## 2. Crates and processes

```
┌─────────────────────────────┐         ┌──────────────────────────────┐
│ apps/desktop (React/Tauri)  │  UDS    │ a4l-engine daemon            │
│  - pages, store, UI         │◄───────►│  - RPC server + D-Bus        │
│  - src-tauri bridge         │ JSON    │  - device registry (2 s)     │
└─────────────────────────────┘         │  - supervisor / recovery     │
                                        │  - EngineController          │
                                        │      └─ workers, RtEngine    │
                                        └──────────────────────────────┘
```

### `crates/a4l-core`
Shared, hardware-independent model:

- `device.rs` — `AudioDevice`, `BackendKind`, `DeviceKind`, status and capability lists.
- `config.rs` — `EngineConfig`, sync/real-time/PipeWire/daemon preferences.
- `routing.rs` — routes, virtual devices, `derive_channels` (source/destination channel layout), default-device helpers.
- `profile.rs` — persisted profile and portable `ProfileFile` wrapper.
- `validation.rs` — pure validation of device, rate, buffer, aggregation, routing and virtual-device settings.
- `protocol.rs` — newline-delimited JSON request/response/event envelope, method names and error codes.
- `telemetry.rs` — engine status/health, clock status, stream status, channel meters, XRUN events.
- `system.rs`, `diagnostics.rs` — overview, audit and report models and Markdown renderer.
- `paths.rs` — XDG paths with environment overrides (`A4L_CONFIG_DIR`, `A4L_RUNTIME_DIR`, `A4L_DATA_DIR`, `A4L_EXPORT_DIR`).

### `crates/a4l-engine`
The engine daemon and its library:

| Module | Responsibility |
| --- | --- |
| `alsa/` | `dlopen("libasound.so.2")` FFI, device discovery/capability probing, exact PCM configuration, interleaved conversion, XRUN recovery. |
| `pipewire/` | `dlopen("libpipewire-0.3.so.0")` FFI, `pw_stream` workers, device discovery through `pw-dump`, graph clock via `pw-metadata`, virtual null-sink management. |
| `jack/` | `dlopen` of PipeWire's JACK library (preferred) or `libjack.so.0`, physical port discovery, duplex JACK client and process callback. |
| `rt/ring.rs` | Split SPSC lock-free ring buffer (`RingProducer`, `RingConsumer`, `RingProbe`) with exact frame capacity. |
| `rt/resampler.rs` | Rubato `SincFixedOut` (async inputs) / `SincFixedIn` (async outputs), `DriftController` with acquisition boost, anti-windup and lock/unstable detection. |
| `rt/processor.rs` | `RtEngine`: per-block routing, meters, master scatter/gather, asynchronous ring handling, counters/events, DSP-load measurement. |
| `backend_workers.rs` | ALSA worker threads (direct master, async input/output) and timer-based master for virtual-only PipeWire setups. |
| `engine/builder.rs` | Translates a validated `EngineConfig` and current `DeviceList` into backend workers, streams, clock-domain decisions, rings, estimates and a running `Session`. |
| `engine/mod.rs` | `EngineController`: session lifecycle, telemetry snapshot building, XRUN history, failure polling and recovery hooks. |
| `daemon.rs` | Persistent state, device registry, profile store, RPC method dispatch, telemetry/supervisor task, automatic recovery. |
| `server.rs` | Unix socket server (0600 socket in a 0700 runtime directory), subscriptions and event forwarding. |
| `dbus.rs` | Optional session-bus service `org.asio4linux.Engine` / `org.asio4linux.Engine1`. |
| `realtime.rs` | RTKit `MakeThreadRealtime` via zbus, fallback to `sched_setscheduler(SCHED_FIFO)`, honest status query. |
| `profiles.rs` | Built-in templates generated from connected hardware, custom profile TOML files, import/export, duplicate/rename/delete. |
| `audit.rs` | Linux optimisation audit and safe user-level actions. |
| `diagnostics.rs` | System overview, report assembly and Markdown export. |

### `apps/desktop` and `apps/desktop/src-tauri`
- React 19 + TypeScript + Tailwind CSS v4 interface (nine pages).
- Zustand store synchronises applied configuration, draft configuration, live telemetry, devices, profiles and event toasts.
- The Tauri backend exposes one command (`engine_rpc`) that forwards JSON-RPC to the daemon's Unix socket and a background thread that holds a `subscribe` connection and emits events (`a4l-event`, `a4l-bridge`) to the webview.
- If the daemon is not running, the Tauri backend launches `a4l-engine daemon` (sibling binary, `A4L_ENGINE_BIN`, or `PATH`) and waits for the socket.
- In Vite development mode only, a dev middleware (`/__a4l/rpc`, `/__a4l/events`) provides the same bridge for a plain browser; it talks to the real daemon socket.

## 3. Audio session model

When `engine.start` is called:

1. `validate_config` checks the configuration against the live device list. Invalid configurations never reach the audio layer.
2. `derive_channels` produces the ordered routing sources (physical inputs, enabled virtual inputs) and destinations (physical outputs, enabled virtual outputs).
3. The backend builder chooses the **clock master**:
   - **ALSA:** first selected output. If the same device is also the first input, one worker opens both PCMs and runs the direct duplex loop. Otherwise extra inputs/outputs are asynchronous.
   - **PipeWire:** first physical output stream, else first physical input stream, else a timer master (virtual-only).
   - **JACK:** one duplex client; JACK owns clocking.
4. Each non-master stream gets an asynchronous ring buffer:
   - ALSA independent clock domains: adaptive Rubato resampling, capacity = max(4 periods, 512 frames).
   - ALSA same-card extra streams: direct ring copy (shared hardware clock).
   - PipeWire non-master streams: capacity = max(6 periods, 768 frames), adaptive Rubato resampling. PipeWire sub-graphs (hardware devices, software null sinks with `node.driver=false`) can still be driven by different graph segments; the resampler centres the ring and reports measured drift. When no drift exists the ratio remains 1.
5. `RtEngine` is constructed with every scratch buffer and resampler pre-allocated, then moved into the master worker thread.
6. Workers start and report ready through a channel. `PipeWire` callbacks run on PipeWire's real-time data loop (`PW_STREAM_FLAG_RT_PROCESS`); `ALSA` workers use blocking PCMs with a 50 ms `snd_pcm_wait` before each period (stable on HDA/USB drivers and responsive to stop).
7. Asynchronous input rings are prefilled before the master is released (ALSA: configured target fill; PipeWire: 95 % of capacity) so the first graph cycles do not underrun. Output workers begin consuming after their prefill gate is met. Startup ring misses during drift-lock acquisition are not counted as session dropouts; once a controller has locked (or is flagged unstable), every miss is reported.
8. `shared.started` is set, and telemetry begins reporting live state.

### Direct master callback

For an ALSA duplex master, each period does:

```
read capture period -> decode to f32 -> RtEngine.capture_master_input(0)
                  -> RtEngine.process_block(N)
                  -> encode to hardware format -> write playback period
```

No ring is involved in the master path. For ASIO4LINUX, this is the primary low-latency route.

### Routing processing

`RtEngine::process_block(N)`:

1. Clears graph input and scatters master inputs and asynchronous inputs (`[frame * channels + channel]` interleaved).
2. Updates per-source meters.
3. Clears graph output and applies every compiled route: `out[dest] += in[source] * linear_gain`.
4. Clamps destinations to `[-1, 1]` and updates destination meters.
5. Scatters master outputs and pushes asynchronous outputs (direct or resampled).
6. Updates DSP load as `processing_time / block_duration`, smoothed.

Meters use atomics only. `RtShared` holds counters, ring fill, drift, locked/unstable flags, master started flag, failure code, a pre-allocated `ArrayQueue` for RT events and a control-plane-only mutex for real-time status.

## 4. Clock domains and aggregation

Each device has a `clock_domain`:

- ALSA: `alsa:card<N>` (PCMs on the same card share the hardware clock).
- PipeWire: `pipewire:graph` for discovery metadata; the engine treats every non-master stream as potentially asynchronous and compensates.
- JACK: `jack:graph`.

Aggregation decisions:

- ALSA with devices from multiple cards requires `sync.allow_async_aggregation` and `sync.drift_compensation`. Validation errors otherwise explain exactly why.
- `max_drift_ppm` (default 1000, range 50–5000) bounds steady-state adaptive resampling.
- During acquisition (initial fill, or when a scheduling hiccup moves a ring more than 25 % from target), the controller temporarily allows up to 6× that range to re-centre quickly; once the ring is within 6 % of target, the allowance is removed permanently for that acquisition.
- If error stays large while saturated for more than 1.5 s, the stream is marked **unstable**. It is excluded from a healthy lock state, listed as not reliable, and aggregation is marked unlocked/critical.
- Matching sample rates are never assumed to mean synchronised clocks.

Reported drift sign convention: for inputs, positive means the device runs faster than the master; for outputs, positive means the device runs slower (the raw physical clock error relative to master).

## 5. PipeWire specifics

- Streams negotiate interleaved `F32_LE` at the configured rate/channels. A SPA `EnumFormat` POD is built directly in Rust (`build_audio_format_pod`) and byte-verified against `spa_format_audio_raw_build`.
- `target.object` is set to the target node name (stable across restarts), with `media.type=Audio`.
- Output streams process exactly the configured period (or PipeWire's `requested` value when provided); never the full buffer capacity.
- **Graph clock management:** when `config.pipewire.manage_clock` is enabled, the engine calls `pw-metadata -n settings 0 clock.force-rate <rate>` and `clock.force-quantum <quantum>`, verifies the effective values, and restores the previous `force-rate`/`force-quantum` when stopping. When disabled, the engine only starts if the graph already matches.
- **Virtual devices:** each enabled virtual device becomes a PipeWire null sink (`support.null-audio-sink`, `media.class=Audio/Sink`, `object.linger=true`, `node.driver=false`) named `a4l_v_<id>`.
  - Virtual Input: applications play into the sink; the engine opens a capture stream to the sink's monitor ports (`stream.capture.sink=true`).
  - Virtual Output: the engine plays into the sink; applications record from it or its monitor.
  - Nodes are created before streams and destroyed on stop. Stale `a4l_v_*` nodes from a crashed daemon are cleaned at daemon startup and before a new PipeWire session.
- PipeWire discovery runs `pw-dump` and merges sink+source nodes sharing a PipeWire device id into one logical device. Internal `a4l_*` nodes are excluded. If WirePlumber exposes only one direction for a card, the device shows only that direction; the inspector explains this.

## 6. Device discovery

- **ALSA:** enumerates `hw:CARD=...,DEV=...` hints, probes each opened PCM for real channels/formats/rates/period sizes, reads card/sysfs/USB metadata, parses current `hw_params` where active. A busy PCM is reported as `busy` with no fabricated capabilities.
- **PipeWire:** parses `pw-dump` nodes/params, reads `pw-metadata -n settings`, and uses `pactl get-default-sink/source` for default flags.
- **JACK:** opens a probe client with `JackNoStartServer`, lists physical capture/playback ports, the server rate and buffer size, then disconnects. PipeWire's JACK library is tried first; `libjack.so.0` is the fallback.
- The daemon re-scans every 2 seconds, compares a signature (ignoring transient rate counters) and emits `devices.changed`. If an active device disappears, the engine is stopped cleanly and automatic recovery is scheduled.

## 7. Control-plane services

- **Profiles:** built-in templates are computed from the current devices (default input/output, capabilities) and cannot be edited/deleted. Custom profiles are stored as `~/.config/asio4linux/profiles/<id>.toml`; atomic temp-file writes are used. Export uses a `format = "asio4linux-profile"` wrapper; import accepts the wrapper, a bare profile or a raw config.
- **Recovery supervisor:** the daemon checks engine failure atomics, device disconnects and a recovery state machine. Up to 8 attempts are made, two seconds apart. Attempts and outcomes are recorded in telemetry, the event log and UI notices.
- **Audit:** read-only checks; privileged recommendations carry the exact command for manual execution. Only `pipewire_clock` / `pipewire_clock_reset` actions can be applied by the daemon, at user privilege.
- **Locks:** single-instance `flock` on `engine.lock`; runtime directory 0700; socket 0600; no network listener.

## 8. Telemetry path

1. RT workers update atomics/counters and push RT events to a fixed lock-free queue.
2. The daemon supervisor drains RT events, converts them into timestamped history records, broadcasts `xrun` events, takes a telemetry snapshot (swapping accumulated peak atomics) and broadcasts `telemetry` at the configured interval (default 50 ms).
3. The bridge thread in the desktop backend forwards events; the React store updates and renders.
4. Snapshots never take an engine mutex from an audio callback. The engine controller mutex is only taken by control-plane RPC calls and the supervisor.

## 9. Failure handling

- Worker open/config failures are reported through startup channels with the actual ALSA/PipeWire/JACK error; session construction aborts, stops and joins already-started workers and cleans up virtual nodes/clock settings.
- ALSA XRUNs (`EPIPE`/`ESTRPIPE`) are recovered and counted. Fatal PCM errors report `FAILURE_DEVICE_LOST`.
- PipeWire stream `ERROR` states after startup report `FAILURE_STREAM` unless a stop was requested.
- JACK `on_shutdown` reports device loss; JACK XRUN callbacks increment counters.
- Thread joins are bounded by a reaper timeout so the control plane cannot hang indefinitely; a timed-out worker is logged.
