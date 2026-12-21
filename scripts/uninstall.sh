#!/usr/bin/env bash
# Remove an ASIO4LINUX --user or --system installation. User configuration and
# profiles in ~/.config/asio4linux are kept unless --purge is given.
set -euo pipefail

MODE="user"
PURGE=0
for arg in "$@"; do
  case "$arg" in
    --user) MODE="user" ;;
    --system) MODE="system" ;;
    --purge) PURGE=1 ;;
    -h|--help) sed -n '2,5p' "$0"; exit 0 ;;
    *) echo "unknown option: $arg" >&2; exit 2 ;;
  esac
done

if [[ "$MODE" == "system" ]]; then
  PREFIX="${PREFIX:-/usr/local}"
  SUDO="sudo"; [[ $EUID -eq 0 ]] && SUDO=""
  BIN_DIR="$PREFIX/bin"; APP_DIR="$PREFIX/share/applications"; ICON_DIR="$PREFIX/share/icons/hicolor/256x256/apps"
  UNIT_DIR="$PREFIX/lib/systemd/user"; DOC_DIR="$PREFIX/share/doc/asio4linux"
else
  BIN_DIR="$HOME/.local/bin"; APP_DIR="$HOME/.local/share/applications"; ICON_DIR="$HOME/.local/share/icons/hicolor/256x256/apps"
  UNIT_DIR="$HOME/.config/systemd/user"; DOC_DIR="$HOME/.local/share/doc/asio4linux"
  SUDO=""
fi

if command -v systemctl >/dev/null 2>&1 && [[ -d /run/systemd/system ]]; then
  systemctl --user disable --now asio4linux-engine.service >/dev/null 2>&1 || true
fi
# Stop a manually started daemon for this user.
if command -v pkill >/dev/null 2>&1 && [[ "$MODE" == "user" ]]; then
  pkill -x a4l-desktop >/dev/null 2>&1 || true
  pkill -x a4l-engine >/dev/null 2>&1 || true
fi

$SUDO rm -f "$BIN_DIR/a4l-engine" "$BIN_DIR/a4l-desktop" \
  "$APP_DIR/asio4linux.desktop" "$ICON_DIR/asio4linux.png" \
  "$UNIT_DIR/asio4linux-engine.service"
$SUDO rm -rf "$DOC_DIR"
if command -v systemctl >/dev/null 2>&1 && [[ -d /run/systemd/system ]]; then
  systemctl --user daemon-reload >/dev/null 2>&1 || true
fi
if [[ $PURGE -eq 1 ]]; then
  rm -rf "$HOME/.config/asio4linux" "$HOME/.local/share/asio4linux"
  echo "Removed user configuration, profiles and logs."
fi
echo "ASIO4LINUX binaries and launchers removed."
