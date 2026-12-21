# Troubleshooting

## Opening the application

| Symptom | Cause / fix |
| --- | --- |
| Debug `a4l-desktop` shows **“Could not connect to 127.0.0.1: Connection refused”** | A debug build loads the UI from the Vite dev server. Start it first (`cd apps/desktop && npm run dev`), or use `./scripts/run-dev.sh`, or launch the release binary (`target/release/a4l-desktop`, installed as `~/.local/bin/a4l-desktop`) which embeds the frontend. |
| UI shows **“Engine service offline”** | The daemon is not reachable at `$XDG_RUNTIME_DIR/asio4linux/engine.sock`. Start `a4l-engine daemon` (or `systemctl --user start asio4linux-engine` if installed as a service). If the desktop app launches the daemon itself, ensure `a4l-engine` sits next to `a4l-desktop`, is on `PATH`, or set `A4L_ENGINE_BIN`. Check `~/.local/share/asio4linux/logs/engine.log`. |
| Engine daemon exits with “another ASIO4LINUX engine daemon is already running” | A daemon already holds `engine.lock`. Check `pgrep -a a4l-engine`; one daemon controls the user session. |
| No devices in the UI | Click **Refresh Hardware**. Check `pipewire`/`wireplumber` are running (`systemctl --user status pipewire wireplumber`) and that `pw-dump`, `pw-cli`, `pw-metadata` and `pactl` are installed. The audit reports backend availability. |

## Engine start failures

| Message in UI / CLI | Meaning / fix |
| --- | --- |
| `cannot open hw:CARD=...,DEV=0 (playback): Device or resource busy` | Another server (usually PipeWire/WirePlumber) owns the ALSA device. Use the **PipeWire** backend, or stop/release the device there. On PipeWire-backed desktops, ALSA Direct is normally only usable for cards PipeWire is not currently holding. |
| `... rounded the period size to N frames` / `cannot use exactly X periods` / `set_rate: Invalid argument` | The hardware rejected the exact period/periods/rate/channel combination. Only probed combinations are offered in the UI; re-run **Refresh Hardware** and pick a supported option. |
| `PipeWire graph is running at … but the configuration requests …` | The graph clock does not match and **Manage PipeWire graph clock** is disabled. Enable it in Engine Settings → Graph Clock Management, or match the graph settings. |
| `PipeWire did not accept the requested graph clock` / `Failed to apply PipeWire graph clock` | PipeWire metadata is unavailable or rejected the values. Ensure PipeWire ≥ 1.0 is running and `pw-metadata` works. Check `clock.min-quantum`/`clock.max-quantum` (16-frame periods are below PipeWire's default minimum of 32). |
| `target node available` / `could not connect stream to PipeWire node` / startup timeout | The target node disappeared or the PipeWire graph is not running. Refresh devices; stale virtual nodes are cleaned automatically on restart. |
| `JACK server runs at … but the engine is configured for …` | JACK owns rate and buffer size. Choose the server's rate/period (the JACK device's supported lists show only these). |
| `JACK server is not running` | JACK compatibility needs PipeWire's JACK server (install `pipewire-jack`, normally already present) or a running JACK daemon. The engine prefers PipeWire's `libjack.so.0`; set `A4L_JACK_LIBRARY` to override. |
| `Virtual audio devices are … require the PipeWire backend` | Virtual devices are PipeWire null sinks. Switch the backend to PipeWire or remove/disable virtual devices (switching backend in the UI removes them from the draft). |

## Audio is silent / no signal in meters

1. Open **Routing Matrix** — if there are no active routes, outputs are silent by design. Connect a source cell to a destination cell and apply the draft.
2. For virtual inputs: applications must play into the device named **“ASIO4LINUX Virtual Input: <name>”** (`a4l_v_<id>`). Check `wpctl status` while the engine is running; the virtual node exists only while the engine is active.
3. For virtual outputs: applications record from **“ASIO4LINUX Virtual Output: <name>”** or its monitor.
4. Verify channel mapping: a route's source and destination channel are in the cell tooltip and inspector. A stereo-linked click connects both L/R pairs when available.
5. Check that the volume in WirePlumber/PipeWire for the application stream and device is not muted (`wpctl status`, `alsamixer`).

## HDA / onboard card missing from the Output Chain (PipeWire)

