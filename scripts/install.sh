#!/usr/bin/env bash
set -euo pipefail

SCRIPT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
# Release bundles ship this script at their root (next to usr/); a source checkout keeps it in scripts/.
if [[ -x "$SCRIPT_DIR/usr/bin/banyux-terminal" || -x "$SCRIPT_DIR/bin/banyux-terminal" ]]; then
    ROOT_DIR="$SCRIPT_DIR"
else
    ROOT_DIR="$(cd "$SCRIPT_DIR/.." && pwd)"
fi
PREFIX="${PREFIX:-$HOME/.local}"
BIN_DIR="$PREFIX/bin"
APP_DIR="$PREFIX/share/applications"
HICOLOR_DIR="$PREFIX/share/icons/hicolor"

if [[ -x "$ROOT_DIR/bin/banyux-terminal" ]]; then
    SRC_BIN="$ROOT_DIR/bin/banyux-terminal"
elif [[ -x "$ROOT_DIR/usr/bin/banyux-terminal" ]]; then
    SRC_BIN="$ROOT_DIR/usr/bin/banyux-terminal"
elif [[ -x "$ROOT_DIR/target/release/banyux-terminal" ]]; then
    SRC_BIN="$ROOT_DIR/target/release/banyux-terminal"
else
    echo "[BANYUX Terminal] Building release binary..."
    (cd "$ROOT_DIR" && CARGO_BUILD_JOBS="${CARGO_BUILD_JOBS:-2}" cargo build --release -p banyux-terminal)
    SRC_BIN="$ROOT_DIR/target/release/banyux-terminal"
fi

RES_DIR="$ROOT_DIR/resources"
if [[ ! -d "$RES_DIR" && -d "$ROOT_DIR/usr/share" ]]; then
    install -Dm755 "$SRC_BIN" "$BIN_DIR/banyux-terminal"
    install -Dm644 "$ROOT_DIR/usr/share/applications/org.banyux.Terminal.desktop" "$APP_DIR/org.banyux.Terminal.desktop"
    cp -a "$ROOT_DIR/usr/share/icons/hicolor/." "$HICOLOR_DIR/"
else
    install -Dm755 "$SRC_BIN" "$BIN_DIR/banyux-terminal"
    install -Dm644 "$RES_DIR/org.banyux.Terminal.desktop" "$APP_DIR/org.banyux.Terminal.desktop"
    install -Dm644 "$RES_DIR/icons/hicolor/scalable/apps/org.banyux.Terminal.svg" \
        "$HICOLOR_DIR/scalable/apps/org.banyux.Terminal.svg"
    for sz in 16 24 32 48 64 128 256; do
        if [[ -f "$RES_DIR/icons/hicolor/${sz}x${sz}/apps/org.banyux.Terminal.png" ]]; then
            install -Dm644 "$RES_DIR/icons/hicolor/${sz}x${sz}/apps/org.banyux.Terminal.png" \
                "$HICOLOR_DIR/${sz}x${sz}/apps/org.banyux.Terminal.png"
        fi
    done
fi

# Point Exec= and TryExec= to the exact installed binary path so desktop search menus
# (XFCE Whisker/Appfinder, GNOME, KDE) always discover it even when ~/.local/bin is not in DM PATH.
sed -i "s|^Exec=banyux-terminal|Exec=${BIN_DIR}/banyux-terminal|g" "$APP_DIR/org.banyux.Terminal.desktop"
sed -i "s|^TryExec=banyux-terminal|TryExec=${BIN_DIR}/banyux-terminal|g" "$APP_DIR/org.banyux.Terminal.desktop"
chmod 0644 "$APP_DIR/org.banyux.Terminal.desktop"

# `banyux-fetch` = same binary, prints the BANYUX logo with system details.
ln -sf banyux-terminal "$BIN_DIR/banyux-fetch"

if command -v gtk-update-icon-cache >/dev/null 2>&1; then
    gtk-update-icon-cache -f -t "$HICOLOR_DIR" >/dev/null 2>&1 || true
fi
if command -v gtk4-update-icon-cache >/dev/null 2>&1; then
    gtk4-update-icon-cache -f -t "$HICOLOR_DIR" >/dev/null 2>&1 || true
fi
if command -v update-desktop-database >/dev/null 2>&1; then
    update-desktop-database "$APP_DIR" >/dev/null 2>&1 || true
fi
if command -v xdg-desktop-menu >/dev/null 2>&1; then
    xdg-desktop-menu forceupdate >/dev/null 2>&1 || true
fi

echo "[BANYUX Terminal] Installed successfully to $BIN_DIR/banyux-terminal"
echo "[BANYUX Terminal] Desktop launcher ready at $APP_DIR/org.banyux.Terminal.desktop"
