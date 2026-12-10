#!/usr/bin/env bash
set -euo pipefail

PREFIX="${PREFIX:-$HOME/.local}"
rm -f "$PREFIX/bin/banyux-terminal"
rm -f "$PREFIX/share/applications/org.banyux.Terminal.desktop"
rm -f "$PREFIX/share/icons/hicolor/scalable/apps/org.banyux.Terminal.svg"

if command -v update-desktop-database >/dev/null 2>&1; then
    update-desktop-database "$PREFIX/share/applications" >/dev/null 2>&1 || true
fi

echo "[BANYUX Terminal] Uninstalled from $PREFIX"
echo "Note: User configuration in ~/.config/banyux-terminal was preserved."
