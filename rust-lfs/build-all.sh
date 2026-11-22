#!/bin/sh
# Orchestrator for building & installing the Rust-heavy LFS/BLFS package set.
#
# Profiles:
#   base     uutils-coreutils, uutils-findutils, uutils-diffutils, peloader
#   desktop  base + sudo-rs, ntpd-rs, peloader-gui
#   full     desktop + modern-cli (ripgrep, fd, bat, eza)

set -eu

SCRIPT_DIR="$(cd "$(dirname "$0")" && pwd)"
# shellcheck source=lib/common.sh
. "${SCRIPT_DIR}/lib/common.sh"

PROFILE="base"
ONLY_LIST=""
SKIP_LIST=""
VENDOR_ONLY="${VENDOR_ONLY:-0}"

usage() {
    cat << 'EOF'
rust-lfs/build-all.sh — Build Rust userspace replacements + peloader for LFS/BLFS

USAGE:
    ./build-all.sh [OPTIONS]

OPTIONS:
    --profile <name>    Package profile: base (default), desktop, or full
    --prefix <path>     Install prefix (default: /usr)
    --destdir <path>    Staging root (e.g. /tmp/rust-lfs-root)
    --prog-prefix <pfx> Prefix installed binaries (e.g. uu-) instead of replacing GNU tools
    --src-dir <path>    Source checkout directory (default: /sources/rust-lfs)
    --only <list>       Space/comma-separated package keys to run
    --skip <list>       Space/comma-separated package keys to skip
    --vendor            Clone & vendor Cargo crates for offline LFS chroot builds
    --offline           Pass --offline to Cargo (uses pre-fetched SRC_DIR + vendor/)
    --dry-run           Print commands without cloning, building, or installing
    -h, --help          Show this help message

PACKAGE KEYS:
    uutils-coreutils    uutils-findutils    uutils-diffutils
    sudo-rs             ntpd-rs             modern-cli
    peloader            peloader-gui
EOF
}

while [ $# -gt 0 ]; do
    case "$1" in
        --profile)
            PROFILE="${2:?--profile requires a value}"; shift 2 ;;
        --prefix)
            PREFIX="${2:?--prefix requires a value}"; shift 2 ;;
        --destdir)
            DESTDIR="${2:?--destdir requires a value}"; shift 2 ;;
        --prog-prefix)
            PROG_PREFIX="${2:?--prog-prefix requires a value}"; shift 2 ;;
        --src-dir)
            SRC_DIR="${2:?--src-dir requires a value}"; shift 2 ;;
        --only)
            ONLY_LIST="$(printf '%s' "${2:?--only requires a value}" | tr ',' ' ')"; shift 2 ;;
        --skip)
            SKIP_LIST="$(printf '%s' "${2:?--skip requires a value}" | tr ',' ' ')"; shift 2 ;;
        --vendor)
            VENDOR_ONLY=1; shift ;;
        --offline)
            OFFLINE=1; shift ;;
        --dry-run)
            DRY_RUN=1; shift ;;
        -h|--help)
            usage; exit 0 ;;
        *)
            die "unknown option: $1 (try --help)" ;;
    esac
done

case "${PROFILE}" in
    base)
        PACKAGES="uutils-coreutils uutils-findutils uutils-diffutils peloader"
        ;;
    desktop)
        PACKAGES="uutils-coreutils uutils-findutils uutils-diffutils sudo-rs ntpd-rs peloader peloader-gui"
        ;;
    full)
        PACKAGES="uutils-coreutils uutils-findutils uutils-diffutils sudo-rs ntpd-rs modern-cli peloader peloader-gui"
        ;;
    *)
        die "invalid profile '${PROFILE}' (expected base, desktop, or full)"
        ;;
esac

if [ -n "${ONLY_LIST}" ]; then
    PACKAGES="${ONLY_LIST}"
fi

in_list() {
    _il_needle="$1"
    _il_haystack="$2"
    for _il_item in ${_il_haystack}; do
        [ "${_il_item}" = "${_il_needle}" ] && return 0
    done
    return 1
}

script_for_pkg() {
    case "$1" in
        uutils-coreutils) echo "${SCRIPT_DIR}/packages/01-uutils-coreutils.lfs.sh" ;;
        uutils-findutils) echo "${SCRIPT_DIR}/packages/02-uutils-findutils.lfs.sh" ;;
        uutils-diffutils) echo "${SCRIPT_DIR}/packages/03-uutils-diffutils.lfs.sh" ;;
        sudo-rs)          echo "${SCRIPT_DIR}/packages/04-sudo-rs.blfs.sh" ;;
        ntpd-rs)          echo "${SCRIPT_DIR}/packages/05-ntpd-rs.blfs.sh" ;;
        modern-cli)       echo "${SCRIPT_DIR}/packages/06-modern-cli.blfs.sh" ;;
        peloader)         echo "${SCRIPT_DIR}/packages/07-peloader.lfs.sh" ;;
        peloader-gui)     echo "${SCRIPT_DIR}/packages/08-peloader-gui.blfs.sh" ;;
        *) die "unknown package key: $1" ;;
    esac
}

export PREFIX DESTDIR SRC_DIR OFFLINE DRY_RUN PROG_PREFIX BACKUP_GNU JOBS VENDOR_ONLY

log "Profile=${PROFILE} PREFIX=${PREFIX} DESTDIR=${DESTDIR:-<live>} OFFLINE=${OFFLINE} VENDOR_ONLY=${VENDOR_ONLY}"

for pkg in ${PACKAGES}; do
    if in_list "${pkg}" "${SKIP_LIST}"; then
        log "Skipping ${pkg} (--skip)"
        continue
    fi
    pkg_script="$(script_for_pkg "${pkg}")"
    log "Running ${pkg} ($(basename "${pkg_script}"))"
    sh "${pkg_script}"
done

log "All requested rust-lfs packages completed."
