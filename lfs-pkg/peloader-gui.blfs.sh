#!/bin/sh
# BLFS build & install script for peloader-gui-0.1.0 (graphical X11 plugin for peloader).
#
# Dependencies:
#   - peloader-0.1.0 (base LFS package)
#   - Rust (rustc >= 1.70; cargo optional, zero external crates required)
#   - Xorg Libraries (libX11)
#
# Usage:
#   ./peloader-gui.blfs.sh                  # Build & install to /usr
#   DESTDIR=/tmp/pkg ./peloader-gui.blfs.sh # Stage into DESTDIR for package managers

set -eu

PREFIX="${PREFIX:-/usr}"
DESTDIR="${DESTDIR:-}"

SCRIPT_DIR="$(cd "$(dirname "$0")" && pwd)"
if [ -f "${SCRIPT_DIR}/peloader-gui/Cargo.toml" ]; then
    SRC_ROOT="${SCRIPT_DIR}/peloader-gui"
    PKG_ROOT="${SCRIPT_DIR}"
elif [ -f "${SCRIPT_DIR}/../peloader-gui/Cargo.toml" ]; then
    SRC_ROOT="$(cd "${SCRIPT_DIR}/../peloader-gui" && pwd)"
    PKG_ROOT="$(cd "${SCRIPT_DIR}/.." && pwd)"
elif [ -f "${SCRIPT_DIR}/Cargo.toml" ]; then
    SRC_ROOT="${SCRIPT_DIR}"
    PKG_ROOT="${SCRIPT_DIR}"
else
    echo "error: cannot locate peloader-gui Cargo.toml" >&2
    exit 1
fi

# Verify X11 is available on BLFS
if command -v pkg-config >/dev/null 2>&1; then
    if ! pkg-config --exists x11; then
        echo "warning: pkg-config did not find 'x11'; ensure BLFS Xorg Libraries (libX11) are installed." >&2
    fi
fi

echo "==> Building peloader-gui-0.1.0 (BLFS X11 graphical plugin)"
mkdir -p "${SRC_ROOT}/target/release"
if command -v cargo >/dev/null 2>&1; then
    (cd "${SRC_ROOT}" && cargo build --release --offline)
    LIB_PATH="${SRC_ROOT}/target/release/libpeloader_gui.so"
elif command -v rustc >/dev/null 2>&1; then
    rustc --edition 2021 --crate-type cdylib -O -l X11 \
        "${SRC_ROOT}/src/lib.rs" -o "${SRC_ROOT}/target/release/libpeloader_gui.so"
    LIB_PATH="${SRC_ROOT}/target/release/libpeloader_gui.so"
else
    echo "error: neither cargo nor rustc found in PATH" >&2
    exit 1
fi

echo "==> Installing libpeloader_gui.so to ${DESTDIR}${PREFIX}/lib/peloader"
install -vdm755 "${DESTDIR}${PREFIX}/lib/peloader"
install -vm755 "${LIB_PATH}" "${DESTDIR}${PREFIX}/lib/peloader/libpeloader_gui.so"

# Install FreeDesktop .desktop handler for graphical .exe files
DESKTOP_FILE=""
if [ -f "${PKG_ROOT}/lfs-pkg/peloader.desktop" ]; then
    DESKTOP_FILE="${PKG_ROOT}/lfs-pkg/peloader.desktop"
elif [ -f "${PKG_ROOT}/peloader.desktop" ]; then
    DESKTOP_FILE="${PKG_ROOT}/peloader.desktop"
fi

if [ -n "${DESKTOP_FILE}" ] && [ -f "${DESKTOP_FILE}" ]; then
    install -vdm755 "${DESTDIR}${PREFIX}/share/applications"
    install -vm644 "${DESKTOP_FILE}" "${DESTDIR}${PREFIX}/share/applications/peloader.desktop"
    if [ -z "${DESTDIR}" ] && command -v update-desktop-database >/dev/null 2>&1; then
        update-desktop-database "${PREFIX}/share/applications" >/dev/null 2>&1 || true
    fi
fi

echo "==> peloader-gui-0.1.0 installed successfully."
echo "    Verify: peloader --version"
echo "    Try:    peloader ${PREFIX}/share/peloader/examples/hello_gui.exe"
