# ASIO4LINUX

**Professional low-latency audio engine and hardware control centre for Linux.**

ASIO4LINUX is a native Linux audio infrastructure product. It does **not** emulate Windows ASIO and does not wrap a proprietary driver. Instead it provides a real-time Rust audio engine on top of the native Linux audio stack — **PipeWire**, direct **ALSA** hardware access and **JACK** — controlled by a premium Tauri 2 + React desktop application.

```
┌──────────────────────────────┐        Unix socket JSON protocol        ┌─────────────────────────────┐
│  ASIO4LINUX Desktop (Tauri)  │  ◄──────────────────────────────────►  │   a4l-engine daemon (Rust)  │
│  React + TypeScript + Tailwind│        requests / responses            │  D-Bus · RTKit · systemd    │
└──────────────────────────────┘        telemetry / xrun events         └──────────────┬──────────────┘
                                                                                       │
                                    ┌──────────────────┬─────────────────┬─────────────┴───────────┐
                                    │  PipeWire        │  ALSA Direct    │  JACK (libjack)         │
                                    │  native pw_stream│  hw: PCM via    │  duplex client,         │
                                    │  + virtual nodes │  libasound dlopen│  PipeWire JACK preferred│
                                    └──────────────────┴─────────────────┴─────────────────────────┘
```

## Open the application

### Installed (recommended)

After running `./scripts/install.sh --user` (or installing the `.deb`):

- Search for **ASIO4LINUX** in your desktop application menu (Audio & Video / Multimedia), **or**
- Run:

```bash
~/.local/bin/a4l-desktop
```

The desktop app automatically starts `a4l-engine` (installed beside it in `~/.local/bin`) when the engine daemon is not already running. The engine keeps running independently of the window.

### Development checkout

In this repository the current build output is:

| File | Purpose |
| --- | --- |
| `target/release/a4l-desktop` | Standalone desktop application (embedded frontend, no dev server needed) |
| `target/release/a4l-engine` | Audio engine daemon + CLI |
| `target/debug/a4l-desktop` | Debug shell (loads the UI from the Vite dev server at `http://127.0.0.1:1420`) |
| `target/debug/a4l-engine` | Debug engine daemon |

Run the standalone release app directly:

```bash
cd /media/axiom/Data1/Projects/asio4linux
./target/release/a4l-desktop
```

Or use the dev launcher (Vite + daemon + debug Tauri shell):

```bash
./scripts/run-dev.sh
```

While the Vite dev server is running, the same interface can also be opened in any browser at <http://127.0.0.1:1420>; the dev server proxies requests to the real engine daemon over its Unix socket.

### CLI quick reference

```bash
a4l-engine status                     # engine summary
a4l-engine devices                    # discovered devices (JSON)
a4l-engine start | stop               # control the engine
a4l-engine profiles                   # list profiles
a4l-engine profile-apply builtin:dj-studio
a4l-engine diagnostics                # export a Markdown report
a4l-engine audit                      # optimisation audit
a4l-engine audit --apply pipewire_clock
```

## Features

- **Native PipeWire backend** using `pw_stream` with real-time process callbacks, graph clock management through PipeWire settings metadata, and PipeWire null-sink virtual devices.
- **Direct ALSA backend** through `libasound.so.2` loaded at runtime — no ALSA development headers required at build time. Exact hardware parameters, non-hidden conversions, XRUN recovery.
- **JACK backend** using `libjack` (preferring PipeWire's JACK library so JACK clients share the PipeWire graph), registering duplex ports on the system graph.
- **Real-time safe routing processor**: pre-allocated buffers, lock-free SPSC ring buffers, no allocation / no blocking locks / no disk I/O in callbacks, DSP load measurement, XRUN accounting.
- **Multi-device aggregation** with real clock-domain detection. Independent hardware clocks are bridged by adaptive windowed-sinc resampling (Rubato) with drift estimation, lock state and explicit "not reliable" reporting when drift exceeds the configured range.
- **Routing matrix** with fan-out, many-to-one mixing, per-route gain/mute, stereo pair linking, channel renaming, loopback via virtual devices and profile snapshots.
- **Virtual devices** as PipeWire null sinks with monitor ports, created on engine start and removed on stop; no kernel modules.
- **Profiles** (six built-in templates plus custom profiles, duplicate/rename/delete/import/export, missing-device resolution).
- **Live performance monitor**: channel meters, peak/RMS, real-time scheduling status, clock sync, drift, ring fill, stream table and XRUN history.
- **Optimisation audit and diagnostics**: RTKit/RT limits, CPU governor, PipeWire clock, kernel preemption, USB autosuspend, audio group, backends and live stability. System changes are never applied automatically; only explicitly marked user-level actions (PipeWire runtime clock) can be applied with a click.
- **System integration**: systemd user service, optional D-Bus session service (`org.asio4linux.Engine`), automatic device-disconnect detection and engine recovery, RTKit scheduling with honest fallback reporting.

## Repository layout

```
.
├── crates/
│   ├── a4l-core/          Shared domain model, config, routing, profiles, validation, wire protocol
│   └── a4l-engine/        Engine daemon, backends, RT core, routing, diagnostics, CLI
├── apps/desktop/          React + TypeScript + Tailwind CSS frontend
│   └── src-tauri/         Tauri 2 Rust desktop backend
├── packaging/             .desktop launcher, systemd user unit, D-Bus service
├── scripts/               install.sh, uninstall.sh, build.sh, run-dev.sh
└── docs/                  Architecture, protocol, development, troubleshooting
```

## Requirements

**Runtime (Ubuntu 24.04+, Debian, Linux Mint, Zorin OS, MX Linux):**

- PipeWire, WirePlumber, `pipewire-jack` (optional, for JACK compatibility)
- ALSA runtime (`libasound2` / `libasound2t64`)
- RTKit (optional but strongly recommended for real-time priority)
- WebKitGTK 4.1, GTK 3 runtime for the desktop shell

**Build:** Rust (stable), Cargo, Node.js 20+, npm, and the development packages listed in [docs/DEVELOPMENT.md](docs/DEVELOPMENT.md). The engine itself uses `dlopen` for ALSA, PipeWire and JACK, so it only needs those runtime libraries; the Tauri desktop shell needs the WebKitGTK/GTK development packages.

```bash
./scripts/install.sh --deps     # apt-based systems, uses sudo
./scripts/build.sh
./scripts/install.sh --user --no-build
```

## Documentation

- [Architecture](docs/ARCHITECTURE.md)
- [Engine ↔ desktop protocol](docs/PROTOCOL.md)
- [Development & building](docs/DEVELOPMENT.md)
- [Troubleshooting](docs/TROUBLESHOOTING.md)

## Honest limitations

- Latency **estimates** are derived from sample rate, period size, period count and asynchronous ring targets. **Reported** latency comes from the active backend (ALSA delay, PipeWire `pw_time`, JACK port latency) and is shown separately. Neither is a laboratory measurement of converter latency.
- A supported buffer size is not a guarantee of reliable operation. 16/32-frame periods are validated and offered only where the backend/hardware allows them, but stability depends on real-time scheduling, CPU governor, drivers and device behaviour.
- PipeWire decides which sink/source nodes exist for a card from its active WirePlumber profile. If PipeWire exposes a card as capture-only, ASIO4LINUX reports it that way; the ALSA Direct backend can still access the raw hardware when it is free.
- Virtual devices and PipeWire clock management require the PipeWire backend. JACK aggregation is performed by the JACK server, not by selecting multiple JACK devices in ASIO4LINUX.

## License

MIT
