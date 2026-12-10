#!/usr/bin/env bash
set -euo pipefail

ROOT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
VERSION="0.1.0"
ARCH="${DEB_ARCH:-amd64}"
PKG_NAME="banyux-terminal"
OUT_DIR="$ROOT_DIR/target/debian"
STAGE_DIR="$(mktemp -d)"
trap 'rm -rf "$STAGE_DIR"' EXIT

if [[ ! -x "$ROOT_DIR/target/release/banyux-terminal" ]]; then
    (cd "$ROOT_DIR" && CARGO_BUILD_JOBS="${CARGO_BUILD_JOBS:-2}" cargo build --release -p banyux-terminal)
fi

mkdir -p "$OUT_DIR"
mkdir -p "$STAGE_DIR/pkg/DEBIAN"
mkdir -p "$STAGE_DIR/pkg/usr/bin"
mkdir -p "$STAGE_DIR/pkg/usr/share/applications"
mkdir -p "$STAGE_DIR/pkg/usr/share/icons/hicolor/scalable/apps"
mkdir -p "$STAGE_DIR/pkg/usr/share/doc/$PKG_NAME"

install -Dm755 "$ROOT_DIR/target/release/banyux-terminal" "$STAGE_DIR/pkg/usr/bin/banyux-terminal"
install -Dm644 "$ROOT_DIR/resources/org.banyux.Terminal.desktop" "$STAGE_DIR/pkg/usr/share/applications/org.banyux.Terminal.desktop"
install -Dm644 "$ROOT_DIR/resources/icons/hicolor/scalable/apps/org.banyux.Terminal.svg" "$STAGE_DIR/pkg/usr/share/icons/hicolor/scalable/apps/org.banyux.Terminal.svg"
install -Dm644 "$ROOT_DIR/resources/default-config.toml" "$STAGE_DIR/pkg/usr/share/doc/$PKG_NAME/default-config.toml"

INSTALLED_KB="$(du -sk "$STAGE_DIR/pkg/usr" | awk '{print $1}')"

cat > "$STAGE_DIR/pkg/DEBIAN/control" <<EOF
Package: $PKG_NAME
Version: $VERSION
Section: x11
Priority: optional
Architecture: $ARCH
Installed-Size: $INSTALLED_KB
Depends: libc6 (>= 2.38), libgtk-4-1 (>= 4.10), libglib2.0-0t64 | libglib2.0-0, libpango-1.0-0, libcairo2, libgdk-pixbuf-2.0-0
Maintainer: Mukutist <banyux-dev@mukutist.my.id>
Homepage: https://mukutist.my.id
Description: Native GTK4 terminal emulator for BANYUX OS and Linux
 BANYUX Terminal is a fast, lightweight native Linux terminal emulator built in
 Rust and GTK4 featuring tabs, split panes, bounded scrollback, GPU/CPU batched
 cell rendering, scrollback search, command palette, and TOML configuration.
EOF

chmod 0755 "$STAGE_DIR/pkg/DEBIAN"
chmod 0644 "$STAGE_DIR/pkg/DEBIAN/control"

DEB_FILE="$OUT_DIR/${PKG_NAME}_${VERSION}_${ARCH}.deb"
rm -f "$DEB_FILE"

if command -v dpkg-deb >/dev/null 2>&1; then
    dpkg-deb --root-owner-group --build "$STAGE_DIR/pkg" "$DEB_FILE"
else
    # Portable Debian binary package 2.0 assembly using standard GNU tar + binutils ar
    printf '2.0\n' > "$STAGE_DIR/debian-binary"
    (cd "$STAGE_DIR/pkg/DEBIAN" && tar --owner=0 --group=0 -czf "$STAGE_DIR/control.tar.gz" ./control)
    (cd "$STAGE_DIR/pkg" && tar --owner=0 --group=0 -czf "$STAGE_DIR/data.tar.gz" ./usr)
    (cd "$STAGE_DIR" && ar rcs "$DEB_FILE" debian-binary control.tar.gz data.tar.gz)
fi

echo "[BANYUX Terminal] Built Debian package: $DEB_FILE"
