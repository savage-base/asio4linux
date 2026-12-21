#!/usr/bin/env bash
# Development launcher: Vite dev server + engine daemon + Tauri debug shell.
# For a standalone installed app, use ./scripts/install.sh --user instead.
set -euo pipefail
ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
export PATH="$HOME/.cargo/bin:$PATH"
cd "$ROOT"

if [[ ! -x target/debug/a4l-engine || ! -x target/debug/a4l-desktop ]]; then
  echo "==> Building debug binaries"
  (cd apps/desktop && [[ -d node_modules ]] || npm install --no-audit --no-fund)
  cargo build -p a4l-engine -p a4l-desktop
fi

if ! pgrep -x a4l-engine >/dev/null 2>&1; then
  echo "==> Starting engine daemon"
  mkdir -p "$HOME/.local/share/asio4linux/logs"
  nohup target/debug/a4l-engine daemon >> "$HOME/.local/share/asio4linux/logs/engine.log" 2>&1 &
  sleep 1
fi

if ! curl -fsS -m 1 http://127.0.0.1:1420/ >/dev/null 2>&1; then
  echo "==> Starting Vite dev server on http://127.0.0.1:1420"
  (cd apps/desktop && nohup npm run dev > /tmp/a4l-vite.log 2>&1 &)
  for _ in $(seq 1 40); do
    curl -fsS -m 1 http://127.0.0.1:1420/ >/dev/null 2>&1 && break
    sleep 0.25
  done
fi

echo "==> Launching ASIO4LINUX desktop (debug shell, frontend from Vite)"
if [[ -z "${WAYLAND_DISPLAY:-}" || "${A4L_FORCE_X11:-0}" == "1" ]]; then
  exec env GDK_BACKEND=x11 WEBKIT_DISABLE_COMPOSITING_MODE=1 target/debug/a4l-desktop
else
  exec target/debug/a4l-desktop
fi
