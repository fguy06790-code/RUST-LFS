#!/bin/sh
# LFS package wrapper: peloader (Rust x86-64 Windows PE32+ console loader + binfmt_misc)

set -eu

SCRIPT_DIR="$(cd "$(dirname "$0")" && pwd)"
# shellcheck source=../lib/common.sh
. "${SCRIPT_DIR}/../lib/common.sh"

ROOT_DIR="$(cd "${SCRIPT_DIR}/../.." && pwd)"

if [ "${VENDOR_ONLY:-0}" = "1" ]; then
    log "peloader uses zero external crates; no Cargo vendoring required."
    exit 0
fi

if [ "${DRY_RUN}" = "1" ]; then
    printf '[dry-run] PREFIX=%s DESTDIR=%s sh %s/lfs-pkg/peloader.lfs.sh\n' "${PREFIX}" "${DESTDIR}" "${ROOT_DIR}"
    exit 0
fi

PREFIX="${PREFIX}" DESTDIR="${DESTDIR}" sh "${ROOT_DIR}/lfs-pkg/peloader.lfs.sh"
