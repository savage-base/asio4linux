<p align="center">
  <img src="screenshots/ASIO4Linux%20Pro%20Audio%20Logo.png" alt="ASIO4Linux Pro Audio Engine" width="680">
</p>

<p align="center">
  <strong>Low-latency audio control for Linux</strong><br>
  Manage devices, route channels and monitor your audio engine from one desktop application.
</p>

<p align="center">
  <img src="https://img.shields.io/badge/Platform-Linux-FCC624?logo=linux&logoColor=black" alt="Linux">
  <img src="https://img.shields.io/badge/Engine-Rust-DEA584?logo=rust&logoColor=black" alt="Rust">
  <img src="https://img.shields.io/badge/Desktop-Tauri%202-24C8DB?logo=tauri&logoColor=white" alt="Tauri 2">
  <a href="LICENSE"><img src="https://img.shields.io/badge/License-MIT-blue.svg" alt="MIT license"></a>
</p>

<p align="center">
  <a href="#overview">Overview</a> ·
  <a href="#features">Features</a> ·
  <a href="#getting-started">Getting started</a> ·
  <a href="#interface">Interface</a> ·
  <a href="#development">Development</a> ·
  <a href="#documentation">Documentation</a>
</p>

<p align="center">
  <img src="screenshots/Dashboard.png" alt="ASIO4LINUX audio engine dashboard" width="100%">
</p>

## Overview

ASIO4LINUX pairs a native Rust audio engine with a Tauri 2 desktop control centre. It supports PipeWire, direct ALSA and JACK on Linux, with a shared routing matrix, device profiles and live engine telemetry.

The engine uses the native Linux audio stack. It does not implement the Windows ASIO driver interface.

## Features

| Area | Capabilities |
| --- | --- |
| Audio backends | Native PipeWire streams, direct ALSA hardware access and JACK duplex ports |
| Routing | Channel-level gain and mute, stereo linking, fan-out and many-to-one mixing |
| Device management | Device discovery, PipeWire virtual devices and disconnect recovery |
| Clocking | Multi-device aggregation with adaptive resampling for independent clocks |
| Monitoring | Peak/RMS meters, DSP load, XRUN history, clock drift and ring-buffer status |
| Profiles | Seven built-in templates plus custom profile import, export and management |
| Diagnostics | System reports, optimisation audits and real-time scheduling status |

## Getting started

### Requirements

- Linux with PipeWire and WirePlumber for PipeWire features
- ALSA runtime libraries, and JACK libraries if using the JACK backend
- GTK 3 and WebKitGTK 4.1 for the desktop application
- Rust 1.80+, Cargo, Node.js 20+, npm and a C build toolchain to build from source

### Build and install

From the repository root, on an apt-based distribution such as Ubuntu, Debian or Linux Mint:

```bash
# Install system dependencies (uses sudo)
./scripts/install.sh --deps

# Build the frontend and release binaries
./scripts/build.sh

# Install for the current user
./scripts/install.sh --user --no-build
```

Launch **ASIO4LINUX** from your application menu, or run

```bash
~/.local/bin/a4l-desktop
```

The desktop app starts the engine daemon when needed. The daemon runs independently of the window. For other distributions, see the dependency guidance in [Development & building](docs/DEVELOPMENT.md).

### CLI quick reference

With the engine daemon running and `a4l-engine` on your PATH:

```bash
a4l-engine status
a4l-engine devices
a4l-engine start
a4l-engine stop
a4l-engine profiles
a4l-engine profile-apply builtin:dj-studio
a4l-engine diagnostics
a4l-engine audit
```

Run `a4l-engine --help` for available commands.

## Interface

### Routing matrix

<p align="center">
  <img src="screenshots/Routing%20Matrix.png" alt="Channel routing matrix" width="100%">
</p>

Connect input and output channels, adjust route gain and mute individual connections.

### Devices and engine

| Audio devices | Engine settings |
| --- | --- |
| [![Audio devices](screenshots/Audio%20Devices.png)](screenshots/Audio%20Devices.png) | [![Engine settings](screenshots/Engine%20Settings.png)](screenshots/Engine%20Settings.png) |
| Inspect available hardware and backends. | Configure engine parameters. |
| [![Virtual devices](screenshots/Virtual%20Devices.png)](screenshots/Virtual%20Devices.png) | [![Profiles](screenshots/Profiles.png)](screenshots/Profiles.png) |
| Manage PipeWire virtual endpoints. | Save and recall configurations. |

### Monitoring and preferences

| Performance monitor | System diagnostics |
| --- | --- |
| [![Performance monitor](screenshots/Performance%20Monitor.png)](screenshots/Performance%20Monitor.png) | [![System diagnostics](screenshots/System%20Diagnostics.png)](screenshots/System%20Diagnostics.png) |
| Track live engine metrics. | Review system and audio status. |
| [![Preferences](screenshots/Preferences.png)](screenshots/Preferences.png) | |
| Adjust application preferences. | |

## Development

Run the desktop shell, frontend dev server and engine together

```bash
./scripts/run-dev.sh
```

The development interface is also available at [localhost:1420](http://127.0.0.1:1420) while Vite is running.

| Component | Location |
| --- | --- |
| Shared models and protocol | [crates/a4l-core](crates/a4l-core) |
| Audio engine and CLI | [crates/a4l-engine](crates/a4l-engine) |
| React and Tauri desktop | [apps/desktop](apps/desktop) |
| Installation and launch scripts | [scripts](scripts) |

Run the hardware-independent Rust tests

```bash
cargo test -p a4l-core -p a4l-engine --lib
```

## Audio notes

- Latency estimates and backend-reported latency are displayed separately. Neither measures converter latency in a laboratory.
- Stable buffer sizes depend on hardware, scheduling and the active backend.
- Virtual devices and PipeWire clock management require PipeWire. JACK graph aggregation is handled by the JACK server.

## Documentation

- [Architecture](docs/ARCHITECTURE.md)
- [Engine and desktop protocol](docs/PROTOCOL.md)
- [Development and building](docs/DEVELOPMENT.md)
- [Troubleshooting](docs/TROUBLESHOOTING.md)

## License

Released under the [MIT License](LICENSE).
