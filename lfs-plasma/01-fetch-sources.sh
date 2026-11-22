#!/bin/sh
# Stage 01: Prepare $LFS/sources, fetch official LFS wget-list & md5sums,
# download & verify base LFS tarballs, and fetch jhalfs + BLFS book sources.

set -eu

SCRIPT_DIR="$(cd "$(dirname "$0")" && pwd)"
# shellcheck source=lib/env.sh
. "${SCRIPT_DIR}/lib/env.sh"

require_root

if [ "${LFS_INIT}" = "systemd" ]; then
    LFS_DL_BASE="https://www.linuxfromscratch.org/lfs/downloads/stable-systemd"
else
    LFS_DL_BASE="https://www.linuxfromscratch.org/lfs/downloads/stable"
fi

JHALFS_URL="${JHALFS_URL:-https://git.linuxfromscratch.org/jhalfs.git}"
BLFS_GIT_URL="${BLFS_GIT_URL:-https://git.linuxfromscratch.org/blfs.git}"

log "Preparing ${LFS}/sources and ${LFS_WORK}"
run_cmd mkdir -pv "${LFS}/sources" "${LFS_WORK}"
run_cmd chmod -v a+wt "${LFS}/sources"

log "Fetching official LFS (${LFS_INIT}) wget-list and md5sums from ${LFS_DL_BASE}"
run_cmd wget -c -O "${LFS}/sources/wget-list" "${LFS_DL_BASE}/wget-list"
run_cmd wget -c -O "${LFS}/sources/md5sums" "${LFS_DL_BASE}/md5sums"

log "Downloading all base LFS source tarballs and patches..."
run_cmd wget --input-file="${LFS}/sources/wget-list" --continue --directory-prefix="${LFS}/sources"

log "Verifying LFS source tarball MD5 checksums..."
if [ "${DRY_RUN}" = "1" ]; then
    printf '[dry-run] (cd %s/sources && md5sum -c md5sums)\n' "${LFS}"
else
    (cd "${LFS}/sources" && md5sum -c md5sums)
fi

log "Fetching official ALFS/jhalfs automation tool -> ${LFS_WORK}/jhalfs"
if [ -d "${LFS_WORK}/jhalfs/.git" ]; then
    run_cmd git -C "${LFS_WORK}/jhalfs" pull --ff-only
else
    run_cmd git clone --depth 1 "${JHALFS_URL}" "${LFS_WORK}/jhalfs"
fi

log "Fetching BLFS book XML (for exact KDE Frameworks 6 & Plasma 6 dependency graph) -> ${LFS_WORK}/blfs-book"
if [ -d "${LFS_WORK}/blfs-book/.git" ]; then
    run_cmd git -C "${LFS_WORK}/blfs-book" pull --ff-only
else
    run_cmd git clone --depth 1 "${BLFS_GIT_URL}" "${LFS_WORK}/blfs-book"
fi

log "Stage 01 complete."
