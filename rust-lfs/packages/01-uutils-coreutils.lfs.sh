#!/bin/sh
# LFS package script: uutils/coreutils (Rust replacement for GNU Coreutils)
#
# Upstream: https://github.com/uutils/coreutils
#
# LFS notes:
#   - By default, skips utilities provided by other core LFS packages:
#     hostname (inetutils), kill & uptime (procps-ng), groups (shadow), more (util-linux).
#   - Builds as a single multicall binary (`MULTICALL=y`) to minimize footprint.
#   - Set PROG_PREFIX=uu- to install side-by-side instead of replacing GNU Coreutils.
#   - Set VENDOR_ONLY=1 to fetch + vendor crates for offline LFS chroot builds.

set -eu

SCRIPT_DIR="$(cd "$(dirname "$0")" && pwd)"
# shellcheck source=../lib/common.sh
. "${SCRIPT_DIR}/../lib/common.sh"

UUTILS_COREUTILS_URL="${UUTILS_COREUTILS_URL:-https://github.com/uutils/coreutils.git}"
UUTILS_COREUTILS_REF="${UUTILS_COREUTILS_REF:-}"
UUTILS_SKIP_UTILS="${UUTILS_SKIP_UTILS:-hostname kill uptime groups more}"
MULTICALL="${MULTICALL:-y}"
VENDOR_ONLY="${VENDOR_ONLY:-0}"

REPO_DIR="$(fetch_git uutils-coreutils "${UUTILS_COREUTILS_URL}" "${UUTILS_COREUTILS_REF}")"

if [ "${VENDOR_ONLY}" = "1" ]; then
    cargo_vendor_repo "${REPO_DIR}"
    exit 0
fi

log "Building uutils/coreutils (MULTICALL=${MULTICALL}, SKIP_UTILS='${UUTILS_SKIP_UTILS}')"
cargo_build_release "${REPO_DIR}" --features unix

if [ "${DRY_RUN}" = "1" ]; then
    printf '[dry-run] (cd %s && make MULTICALL=%s PREFIX=%s DESTDIR=%s PROG_PREFIX=%s SKIP_UTILS="%s" install)\n' \
        "${REPO_DIR}" "${MULTICALL}" "${PREFIX}" "${DESTDIR}" "${PROG_PREFIX}" "${UUTILS_SKIP_UTILS}"
    exit 0
fi

if [ -z "${DESTDIR}" ] && [ -z "${PROG_PREFIX}" ] && [ "${BACKUP_GNU}" = "1" ]; then
    log "Backing up existing ${PREFIX}/bin GNU coreutils to ${PREFIX}/libexec/gnu-backup before overwrite"
    install -vdm755 "${PREFIX}/libexec/gnu-backup"
    for tool in ls cat cp mv rm mkdir rmdir ln chmod chown chgrp touch head tail sort uniq wc cut tr date env id uname; do
        [ -e "${PREFIX}/bin/${tool}" ] && [ ! -L "${PREFIX}/bin/${tool}" ] && \
            [ ! -e "${PREFIX}/libexec/gnu-backup/${tool}" ] && \
            cp -a "${PREFIX}/bin/${tool}" "${PREFIX}/libexec/gnu-backup/${tool}" || true
    done
fi

log "Installing uutils/coreutils -> ${DESTDIR}${PREFIX}"
(
    cd "${REPO_DIR}"
    make \
        MULTICALL="${MULTICALL}" \
        PREFIX="${PREFIX}" \
        DESTDIR="${DESTDIR}" \
        PROG_PREFIX="${PROG_PREFIX}" \
        SKIP_UTILS="${UUTILS_SKIP_UTILS}" \
        install
)

log "uutils/coreutils installation complete."
