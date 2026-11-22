#!/bin/sh
# LFS/BLFS build & install script for `seal` (zero-dependency Rust package manager).
#
# Dependencies:
#   - Rust (rustc >= 1.70; cargo optional, zero external crates required)
#   - GNU tar + xz (standard LFS base packages)

set -eu

PREFIX="${PREFIX:-/usr}"
DESTDIR="${DESTDIR:-}"

SCRIPT_DIR="$(cd "$(dirname "$0")" && pwd)"
if [ -f "${SCRIPT_DIR}/seal/Cargo.toml" ]; then
    SRC_ROOT="${SCRIPT_DIR}/seal"
elif [ -f "${SCRIPT_DIR}/../seal/Cargo.toml" ]; then
    SRC_ROOT="$(cd "${SCRIPT_DIR}/../seal" && pwd)"
elif [ -f "${SCRIPT_DIR}/Cargo.toml" ]; then
    SRC_ROOT="${SCRIPT_DIR}"
else
    echo "error: cannot locate seal Cargo.toml" >&2
    exit 1
fi

echo "==> Building seal-0.1.0 (Rust LFS package manager, offline)"
mkdir -p "${SRC_ROOT}/target/release"
if command -v cargo >/dev/null 2>&1; then
    (cd "${SRC_ROOT}" && cargo build --release --offline)
    BIN_PATH="${SRC_ROOT}/target/release/seal"
elif command -v rustc >/dev/null 2>&1; then
    rustc --edition 2021 -O "${SRC_ROOT}/src/main.rs" -o "${SRC_ROOT}/target/release/seal"
    BIN_PATH="${SRC_ROOT}/target/release/seal"
else
    echo "error: neither cargo nor rustc found in PATH" >&2
    exit 1
fi

echo "==> Installing seal to ${DESTDIR}${PREFIX}"
install -vdm755 "${DESTDIR}${PREFIX}/bin" "${DESTDIR}/var/lib/seal/db"
install -vm755 "${BIN_PATH}" "${DESTDIR}${PREFIX}/bin/seal"

if [ -d "${SRC_ROOT}/recipes" ]; then
    install -vdm755 "${DESTDIR}${PREFIX}/share/seal/recipes"
    cp -a "${SRC_ROOT}/recipes/." "${DESTDIR}${PREFIX}/share/seal/recipes/"
fi

echo "==> seal-0.1.0 installed successfully."
echo "    Try: ${PREFIX}/bin/seal --help"
