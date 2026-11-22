#!/bin/sh
# LFS/BLFS build & install script for `sealinstall` (archinstall-style config manager & installer).

set -eu

PREFIX="${PREFIX:-/usr}"
DESTDIR="${DESTDIR:-}"

SCRIPT_DIR="$(cd "$(dirname "$0")" && pwd)"
if [ -f "${SCRIPT_DIR}/sealinstall/Cargo.toml" ]; then
    SRC_ROOT="${SCRIPT_DIR}/sealinstall"
elif [ -f "${SCRIPT_DIR}/../sealinstall/Cargo.toml" ]; then
    SRC_ROOT="$(cd "${SCRIPT_DIR}/../sealinstall" && pwd)"
elif [ -f "${SCRIPT_DIR}/Cargo.toml" ]; then
    SRC_ROOT="${SCRIPT_DIR}"
else
    echo "error: cannot locate sealinstall Cargo.toml" >&2
    exit 1
fi

echo "==> Building sealinstall-0.1.0 (offline Rust)"
mkdir -p "${SRC_ROOT}/target/release"
if command -v cargo >/dev/null 2>&1; then
    (cd "${SRC_ROOT}" && cargo build --release --offline)
    BIN_PATH="${SRC_ROOT}/target/release/sealinstall"
elif command -v rustc >/dev/null 2>&1; then
    rustc --edition 2021 -O "${SRC_ROOT}/src/main.rs" -o "${SRC_ROOT}/target/release/sealinstall"
    BIN_PATH="${SRC_ROOT}/target/release/sealinstall"
else
    echo "error: neither cargo nor rustc found in PATH" >&2
    exit 1
fi

install -vdm755 "${DESTDIR}${PREFIX}/bin" "${DESTDIR}/etc/sealinstall"
install -vm755 "${BIN_PATH}" "${DESTDIR}${PREFIX}/bin/sealinstall"
echo "==> sealinstall-0.1.0 installed to ${DESTDIR}${PREFIX}/bin/sealinstall"
