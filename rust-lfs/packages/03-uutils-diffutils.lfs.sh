#!/bin/sh
# LFS package script: uutils/diffutils (Rust replacement for GNU Diffutils: diff, cmp)
#
# Upstream: https://github.com/uutils/diffutils

set -eu

SCRIPT_DIR="$(cd "$(dirname "$0")" && pwd)"
# shellcheck source=../lib/common.sh
. "${SCRIPT_DIR}/../lib/common.sh"

UUTILS_DIFFUTILS_URL="${UUTILS_DIFFUTILS_URL:-https://github.com/uutils/diffutils.git}"
UUTILS_DIFFUTILS_REF="${UUTILS_DIFFUTILS_REF:-}"
VENDOR_ONLY="${VENDOR_ONLY:-0}"

REPO_DIR="$(fetch_git uutils-diffutils "${UUTILS_DIFFUTILS_URL}" "${UUTILS_DIFFUTILS_REF}")"

if [ "${VENDOR_ONLY}" = "1" ]; then
    cargo_vendor_repo "${REPO_DIR}"
    exit 0
fi

log "Building uutils/diffutils"
cargo_build_release "${REPO_DIR}"

if [ "${DRY_RUN}" = "1" ]; then
    printf '[dry-run] install diffutils (diff, cmp) -> %s%s/bin/\n' "${DESTDIR}" "${PREFIX}"
    exit 0
fi

if [ -x "${REPO_DIR}/target/release/diffutils" ]; then
    install_bin "${REPO_DIR}/target/release/diffutils" "diffutils"
    for applet in diff cmp; do
        backup_existing_bin "${DESTDIR}${PREFIX}/bin/${applet}"
        ln -svf "${PROG_PREFIX}diffutils" "${DESTDIR}${PREFIX}/bin/${PROG_PREFIX}${applet}"
    done
else
    for applet in diff cmp; do
        [ -x "${REPO_DIR}/target/release/${applet}" ] && \
            install_bin "${REPO_DIR}/target/release/${applet}" "${applet}"
    done
fi

log "uutils/diffutils installation complete."
