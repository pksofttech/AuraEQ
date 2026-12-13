#!/usr/bin/env bash
set -euo pipefail

ROOT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
CALLER_PWD="$(pwd)"

SKIP_BUILD=0
VERSION=""
ARCH=""
OUT_DIR=""

usage() {
    cat <<'EOF'
Usage: scripts/build-deb.sh [OPTIONS]

Build a Debian (.deb) package for AuraEQ with FreeDesktop .desktop entry,
hicolor SVG/PNG icon theme assets, pixmap fallback, and documentation.

Options:
  --skip-build        Skip 'cargo build --release' and reuse target/release/auraeq
  --version <ver>     Override Debian package version (default: Cargo.toml workspace version)
  --arch <arch>       Override Debian architecture (default: dpkg --print-architecture)
  --out-dir <dir>     Output directory for the .deb artifact (default: dist)
  -h, --help          Show this help message
EOF
}

while [[ $# -gt 0 ]]; do
    case "$1" in
        --skip-build)
            SKIP_BUILD=1
            shift
            ;;
        --version)
            if [[ $# -lt 2 || -z "$2" ]]; then
                echo "Error: --version requires a non-empty value" >&2
                exit 1
            fi
            VERSION="$2"
            shift 2
            ;;
        --arch)
            if [[ $# -lt 2 || -z "$2" ]]; then
                echo "Error: --arch requires a non-empty value" >&2
                exit 1
            fi
            ARCH="$2"
            shift 2
            ;;
        --out-dir)
            if [[ $# -lt 2 || -z "$2" ]]; then
                echo "Error: --out-dir requires a non-empty value" >&2
                exit 1
            fi
            OUT_DIR="$2"
            shift 2
            ;;
        -h|--help)
            usage
            exit 0
            ;;
        *)
            echo "Error: unknown argument '$1'" >&2
            usage >&2
            exit 1
            ;;
    esac
done

if [[ -z "$OUT_DIR" ]]; then
    OUT_DIR="$ROOT_DIR/dist"
elif [[ "$OUT_DIR" != /* ]]; then
    OUT_DIR="$CALLER_PWD/$OUT_DIR"
fi

cd "$ROOT_DIR"

if ! command -v dpkg-deb >/dev/null 2>&1; then
    echo "Error: 'dpkg-deb' is required to build .deb packages" >&2
    exit 1
fi

if [[ -z "$VERSION" ]]; then
    VERSION="$(awk '
        /^\[workspace\.package\]/ { in_section = 1; next }
        /^\[/ { in_section = 0 }
        in_section && /^version[[:space:]]*=/ {
            gsub(/^version[[:space:]]*=[[:space:]]*"|".*$/, "")
            print
            exit
        }
    ' "$ROOT_DIR/Cargo.toml")"
fi

if [[ -z "$VERSION" ]]; then
    echo "Error: failed to determine version from Cargo.toml" >&2
    exit 1
fi

if [[ -z "$ARCH" ]]; then
    ARCH="$(dpkg --print-architecture)"
fi

BIN_PATH="$ROOT_DIR/target/release/auraeq"

if [[ "$SKIP_BUILD" -eq 0 ]]; then
    echo "==> Building release binary (auraeq)..."
    cargo build --release -p aura-app --bin auraeq
fi

if [[ ! -x "$BIN_PATH" ]]; then
    echo "Error: release binary not found or not executable at '$BIN_PATH'." >&2
    echo "Run without --skip-build or run 'cargo build --release -p aura-app --bin auraeq' first." >&2
    exit 1
fi

# Verify all required packaging assets exist before staging
REQUIRED_FILES=(
    "$ROOT_DIR/packaging/linux/auraeq.desktop"
    "$ROOT_DIR/assets/auraeq.svg"
    "$ROOT_DIR/assets/icons/hicolor/48x48/apps/auraeq.png"
    "$ROOT_DIR/assets/icons/hicolor/64x64/apps/auraeq.png"
    "$ROOT_DIR/assets/icons/hicolor/128x128/apps/auraeq.png"
    "$ROOT_DIR/assets/icons/hicolor/256x256/apps/auraeq.png"
    "$ROOT_DIR/assets/icons/hicolor/512x512/apps/auraeq.png"
    "$ROOT_DIR/LICENSE"
    "$ROOT_DIR/README.md"
    "$ROOT_DIR/docs/PIPEWIRE_GUIDE.md"
)

for req in "${REQUIRED_FILES[@]}"; do
    if [[ ! -f "$req" ]]; then
        echo "Error: required packaging asset missing: $req" >&2
        exit 1
    fi
done

STAGE_DIR="$(mktemp -d)"
cleanup() {
    rm -rf "$STAGE_DIR"
}
trap cleanup EXIT

chmod 0755 "$STAGE_DIR"

echo "==> Staging Debian package tree (auraeq ${VERSION} / ${ARCH})..."

install -d -m 0755 \
    "$STAGE_DIR/DEBIAN" \
    "$STAGE_DIR/usr/bin" \
    "$STAGE_DIR/usr/share/applications" \
    "$STAGE_DIR/usr/share/icons/hicolor/scalable/apps" \
    "$STAGE_DIR/usr/share/pixmaps" \
    "$STAGE_DIR/usr/share/doc/auraeq"

# Binary (stripped copy)
install -m 0755 "$BIN_PATH" "$STAGE_DIR/usr/bin/auraeq"
if command -v strip >/dev/null 2>&1; then
    strip --strip-unneeded "$STAGE_DIR/usr/bin/auraeq" || strip "$STAGE_DIR/usr/bin/auraeq"
fi

# Desktop entry
install -m 0644 \
    "$ROOT_DIR/packaging/linux/auraeq.desktop" \
    "$STAGE_DIR/usr/share/applications/auraeq.desktop"

# FreeDesktop hicolor icons (scalable SVG + raster PNGs)
install -m 0644 \
    "$ROOT_DIR/assets/auraeq.svg" \
    "$STAGE_DIR/usr/share/icons/hicolor/scalable/apps/auraeq.svg"

for size in 48 64 128 256 512; do
    install -d -m 0755 "$STAGE_DIR/usr/share/icons/hicolor/${size}x${size}/apps"
    install -m 0644 \
        "$ROOT_DIR/assets/icons/hicolor/${size}x${size}/apps/auraeq.png" \
        "$STAGE_DIR/usr/share/icons/hicolor/${size}x${size}/apps/auraeq.png"
done

# Legacy pixmap fallback
install -m 0644 \
    "$ROOT_DIR/assets/icons/hicolor/256x256/apps/auraeq.png" \
    "$STAGE_DIR/usr/share/pixmaps/auraeq.png"

# Documentation & copyright
install -m 0644 "$ROOT_DIR/LICENSE" "$STAGE_DIR/usr/share/doc/auraeq/copyright"
install -m 0644 "$ROOT_DIR/README.md" "$STAGE_DIR/usr/share/doc/auraeq/README.md"
install -m 0644 "$ROOT_DIR/docs/PIPEWIRE_GUIDE.md" "$STAGE_DIR/usr/share/doc/auraeq/PIPEWIRE_GUIDE.md"

# Generate DEBIAN/md5sums for all files under usr/
(
    cd "$STAGE_DIR"
    find usr -type f | LC_ALL=C sort | xargs md5sum > DEBIAN/md5sums
)
chmod 0644 "$STAGE_DIR/DEBIAN/md5sums"

# Compute installed size in KiB
INSTALLED_SIZE="$(du -sk "$STAGE_DIR/usr" | awk '{print $1}')"

# Write DEBIAN/control
cat > "$STAGE_DIR/DEBIAN/control" <<EOF
Package: auraeq
Version: ${VERSION}
Section: sound
Priority: optional
Architecture: ${ARCH}
Maintainer: AuraEQ Contributors <auraeq@users.noreply.github.com>
Homepage: https://github.com/pksofttech/AuraEQ
Installed-Size: ${INSTALLED_SIZE}
Depends: libc6, libgcc-s1, libgl1 | libegl1, libfontconfig1, libxkbcommon0
Recommends: pipewire, wireplumber, pulseaudio-utils, pipewire-pulse
Description: Safe 10-band system-wide desktop graphic & parametric equalizer
 AuraEQ is a cross-platform 10-band graphic and parametric audio equalizer
 written in pure safe Rust. On Linux it integrates with PipeWire filter-chain
 with automatic config backups and feedback-loop protection, plus a live FFT
 spectrum analyzer and bilingual (English/Thai) desktop UI.
EOF
chmod 0644 "$STAGE_DIR/DEBIAN/control"

# Write DEBIAN/postinst and DEBIAN/postrm
for hook in postinst postrm; do
    cat > "$STAGE_DIR/DEBIAN/${hook}" <<'EOF'
#!/bin/sh
set -e
if command -v gtk-update-icon-cache >/dev/null 2>&1; then
    gtk-update-icon-cache -f -q -t /usr/share/icons/hicolor || true
fi
if command -v update-desktop-database >/dev/null 2>&1; then
    update-desktop-database -q /usr/share/applications || true
fi
EOF
    chmod 0755 "$STAGE_DIR/DEBIAN/${hook}"
done

mkdir -p "$OUT_DIR"
DEB_PATH="$OUT_DIR/auraeq_${VERSION}_${ARCH}.deb"

echo "==> Building ${DEB_PATH}..."
dpkg-deb --build --root-owner-group "$STAGE_DIR" "$DEB_PATH"

DEB_SIZE="$(du -h "$DEB_PATH" | awk '{print $1}')"
echo ""
echo "==> Successfully built: ${DEB_PATH} (${DEB_SIZE})"
echo ""
echo "==> Package metadata (dpkg-deb --info):"
dpkg-deb --info "$DEB_PATH"
echo ""
echo "==> Package contents (dpkg-deb --contents):"
dpkg-deb --contents "$DEB_PATH"
