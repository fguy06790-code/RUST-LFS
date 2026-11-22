#!/bin/sh
# LFS package script: uutils/findutils (Rust replacement for GNU Findutils: find, xargs)
#
# Upstream: https://github.com/uutils/findutils

set -eu

SCRIPT_DIR="$(cd "$(dirname "$0")" && pwd)"
# shellcheck source=../lib/common.sh
. "${SCRIPT_DIR}/../lib/common.sh"

UUTILS_FINDUTILS_URL="${UUTILS_FINDUTILS_URL:-https://github.com/uutils/findutils.git}"
UUTILS_FINDUTILS_REF="${UUTILS_FINDUTILS_REF:-}"
VENDOR_ONLY="${VENDOR_ONLY:-0}"

REPO_DIR="$(fetch_git uutils-findutils "${UUTILS_FINDUTILS_URL}" "${UUTILS_FINDUTILS_REF}")"

if [ "${VENDOR_ONLY}" = "1" ]; then
    cargo_vendor_repo "${REPO_DIR}"
    exit 0
fi

log "Building uutils/findutils (find, xargs)"
cargo_build_release "${REPO_DIR}" --bin find --bin xargs

if [ "${DRY_RUN}" = "1" ]; then
    printf '[dry-run] install find & xargs -> %s%s/bin/\n' "${DESTDIR}" "${PREFIX}"
    exit 0
fi

install_bin "${REPO_DIR}/target/release/find" "find"
install_bin "${REPO_DIR}/target/release/xargs" "xargs"

log "uutils/findutils installation complete."
