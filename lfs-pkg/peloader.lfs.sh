#!/bin/sh
# LFS / BLFS build & install script for peloader-0.2.0 (x86-64 Windows program loader).
#
# Dependencies:
#   - Rust (rustc >= 1.70; cargo optional, zero external crates required)
#   - Linux x86-64 kernel (optional: CONFIG_BINFMT_MISC for direct ./app.exe execution)
#
# Usage:
#   ./peloader.lfs.sh                       # Build & install to /usr
#   DESTDIR=/tmp/pkg ./peloader.lfs.sh      # Stage into DESTDIR for package managers
#   ENABLE_BINFMT=1 ./peloader.lfs.sh       # Also register binfmt_misc immediately

set -eu

PREFIX="${PREFIX:-/usr}"
DESTDIR="${DESTDIR:-}"
ENABLE_BINFMT="${ENABLE_BINFMT:-0}"

SCRIPT_DIR="$(cd "$(dirname "$0")" && pwd)"
if [ -f "${SCRIPT_DIR}/peloader/Cargo.toml" ]; then
    SRC_ROOT="${SCRIPT_DIR}/peloader"
    PKG_ROOT="${SCRIPT_DIR}"
elif [ -f "${SCRIPT_DIR}/../peloader/Cargo.toml" ]; then
    SRC_ROOT="$(cd "${SCRIPT_DIR}/../peloader" && pwd)"
    PKG_ROOT="$(cd "${SCRIPT_DIR}/.." && pwd)"
elif [ -f "${SCRIPT_DIR}/Cargo.toml" ]; then
    SRC_ROOT="${SCRIPT_DIR}"
    PKG_ROOT="${SCRIPT_DIR}"
else
    echo "error: cannot locate peloader Cargo.toml" >&2
    exit 1
fi

echo "==> Building peloader-0.2.0"
mkdir -p "${SRC_ROOT}/target/release"
if command -v cargo >/dev/null 2>&1; then
    (cd "${SRC_ROOT}" && cargo build --release --offline)
    BIN_PATH="${SRC_ROOT}/target/release/peloader"
elif command -v rustc >/dev/null 2>&1; then
    rustc --edition 2021 -O "${SRC_ROOT}/src/main.rs" -o "${SRC_ROOT}/target/release/peloader"
    BIN_PATH="${SRC_ROOT}/target/release/peloader"
else
    echo "error: neither cargo nor rustc found in PATH" >&2
    exit 1
fi

echo "==> Installing peloader to ${DESTDIR}${PREFIX}"
install -vdm755 "${DESTDIR}${PREFIX}/bin"
install -vm755 "${BIN_PATH}" "${DESTDIR}${PREFIX}/bin/peloader"
if [ -f "${PKG_ROOT}/tools/peloader-import-windows-dlls.sh" ]; then
    install -vm755 "${PKG_ROOT}/tools/peloader-import-windows-dlls.sh" "${DESTDIR}${PREFIX}/bin/peloader-import-windows-dlls"
fi

# Install binfmt_misc configuration (systemd + LFS SysVinit)
BINFMT_CONF=""
INIT_SCRIPT=""
if [ -f "${PKG_ROOT}/lfs-pkg/peloader-binfmt.conf" ]; then
    BINFMT_CONF="${PKG_ROOT}/lfs-pkg/peloader-binfmt.conf"
    INIT_SCRIPT="${PKG_ROOT}/lfs-pkg/init.d/peloader-binfmt"
elif [ -f "${PKG_ROOT}/peloader-binfmt.conf" ]; then
    BINFMT_CONF="${PKG_ROOT}/peloader-binfmt.conf"
    INIT_SCRIPT="${PKG_ROOT}/init.d/peloader-binfmt"
fi

if [ -n "${BINFMT_CONF}" ] && [ -f "${BINFMT_CONF}" ]; then
    install -vdm755 "${DESTDIR}${PREFIX}/lib/binfmt.d"
    install -vm644 "${BINFMT_CONF}" "${DESTDIR}${PREFIX}/lib/binfmt.d/peloader.conf"
fi

if [ -n "${INIT_SCRIPT}" ] && [ -f "${INIT_SCRIPT}" ]; then
    install -vdm755 "${DESTDIR}/etc/rc.d/init.d"
    install -vm755 "${INIT_SCRIPT}" "${DESTDIR}/etc/rc.d/init.d/peloader-binfmt"
fi

# Install example PE32+ binaries if present
if [ -d "${PKG_ROOT}/tests" ]; then
    install -vdm755 "${DESTDIR}${PREFIX}/share/peloader/examples"
    for f in "${PKG_ROOT}/tests"/*.exe; do
        [ -f "$f" ] && install -vm755 "$f" "${DESTDIR}${PREFIX}/share/peloader/examples/"
    done
fi

if [ "${ENABLE_BINFMT}" = "1" ] && [ -z "${DESTDIR}" ]; then
    if [ -x /etc/rc.d/init.d/peloader-binfmt ]; then
        /etc/rc.d/init.d/peloader-binfmt start
    fi
fi

echo "==> peloader-0.2.0 installed successfully."
echo "    Try: ${PREFIX}/bin/peloader --info ${PREFIX}/share/peloader/examples/hello_console.exe"
