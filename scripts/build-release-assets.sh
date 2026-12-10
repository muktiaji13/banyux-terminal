#!/usr/bin/env bash
set -euo pipefail

ROOT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
VERSION="${1:-0.1.1}"
OUT_DIR="${2:-$ROOT_DIR/dist}"

rm -rf "$OUT_DIR"
mkdir -p "$OUT_DIR"

if [[ ! -x "$ROOT_DIR/target/release/banyux-terminal" ]]; then
    (cd "$ROOT_DIR" && CARGO_BUILD_JOBS="${CARGO_BUILD_JOBS:-2}" cargo build --release -p banyux-terminal)
fi

"$ROOT_DIR/scripts/build-deb.sh" "$VERSION" "$OUT_DIR"

TAR_STAGE="$(mktemp -d)"
trap 'rm -rf "$TAR_STAGE"' EXIT
BUNDLE_NAME="banyux-terminal-${VERSION}-linux-x86_64"
BUNDLE_DIR="$TAR_STAGE/$BUNDLE_NAME"
mkdir -p "$BUNDLE_DIR/usr/bin"
mkdir -p "$BUNDLE_DIR/usr/share/applications"
mkdir -p "$BUNDLE_DIR/usr/share/icons/hicolor/scalable/apps"

install -Dm755 "$ROOT_DIR/target/release/banyux-terminal" "$BUNDLE_DIR/usr/bin/banyux-terminal"
ln -s banyux-terminal "$BUNDLE_DIR/usr/bin/banyux-fetch"
install -Dm644 "$ROOT_DIR/resources/org.banyux.Terminal.desktop" "$BUNDLE_DIR/usr/share/applications/org.banyux.Terminal.desktop"
install -Dm644 "$ROOT_DIR/resources/icons/hicolor/scalable/apps/org.banyux.Terminal.svg" \
    "$BUNDLE_DIR/usr/share/icons/hicolor/scalable/apps/org.banyux.Terminal.svg"
for sz in 16 24 32 48 64 128 256; do
    if [[ -f "$ROOT_DIR/resources/icons/hicolor/${sz}x${sz}/apps/org.banyux.Terminal.png" ]]; then
        install -Dm644 "$ROOT_DIR/resources/icons/hicolor/${sz}x${sz}/apps/org.banyux.Terminal.png" \
            "$BUNDLE_DIR/usr/share/icons/hicolor/${sz}x${sz}/apps/org.banyux.Terminal.png"
    fi
done
install -Dm755 "$ROOT_DIR/scripts/install.sh" "$BUNDLE_DIR/install.sh"
install -Dm755 "$ROOT_DIR/scripts/uninstall.sh" "$BUNDLE_DIR/uninstall.sh"
install -Dm644 "$ROOT_DIR/packaging/release/INSTALL.md" "$BUNDLE_DIR/INSTALL.md"
install -Dm644 "$ROOT_DIR/LICENSE" "$BUNDLE_DIR/LICENSE"

TAR_OUT="$OUT_DIR/${BUNDLE_NAME}.tar.gz"
tar -C "$TAR_STAGE" -czf "$TAR_OUT" "$BUNDLE_NAME"

cp -a "$ROOT_DIR/scripts/install.sh" "$OUT_DIR/install.sh"
cp -a "$ROOT_DIR/packaging/release/INSTALL.md" "$OUT_DIR/INSTALL.md"

(
    cd "$OUT_DIR"
    sha256sum ./* > SHA256SUMS
)

echo "[BANYUX Terminal] Release assets generated in $OUT_DIR"
