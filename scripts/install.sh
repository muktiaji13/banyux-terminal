#!/usr/bin/env bash
set -euo pipefail

ROOT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
PREFIX="${PREFIX:-$HOME/.local}"
BIN_DIR="$PREFIX/bin"
APP_DIR="$PREFIX/share/applications"
ICON_DIR="$PREFIX/share/icons/hicolor/scalable/apps"

if [[ ! -x "$ROOT_DIR/target/release/banyux-terminal" ]]; then
    echo "[BANYUX Terminal] Building release binary..."
    (cd "$ROOT_DIR" && CARGO_BUILD_JOBS="${CARGO_BUILD_JOBS:-2}" cargo build --release -p banyux-terminal)
fi

install -Dm755 "$ROOT_DIR/target/release/banyux-terminal" "$BIN_DIR/banyux-terminal"
install -Dm644 "$ROOT_DIR/resources/org.banyux.Terminal.desktop" "$APP_DIR/org.banyux.Terminal.desktop"
install -Dm644 "$ROOT_DIR/resources/icons/hicolor/scalable/apps/org.banyux.Terminal.svg" "$ICON_DIR/org.banyux.Terminal.svg"

if command -v gtk-update-icon-cache >/dev/null 2>&1; then
    gtk-update-icon-cache -f -t "$PREFIX/share/icons/hicolor" >/dev/null 2>&1 || true
fi
if command -v update-desktop-database >/dev/null 2>&1; then
    update-desktop-database "$APP_DIR" >/dev/null 2>&1 || true
fi

echo "[BANYUX Terminal] Installed successfully to $BIN_DIR/banyux-terminal"
