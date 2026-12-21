#!/usr/bin/env bash
# ASIO4LINUX installer.
#
#   ./scripts/install.sh --user     install for the current user (default; no root)
#   ./scripts/install.sh --system   install system-wide under /usr/local (uses sudo)
#   ./scripts/install.sh --deps     install build/runtime dependencies with apt (uses sudo)
#   ./scripts/install.sh --no-build skip `cargo build --release`
#
# Environment:
#   PREFIX   installation prefix for --user (default: ~/.local)
#   CARGO    cargo binary (default: cargo or ~/.cargo/bin/cargo)
set -euo pipefail

ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
MODE="user"
BUILD=1
INSTALL_DEPS=0

for arg in "$@"; do
  case "$arg" in
    --user) MODE="user" ;;
    --system) MODE="system" ;;
    --no-build) BUILD=0 ;;
    --deps) INSTALL_DEPS=1 ;;
    -h|--help) sed -n '2,14p' "$0"; exit 0 ;;
    *) echo "unknown option: $arg" >&2; exit 2 ;;
  esac
done

if [[ "$MODE" == "system" ]]; then
  PREFIX="${PREFIX:-/usr/local}"
  SUDO="sudo"
  if [[ $EUID -eq 0 ]]; then SUDO=""; fi
else
  PREFIX="${PREFIX:-$HOME/.local}"
  SUDO=""
fi

say() { printf '\033[1;34m==>\033[0m %s\n' "$*"; }

install_deps() {
  if ! command -v apt-get >/dev/null 2>&1; then
    echo "Automatic dependency installation is only implemented for apt-based distributions (Ubuntu, Debian, Linux Mint, Zorin, MX Linux)." >&2
    echo "See docs/BUILDING.md for the package list on other distributions." >&2
    exit 1
  fi
  say "Installing build and runtime dependencies (sudo required)"
  sudo apt-get update
  sudo apt-get install -y --no-install-recommends \
    build-essential curl wget file pkg-config libssl-dev \
    libwebkit2gtk-4.1-dev libgtk-3-dev librsvg2-dev libayatana-appindicator3-dev \
    libpipewire-0.3-dev libasound2-dev libjack-jackd2-dev \
    pipewire pipewire-pulse wireplumber pipewire-jack alsa-utils rtkit
}

if [[ $INSTALL_DEPS -eq 1 ]]; then
  install_deps
fi

if [[ $BUILD -eq 1 ]]; then
  CARGO_BIN="${CARGO:-cargo}"
  if ! command -v "$CARGO_BIN" >/dev/null 2>&1 && [[ -x "$HOME/.cargo/bin/cargo" ]]; then
    CARGO_BIN="$HOME/.cargo/bin/cargo"
  fi
  if ! command -v "$CARGO_BIN" >/dev/null 2>&1; then
    echo "Rust/Cargo was not found. Install it from https://rustup.rs and run this script again (or use --no-build to install prebuilt binaries)." >&2
    exit 1
  fi
  say "Building ASIO4LINUX (release, this can take several minutes)"
  (cd "$ROOT/apps/desktop" && npm install --no-audit --no-fund && npm run build)
  (cd "$ROOT" && "$CARGO_BIN" build --release -p a4l-engine -p a4l-desktop)
fi

BIN_SRC="$ROOT/target/release"
for f in a4l-engine a4l-desktop; do
  if [[ ! -x "$BIN_SRC/$f" ]]; then
    echo "Missing $BIN_SRC/$f. Build first (omit --no-build) or build with: cargo build --release -p a4l-engine -p a4l-desktop" >&2
    exit 1
  fi
done

BIN_DIR="$PREFIX/bin"
ICON_DIR="$PREFIX/share/icons/hicolor/256x256/apps"
APP_DIR="$PREFIX/share/applications"
UNIT_DIR="$PREFIX/lib/systemd/user"
DOC_DIR="$PREFIX/share/doc/asio4linux"
SYSTEMD_DIR="$PREFIX/lib/systemd/user"
if [[ "$MODE" == "user" ]]; then
  UNIT_DIR="$HOME/.config/systemd/user"
  SYSTEMD_DIR="$UNIT_DIR"
  APP_DIR="$HOME/.local/share/applications"
  ICON_DIR="$HOME/.local/share/icons/hicolor/256x256/apps"
  DOC_DIR="$HOME/.local/share/doc/asio4linux"
  BIN_DIR="${BIN_DIR:-$HOME/.local/bin}"
fi

say "Installing binaries to $BIN_DIR"
$SUDO install -d "$BIN_DIR" "$ICON_DIR" "$APP_DIR" "$DOC_DIR"
$SUDO install -m 0755 "$BIN_SRC/a4l-engine" "$BIN_DIR/a4l-engine"
$SUDO install -m 0755 "$BIN_SRC/a4l-desktop" "$BIN_DIR/a4l-desktop"

say "Installing icon and desktop launcher"
$SUDO install -m 0644 "$ROOT/apps/desktop/src-tauri/icons/icon.png" "$ICON_DIR/asio4linux.png"
TMP_DESKTOP="$(mktemp)"
sed -e "s|@BIN_DIR@|$BIN_DIR|g" -e "s|@ICON_PATH@|$ICON_DIR/asio4linux.png|g" \
  "$ROOT/packaging/asio4linux.desktop.in" > "$TMP_DESKTOP"
$SUDO install -m 0644 "$TMP_DESKTOP" "$APP_DIR/asio4linux.desktop"
rm -f "$TMP_DESKTOP"
if command -v update-desktop-database >/dev/null 2>&1; then
  $SUDO update-desktop-database "$APP_DIR" >/dev/null 2>&1 || true
fi
if command -v gtk-update-icon-cache >/dev/null 2>&1; then
  $SUDO gtk-update-icon-cache -q "$PREFIX/share/icons/hicolor" >/dev/null 2>&1 || true
fi

say "Installing documentation"
for doc in README.md docs/ARCHITECTURE.md docs/PROTOCOL.md docs/TROUBLESHOOTING.md docs/DEVELOPMENT.md; do
  if [[ -f "$ROOT/$doc" ]]; then
    $SUDO install -m 0644 "$ROOT/$doc" "$DOC_DIR/$(basename "$doc")"
  fi
done

say "Installing systemd user unit"
$SUDO install -d "$UNIT_DIR"
TMP_UNIT="$(mktemp)"
sed -e "s|@BIN_DIR@|$BIN_DIR|g" -e "s|@DOC_DIR@|$DOC_DIR|g" \
  "$ROOT/packaging/asio4linux-engine.service.in" > "$TMP_UNIT"
$SUDO install -m 0644 "$TMP_UNIT" "$UNIT_DIR/asio4linux-engine.service"
rm -f "$TMP_UNIT"
if command -v systemctl >/dev/null 2>&1 && [[ -d /run/systemd/system ]]; then
  systemctl --user daemon-reload || true
  systemctl --user enable asio4linux-engine.service || true
  say "Enabled asio4linux-engine.service as a systemd user service"
else
  say "systemd user session not detected; the desktop app will start the engine daemon on demand"
fi

case ":$PATH:" in
  *":$BIN_DIR:"*) ;;
  *) say "Note: $BIN_DIR is not on your PATH. Use the absolute path or add it to PATH." ;;
esac

say "Installed."
echo "  Desktop app : $BIN_DIR/a4l-desktop"
echo "  Engine CLI  : $BIN_DIR/a4l-engine"
echo "  Launcher    : $APP_DIR/asio4linux.desktop (search for \"ASIO4LINUX\" in your application menu)"
