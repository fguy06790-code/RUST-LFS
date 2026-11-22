#!/bin/sh
# Shared configuration and helper routines for lfs-plasma.

: "${LFS:=/mnt/lfs}"
: "${LFS_TGT:=x86_64-lfs-linux-gnu}"
: "${LFS_INIT:=systemd}"          # systemd or sysv
: "${KF6_PREFIX:=/usr}"
: "${QT6DIR:=/opt/qt6}"
: "${JOBS:=$(nproc 2>/dev/null || echo 1)}"
: "${MAKEFLAGS:=-j${JOBS}}"
: "${DRY_RUN:=0}"
: "${WITH_RUST_LFS:=1}"
: "${RUST_LFS_PROFILE:=desktop}"
: "${SKIP_HOST_DEPS:=0}"
: "${AUTO_BUILD:=0}"              # Set 1 to run destructive/long builds non-interactively
: "${LFS_WORK:=/var/tmp/lfs-plasma-work}"

export LFS LFS_TGT LFS_INIT KF6_PREFIX QT6DIR JOBS MAKEFLAGS

log() {
    printf '==> [lfs-plasma] %s\n' "$*"
}

warn() {
    printf 'warning: [lfs-plasma] %s\n' "$*" >&2
}

die() {
    printf 'error: [lfs-plasma] %s\n' "$*" >&2
    exit 1
}

run_cmd() {
    if [ "${DRY_RUN}" = "1" ]; then
        printf '[dry-run] %s\n' "$*"
        return 0
    fi
    "$@"
}

require_root() {
    [ "${DRY_RUN}" = "1" ] && return 0
    [ "$(id -u)" = "0" ] || die "this stage must run as root (try sudo -E)"
}

# Run a command inside the $LFS chroot with clean LFS environment variables.
lfs_chroot() {
    if [ "${DRY_RUN}" = "1" ]; then
        printf '[dry-run] chroot %s /usr/bin/env -i HOME=/root TERM=%s PATH=/usr/bin:/usr/sbin:/opt/qt6/bin KF6_PREFIX=%s QT6DIR=%s MAKEFLAGS=%s /bin/bash -lc %s\n' \
            "${LFS}" "${TERM:-xterm-256color}" "${KF6_PREFIX}" "${QT6DIR}" "${MAKEFLAGS}" "$*"
        return 0
    fi
    chroot "${LFS}" /usr/bin/env -i \
        HOME=/root \
        TERM="${TERM:-xterm-256color}" \
        PS1='(lfs chroot) \u:\w\$ ' \
        PATH="/usr/bin:/usr/sbin:${QT6DIR}/bin:/usr/local/bin" \
        KF6_PREFIX="${KF6_PREFIX}" \
        QT6DIR="${QT6DIR}" \
        MAKEFLAGS="${MAKEFLAGS}" \
        JOBS="${JOBS}" \
        LFS_INIT="${LFS_INIT}" \
        /bin/bash -lc "$*"
}
