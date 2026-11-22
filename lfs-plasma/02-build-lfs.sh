#!/bin/sh
# Stage 02: Prepare $LFS filesystem layout, create the unprivileged `lfs` builder
# user, configure jhalfs for LFS (systemd or sysv), and build base LFS (Ch. 4-8).

set -eu

SCRIPT_DIR="$(cd "$(dirname "$0")" && pwd)"
# shellcheck source=lib/env.sh
. "${SCRIPT_DIR}/lib/env.sh"

require_root

if [ ! -d "${LFS}" ]; then
    if [ "${DRY_RUN}" = "1" ]; then
        warn "${LFS} does not exist yet (continuing because DRY_RUN=1)"
    else
        die "Mount your target LFS partition at ${LFS} first (or set LFS=/path)."
    fi
fi

prepare_lfs_layout() {
    log "Creating LFS Chapter 4 directory layout under ${LFS}"
    run_cmd mkdir -pv "${LFS}/etc" "${LFS}/var" "${LFS}/usr/bin" "${LFS}/usr/lib" "${LFS}/usr/sbin" "${LFS}/tools"
    for i in bin lib sbin; do
        if [ ! -e "${LFS}/${i}" ]; then
            run_cmd ln -sv "usr/${i}" "${LFS}/${i}"
        fi
    done
    case "$(uname -m)" in
        x86_64) run_cmd mkdir -pv "${LFS}/lib64" ;;
    esac

    if [ "${DRY_RUN}" = "1" ]; then
        printf '[dry-run] create group/user lfs and chown %s/{usr,var,etc,tools,sources}\n' "${LFS}"
        return 0
    fi

    if ! getent group lfs >/dev/null 2>&1; then
        groupadd lfs
    fi
    if ! id lfs >/dev/null 2>&1; then
        useradd -s /bin/bash -g lfs -m -k /dev/null lfs
    fi
    chown -v lfs "${LFS}/usr" "${LFS}/var" "${LFS}/etc" "${LFS}/tools" "${LFS}/sources"
    for d in bin lib sbin lib64; do
        [ -d "${LFS}/${d}" ] && chown -v lfs "${LFS}/${d}" || true
    done
}

write_jhalfs_config() {
    _cfg="${LFS_WORK}/jhalfs.configuration"
    log "Writing jhalfs configuration (${LFS_INIT}, BUILDDIR=${LFS}) -> ${_cfg}"
    if [ "${DRY_RUN}" = "1" ]; then
        printf '[dry-run] write %s (BOOK=lfs, INITSYS=%s, BUILDDIR=%s, BLFS_TOOL=y)\n' \
            "${_cfg}" "${LFS_INIT}" "${LFS}"
        return 0
    fi

    cat > "${_cfg}" << EOF
BOOK_LFS=y
PROGNAME="lfs"
INITSYS="${LFS_INIT}"
BUILDDIR="${LFS}"
SRC_ARCHIVE="${LFS}/sources"
GETPKG=n
RUNMAKE=y
TEST=0
STRIP=y
REPORT=y
TIMEZONE="UTC"
PAGE_LETTER=y
LANG="en_US.UTF-8"
BLFS_TOOL=y
BLFS_ROOT="/blfs_root"
EOF
}

mount_vkfs() {
    log "Mounting virtual kernel filesystems under ${LFS}"
    run_cmd mkdir -pv "${LFS}/dev" "${LFS}/proc" "${LFS}/sys" "${LFS}/run"
    if [ "${DRY_RUN}" = "1" ]; then
        return 0
    fi
    mountpoint -q "${LFS}/dev"     || mount -v --bind /dev "${LFS}/dev"
    mountpoint -q "${LFS}/dev/pts" || mount -vt devpts devpts -o gid=5,mode=0620 "${LFS}/dev/pts"
    mountpoint -q "${LFS}/proc"    || mount -vt proc proc "${LFS}/proc"
    mountpoint -q "${LFS}/sys"     || mount -vt sysfs sysfs "${LFS}/sys"
    mountpoint -q "${LFS}/run"     || mount -vt tmpfs tmpfs "${LFS}/run"
}

unmount_vkfs() {
    [ "${DRY_RUN}" = "1" ] && return 0
    for mp in "${LFS}/dev/pts" "${LFS}/dev" "${LFS}/run" "${LFS}/proc" "${LFS}/sys"; do
        mountpoint -q "${mp}" 2>/dev/null && umount -l "${mp}" || true
    done
}

prepare_lfs_layout
write_jhalfs_config

if [ "${DRY_RUN}" != "1" ] && [ "${AUTO_BUILD}" != "1" ]; then
    die "Safety guard: building LFS into ${LFS} formats/populates a full OS root. Re-run with AUTO_BUILD=1 (or --yes) to execute jhalfs."
fi

trap unmount_vkfs EXIT INT TERM

log "Running jhalfs to build base LFS (Chapters 5-8) + blfs-tool support..."
if [ "${DRY_RUN}" = "1" ]; then
    printf '[dry-run] cp %s/jhalfs.configuration %s/jhalfs/configuration && make -C %s/jhalfs\n' \
        "${LFS_WORK}" "${LFS_WORK}" "${LFS_WORK}"
else
    [ -d "${LFS_WORK}/jhalfs" ] || die "jhalfs not found at ${LFS_WORK}/jhalfs; run 01-fetch-sources.sh first"
    cp -f "${LFS_WORK}/jhalfs.configuration" "${LFS_WORK}/jhalfs/configuration"
    cp -f "${LFS_WORK}/jhalfs.configuration" "${LFS_WORK}/jhalfs/.config"
    make -C "${LFS_WORK}/jhalfs"
fi

mount_vkfs
log "Base LFS build stage complete."
