#!/bin/sh
# Helper script to check `make LLVM=1 rustavailable` and merge rust-lfs.config
# into an LFS Linux kernel source tree (e.g. /usr/src/linux).
#
# Usage:
#   KERNEL_SRC=/usr/src/linux ./rust-kernel-lfs.sh
#   KERNEL_SRC=/usr/src/linux BUILD_KERNEL=1 ./rust-kernel-lfs.sh

set -eu

SCRIPT_DIR="$(cd "$(dirname "$0")" && pwd)"
KERNEL_SRC="${KERNEL_SRC:-/usr/src/linux}"
FRAGMENT="${SCRIPT_DIR}/rust-lfs.config"
BUILD_KERNEL="${BUILD_KERNEL:-0}"
JOBS="${JOBS:-$(nproc 2>/dev/null || echo 1)}"

[ -d "${KERNEL_SRC}" ] || {
    echo "error: kernel source directory not found: ${KERNEL_SRC}" >&2
    exit 1
}

echo "==> Checking Rust-for-Linux toolchain availability in ${KERNEL_SRC}"
if ! make -C "${KERNEL_SRC}" LLVM=1 rustavailable; then
    echo "" >&2
    echo "Rust-for-Linux prerequisites not met. On LFS/BLFS ensure:" >&2
    echo "  1. LLVM/Clang + libclang installed" >&2
    echo "  2. rustc matches: \$(\"${KERNEL_SRC}/scripts/min-tool-version.sh\" rustc)" >&2
    echo "  3. rust-src component installed: rustup component add rust-src" >&2
    echo "  4. bindgen-cli matches: \$(\"${KERNEL_SRC}/scripts/min-tool-version.sh\" bindgen)" >&2
    exit 1
fi

if [ ! -f "${KERNEL_SRC}/.config" ]; then
    echo "==> No .config found; generating defconfig with LLVM=1"
    make -C "${KERNEL_SRC}" LLVM=1 defconfig
fi

echo "==> Merging ${FRAGMENT} into ${KERNEL_SRC}/.config"
(
    cd "${KERNEL_SRC}"
    LLVM=1 ./scripts/kconfig/merge_config.sh -m .config "${FRAGMENT}"
    make LLVM=1 olddefconfig
)

if [ "${BUILD_KERNEL}" = "1" ]; then
    echo "==> Building kernel and modules with LLVM=1 -j${JOBS}"
    make -C "${KERNEL_SRC}" LLVM=1 -j"${JOBS}"
else
    echo "==> Kernel config updated. Build with:"
    echo "    cd ${KERNEL_SRC} && make LLVM=1 -j${JOBS}"
fi
