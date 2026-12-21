# Development & Building

## 1. Toolchain

- Rust stable (1.80+; developed with 1.100) and Cargo
- Node.js 20+ and npm
- A C linker/build tools (`build-essential`)
- Runtime audio libraries: PipeWire (`libpipewire-0.3.so.0`), ALSA (`libasound.so.2`), optionally JACK
- For the Tauri 2 desktop shell: WebKitGTK 4.1, GTK 3, libsoup 3, librsvg and optionally Ayatana AppIndicator development packages

The Rust audio backends load `libpipewire-0.3.so.0`, `libasound.so.2` and `libjack` with `dlopen` at runtime, so the engine crate does not need their development headers at build time. The standard Tauri Linux build requirements still apply.

### Ubuntu 24.04+ / Debian / Linux Mint / Zorin OS / MX Linux

```bash
sudo apt-get update
sudo apt-get install -y --no-install-recommends \
  build-essential curl wget file pkg-config libssl-dev \
  libwebkit2gtk-4.1-dev libgtk-3-dev librsvg2-dev libayatana-appindicator3-dev \
  libpipewire-0.3-dev libasound2-dev libjack-jackd2-dev \
  pipewire pipewire-pulse wireplumber pipewire-jack alsa-utils rtkit
```

The convenience command `./scripts/install.sh --deps` runs the equivalent install. Fedora/Arch support is planned; the engine's runtime `dlopen` approach ports directly, while Tauri's package names differ (`webkit2gtk4.1-devel`, `gtk3-devel`, etc.).

## 2. Build

```bash
# Frontend + release binaries (engine and desktop)
./scripts/build.sh

# Install for the current user (no root) and register the desktop launcher
./scripts/install.sh --user --no-build
```

Outputs:

- `target/release/a4l-engine` — daemon + CLI
- `target/release/a4l-desktop` — standalone desktop app with embedded frontend

For iterating on the UI:

```bash
./scripts/run-dev.sh
# or manually:
./target/debug/a4l-engine daemon &
(cd apps/desktop && npm run dev) &
./target/debug/a4l-desktop          # debug shell loads http://127.0.0.1:1420
```

The debug desktop binary always loads the Vite dev server (`devUrl`), so Vite must be running. The release binary embeds `apps/desktop/dist` and needs no dev server. The browser URL `http://127.0.0.1:1420` also works during Vite development; its dev middleware proxies RPC/events to the real daemon socket.

### Building without root (local sysroot)

On a machine where you cannot `apt install` the `-dev` packages, you can download and extract them locally and point the build at them. This is how the project was compiled in its original environment (Debian 13, no passwordless sudo):

```bash
# 1. Download missing dev packages without installing them
mkdir -p /tmp/a4l-debs-extra /tmp/a4l-sysroot && cd /tmp/a4l-debs-extra
apt-get download libwebkit2gtk-4.1-dev libgtk-3-dev libsoup-3.0-dev \
  libjavascriptcoregtk-4.1-dev librsvg2-dev libayatana-appindicator3-dev \
  libxdo-dev pkgconf pkgconf-bin libssl-dev libffi-dev zlib1g-dev \
  x11proto-dev libx11-dev libxext-dev libxcb1-dev libxau-dev libxdmcp-dev \
  libzstd-dev shared-mime-info libgl-dev libegl-dev libgles-dev libglx-dev
for f in *.deb; do dpkg-deb -x "$f" /tmp/a4l-sysroot; done
# 2. Relocate .pc files and repair .so symlinks (details in git history/scripts)
# 3. Build with:
source /tmp/a4l-sysroot/env.sh   # sets PKG_CONFIG, PKG_CONFIG_PATH, LD_LIBRARY_PATH
cargo build --release -p a4l-engine -p a4l-desktop
```

The env script must set `PKG_CONFIG` to the extracted `pkgconf` binary, `PKG_CONFIG_PATH`/`PKG_CONFIG_LIBDIR` to the extracted pkgconfig directories, and `LD_LIBRARY_PATH` to the extracted lib directory. `.pc` files must have `prefix=/usr` rewritten to the sysroot prefix; broken `.so` symlinks inside the sysroot should point at the system runtime libraries.