PipeWire creates sink/source nodes according to the card's active WirePlumber profile.

- Run `wpctl status` and `pactl list cards`. If Built-in Audio appears only under Sources, the active profile is input-only; all `output:*` profiles may be marked `available: no` by ACP port detection.
- Switch the card to a duplex/output profile when the output is physically usable, for example:

  ```bash
  pactl set-card-profile alsa_card.pci-0000_00_1f.3 output:analog-stereo+input:analog-stereo
  ```

  (Choose the card/profile names shown by `pactl list cards short` / `pactl list cards`.) Then press **Refresh Hardware** in ASIO4LINUX.
- With PipeWire's JACK server active, the card may also appear as `system:*` ports under the JACK backend.
- The **ALSA Direct** backend talks to raw `hw:` PCMs and shows the hardware's real playback/capture capabilities even when PipeWire currently exposes only one direction. It requires the device not to be busy.

## Dropouts, XRUNs and high DSP/CPU load

- **First check real-time scheduling.** If the Performance Monitor says `No RT` / `Inactive`, install and enable RTKit (`sudo apt install rtkit && sudo systemctl enable --now rtkit-daemon`) and log out/in. Without RTKit, the fallback is an `RLIMIT_RTPRIO`/`SCHED_FIFO` allowance (see audit for the exact `limits.conf` command). The engine reports `UNKNOWN`/inactive honestly when neither is available.
- **CPU governor:** `powersave`/`schedutil` can add wake-up jitter. The audit recommends switching to `performance` while producing; the daemon never changes this itself.
- **USB autosuspend:** if `/sys/bus/usb/devices/.../power/control` is `auto` for the audio interface, disable it for that device (exact command in the audit). Suspend/resume causes clicks and even disconnects.
- **Buffer size:** 16/32-frame periods are at the hardware/scheduler limit; a supported size is not a guarantee. Increase one step (e.g. 64 → 128) and observe. 64-frame periods with a USB interface and no RT scheduling will usually drop out under load.
- **Aggregation:** independent hardware clocks require `allow_async_aggregation` and `drift_compensation`. If the measured drift exceeds `max_drift_ppm`, the clock card says **not reliable** and health becomes Critical; increase the limit only after checking the measured drift, or use a single clock domain.
- **Ring buffer metrics:** on PipeWire, non-master streams use adaptive resampling and ring buffers. Transient misses during initial lock acquisition are treated as startup artefacts; persistent underruns/overruns after lock or an `unstable` flag are reported. Large scheduling glitches or missing RT priority show up as underruns/overruns.
- **Multi-device latency estimates** include asynchronous ring targets and resampler delay. Reported latency can legitimately be smaller; estimates are intentionally conservative and never presented as measured converter latency.

## Diagnostic report for support

```bash
a4l-engine diagnostics              # writes to ~/Documents/ASIO4LINUX/exports/
a4l-engine audit
a4l-engine xruns
```

The report includes OS/kernel, component versions, device capabilities, current engine telemetry/config, validation, audit and recent XRUN events. Review it before sharing publicly: it contains hostname, device names and USB paths, but no passwords or secrets.

## Resetting

- **Configuration only:** close the app, stop the daemon, remove or rename `~/.config/asio4linux/config.toml`; on next start ASIO4LINUX regenerates the default desktop configuration.
- **Everything (profiles, preferences, logs):** `rm -rf ~/.config/asio4linux ~/.local/share/asio4linux`. Uninstall binaries/launchers with `./scripts/uninstall.sh --user --purge`.
- **Forced PipeWire clock left behind after a crash:** `pw-metadata -n settings 0 clock.force-rate 0` and `pw-metadata -n settings 0 clock.force-quantum 0`, or `a4l-engine audit --apply pipewire_clock_reset`.
- **Stale virtual nodes:** normally removed automatically on the next engine start. Manually: list `pw-dump` for nodes named `a4l_v_*` and destroy them with `pw-cli destroy <id>`.

## Logs

- Daemon launched by the desktop app: `~/.local/share/asio4linux/logs/engine.log`.
- systemd user service: `journalctl --user -u asio4linux-engine -f`.
- Desktop debug: stderr of `a4l-desktop` / the terminal running `scripts/run-dev.sh`.
- Vite dev server: `/tmp/a4l-vite.log` when started via `scripts/run-dev.sh`.
