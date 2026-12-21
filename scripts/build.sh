#!/usr/bin/env bash
# Build ASIO4LINUX release binaries (engine + desktop) into target/release.
set -euo pipefail
ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
export PATH="$HOME/.cargo/bin:$PATH"

echo "==> Building frontend"
(cd "$ROOT/apps/desktop" && npm install --no-audit --no-fund && npm run build)

echo "==> Building Rust workspace (release)"
(cd "$ROOT" && cargo build --release -p a4l-engine -p a4l-desktop)

echo "==> Built:"
ls -lh "$ROOT/target/release/a4l-engine" "$ROOT/target/release/a4l-desktop"
echo "Install with: ./scripts/install.sh --user --no-build"
