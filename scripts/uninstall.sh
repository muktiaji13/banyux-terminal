#!/usr/bin/env bash
set -euo pipefail

PREFIX="${PREFIX:-$HOME/.local}"
rm -f "$PREFIX/bin/banyux-terminal" "$PREFIX/bin/banyux-fetch"
rm -f "$PREFIX/share/applications/org.banyux.Terminal.desktop"
rm -f "$PREFIX/share/icons/hicolor/scalable/apps/org.banyux.Terminal.svg"
for sz in 16 24 32 48 64 128 256; do
    rm -f "$PREFIX/share/icons/hicolor/${sz}x${sz}/apps/org.banyux.Terminal.png"
done

if command -v gtk-update-icon-cache >/dev/null 2>&1; then
    gtk-update-icon-cache -f -t "$PREFIX/share/icons/hicolor" >/dev/null 2>&1 || true
fi
if command -v update-desktop-database >/dev/null 2>&1; then
    update-desktop-database "$PREFIX/share/applications" >/dev/null 2>&1 || true
fi
if command -v xdg-desktop-menu >/dev/null 2>&1; then
    xdg-desktop-menu forceupdate >/dev/null 2>&1 || true
fi

echo "[BANYUX Terminal] Uninstalled from $PREFIX"
echo "Note: User configuration in ~/.config/banyux-terminal was preserved."