## 3. Tests and checks

```bash
# Fast, hardware-independent test suite
cargo test -p a4l-core -p a4l-engine --lib

# Type-check and production-build the frontend
cd apps/desktop && npm run build

# Whole workspace check (requires Tauri system dependencies)
cargo check --workspace
```

Covered automatically:

- Lock-free ring round-trips, wrap-around, overflow/underflow bounds and shared probes.
- Drift controller convergence with quantised integer fill, clamp/unstable detection, acquisition and resampling of a sine wave to finite bounded output.
- Direct duplex routing with one-to-many and gain, silence after missing capture, async underflow counting, resampled async input end-to-end.
- ALSA sample conversion round-trips, runtime `libasound` visibility, discovery robustness.
- PipeWire FFI layout checks (stream events, `pw_time`, `pw_buffer`), SPA format POD byte-for-byte layout, virtual node argument formatting, discovery robustness.
- Profile CRUD, built-in generation, export/import round-trip.
- Validation helper behaviour, controller invalid-config handling, CPU sampler, audit structure and action safety, overview/report rendering.

Live smoke examples (run manually, touch real audio hardware/daemon):

```bash
cargo run -p a4l-engine --example probe        # list ALSA, PipeWire and JACK devices
cargo run -p a4l-engine --example smoke        # start PipeWire session (silent routing) for 2 s
cargo run -p a4l-engine --example smoke_alsa   # ALSA direct duplex on onboard hw:CARD=PCH,DEV=0
cargo run -p a4l-engine --example smoke_jack   # JACK duplex client on the system graph
```

## 4. Environment variables

| Variable | Effect |
| --- | --- |
| `A4L_CONFIG_DIR` | Override configuration directory (`config.toml`, `preferences.toml`, `profiles/`) |
| `A4L_RUNTIME_DIR` | Use this exact directory for `engine.sock`/`engine.lock` (no `asio4linux` suffix added) |
| `A4L_DATA_DIR` | Override data/log directory |
| `A4L_EXPORT_DIR` | Override default export directory |
| `A4L_ENGINE_BIN` | Desktop bridge: explicit path to the `a4l-engine` binary |
| `A4L_JACK_LIBRARY` | Explicit `libjack` library path (otherwise PipeWire's JACK library is preferred) |
| `A4L_SOCKET` | Vite dev bridge: explicit daemon socket path |

Paths default to XDG locations: `~/.config/asio4linux`, `$XDG_RUNTIME_DIR/asio4linux`, `~/.local/share/asio4linux`, `~/Documents/ASIO4LINUX/exports`.

## 5. Code conventions

- Shared wire types live in `a4l-core`; both the daemon and the Tauri bridge depend on it rather than duplicating JSON shapes.
- Real-time code (modules under `rt/` and callbacks in `pipewire/worker.rs`, `backend_workers.rs`, `jack/mod.rs`) must stay free of allocation, blocking locks, I/O and logging. Pre-allocate in `RtEngine::new`.
- New configuration fields need `#[serde(default)]`/defaults so older TOML files remain readable.
- Validation rules belong in `a4l-core::validation` so the UI, profiles and engine agree.
- UI pages read applied state from `config`, edit `draft`, and rely on the shared `DraftBar` (`applyDraft`) to validate/apply/restart. Never call `engine.configure` per keystroke.
- User-facing explanations should be factual: estimates are labelled as estimates, backend-reported values as reported, and unsupported/invalid options are disabled rather than silently accepted.

## 6. Adding a backend or control feature

1. Add/extend wire types in `a4l-core` with serde defaults and tests.
2. Implement discovery and a worker in `a4l-engine`, isolating all real-time data behind `rt` primitives.
3. Extend `engine/builder.rs` (clock master choice, rings, estimates, summary) and `EngineController` telemetry.
4. Add the RPC method in `daemon.rs` and document it in `docs/PROTOCOL.md`.
5. Add tests and update the frontend store/types as needed.
