#!/bin/sh
# =============================================================================
# build-lfs-plasma-all-in-one.sh
#
# Single self-contained build script for:
#   1. Host OS build dependencies + LFS Chapter 2 version-check (FIRST)
#   2. Official LFS wget-list/md5sums + jhalfs + BLFS XML book download
#   3. Base Linux From Scratch (LFS Chapters 4-8 via jhalfs)
#   4. ALL BLFS KDE Plasma 6 dependencies FIRST (Layers 1 -> 4):
#        PAM/Shadow/D-Bus/elogind/Polkit -> Wayland/Mesa/Xorg/Xwayland ->
#        PipeWire/WirePlumber/FFmpeg/Boost/NetworkManager/UPower/UDisks2 ->
#        Qt6/ECM/Phonon/Polkit-Qt-1/QCA/QCoro/Plasma-Wayland-Protocols
#   5. KDE Frameworks 6 (KF6) + KDE Plasma 6 + SDDM + Konsole/Dolphin/Kate
#   6. Rust-heavy LFS userspace (uutils-coreutils, findutils, diffutils,
#      sudo-rs, ntpd-rs, optional ripgrep/fd/bat/eza) + CONFIG_RUST kernel helper
#   7. Embedded Rust x86-64 Windows PE32+ loader (`peloader` + `peloader-gui`
#      X11 Win32 plugin + binfmt_misc + .desktop + test PE32+ executables)
#
# Zero external helper files required — copy this single script anywhere and run.
# =============================================================================

set -eu

# -----------------------------------------------------------------------------
# Configuration Defaults (override via CLI flags or environment variables)
# -----------------------------------------------------------------------------
: "${LFS:=/mnt/lfs}"
: "${LFS_TGT:=x86_64-lfs-linux-gnu}"
: "${LFS_INIT:=systemd}"          # systemd or sysv
: "${KF6_PREFIX:=/opt/kf6}"
: "${QT6DIR:=/opt/qt6}"
: "${PREFIX:=/usr}"
: "${DESTDIR:=}"
: "${JOBS:=$(nproc 2>/dev/null || echo 1)}"
: "${MAKEFLAGS:=-j${JOBS}}"
: "${LFS_WORK:=/var/tmp/lfs-plasma-work}"
: "${RUST_SRC_DIR:=/sources/rust-lfs}"
: "${UUTILS_SKIP_UTILS:=hostname kill uptime groups more}"
: "${PROG_PREFIX:=}"
: "${BACKUP_GNU:=1}"
: "${OFFLINE:=0}"
: "${DRY_RUN:=0}"
: "${AUTO_BUILD:=0}"
: "${SKIP_HOST_DEPS:=0}"
: "${WITH_RUST_LFS:=1}"
: "${WITH_MODERN_CLI:=0}"
: "${WITH_SEAL:=1}"
: "${WITH_PELOADER:=1}"
: "${WITH_PELOADER_GUI:=1}"
: "${LIVE_HOST:=0}"               # Set 1 (--live) to run seal/rust/peloader directly on host instead of chroot
: "${LOOP_BUILD_IMG:=}"           # Optional sparse loopback build disk image (no host repartitioning!)
: "${LOOP_BUILD_SIZE:=70G}"
: "${MAKE_IMAGE:=}"               # Optional final bootable image format: raw | qcow2 | vdi | vmdk | iso
: "${IMAGE_SIZE:=20G}"
: "${IMAGE_OUT:=}"

ONLY_STAGE=""
BUILD_LOOP_DEV=""

export LFS LFS_TGT LFS_INIT KF6_PREFIX QT6DIR PREFIX DESTDIR JOBS MAKEFLAGS

usage() {
    cat << 'EOF'
build-lfs-plasma-all-in-one.sh — Single-file LFS + Dependencies-First KDE Plasma 6 + seal + Rust Stack Builder

USAGE:
    ./build-lfs-plasma-all-in-one.sh [OPTIONS]

OPTIONS:
    --lfs <path>            Target LFS mountpoint (default: /mnt/lfs)
    --init <systemd|sysv>   Init system for LFS/BLFS (default: systemd)
    --jobs <N>              Parallel build jobs (default: nproc)
    --only-stage <stage>    Run one stage: host | fetch | lfs | deps | plasma | seal | rust | peloader | image
    --skip-host-deps        Skip host OS package manager install in stage 00
    --no-seal               Skip building/installing the `seal` Rust package manager
    --no-rust-lfs           Skip uutils / sudo-rs / ntpd-rs stage
    --modern-cli            Also build ripgrep, fd, bat, and eza in rust stage
    --no-peloader           Skip embedded Rust PE32+ loader (peloader + peloader-gui)
    --no-peloader-gui       Build console peloader only (skip X11 libpeloader_gui.so)
    --prog-prefix <pfx>     Prefix Rust coreutils/findutils/diffutils binaries (e.g. uu-)
    --prefix <path>         Prefix for seal/rust/peloader installs (default: /usr)
    --destdir <path>        Staging root for --live seal/rust/peloader installs
    --live                  Run seal/rust/peloader stage directly on current OS instead of $LFS chroot
    --loop-build <img.raw>  Build inside a sparse loopback ext4 image mounted at $LFS (no real partition needed!)
    --loop-size <size>      Loopback build workspace image size (default: 70G)
    --make-image <fmt>      Pack bootable Seal Linux image at end: raw | qcow2 | vdi | vmdk | iso
    --image-size <size>     Output bootable disk image size (default: 20G)
    --image-out <path>      Output bootable image filename
    --offline               Pass --offline to Cargo where supported
    --yes                   Confirm full non-interactive LFS build into $LFS (AUTO_BUILD=1)
    --dry-run               Print every command without modifying host or disk
    -h, --help              Show this help message

STAGES (strict dependency-first order):
    00 host      Install host build tools & run LFS Chapter 2 version-check
    01 fetch     Download official LFS wget-list/md5sums, jhalfs & BLFS XML book
    02 lfs       Build base LFS Chapters 4-8 via jhalfs + mount VKFS
    03 deps      Install ALL BLFS Plasma dependencies FIRST (Layers 1 -> 4) & verify pkg-config
    04 plasma    Build KDE Frameworks 6 -> KDE Plasma 6 -> SDDM -> Konsole/Dolphin/Kate + Seal branding
    05 seal      Extract & build embedded 'seal' Rust package manager + Sealfile recipes
    06 rust      Build Rust userspace (uutils, sudo-rs, ntpd-rs) + install CONFIG_RUST kernel helper
    07 peloader  Build & pack Rust PE32+ loader + X11 GUI plugin (registered via 'seal' when available)
    08 image     Pack $LFS into a bootable UEFI .img/.qcow2/.vdi/.vmdk/.iso (with --make-image or --only-stage image)
EOF
}

while [ $# -gt 0 ]; do
    case "$1" in
        --lfs)              LFS="${2:?--lfs requires a path}"; shift 2 ;;
        --init)             LFS_INIT="${2:?--init requires systemd or sysv}"; shift 2 ;;
        --jobs)             JOBS="${2:?--jobs requires a number}"; MAKEFLAGS="-j${JOBS}"; shift 2 ;;
        --only-stage)       ONLY_STAGE="${2:?--only-stage requires a stage}"; shift 2 ;;
        --skip-host-deps)   SKIP_HOST_DEPS=1; shift ;;
        --no-seal)          WITH_SEAL=0; shift ;;
        --no-rust-lfs)      WITH_RUST_LFS=0; shift ;;
        --modern-cli)       WITH_MODERN_CLI=1; shift ;;
        --no-peloader)      WITH_PELOADER=0; shift ;;
        --no-peloader-gui)  WITH_PELOADER_GUI=0; shift ;;
        --prog-prefix)      PROG_PREFIX="${2:?--prog-prefix requires a value}"; shift 2 ;;
        --prefix)           PREFIX="${2:?--prefix requires a path}"; shift 2 ;;
        --destdir)          DESTDIR="${2:?--destdir requires a path}"; shift 2 ;;
        --live)             LIVE_HOST=1; shift ;;
        --loop-build)       LOOP_BUILD_IMG="${2:?--loop-build requires a file path}"; shift 2 ;;
        --loop-size)        LOOP_BUILD_SIZE="${2:?--loop-size requires a size}"; shift 2 ;;
        --make-image)       MAKE_IMAGE="${2:?--make-image requires raw|qcow2|vdi|vmdk|iso}"; shift 2 ;;
        --image-size)       IMAGE_SIZE="${2:?--image-size requires a size}"; shift 2 ;;
        --image-out)        IMAGE_OUT="${2:?--image-out requires a path}"; shift 2 ;;
        --offline)          OFFLINE=1; shift ;;
        --yes)              AUTO_BUILD=1; shift ;;
        --dry-run)          DRY_RUN=1; shift ;;
        -h|--help)          usage; exit 0 ;;
        *)                  printf 'error: unknown option: %s (try --help)\n' "$1" >&2; exit 2 ;;
    esac
done

case "${LFS_INIT}" in
    systemd|sysv) ;;
    *) printf 'error: invalid --init "%s" (expected systemd or sysv)\n' "${LFS_INIT}" >&2; exit 2 ;;
esac

# -----------------------------------------------------------------------------
# Logging & Execution Helpers
# -----------------------------------------------------------------------------
log() {
    printf '==> [lfs-aio] %s\n' "$*" >&2
}

warn() {
    printf 'warning: [lfs-aio] %s\n' "$*" >&2
}

die() {
    printf 'error: [lfs-aio] %s\n' "$*" >&2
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

mount_vkfs() {
    log "Mounting virtual kernel filesystems under ${LFS}"
    run_cmd mkdir -pv "${LFS}/dev" "${LFS}/proc" "${LFS}/sys" "${LFS}/run"
    [ "${DRY_RUN}" = "1" ] && return 0
    mountpoint -q "${LFS}/dev"     || mount -v --bind /dev "${LFS}/dev"
    mountpoint -q "${LFS}/dev/pts" || mount -vt devpts devpts -o gid=5,mode=0620 "${LFS}/dev/pts"
    mountpoint -q "${LFS}/proc"    || mount -vt proc proc "${LFS}/proc"
    mountpoint -q "${LFS}/sys"     || mount -vt sysfs sysfs "${LFS}/sys"
    mountpoint -q "${LFS}/run"     || mount -vt tmpfs tmpfs "${LFS}/run"
    if [ -e /etc/resolv.conf ] && [ -d "${LFS}/etc" ]; then
        cp -fL /etc/resolv.conf "${LFS}/etc/resolv.conf" 2>/dev/null || true
    fi
}

unmount_vkfs() {
    [ "${DRY_RUN}" = "1" ] && return 0
    [ -d "${LFS}" ] || return 0
    for mp in "${LFS}/dev/pts" "${LFS}/dev" "${LFS}/run" "${LFS}/proc" "${LFS}/sys"; do
        mountpoint -q "${mp}" 2>/dev/null && umount -l "${mp}" || true
    done
    if [ -n "${BUILD_LOOP_DEV}" ]; then
        mountpoint -q "${LFS}" 2>/dev/null && umount -l "${LFS}" || true
        losetup -d "${BUILD_LOOP_DEV}" 2>/dev/null || true
        BUILD_LOOP_DEV=""
    fi
}

setup_loop_build_disk() {
    [ -n "${LOOP_BUILD_IMG}" ] || return 0
    require_root
    log "Setting up sparse loopback build disk (${LOOP_BUILD_SIZE}) -> ${LOOP_BUILD_IMG} mounted at ${LFS}"
    run_cmd mkdir -pv "${LFS}"
    if [ "${DRY_RUN}" = "1" ]; then
        printf '[dry-run] truncate -s %s %s && mkfs.ext4 -F -L SEALBUILD %s\n' "${LOOP_BUILD_SIZE}" "${LOOP_BUILD_IMG}" "${LOOP_BUILD_IMG}"
        printf '[dry-run] losetup --find --show %s && mount <loop> %s\n' "${LOOP_BUILD_IMG}" "${LFS}"
        return 0
    fi
    if [ ! -f "${LOOP_BUILD_IMG}" ]; then
        truncate -s "${LOOP_BUILD_SIZE}" "${LOOP_BUILD_IMG}"
        mkfs.ext4 -F -L SEALBUILD "${LOOP_BUILD_IMG}"
    fi
    if ! mountpoint -q "${LFS}"; then
        BUILD_LOOP_DEV="$(losetup --find --show "${LOOP_BUILD_IMG}")"
        mount "${BUILD_LOOP_DEV}" "${LFS}"
    fi
}

lfs_chroot() {
    if [ "${DRY_RUN}" = "1" ]; then
        printf '[dry-run] chroot %s /usr/bin/env -i ... /bin/bash -lc %s\n' "${LFS}" "$1"
        return 0
    fi
    mount_vkfs
    chroot "${LFS}" /usr/bin/env -i \
        HOME=/root \
        TERM="${TERM:-xterm-256color}" \
        PS1='(lfs chroot) \u:\w\$ ' \
        PATH="/usr/bin:/usr/sbin:/opt/rustc/bin:${QT6DIR}/bin:${KF6_PREFIX}/bin:/usr/local/bin:/root/.cargo/bin" \
        CARGO_NET_GIT_FETCH_WITH_CLI=true \
        KF6_PREFIX="${KF6_PREFIX}" \
        QT6DIR="${QT6DIR}" \
        PREFIX="${PREFIX}" \
        MAKEFLAGS="${MAKEFLAGS}" \
        JOBS="${JOBS}" \
        LFS_INIT="${LFS_INIT}" \
        PROG_PREFIX="${PROG_PREFIX}" \
        BACKUP_GNU="${BACKUP_GNU}" \
        OFFLINE="${OFFLINE}" \
        UUTILS_SKIP_UTILS="${UUTILS_SKIP_UTILS}" \
        WITH_MODERN_CLI="${WITH_MODERN_CLI}" \
        WITH_PELOADER_GUI="${WITH_PELOADER_GUI}" \
        RUST_SRC_DIR="${RUST_SRC_DIR}" \
        /bin/bash -lc "$1"
}

# =============================================================================
# STAGE 00: HOST DEPENDENCIES FIRST + LFS CHAPTER 2 VERSION CHECK
# =============================================================================
stage_host() {
    require_root
    if [ "${SKIP_HOST_DEPS}" != "1" ]; then
        if command -v apt-get >/dev/null 2>&1; then
            log "Stage 00: Installing Debian/Ubuntu host build dependencies (apt-get)..."
            run_cmd env DEBIAN_FRONTEND=noninteractive apt-get update
            run_cmd env DEBIAN_FRONTEND=noninteractive apt-get install -y \
                bash binutils bison build-essential gawk gcc g++ grep gzip m4 make \
                patch perl python3 sed tar texinfo xz-utils zstd bzip2 coreutils \
                diffutils findutils wget curl git ca-certificates \
                libxml2-utils xsltproc docbook-xsl cmake meson ninja-build pkg-config \
                libncurses-dev libssl-dev libx11-dev bc rsync parted dosfstools e2fsprogs \
                xorriso grub-pc-bin grub-efi-amd64-bin mtools squashfs-tools cpio </dev/null
        elif command -v dnf >/dev/null 2>&1; then
            log "Stage 00: Installing Fedora/RHEL host build dependencies (dnf)..."
            run_cmd dnf install -y \
                bash binutils bison gcc gcc-c++ gawk grep gzip m4 make patch perl \
                python3 sed tar texinfo xz zstd bzip2 coreutils diffutils findutils \
                wget curl git ca-certificates libxml2 libxslt docbook-style-xsl \
                cmake meson ninja-build pkgconf-pkg-config ncurses-devel openssl-devel \
                bc rsync parted dosfstools e2fsprogs
        elif command -v pacman >/dev/null 2>&1; then
            log "Stage 00: Installing Arch Linux host build dependencies (pacman)..."
            run_cmd pacman -Sy --needed --noconfirm \
                base-devel bash binutils bison gawk gcc grep gzip m4 make patch perl \
                python sed tar texinfo xz zstd bzip2 coreutils diffutils findutils \
                wget curl git ca-certificates libxml2 libxslt docbook-xsl \
                cmake meson ninja pkgconf ncurses openssl bc rsync parted dosfstools e2fsprogs
        elif command -v zypper >/dev/null 2>&1; then
            log "Stage 00: Installing openSUSE host build dependencies (zypper)..."
            run_cmd zypper install -y \
                bash binutils bison gcc gcc-c++ gawk grep gzip m4 make patch perl \
                python3 sed tar texinfo xz zstd bzip2 coreutils diffutils findutils \
                wget curl git ca-certificates libxml2-tools libxslt-tools docbook-xsl-stylesheets \
                cmake meson ninja pkg-config ncurses-devel libopenssl-devel bc rsync \
                parted dosfstools e2fsprogs
        else
            warn "Unknown host package manager; skipping auto-install and running version check."
        fi

        if [ -L /bin/sh ] && [ "$(readlink -f /bin/sh)" != "/bin/bash" ] && [ "$(readlink -f /bin/sh)" != "/usr/bin/bash" ]; then
            if [ -x /bin/bash ]; then
                warn "/bin/sh points to $(readlink -f /bin/sh); LFS requires bash."
                if [ "${DRY_RUN}" = "1" ] || [ "${AUTO_BUILD}" = "1" ]; then
                    run_cmd ln -sf /bin/bash /bin/sh
                fi
            fi
        fi

        if [ "${WITH_RUST_LFS}" = "1" ] || [ "${WITH_PELOADER}" = "1" ]; then
            # shellcheck disable=SC1091
            [ -f "${HOME}/.cargo/env" ] && . "${HOME}/.cargo/env"
            if ! command -v cargo >/dev/null 2>&1; then
                log "Stage 00: Installing host Rust toolchain via rustup..."
                if [ "${DRY_RUN}" = "1" ]; then
                    printf '[dry-run] curl --proto "=https" --tlsv1.2 -sSf https://sh.rustup.rs | sh -s -- -y\n'
                else
                    curl --proto '=https' --tlsv1.2 -sSf https://sh.rustup.rs | sh -s -- -y
                    # shellcheck disable=SC1091
                    [ -f "${HOME}/.cargo/env" ] && . "${HOME}/.cargo/env"
                fi
            fi
        fi
    else
        log "Stage 00: Skipping host package install (--skip-host-deps)."
    fi

    log "Stage 00: Running LFS Chapter 2 host tool verification..."
    if [ "${DRY_RUN}" = "1" ]; then
        printf '[dry-run] verify bash, binutils, bison, coreutils, diffutils, findutils, gawk, gcc, g++, grep, gzip, m4, make, patch, perl, python3, sed, tar, makeinfo, xz, xsltproc, cmake, meson, ninja, git\n'
        return 0
    fi

    _fail=0
    for _tool in bash ld bison chown diff find gawk gcc g++ grep gzip m4 make patch perl python3 sed tar makeinfo xz xsltproc cmake meson ninja git; do
        if command -v "${_tool}" >/dev/null 2>&1; then
            printf '  OK  %s\n' "${_tool}"
        else
            printf '  MISSING: %s\n' "${_tool}" >&2
            _fail=1
        fi
    done
    [ "${_fail}" = "0" ] || die "Host prerequisites incomplete; install missing tools above."
    log "Stage 00 complete."
}

# =============================================================================
# STAGE 01: FETCH OFFICIAL LFS + BLFS SOURCES & VERIFY MD5SUMS
# =============================================================================
stage_fetch() {
    require_root
    if [ "${LFS_INIT}" = "systemd" ]; then
        _lfs_dl="https://www.linuxfromscratch.org/lfs/downloads/stable-systemd"
    else
        _lfs_dl="https://www.linuxfromscratch.org/lfs/downloads/stable"
    fi

    log "Stage 01: Preparing ${LFS}/sources and ${LFS_WORK}"
    run_cmd mkdir -pv "${LFS}/sources" "${LFS_WORK}"
    run_cmd chmod -v a+wt "${LFS}/sources"

    log "Stage 01: Fetching official LFS (${LFS_INIT}) wget-list & md5sums from ${_lfs_dl}"
    run_cmd wget -c -O "${LFS}/sources/wget-list" "${_lfs_dl}/wget-list"
    run_cmd wget -c -O "${LFS}/sources/md5sums" "${_lfs_dl}/md5sums"

    if [ "${DRY_RUN}" = "1" ]; then
        printf '[dry-run] wget --input-file=%s/sources/wget-list --continue --directory-prefix=%s/sources\n' "${LFS}" "${LFS}"
        printf '[dry-run] (cd %s/sources && md5sum -c md5sums)\n' "${LFS}"
    else
        # Skip re-downloading if all required tarballs already pass md5sum
        if ! (cd "${LFS}/sources" && md5sum -c --status md5sums 2>/dev/null); then
            # LFS stable-systemd wget-list occasionally includes unused SysV URLs (e.g. lfs-bootscripts 404);
            # let md5sum -c md5sums be the strict authoritative check for required tarballs.
            wget --input-file="${LFS}/sources/wget-list" --continue --directory-prefix="${LFS}/sources" || \
                warn "Some optional URLs in wget-list failed; verifying required md5sums..."
        else
            log "Stage 01: All required LFS tarballs already present & MD5-verified."
        fi
        (cd "${LFS}/sources" && md5sum -c md5sums)
    fi

    log "Stage 01: Fetching official jhalfs + BLFS XML book..."
    if [ -d "${LFS_WORK}/jhalfs/.git" ]; then
        run_cmd git -C "${LFS_WORK}/jhalfs" pull --ff-only
    else
        run_cmd git clone --depth 1 "https://git.linuxfromscratch.org/jhalfs.git" "${LFS_WORK}/jhalfs"
    fi

    if [ -d "${LFS_WORK}/blfs-book/.git" ]; then
        run_cmd git -C "${LFS_WORK}/blfs-book" pull --ff-only
    else
        run_cmd git clone --depth 1 "https://git.linuxfromscratch.org/blfs.git" "${LFS_WORK}/blfs-book"
    fi
    log "Stage 01 complete."
}

# =============================================================================
# STAGE 02: BUILD BASE LFS (CHAPTERS 4-8 VIA JHALFS)
# =============================================================================
stage_lfs() {
    require_root
    if [ ! -d "${LFS}" ]; then
        if [ "${DRY_RUN}" = "1" ]; then
            warn "${LFS} does not exist yet (continuing because DRY_RUN=1)"
        else
            die "Mount your target LFS partition at ${LFS} first (or pass --lfs <path>)."
        fi
    fi

    if [ "${DRY_RUN}" = "1" ]; then
        printf '[dry-run] write %s/jhalfs.configuration (BOOK_LFS=y, INITSYS=%s, BUILDDIR=%s, BLFS_TOOL=y)\n' \
            "${LFS_WORK}" "${LFS_INIT}" "${LFS}"
        printf '[dry-run] run jhalfs as non-root user & make -C %s/jhalfs (jhalfs creates Chapter 4 layout & lfs user)\n' \
            "${LFS}"
        mount_vkfs
        log "Stage 02 complete."
        return 0
    fi

    _jhalfs_user="${SUDO_USER:-}"
    if [ -z "${_jhalfs_user}" ] || [ "${_jhalfs_user}" = "root" ] || ! id "${_jhalfs_user}" >/dev/null 2>&1; then
        _jhalfs_user="$(awk -F: '$3 >= 1000 && $3 < 65534 && $1 != "lfs" {print $1; exit}' /etc/passwd || true)"
    fi
    [ -n "${_jhalfs_user}" ] || die "jhalfs requires a non-root invoking user (run via sudo from your regular account)."

    _book_flag="BOOK_LFS_SYSD=y"
    if [ "${LFS_INIT}" != "systemd" ]; then
        _book_flag="BOOK_LFS=y"
    fi

    # Detect matching LFS release tag (e.g. r13.1 from wget-list URLs, fallback to trunk)
    _lfs_tag="trunk"
    if [ -f "${LFS}/sources/wget-list" ]; then
        _det="$(grep -oE 'downloads/[0-9]+\.[0-9]+' "${LFS}/sources/wget-list" | head -n 1 | cut -d/ -f2 || true)"
        [ -n "${_det}" ] && _lfs_tag="r${_det}"
    fi

    cat > "${LFS_WORK}/jhalfs.configuration" << EOF
BOOK_LFS_ANY=y
${_book_flag}
INITSYS="${LFS_INIT}"
RUN_ME="./jhalfs run"
BRANCH=y
COMMIT="${_lfs_tag}"
LFS_MULTILIB_NO=y
MULTILIB="default"
ARCH="x86_64"
BUILD_CHROOT=y
METHOD="chroot"
BLFS_TOOL=y
DEP_LIBXML=y
DEP_LIBXSLT=y
DEP_DBXML=y
DEP_SUDO=y
DEP_WGET=y
DEP_GIT=y
BLFS_BRANCH=y
BLFS_COMMIT="${_lfs_tag}"
BLFS_ROOT="/blfs_root"
BLFS_XML="blfs-xml"
LFS_XML="lfs-xml"
LFS_BRANCH=y
BLFS_LFS_COMMIT="${_lfs_tag}"
TRACKING_DIR="/var/lib/jhalfs/BLFS"
LUSER="lfs"
LGROUP="lfs"
LHOME="/home"
BUILDDIR="${LFS}"
GETPKG=n
SRC_ARCHIVE="${LFS}/sources"
GNU_REPLACE="ftp.gnu.org"
RETRYSRCDOWNLOAD=n
RETRYDOWNLOADCNT=20
DOWNLOADTIMEOUT=30
RUNMAKE=n
CLEAN=n
ALL_CORES=n
N_PARALLEL=${JOBS}
REALSBU=n
TEST="0"
KEEPDIR=n
TEST_MISMATCH=n
PKGMNGT=n
WRAP_INSTALL=n
INSTALL_LOG=n
STRIP=y
NO_PROGRESS_BAR=y
HAVE_FSTAB=n
CONFIG_BUILD_KERNEL=n
NCURSES5=n
TIMEZONE="UTC"
LANG="en_US.UTF-8"
FULL_LOCALE=n
PAGE_LETTER=y
PAGE="letter"
HOSTNAME="seal-linux"
OPTIMIZE="0"
REPORT=y
SAVE_CH5=n
COMPARE=n
SCRIPT_ROOT="jhalfs"
JHALFSDIR="\$BUILDDIR/\$SCRIPT_ROOT"
LOGDIRBASE="logs"
LOGDIR="\$JHALFSDIR/\$LOGDIRBASE"
TESTLOGDIRBASE="test-logs"
TESTLOGDIR="\$JHALFSDIR/\$TESTLOGDIRBASE"
FILELOGDIRBASE="installed-files"
FILELOGDIR="\$JHALFSDIR/\$FILELOGDIRBASE"
ICALOGDIR="\$LOGDIR/ICA"
MKFILE="\$JHALFSDIR/Makefile"
XSL="lfs.xsl"
PKG_LST="unpacked"
DEL_LA_FILES=y
REBUILD_MAKEFILE=n
EOF

    [ "${AUTO_BUILD}" = "1" ] || die "Safety guard: re-run with --yes (AUTO_BUILD=1) to execute base LFS build into ${LFS}."
    [ -d "${LFS_WORK}/jhalfs" ] || die "jhalfs not found at ${LFS_WORK}/jhalfs; run stage 'fetch' first."

    if [ -f "${LFS}/jhalfs/mk_BLFS_TOOL" ]; then
        log "Stage 02: Base LFS + BLFS bootstrap already complete (${LFS}/jhalfs/mk_BLFS_TOOL present); skipping jhalfs."
    else
        # jhalfs refuses root UID (ck_UID) and checks terminal size on make;
        # grant temporary passwordless sudo to ${_jhalfs_user}, generate Makefile, then run make on real TTY.
        _tmp_sudoers="/etc/sudoers.d/99-seal-jhalfs-build"
        printf '%s ALL=(ALL:ALL) NOPASSWD: ALL\n' "${_jhalfs_user}" > "${_tmp_sudoers}"
        chmod 0440 "${_tmp_sudoers}"
        chown -R "${_jhalfs_user}" "${LFS_WORK}/jhalfs"

        cp -f "${LFS_WORK}/jhalfs.configuration" "${LFS_WORK}/jhalfs/configuration"
        touch -d '-60 seconds' "${LFS_WORK}/jhalfs/configuration.old"
        chown "${_jhalfs_user}" "${LFS_WORK}/jhalfs/configuration" "${LFS_WORK}/jhalfs/configuration.old"

        log "Stage 02: Generating jhalfs LFS (${_lfs_tag}, ${LFS_INIT}, -j${JOBS}) Makefile as user '${_jhalfs_user}'..."
        _jh_rc=0
        if [ ! -f "${LFS}/jhalfs/Makefile" ]; then
            rm -rf "${LFS}/jhalfs" "${LFS}/blfs_root"
            su - "${_jhalfs_user}" -c "cd '${LFS_WORK}/jhalfs' && printf 'yes\n' | ./jhalfs run" || _jh_rc=$?
        fi
        if [ "${_jh_rc}" -eq 0 ]; then
            # Upstream BLFS release tags (e.g. r13.1) still point patch URLs at /patches/blfs/svn/,
            # where release-pinned patches like llvm-22.1.8-upstream_fix-1.patch return 404.
            # Rewrite /patches/blfs/svn/ -> /patches/blfs/<ver>/ (e.g. 13.1) before downloading/building.
            _blfs_ver="${_lfs_tag#r}"
            if [ -n "${_blfs_ver}" ] && [ "${_blfs_ver}" != "trunk" ]; then
                for _pf in "${LFS}/sources/download_script" "${LFS}/blfs_root/blfs-xml/tmp/blfs-full.xml"; do
                    if [ -f "${_pf}" ]; then
                        sed -i "s|/patches/blfs/svn/|/patches/blfs/${_blfs_ver}/|g" "${_pf}"
                    fi
                done
                if [ -d "${LFS}/blfs_root/scripts" ]; then
                    find "${LFS}/blfs_root/scripts" -maxdepth 1 -type f -exec \
                        sed -i "s|/patches/blfs/svn/|/patches/blfs/${_blfs_ver}/|g" {} +
                fi
            fi
            # Pre-download BLFS tool tarballs (icu, libxml2, curl, cmake, llvm, rust, wget, git, sudo)
            # on the host while host `wget` is available, before entering chroot mk_BLFS_TOOL.
            if [ -x "${LFS}/sources/download_script" ]; then
                log "Stage 02: Pre-fetching BLFS bootstrap tarballs (icu, curl, cmake, llvm, rust, git, wget, sudo)..."
                (cd "${LFS}/sources" && JH_SRC_ARCHIVE="${LFS}/sources" bash ./download_script) || \
                    die "Failed downloading BLFS bootstrap tarballs via ${LFS}/sources/download_script"
            fi
            # If Chapter 4 SETUP has not completed yet, ensure no stale lfs user/group or bin/lib/sbin symlinks block 401/402
            if [ ! -f "${LFS}/jhalfs/mk_SETUP" ]; then
                if id lfs >/dev/null 2>&1; then
                    userdel -r lfs >/dev/null 2>&1 || true
                fi
                if getent group lfs >/dev/null 2>&1; then
                    groupdel lfs >/dev/null 2>&1 || true
                fi
                rm -f "${LFS}/bin" "${LFS}/lib" "${LFS}/sbin"
            fi
            log "Stage 02: Compiling base LFS Chapters 5-8 + BLFS bootstrap tools via jhalfs (~1.5h on i7-12700K)..."
            su - "${_jhalfs_user}" -c "make -C '${LFS}/jhalfs'" || _jh_rc=$?
        fi
        rm -f "${_tmp_sudoers}"
        [ "${_jh_rc}" -eq 0 ] || die "jhalfs base LFS build failed (exit ${_jh_rc}). Check ${LFS}/jhalfs/logs."
    fi

    mount_vkfs

    # Sanitize jhalfs Chapter 9/10 placeholder network/hosts/fstab files so `hostname -f`
    # works inside chroot (required by BLFS gen_pkg_book.sh) and Live ISO boots cleanly.
    _cur_host="$(hostname 2>/dev/null || echo seal-linux)"
    cat > "${LFS}/etc/hosts" << EOF
127.0.0.1 localhost seal-linux ${_cur_host}
::1       localhost ip6-localhost ip6-loopback
ff02::1   ip6-allnodes
ff02::2   ip6-allrouters
EOF
    if [ -f "${LFS}/etc/systemd/network/10-eth-static.network" ] && grep -q '^Address=/' "${LFS}/etc/systemd/network/10-eth-static.network"; then
        cat > "${LFS}/etc/systemd/network/10-eth-dhcp.network" << 'EOF'
[Match]
Name=e*

[Network]
DHCP=yes
EOF
        rm -f "${LFS}/etc/systemd/network/10-eth-static.network"
    fi
    if [ -f "${LFS}/etc/fstab" ] && grep -q 'EDITME' "${LFS}/etc/fstab"; then
        cat > "${LFS}/etc/fstab" << 'EOF'
# Seal Linux /etc/fstab (updated automatically by 05-make-image.sh or sealinstall)
tmpfs /tmp tmpfs defaults,nosuid,nodev 0 0
EOF
    fi

    # Build a universal bootable x86_64 Seal Linux kernel (bare-metal + Hyper-V/VMware/VBox/QEMU + Intel VMD + USB-UAS + SD/eMMC + I2C touchpads + Wi-Fi/BT + modular GPU KMS)
    if ! ls "${LFS}"/boot/vmlinuz-* >/dev/null 2>&1 || ! grep -q '^CONFIG_HYPERV=[ym]' "${LFS}"/boot/config-* 2>/dev/null || ! grep -q '^CONFIG_VMD=[ym]' "${LFS}"/boot/config-* 2>/dev/null; then
        log "Stage 02: Compiling universal x86_64 Seal Linux kernel inside LFS chroot (-j${JOBS})..."
        lfs_chroot '
            set -eu
            KTAR="$(ls /sources/linux-*.tar.* 2>/dev/null | head -n 1)"
            [ -n "${KTAR}" ] || { echo "error: linux tarball missing in /sources" >&2; exit 1; }
            rm -rf /tmp/kbuild && mkdir -p /tmp/kbuild
            tar -xf "${KTAR}" -C /tmp/kbuild --strip-components=1
            cd /tmp/kbuild
            make defconfig
            for opt in EFI EFI_STUB FB FB_EFI FB_VESA FB_SIMPLE SYSFB SYSFB_SIMPLEFB \
                       DRM DRM_SIMPLEDRM DRM_VIRTIO_GPU DRM_BOCHS DRM_QXL DRM_CIRRUS_QEMU \
                       DRM_VBOXVIDEO HYPERV HYPERV_STORAGE HYPERV_NET HYPERV_KEYBOARD HID_HYPERV_MOUSE DRM_HYPERV \
                       FRAMEBUFFER_CONSOLE VMD BLK_DEV_NVME SATA_AHCI ATA_PIIX \
                       USB_XHCI_HCD USB_XHCI_PCI USB_EHCI_HCD USB_EHCI_PCI USB_OHCI_HCD USB_OHCI_PCI USB_UHCI_HCD \
                       USB_STORAGE USB_UAS MMC MMC_BLOCK MMC_SDHCI MMC_SDHCI_PCI MMC_SDHCI_ACPI \
                       BLK_DEV_LOOP BLK_DEV_SR BLK_DEV_DM \
                       VIRTIO_PCI VIRTIO_BLK VIRTIO_SCSI VIRTIO_NET VIRTIO_CONSOLE VIRTIO_INPUT \
                       VMWARE_PVSCSI VMXNET3 FUSION_SAS MEGARAID_SAS E1000 E1000E IGB IGC R8169 \
                       INPUT_EVDEV USB_HID HID_GENERIC HID_MULTITOUCH I2C_HID_ACPI \
                       I2C_DESIGNWARE_CORE I2C_DESIGNWARE_PLATFORM I2C_DESIGNWARE_PCI \
                       INTEL_LPSS INTEL_LPSS_PCI INTEL_LPSS_ACPI PINCTRL_INTEL PINCTRL_AMD \
                       RFKILL WLAN CFG80211 MAC80211 WLAN_VENDOR_INTEL \
                       WLAN_VENDOR_REALTEK WLAN_VENDOR_ATH WLAN_VENDOR_MEDIATEK WLAN_VENDOR_BROADCOM \
                       BT BT_RFCOMM BT_BNEP BT_HIDP BT_HCIBTUSB \
                       EXT4_FS VFAT_FS EXFAT_FS NTFS3_FS ISO9660_FS JOLIET ZISOFS NLS_UTF8 NLS_ISO8859_1 \
                       SQUASHFS SQUASHFS_ZSTD OVERLAY_FS \
                       ZRAM ZRAM_BACKEND_ZSTD DEVTMPFS DEVTMPFS_MOUNT TMPFS BINFMT_MISC; do
                ./scripts/config --enable "CONFIG_${opt}" || true
            done
            # Build firmware-backed bare-metal GPU, Wi-Fi & HDA audio drivers as modules so udev loads them AFTER switch_root mounts /usr/lib/firmware
            for mod in DRM_VMWGFX DRM_I915 DRM_XE DRM_AMDGPU DRM_RADEON DRM_NOUVEAU \
                       IWLWIFI IWLMVM IWLDVM RTW88 RTW88_PCI RTW88_8822BE RTW88_8822CE RTW89 RTW89_PCI \
                       ATH9K ATH10K ATH10K_PCI ATH11K ATH11K_PCI MT76 MT7921E BRCMFMAC \
                       SND_HDA_INTEL SND_HDA_CODEC_REALTEK SND_HDA_CODEC_HDMI SND_HDA_GENERIC SND_USB_AUDIO; do
                ./scripts/config --module "CONFIG_${mod}" || true
            done
            make olddefconfig
            make -j"${JOBS}" bzImage modules
            make modules_install
            KVER="$(make -s kernelrelease)"
            mkdir -p /boot
            cp -v arch/x86/boot/bzImage "/boot/vmlinuz-${KVER}-seal"
            cp -v System.map "/boot/System.map-${KVER}"
            cp -v .config "/boot/config-${KVER}"
            rm -rf /tmp/kbuild
        '
    fi
    log "Stage 02 complete."
}

# Helper: drive jhalfs's /blfs_root cleanly via /blfs_root/configuration -> gen_pkg_book.sh -> gen-makefile.sh -> make
blfs_build_targets() {
    _stage_name="$1"
    shift
    _blfs_pkgs="$*"

    if [ "${DRY_RUN}" = "1" ]; then
        printf '[dry-run] %s: configure /blfs_root/configuration (%s) && gen_pkg_book.sh && gen-makefile.sh && make -C /blfs_root/work\n' \
            "${_stage_name}" "${_blfs_pkgs}"
        return 0
    fi

    [ -d "${LFS}/blfs_root" ] || die "${_stage_name}: ${LFS}/blfs_root missing (Stage 02 jhalfs must complete first)"

    {
        for _pkg in ${_blfs_pkgs}; do
            printf 'CONFIG_%s=y\n' "${_pkg}"
        done
        cat << EOF
MAIL_SERVER=sendmail
optDependency=2
SUDO=n
LANGUAGE=en_US.UTF-8
WRAP_INSTALL=n
PACK_INSTALL=/blfs_root/packInstall.sh
DEL_LA_FILES=y
STATS=n
SRC_ARCHIVE=/sources
BUILD_ROOT=/sources
BUILD_SUBDIRS=y
JOBS=${JOBS}
CFG_CFLAGS=EMPTY
CFG_CXXFLAGS=EMPTY
CFG_LDFLAGS=EMPTY
EOF
    } > "${LFS}/blfs_root/configuration"

    # Keep BLFS release patch & systemd-units URLs pointing to /patches/blfs/<ver>/ & /blfs/downloads/<ver>-systemd/
    _blfs_ver=""
    if [ -f "${LFS}/sources/wget-list" ]; then
        _blfs_ver="$(grep -oE 'downloads/[0-9]+\.[0-9]+' "${LFS}/sources/wget-list" | head -n 1 | cut -d/ -f2 || true)"
    fi
    if [ -n "${_blfs_ver}" ] && [ -f "${LFS}/blfs_root/blfs-xml/tmp/blfs-full.xml" ]; then
        sed -i "s|/patches/blfs/svn/|/patches/blfs/${_blfs_ver}/|g; s|/blfs/downloads/systemd/|/blfs/downloads/${_blfs_ver}-systemd/|g" "${LFS}/blfs_root/blfs-xml/tmp/blfs-full.xml"
    fi
    # Ensure hostname -f resolves cleanly inside chroot before gen_pkg_book.sh runs
    _cur_host="$(hostname 2>/dev/null || echo seal-linux)"
    if [ ! -f "${LFS}/etc/hosts" ] || ! grep -q "127.0.0.1" "${LFS}/etc/hosts"; then
        printf '127.0.0.1 localhost seal-linux %s\n::1 localhost ip6-localhost ip6-loopback\n' "${_cur_host}" > "${LFS}/etc/hosts"
    fi

    # Always extract latest embedded sanitize_blfs_scripts.py inside ${LFS}
    extract_embedded_sources "${LFS}/opt/src/lfs-peloader"

    lfs_chroot "
        set -eu
        cd /blfs_root
        # Refresh packages.xml from instpkg.xml so already-installed packages (llvm, rust, cmake,
        # icu, Stage 03 deps, etc.) get <inst-version> and are NEVER rebuilt redundantly!
        xsltproc --stringparam installed-packages /var/lib/jhalfs/BLFS/instpkg.xml \
            --stringparam lfs-full /blfs_root/lfs-xml/tmp/lfs-full.xml \
            -o /blfs_root/packages.xml.tmp /blfs_root/xsl/gen_pkg_list.xsl \
            /blfs_root/blfs-xml/tmp/blfs-full.xml
        xmllint --postvalid --format -o /blfs_root/packages.xml /blfs_root/packages.xml.tmp
        rm -f /blfs_root/packages.xml.tmp

        rm -rf /blfs_root/scripts /blfs_root/work
        yes 'yes' | ./gen_pkg_book.sh /var/lib/jhalfs/BLFS/instpkg.xml /blfs_root

        # Sanitize generated BLFS scripts for unattended chroot builds:
        #   1) Fix release patch & blfs-systemd-units URLs (/svn/ -> /13.1/, /systemd/ -> /13.1-systemd/)
        #   2) Skip placeholder **EDITME...** commands (handled cleanly in Stage 04 user setup)
        #   3) Guard chroot-impossible runtime commands (systemctl start/restart, ldapsearch)
        #   4) Make groupadd/useradd/usermod idempotent across resumed builds (handles backslash continuations)
        if [ -f /opt/src/lfs-peloader/tools/sanitize_blfs_scripts.py ]; then
            python3 /opt/src/lfs-peloader/tools/sanitize_blfs_scripts.py /blfs_root/scripts '${_blfs_ver}'
        fi

        if ls /blfs_root/scripts/* >/dev/null 2>&1; then
            mkdir -p /blfs_root/work
            cd /blfs_root/work
            ../gen-makefile.sh
            make
        else
            echo 'All requested BLFS targets are already installed.'
        fi
    "
}

# =============================================================================
# STAGE 03: INSTALL ALL BLFS DEPENDENCIES FIRST (LAYERS 1 -> 4)
# =============================================================================
stage_deps() {
    require_root
    log "Stage 03: Installing BLFS 13.1 dependencies FIRST in strict topological order:"
    cat << 'EOF'
  [Layer 1] Security/Session : linux-pam, shadow (PAM), dbus, polkit, seatd
  [Layer 2] Graphics/Display : cmake, llvm, libdrm, wayland, wayland-protocols,
                               xorg7-lib, xorg7-app (xrandr), libxkbcommon, libinput,
                               libdisplay-info, libxcvt, mesa (Wayland+Vulkan),
                               xwayland, xorg-server
  [Layer 3] Audio/Net/Plumb  : boost, ffmpeg, pipewire, wireplumber, gst10-plugins-base,
                               libpwquality, libqalculate, taglib, libnl, wpa_supplicant, iw,
                               NetworkManager, bluez, upower, udisks2, gtk3, sassc, xdotool
  [Layer 4] Qt6 & KDE Base   : qt6, extra-cmake-modules, phonon, polkit-qt, qca, qcoro,
                               plasma-wayland-protocols, kirigami-addons, pulseaudio-qt, rust
EOF

    _deps_targets="linux-pam shadow dbus polkit seatd cmake llvm libdrm wayland wayland-protocols xorg7-lib xorg7-app libxkbcommon libinput libdisplay-info libxcvt mesa xwayland xorg-server boost ffmpeg pipewire wireplumber gst10-plugins-base libpwquality libqalculate taglib libnl wpa_supplicant iw NetworkManager bluez upower udisks2 gtk3 sassc xdotool qt6 extra-cmake-modules phonon polkit-qt qca qcoro plasma-wayland-protocols kirigami-addons pulseaudio-qt"
    if [ "${WITH_RUST_LFS}" = "1" ] || [ "${WITH_PELOADER}" = "1" ]; then
        _deps_targets="${_deps_targets} rust"
    fi

    if [ "${DRY_RUN}" = "1" ]; then
        printf '[dry-run] write %s/etc/profile.d/{qt6.sh,kf6.sh}\n' "${LFS}"
    else
        # Only copy raw blfs-book if jhalfs did not already generate validated blfs-full.xml
        if [ -d "${LFS_WORK}/blfs-book" ] && [ ! -f "${LFS}/blfs_root/blfs-xml/tmp/blfs-full.xml" ]; then
            mkdir -p "${LFS}/blfs_root"
            rm -rf "${LFS}/blfs_root/blfs-xml"
            cp -a "${LFS_WORK}/blfs-book" "${LFS}/blfs_root/blfs-xml"
        fi
        mkdir -p "${LFS}/etc/profile.d"
        if [ ! -f "${LFS}/etc/profile.d/qt6.sh" ] || ! grep -q "pathappend" "${LFS}/etc/profile.d/qt6.sh" 2>/dev/null; then
            cat > "${LFS}/etc/profile.d/qt6.sh" << 'EOF'
# Begin /etc/profile.d/qt6.sh
export QT6DIR=/opt/qt6
pathappend $QT6DIR/bin                 PATH
pathappend $QT6DIR/lib/pkgconfig       PKG_CONFIG_PATH
pathappend /usr/lib/plugins            QT_PLUGIN_PATH
pathappend $QT6DIR/plugins             QT_PLUGIN_PATH
pathappend $QT6DIR/qml                 QML2_IMPORT_PATH
# End /etc/profile.d/qt6.sh
EOF
        fi
        if [ ! -f "${LFS}/etc/profile.d/kf6.sh" ] || ! grep -q "${KF6_PREFIX}" "${LFS}/etc/profile.d/kf6.sh" 2>/dev/null; then
            cat > "${LFS}/etc/profile.d/kf6.sh" << EOF
# Begin /etc/profile.d/kf6.sh
export KF6_PREFIX=${KF6_PREFIX}
pathappend \$KF6_PREFIX/bin              PATH
pathappend \$KF6_PREFIX/lib/pkgconfig    PKG_CONFIG_PATH
pathappend \$KF6_PREFIX/etc/xdg          XDG_CONFIG_DIRS
pathappend \$KF6_PREFIX/share            XDG_DATA_DIRS
pathappend \$KF6_PREFIX/lib/plugins      QT_PLUGIN_PATH
pathappend \$KF6_PREFIX/lib/plugins/kcms QT_PLUGIN_PATH
pathappend \$KF6_PREFIX/lib/qml          QML2_IMPORT_PATH
pathappend \$KF6_PREFIX/lib/python3.14/site-packages PYTHONPATH
pathappend \$KF6_PREFIX/include          CPLUS_INCLUDE_PATH
pathappend \$KF6_PREFIX/lib/gtk-3.0      GTK_PATH
# End /etc/profile.d/kf6.sh
EOF
        fi
    fi

    # Build Linux-PAM + Shadow FIRST so /etc/pam.d/login and base PAM configs exist
    # before OpenSSH, Polkit, systemd, CUPS, and SDDM configure PAM!
    blfs_build_targets "Stage 03a (PAM/Shadow)" linux-pam shadow
    blfs_build_targets "Stage 03b (Desktop/Qt6/Wi-Fi deps)" ${_deps_targets}

    log "Stage 03: Verifying required pkg-config libraries & ECM before building KDE Plasma 6..."
    lfs_chroot '
        set -eu
        for pc in pam dbus-1 wayland-client libdrm gbm egl xkbcommon libinput libpipewire-0.3 Qt6Core Qt6WaylandClient; do
            pkg-config --exists "$pc" || { echo "MISSING pkg-config dependency: $pc" >&2; exit 1; }
        done
        command -v cmake >/dev/null
        command -v ninja >/dev/null
        [ -f "${KF6_PREFIX}/share/ECM/cmake/ECMConfig.cmake" ] || [ -f /usr/share/ECM/cmake/ECMConfig.cmake ] || {
            echo "MISSING extra-cmake-modules (ECM)" >&2
            exit 1
        }
        echo "All KDE Plasma 6 prerequisite libraries verified."
    '
    log "Stage 03 complete."
}

# =============================================================================
# STAGE 04: BUILD KDE FRAMEWORKS 6 + KDE PLASMA 6 + SDDM + CORE APPS
# =============================================================================
stage_plasma() {
    require_root
    log "Stage 04: Building KDE Frameworks 6, full Plasma 6 (incl. System Settings, KScreen Display, PowerDevil, BlueDevil, Audio/Net/Info KCMs), SDDM, Konsole, Dolphin, and Kate via BLFS 13.1..."
    # Note: In BLFS 13.1 packages.xml, `plasma-build` is a container of 58 chained <module>s ending
    # in `plasma-post-install` (kdecoration, libkscreen, libksysguard, breeze, breeze-gtk, kwin,
    # kwin-x11, plasma-workspace, plasma-desktop, systemsettings, kscreen, kgamma, powerdevil,
    # bluedevil, plasma-pa, plasma-nm, kinfocenter, sddm-kcm, kscreenlocker, plasma-disks,
    # plasma-firewall, plasma-systemmonitor, polkit-kde-agent-1, xdg-desktop-portal-kde, spectacle,
    # kmenuedit, print-manager, etc.). Selecting `plasma-post-install` builds all 58 in order!
    # Build leptonica first (required by tesseract for Spectacle OCR; missing from BLFS 13.1 tesseract XML deps)
    blfs_build_targets "Stage 04a (Plasma prereqs)" leptonica
    blfs_build_targets "Stage 04b (Plasma 6 + Apps)" \
        kf6-intro kf6-frameworks breeze-icons plasma-post-install \
        sddm konsole dolphin kate

    log "Stage 04: Configuring SDDM Wayland session, default user 'seal', & enabling desktop services (${LFS_INIT})..."
    if [ "${DRY_RUN}" = "1" ]; then
        printf '[dry-run] write %s/etc/sddm.conf.d/10-plasma-wayland.conf, create user seal, and enable dbus/NetworkManager/bluetooth/sddm\n' "${LFS}"
    else
        # Remove default /etc/sddm.conf (which overrides /etc/sddm.conf.d/ and disables Autologin & /opt/kf6/bin PATH)
        rm -f "${LFS}/etc/sddm.conf"
        mkdir -p "${LFS}/etc/sddm.conf.d"
        cat > "${LFS}/etc/sddm.conf.d/10-plasma-wayland.conf" << 'EOF'
[Autologin]
User=seal
Session=plasma
Relogin=false

[Theme]
Current=breeze

[Users]
DefaultPath=/usr/local/bin:/usr/bin:/bin:/opt/kf6/bin:/opt/qt6/bin:/opt/rustc/bin
MinimumUid=1000
MaximumUid=60000

[Wayland]
EnableHiDPI=true
SessionDir=/usr/local/share/wayland-sessions,/usr/share/wayland-sessions

[X11]
EnableHiDPI=true
SessionDir=/usr/local/share/xsessions,/usr/share/xsessions
EOF
        lfs_chroot '
            set -eu
            groupadd -f wheel
            groupadd -f video
            groupadd -f audio
            groupadd -f input
            groupadd -f netdev
            groupadd -f lpadmin
            id -u seal >/dev/null 2>&1 || useradd -m -s /bin/bash -G wheel,video,audio,input,netdev,lpadmin seal
            usermod -a -G wheel,video,audio,input,netdev,lpadmin seal || true
            echo "seal:seal" | chpasswd
            echo "root:seal" | chpasswd
            mkdir -p /etc/sudoers.d
            printf "%%wheel ALL=(ALL:ALL) NOPASSWD: ALL\n" > /etc/sudoers.d/10-seal-wheel
            chmod 0440 /etc/sudoers.d/10-seal-wheel
            if [ "${LFS_INIT}" = "systemd" ]; then
                systemctl enable dbus NetworkManager wpa_supplicant bluetooth sddm || true
            fi
        '
    fi

    log "Stage 04: Installing Seal Linux branding, Papirus-Dark icons, & Arctic Plasma Rice..."
    extract_embedded_sources "${LFS}/opt/src/lfs-peloader"
    if [ "${DRY_RUN}" = "1" ]; then
        printf '[dry-run] DESTDIR=%s PREFIX=/usr sh %s/opt/src/lfs-peloader/branding/install-branding.sh\n' "${LFS}" "${LFS}"
        printf '[dry-run] DESTDIR=%s PREFIX=/usr sh %s/opt/src/lfs-peloader/lfs-pkg/papirus-icons.sh\n' "${LFS}" "${LFS}"
    else
        # Copy binary logo & wallpaper assets if located alongside this script
        _self_dir="$(cd "$(dirname "$0")" && pwd)"
        for _asset in seal-logo.jpg seal-logo.png seal-wallpaper.jpg; do
            if [ -f "${_self_dir}/branding/${_asset}" ]; then
                cp -f "${_self_dir}/branding/${_asset}" "${LFS}/opt/src/lfs-peloader/branding/${_asset}"
            fi
        done
        DESTDIR="${LFS}" PREFIX="/usr" sh "${LFS}/opt/src/lfs-peloader/branding/install-branding.sh"
        DESTDIR="${LFS}" PREFIX="/usr" sh "${LFS}/opt/src/lfs-peloader/lfs-pkg/papirus-icons.sh" || \
            warn "Papirus icon download skipped/failed; run /usr/share/seal/papirus-icons.sh later."
        DESTDIR="${LFS}" PREFIX="/usr" sh "${LFS}/opt/src/lfs-peloader/lfs-pkg/modern-desktop.sh" || \
            warn "Modern desktop fonts/cursors download skipped/failed; run /usr/share/seal/modern-desktop.sh later."
        DESTDIR="${LFS}" PREFIX="/usr" sh "${LFS}/opt/src/lfs-peloader/lfs-pkg/seal-system-tune.sh" || \
            warn "System tuning install skipped/failed."
        lfs_chroot 'sh /opt/src/lfs-peloader/lfs-pkg/xorg-fallback-drivers.sh' || \
            warn "Xorg fallback driver build skipped/failed."
        DESTDIR="${LFS}" sh "${LFS}/opt/src/lfs-peloader/lfs-pkg/wifi-firmware.sh" || \
            warn "Hardware firmware download skipped/failed; run /usr/share/seal/wifi-firmware.sh later."
        DESTDIR="${LFS}" sh "${LFS}/opt/src/lfs-peloader/lfs-pkg/google-chrome.sh" || \
            warn "Google Chrome download skipped/failed; run /usr/share/seal/google-chrome.sh later."
    fi
    log "Stage 04 complete."
}

# =============================================================================
# STAGE 05: EMBEDDED `seal` RUST PACKAGE MANAGER & SYSTEM TOOLS
# =============================================================================
run_seal_body() {
    cat << 'SEAL_BODY_EOF'
set -eu
: "${SRC_ROOT:=/opt/src/lfs-peloader}"
: "${PREFIX:=/usr}"
: "${DESTDIR:=}"

build_zero_dep_crate() {
    _dir="$1"
    _bin="$2"
    mkdir -p "${SRC_ROOT}/${_dir}/target/release"
    if command -v cargo >/dev/null 2>&1; then
        (cd "${SRC_ROOT}/${_dir}" && cargo build --release --offline)
    else
        rustc --edition 2021 -O "${SRC_ROOT}/${_dir}/src/main.rs" -o "${SRC_ROOT}/${_dir}/target/release/${_bin}"
    fi
    install -vm755 "${SRC_ROOT}/${_dir}/target/release/${_bin}" "${DESTDIR}${PREFIX}/bin/${_bin}"
}

install -vdm755 "${DESTDIR}${PREFIX}/bin" "${DESTDIR}${PREFIX}/share/applications" "${DESTDIR}${PREFIX}/share/seal/recipes" "${DESTDIR}/var/lib/seal/db" "${DESTDIR}/var/cache/seal" "${DESTDIR}/etc/sealinstall"
build_zero_dep_crate seal seal
build_zero_dep_crate sealinstall sealinstall
build_zero_dep_crate sealflash sealflash
build_zero_dep_crate sealstore seal-store
build_zero_dep_crate sealsettings seal-settings

if [ -f "${SRC_ROOT}/lfs-pkg/seal-settings.desktop" ]; then
    install -vm644 "${SRC_ROOT}/lfs-pkg/seal-settings.desktop" "${DESTDIR}${PREFIX}/share/applications/seal-settings.desktop"
fi
cp -a "${SRC_ROOT}/seal/recipes/." "${DESTDIR}${PREFIX}/share/seal/recipes/"
install -vm755 "${SRC_ROOT}/lfs-pkg/libernt-dlls.sh" "${DESTDIR}${PREFIX}/share/seal/libernt-dlls.sh"
install -vm755 "${SRC_ROOT}/lfs-pkg/papirus-icons.sh" "${DESTDIR}${PREFIX}/share/seal/papirus-icons.sh"
install -vm755 "${SRC_ROOT}/lfs-pkg/modern-desktop.sh" "${DESTDIR}${PREFIX}/share/seal/modern-desktop.sh"
install -vm755 "${SRC_ROOT}/lfs-pkg/xorg-fallback-drivers.sh" "${DESTDIR}${PREFIX}/share/seal/xorg-fallback-drivers.sh"
install -vm755 "${SRC_ROOT}/lfs-pkg/seal-system-tune.sh" "${DESTDIR}${PREFIX}/share/seal/seal-system-tune.sh"
install -vm755 "${SRC_ROOT}/lfs-pkg/wifi-firmware.sh" "${DESTDIR}${PREFIX}/share/seal/wifi-firmware.sh"
install -vm755 "${SRC_ROOT}/lfs-pkg/google-chrome.sh" "${DESTDIR}${PREFIX}/share/seal/google-chrome.sh"

# Self-register core Seal tools in /var/lib/seal/db when installing live into /
if [ -z "${DESTDIR}" ] && [ -x "${PREFIX}/bin/seal" ]; then
    for _rcp in seal sealinstall sealflash sealstore sealsettings; do
        SEAL_REPO_ROOT="${SRC_ROOT}" "${PREFIX}/bin/seal" build \
            "${SRC_ROOT}/seal/recipes/${_rcp}/Sealfile" \
            --out-dir /var/cache/seal --install --force || true
    done
fi
SEAL_BODY_EOF
}

stage_seal() {
    [ "${WITH_SEAL}" = "1" ] || {
        log "Stage 05: Skipping seal package manager (--no-seal)."
        return 0
    }
    log "Stage 05: Extracting & building embedded 'seal' Rust package manager..."
    if [ "${LIVE_HOST}" = "1" ]; then
        _stage_src="${LFS_WORK}/peloader-src"
        extract_embedded_sources "${_stage_src}"
        if [ "${DRY_RUN}" = "1" ]; then
            printf '[dry-run] build & install seal on live host (PREFIX=%s DESTDIR=%s)\n' "${PREFIX}" "${DESTDIR}"
            return 0
        fi
        SRC_ROOT="${_stage_src}" PREFIX="${PREFIX}" DESTDIR="${DESTDIR}" sh -eu -c "$(run_seal_body)"
    else
        require_root
        extract_embedded_sources "${LFS}/opt/src/lfs-peloader"
        if [ "${DRY_RUN}" = "1" ]; then
            printf '[dry-run] chroot %s: build & install seal package manager + Sealfile recipes + self-register in /var/lib/seal/db\n' "${LFS}"
            return 0
        fi
        # Always extract latest embedded sanitize_blfs_scripts.py inside ${LFS}
    extract_embedded_sources "${LFS}/opt/src/lfs-peloader"

    lfs_chroot "$(run_seal_body)"
    fi
    log "Stage 05 complete."
}

# =============================================================================
# STAGE 06: RUST-HEAVY LFS USERSPACE + CONFIG_RUST KERNEL HELPER
# =============================================================================
run_rust_userspace_body() {
    cat << 'RUST_BODY_EOF'
set -eu
: "${PREFIX:=/usr}"
: "${DESTDIR:=}"
: "${RUST_SRC_DIR:=/sources/rust-lfs}"
: "${JOBS:=$(nproc 2>/dev/null || echo 1)}"
: "${OFFLINE:=0}"
: "${PROG_PREFIX:=}"
: "${BACKUP_GNU:=1}"
: "${UUTILS_SKIP_UTILS:=hostname kill uptime groups more}"
: "${WITH_MODERN_CLI:=0}"

fetch_repo() {
    _name="$1"; _url="$2"; _dst="${RUST_SRC_DIR}/${_name}"
    if [ ! -d "${_dst}/.git" ] && [ ! -f "${_dst}/Cargo.toml" ]; then
        mkdir -p "${RUST_SRC_DIR}"
        git clone --depth 1 "${_url}" "${_dst}"
    fi
    printf '%s\n' "${_dst}"
}

build_cargo() {
    _dir="$1"; shift
    (cd "${_dir}" && if [ "${OFFLINE}" = "1" ]; then cargo build --release --offline -j "${JOBS}" "$@"; else cargo build --release -j "${JOBS}" "$@"; fi)
}

backup_bin() {
    _t="$1"
    [ "${BACKUP_GNU}" = "1" ] && [ -z "${DESTDIR}" ] && [ -z "${PROG_PREFIX}" ] || return 0
    if [ -e "${_t}" ] && [ ! -L "${_t}" ]; then
        mkdir -p "${PREFIX}/libexec/gnu-backup"
        _b="$(basename "${_t}")"
        [ -e "${PREFIX}/libexec/gnu-backup/${_b}" ] || cp -a "${_t}" "${PREFIX}/libexec/gnu-backup/${_b}"
    fi
}

inst_bin() {
    backup_bin "${DESTDIR}${PREFIX}/bin/$2"
    install -vdm755 "${DESTDIR}${PREFIX}/bin"
    install -vm755 "$1" "${DESTDIR}${PREFIX}/bin/${PROG_PREFIX}$2"
}

# 1. uutils/coreutils
_d="$(fetch_repo uutils-coreutils https://github.com/uutils/coreutils.git)"
build_cargo "${_d}" --features unix
(cd "${_d}" && make MULTICALL=y PREFIX="${PREFIX}" DESTDIR="${DESTDIR}" PROG_PREFIX="${PROG_PREFIX}" SKIP_UTILS="${UUTILS_SKIP_UTILS}" install)

# 2. uutils/findutils
_d="$(fetch_repo uutils-findutils https://github.com/uutils/findutils.git)"
build_cargo "${_d}" --bin find --bin xargs
inst_bin "${_d}/target/release/find" find
inst_bin "${_d}/target/release/xargs" xargs

# 3. uutils/diffutils
_d="$(fetch_repo uutils-diffutils https://github.com/uutils/diffutils.git)"
build_cargo "${_d}"
if [ -x "${_d}/target/release/diffutils" ]; then
    inst_bin "${_d}/target/release/diffutils" diffutils
    for _a in diff cmp; do
        backup_bin "${DESTDIR}${PREFIX}/bin/${_a}"
        ln -svf "${PROG_PREFIX}diffutils" "${DESTDIR}${PREFIX}/bin/${PROG_PREFIX}${_a}"
    done
else
    for _a in diff cmp; do [ -x "${_d}/target/release/${_a}" ] && inst_bin "${_d}/target/release/${_a}" "${_a}"; done
fi

# 4. sudo-rs (requires Linux-PAM)
if [ -f /usr/include/security/pam_appl.h ] || [ -f "${PREFIX}/include/security/pam_appl.h" ]; then
    _d="$(fetch_repo sudo-rs https://github.com/trifectatechfoundation/sudo-rs.git)"
    build_cargo "${_d}" --features pam-login
    inst_bin "${_d}/target/release/sudo" sudo
    [ -x "${_d}/target/release/su" ] && inst_bin "${_d}/target/release/su" su
    [ -x "${_d}/target/release/visudo" ] && inst_bin "${_d}/target/release/visudo" visudo
    if [ "$(id -u)" = "0" ]; then
        chown root:root "${DESTDIR}${PREFIX}/bin/${PROG_PREFIX}sudo"
        chmod 4755 "${DESTDIR}${PREFIX}/bin/${PROG_PREFIX}sudo"
        [ -f "${DESTDIR}${PREFIX}/bin/${PROG_PREFIX}su" ] && chown root:root "${DESTDIR}${PREFIX}/bin/${PROG_PREFIX}su" && chmod 4755 "${DESTDIR}${PREFIX}/bin/${PROG_PREFIX}su"
    fi
    if [ ! -e "${DESTDIR}/etc/sudoers" ]; then
        install -vdm755 "${DESTDIR}/etc/sudoers.d"
        printf 'Defaults env_reset\nroot ALL=(ALL:ALL) ALL\n%%wheel ALL=(ALL:ALL) ALL\n@includedir /etc/sudoers.d\n' > "${DESTDIR}/etc/sudoers"
        chmod 0440 "${DESTDIR}/etc/sudoers"
    fi
else
    echo "warning: Linux-PAM headers missing; skipping sudo-rs" >&2
fi

# 5. ntpd-rs
_d="$(fetch_repo ntpd-rs https://github.com/pendulum-project/ntpd-rs.git)"
build_cargo "${_d}"
inst_bin "${_d}/target/release/ntp-daemon" ntp-daemon
inst_bin "${_d}/target/release/ntp-ctl" ntp-ctl
[ -x "${_d}/target/release/ntp-metrics-exporter" ] && inst_bin "${_d}/target/release/ntp-metrics-exporter" ntp-metrics-exporter
if [ ! -e "${DESTDIR}/etc/ntpd-rs/ntp.toml" ]; then
    install -vdm755 "${DESTDIR}/etc/ntpd-rs"
    printf '[observability]\nobservation-path = "/run/ntpd-rs/observe"\n\n[[source]]\nmode = "pool"\naddress = "pool.ntp.org"\n\n[synchronization]\nminimum-agreeing-sources = 2\n' > "${DESTDIR}/etc/ntpd-rs/ntp.toml"
fi

# 6. Optional modern Rust CLI (ripgrep, fd, bat, eza)
if [ "${WITH_MODERN_CLI}" = "1" ]; then
    for _spec in "ripgrep:https://github.com/BurntSushi/ripgrep.git:rg" "fd:https://github.com/sharkdp/fd.git:fd" "bat:https://github.com/sharkdp/bat.git:bat" "eza:https://github.com/eza-community/eza.git:eza"; do
        _n="${_spec%%:*}"; _rest="${_spec#*:}"; _u="${_rest%:*}"; _b="${_rest##*:}"
        _d="$(fetch_repo "${_n}" "${_u}")"
        build_cargo "${_d}"
        inst_bin "${_d}/target/release/${_b}" "${_b}"
    done
fi
RUST_BODY_EOF
}

stage_rust() {
    [ "${WITH_RUST_LFS}" = "1" ] || {
        log "Stage 06: Skipping Rust-heavy LFS userspace (--no-rust-lfs)."
        return 0
    }
    log "Stage 06: Building Rust-heavy LFS userspace (uutils, sudo-rs, ntpd-rs; WITH_MODERN_CLI=${WITH_MODERN_CLI})"
    if [ "${LIVE_HOST}" = "1" ]; then
        if [ "${DRY_RUN}" = "1" ]; then
            printf '[dry-run] execute Rust userspace builds directly on live host (PREFIX=%s DESTDIR=%s)\n' "${PREFIX}" "${DESTDIR}"
            return 0
        fi
        sh -eu -c "$(run_rust_userspace_body)"
    else
        require_root
        if [ "${DRY_RUN}" = "1" ]; then
            printf '[dry-run] extract kernel/{rust-lfs.config,rust-kernel-lfs.sh} -> %s/usr/local/share/rust-lfs/kernel\n' "${LFS}"
            printf '[dry-run] chroot %s: build uutils-coreutils, uutils-findutils, uutils-diffutils, sudo-rs, ntpd-rs (WITH_MODERN_CLI=%s)\n' "${LFS}" "${WITH_MODERN_CLI}"
            return 0
        fi
        extract_embedded_sources "${LFS}/opt/src/lfs-peloader"
        install -vdm755 "${LFS}/usr/local/share/rust-lfs/kernel"
        cp -a "${LFS}/opt/src/lfs-peloader/kernel/." "${LFS}/usr/local/share/rust-lfs/kernel/"
        # Always extract latest embedded sanitize_blfs_scripts.py inside ${LFS}
    extract_embedded_sources "${LFS}/opt/src/lfs-peloader"

    lfs_chroot "$(run_rust_userspace_body)"
    fi
    log "Stage 06 complete."
}

# =============================================================================
# STAGE 07: EMBEDDED RUST PE32+ LOADER (peloader + peloader-gui + binfmt_misc)
# =============================================================================
run_peloader_body() {
    cat << 'PELOADER_BODY_EOF'
set -eu
: "${SRC_ROOT:=/opt/src/lfs-peloader}"
: "${PREFIX:=/usr}"
: "${DESTDIR:=}"
: "${WITH_PELOADER_GUI:=1}"

# Build & install peloader (+ peloader-gui) via `seal` when available, else directly
if [ -z "${DESTDIR}" ] && command -v seal >/dev/null 2>&1 && [ -f "${SRC_ROOT}/seal/recipes/peloader/Sealfile" ]; then
    mkdir -p /var/cache/seal
    SEAL_REPO_ROOT="${SRC_ROOT}" seal build "${SRC_ROOT}/seal/recipes/peloader/Sealfile" --out-dir /var/cache/seal --install
    if [ "${WITH_PELOADER_GUI}" = "1" ]; then
        SEAL_REPO_ROOT="${SRC_ROOT}" seal build "${SRC_ROOT}/seal/recipes/peloader-gui/Sealfile" --out-dir /var/cache/seal --install
    fi
    exit 0
fi

# Direct fallback build (zero external crates -> offline)
mkdir -p "${SRC_ROOT}/peloader/target/release"
if command -v cargo >/dev/null 2>&1; then
    (cd "${SRC_ROOT}/peloader" && cargo build --release --offline)
else
    rustc --edition 2021 -O "${SRC_ROOT}/peloader/src/main.rs" -o "${SRC_ROOT}/peloader/target/release/peloader"
fi

install -vdm755 "${DESTDIR}${PREFIX}/bin" "${DESTDIR}${PREFIX}/lib/binfmt.d" "${DESTDIR}/etc/rc.d/init.d"
install -vm755 "${SRC_ROOT}/peloader/target/release/peloader" "${DESTDIR}${PREFIX}/bin/peloader"
install -vm644 "${SRC_ROOT}/lfs-pkg/peloader-binfmt.conf" "${DESTDIR}${PREFIX}/lib/binfmt.d/peloader.conf"
install -vm755 "${SRC_ROOT}/lfs-pkg/init.d/peloader-binfmt" "${DESTDIR}/etc/rc.d/init.d/peloader-binfmt"

# Generate bundled test PE32+ .exe binaries
if command -v python3 >/dev/null 2>&1 && [ -f "${SRC_ROOT}/tools/gen_test_pe.py" ]; then
    install -vdm755 "${DESTDIR}${PREFIX}/share/peloader/examples"
    python3 "${SRC_ROOT}/tools/gen_test_pe.py" "${DESTDIR}${PREFIX}/share/peloader/examples"
    chmod 755 "${DESTDIR}${PREFIX}/share/peloader/examples"/*.exe || true
fi

# Build peloader-gui (X11 Win32 user32/gdi32 backend plugin)
if [ "${WITH_PELOADER_GUI}" = "1" ]; then
    mkdir -p "${SRC_ROOT}/peloader-gui/target/release"
    if command -v cargo >/dev/null 2>&1; then
        (cd "${SRC_ROOT}/peloader-gui" && cargo build --release --offline)
    else
        rustc --edition 2021 --crate-type cdylib -O -l X11 \
            "${SRC_ROOT}/peloader-gui/src/lib.rs" -o "${SRC_ROOT}/peloader-gui/target/release/libpeloader_gui.so"
    fi
    install -vdm755 "${DESTDIR}${PREFIX}/lib/peloader" "${DESTDIR}${PREFIX}/share/applications"
    install -vm755 "${SRC_ROOT}/peloader-gui/target/release/libpeloader_gui.so" "${DESTDIR}${PREFIX}/lib/peloader/libpeloader_gui.so"
    install -vm644 "${SRC_ROOT}/lfs-pkg/peloader.desktop" "${DESTDIR}${PREFIX}/share/applications/peloader.desktop"
fi
PELOADER_BODY_EOF
}

stage_peloader() {
    [ "${WITH_PELOADER}" = "1" ] || {
        log "Stage 07: Skipping peloader (--no-peloader)."
        return 0
    }
    log "Stage 07: Extracting & building embedded Rust PE32+ loader (GUI=${WITH_PELOADER_GUI})..."
    if [ "${LIVE_HOST}" = "1" ]; then
        _stage_src="${LFS_WORK}/peloader-src"
        extract_embedded_sources "${_stage_src}"
        if [ "${DRY_RUN}" = "1" ]; then
            printf '[dry-run] build & install peloader (+ peloader-gui=%s) on live host (PREFIX=%s DESTDIR=%s)\n' \
                "${WITH_PELOADER_GUI}" "${PREFIX}" "${DESTDIR}"
            return 0
        fi
        SRC_ROOT="${_stage_src}" PREFIX="${PREFIX}" DESTDIR="${DESTDIR}" WITH_PELOADER_GUI="${WITH_PELOADER_GUI}" \
            sh -eu -c "$(run_peloader_body)"
    else
        require_root
        extract_embedded_sources "${LFS}/opt/src/lfs-peloader"
        if [ "${DRY_RUN}" = "1" ]; then
            printf '[dry-run] chroot %s: build & install peloader + peloader-gui (%s) + binfmt_misc + test .exe binaries\n' \
                "${LFS}" "${WITH_PELOADER_GUI}"
            return 0
        fi
        # Always extract latest embedded sanitize_blfs_scripts.py inside ${LFS}
    extract_embedded_sources "${LFS}/opt/src/lfs-peloader"

    lfs_chroot "$(run_peloader_body)"
    fi
    log "Stage 07 complete."
}

# =============================================================================
# STAGE 08: PACK BOOTABLE SEAL LINUX IMAGE (.img / .qcow2 / .vdi / .vmdk / .iso)
# =============================================================================
stage_image() {
    require_root
    _fmt="${MAKE_IMAGE:-raw}"
    log "Stage 08: Packing bootable Seal Linux image (format=${_fmt}, size=${IMAGE_SIZE})..."
    _img_tools="${LFS_WORK}/img-tools"
    extract_embedded_sources "${_img_tools}"
    if [ "${DRY_RUN}" = "1" ]; then
        if [ -n "${IMAGE_OUT}" ]; then
            printf '[dry-run] sh %s/lfs-plasma/05-make-image.sh --lfs %s --format %s --size %s --out %s\n' \
                "${_img_tools}" "${LFS}" "${_fmt}" "${IMAGE_SIZE}" "${IMAGE_OUT}"
        else
            printf '[dry-run] sh %s/lfs-plasma/05-make-image.sh --lfs %s --format %s --size %s\n' \
                "${_img_tools}" "${LFS}" "${_fmt}" "${IMAGE_SIZE}"
        fi
        log "Stage 08 complete."
        return 0
    fi
    if [ -n "${IMAGE_OUT}" ]; then
        LFS="${LFS}" DRY_RUN="${DRY_RUN}" sh "${_img_tools}/lfs-plasma/05-make-image.sh" \
            --lfs "${LFS}" --format "${_fmt}" --size "${IMAGE_SIZE}" --out "${IMAGE_OUT}"
    else
        LFS="${LFS}" DRY_RUN="${DRY_RUN}" sh "${_img_tools}/lfs-plasma/05-make-image.sh" \
            --lfs "${LFS}" --format "${_fmt}" --size "${IMAGE_SIZE}"
    fi
    log "Stage 08 complete."
}

# =============================================================================
# EMBEDDED RUST PE LOADER + KERNEL CONFIG SOURCES (PLAINTEXT)
# =============================================================================

extract_embedded_sources() {
    _ees_dst="$1"
    if [ "${DRY_RUN}" = "1" ]; then
        printf '[dry-run] extract %d embedded Rust/PE-loader/kernel files -> %s\n' 85 "${_ees_dst}"
        return 0
    fi
    mkdir -p "${_ees_dst}"
    mkdir -p "${_ees_dst}/seal"
    cat > "${_ees_dst}/seal/Cargo.toml" << '__LFS_AIO_EOF__'
[package]
name = "seal"
version = "0.1.0"
edition = "2021"
description = "seal — Lightweight, zero-dependency Rust package manager for Linux From Scratch (LFS)"
license = "MIT"

[[bin]]
name = "seal"
path = "src/main.rs"

[profile.release]
opt-level = "z"
lto = true
codegen-units = 1
strip = true
panic = "abort"
__LFS_AIO_EOF__
    mkdir -p "${_ees_dst}/seal/src"
    cat > "${_ees_dst}/seal/src/main.rs" << '__LFS_AIO_EOF__'
//! `seal` — Lightweight, zero-dependency Rust package manager for LFS/BLFS.

mod archive;
mod db;
mod meta;
mod recipe;
mod sha256;

use std::env;
use std::path::{Path, PathBuf};
use std::process;

use db::SealDb;
use meta::{split_list, PackageMeta};

const VERSION: &str = "0.1.0";

fn print_usage() {
    println!("seal {} — Lightweight Rust package manager for LFS/BLFS", VERSION);
    println!();
    println!("USAGE:");
    println!("    seal [GLOBAL OPTIONS] <COMMAND> [ARGS...]");
    println!();
    println!("GLOBAL OPTIONS:");
    println!("    --root <path>    Target system root (default: /, e.g. /mnt/lfs)");
    println!("    --force          Bypass dependency, conflict, or reverse-dep checks");
    println!("    -V, --version    Show seal version");
    println!("    -h, --help       Show this help message");
    println!();
    println!("COMMANDS:");
    println!("    pack <stage_dir> --name <n> --version <v> [--release 1] [--arch x86_64]");
    println!("                     [--desc \"...\"] [--deps a,b] [--conflicts c] [-o <out>]");
    println!("    build <Sealfile> [--out-dir <dir>] [--install]");
    println!("    build-tree <recipes_dir> <pkg...> [--out-dir <dir>] [--install]");
    println!("    install <pkg.seal.tar.xz> [...]");
    println!("    remove <pkg_name> [...]");
    println!("    list");
    println!("    info <pkg_name | pkg.seal.tar.xz>");
    println!("    files <pkg_name>");
    println!("    owns <path>");
    println!("    verify [pkg_name]");
    println!("    resolve <recipes_dir> <pkg...>");
}

fn cmd_pack(args: &[String]) -> Result<(), String> {
    if args.is_empty() {
        return Err("usage: seal pack <stage_dir> --name <n> --version <v> [options]".into());
    }
    let stage_dir = PathBuf::from(&args[0]);
    let mut name = String::new();
    let mut version = String::new();
    let mut release: u32 = 1;
    let mut arch = "x86_64".to_string();
    let mut description = String::new();
    let mut depends = Vec::new();
    let mut conflicts = Vec::new();
    let mut out_path: Option<PathBuf> = None;

    let mut i = 1;
    while i < args.len() {
        match args[i].as_str() {
            "--name" => {
                i += 1;
                name = args.get(i).ok_or("--name requires a value")?.clone();
            }
            "--version" => {
                i += 1;
                version = args.get(i).ok_or("--version requires a value")?.clone();
            }
            "--release" => {
                i += 1;
                let s = args.get(i).ok_or("--release requires a value")?;
                release = s
                    .parse::<u32>()
                    .map_err(|_| format!("invalid --release '{}'", s))?;
            }
            "--arch" => {
                i += 1;
                arch = args.get(i).ok_or("--arch requires a value")?.clone();
            }
            "--desc" | "--description" => {
                i += 1;
                description = args.get(i).ok_or("--desc requires a value")?.clone();
            }
            "--deps" | "--depends" => {
                i += 1;
                let s = args.get(i).ok_or("--deps requires a value")?;
                depends.extend(split_list(s));
            }
            "--conflicts" => {
                i += 1;
                let s = args.get(i).ok_or("--conflicts requires a value")?;
                conflicts.extend(split_list(s));
            }
            "-o" | "--output" => {
                i += 1;
                out_path = Some(PathBuf::from(
                    args.get(i).ok_or("-o/--output requires a path")?,
                ));
            }
            other => return Err(format!("unknown pack option '{}'", other)),
        }
        i += 1;
    }

    if name.is_empty() || version.is_empty() {
        return Err("pack requires both --name and --version".into());
    }

    let meta = PackageMeta {
        name,
        version,
        release,
        arch,
        description,
        depends,
        conflicts,
        build_time: 0,
        installed_size: 0,
    };

    let target_out = out_path.unwrap_or_else(|| PathBuf::from(meta.archive_filename()));
    let (final_meta, count) = archive::pack_directory(&stage_dir, meta, &target_out)?;
    println!(
        "Packed {} ({} entries, {} bytes)",
        target_out.display(),
        count,
        final_meta.installed_size
    );
    Ok(())
}

fn cmd_build(db: &SealDb, force: bool, args: &[String]) -> Result<(), String> {
    if args.is_empty() {
        return Err("usage: seal build <Sealfile> [--out-dir <dir>] [--install]".into());
    }
    let recipe_path = PathBuf::from(&args[0]);
    let mut out_dir = PathBuf::from(".");
    let mut do_install = false;

    let mut i = 1;
    while i < args.len() {
        match args[i].as_str() {
            "--out-dir" => {
                i += 1;
                out_dir = PathBuf::from(args.get(i).ok_or("--out-dir requires a path")?);
            }
            "--install" => do_install = true,
            other => return Err(format!("unknown build option '{}'", other)),
        }
        i += 1;
    }

    let (_, pkg_file) = recipe::build_recipe(&recipe_path, &out_dir)?;
    if do_install {
        archive::install_archive(db, &pkg_file, force)?;
    }
    Ok(())
}

fn cmd_build_tree(db: &SealDb, force: bool, args: &[String]) -> Result<(), String> {
    if args.len() < 2 {
        return Err(
            "usage: seal build-tree <recipes_dir> <pkg...> [--out-dir <dir>] [--install]".into(),
        );
    }
    let recipes_dir = PathBuf::from(&args[0]);
    let mut targets = Vec::new();
    let mut out_dir = PathBuf::from(".");
    let mut do_install = false;

    let mut i = 1;
    while i < args.len() {
        match args[i].as_str() {
            "--out-dir" => {
                i += 1;
                out_dir = PathBuf::from(args.get(i).ok_or("--out-dir requires a path")?);
            }
            "--install" => do_install = true,
            s if s.starts_with('-') => return Err(format!("unknown build-tree option '{}'", s)),
            pkg => targets.push(pkg.to_string()),
        }
        i += 1;
    }

    if targets.is_empty() {
        return Err("build-tree requires at least one target package name".into());
    }

    let order = recipe::resolve_order(&recipes_dir, &targets)?;
    println!("Build order ({} packages):", order.len());
    for (idx, r) in order.iter().enumerate() {
        println!("  {}. {} {}-{}", idx + 1, r.name, r.version, r.release);
    }

    for r in &order {
        let (_, pkg_file) = recipe::build_recipe(&r.path, &out_dir)?;
        if do_install {
            archive::install_archive(db, &pkg_file, force)?;
        }
    }
    Ok(())
}

fn cmd_install(db: &SealDb, force: bool, args: &[String]) -> Result<(), String> {
    if args.is_empty() {
        return Err("usage: seal install <pkg.seal.tar.xz> [...]".into());
    }
    for path_str in args {
        archive::install_archive(db, Path::new(path_str), force)?;
    }
    Ok(())
}

fn cmd_remove(db: &SealDb, force: bool, args: &[String]) -> Result<(), String> {
    if args.is_empty() {
        return Err("usage: seal remove <pkg_name> [...]".into());
    }
    for name in args {
        archive::remove_package(db, name, force)?;
    }
    Ok(())
}

fn cmd_list(db: &SealDb) -> Result<(), String> {
    let pkgs = db.list_installed()?;
    if pkgs.is_empty() {
        println!("(no packages installed in {})", db.root().display());
        return Ok(());
    }
    for (meta, file_count) in pkgs {
        println!(
            "{:<24} {:<14} ({} entries)  {}",
            meta.name,
            format!("{}-{}", meta.version, meta.release),
            file_count,
            meta.description
        );
    }
    Ok(())
}

fn cmd_info(db: &SealDb, args: &[String]) -> Result<(), String> {
    if args.len() != 1 {
        return Err("usage: seal info <pkg_name | pkg.seal.tar.xz>".into());
    }
    let target = &args[0];
    let p = Path::new(target);
    if p.is_file() && target.ends_with(".tar.xz") {
        let (meta, files) = archive::inspect_archive(p)?;
        print!("{}", meta);
        println!("Entries:        {}", files.len());
    } else {
        let (meta, files) = db.read_pkg(target)?;
        print!("{}", meta);
        println!("Entries:        {}", files.len());
    }
    Ok(())
}

fn cmd_files(db: &SealDb, args: &[String]) -> Result<(), String> {
    if args.len() != 1 {
        return Err("usage: seal files <pkg_name>".into());
    }
    let (_, files) = db.read_pkg(&args[0])?;
    for f in files {
        println!("{} /{}", f.kind.as_tag(), f.path);
    }
    Ok(())
}

fn cmd_owns(db: &SealDb, args: &[String]) -> Result<(), String> {
    if args.len() != 1 {
        return Err("usage: seal owns <path>".into());
    }
    let owners = db.find_owner(&args[0])?;
    if owners.is_empty() {
        return Err(format!("no installed package owns '{}'", args[0]));
    }
    for o in owners {
        println!("{} owns /{}", o, args[0].trim_start_matches('/'));
    }
    Ok(())
}

fn cmd_verify(db: &SealDb, args: &[String]) -> Result<(), String> {
    let names: Vec<String> = if args.is_empty() {
        db.list_installed()?
            .into_iter()
            .map(|(m, _)| m.name)
            .collect()
    } else {
        args.to_vec()
    };

    if names.is_empty() {
        println!("(no installed packages to verify)");
        return Ok(());
    }

    let mut total_bad = 0usize;
    for name in &names {
        let (ok, modified, missing) = db.verify_pkg(name)?;
        if modified == 0 && missing == 0 {
            println!("OK       {} ({} entries verified)", name, ok);
        } else {
            println!(
                "FAILED   {} ({} ok, {} modified, {} missing)",
                name, ok, modified, missing
            );
            total_bad += modified + missing;
        }
    }

    if total_bad > 0 {
        return Err(format!("verification failed ({} issue(s))", total_bad));
    }
    Ok(())
}

fn cmd_resolve(args: &[String]) -> Result<(), String> {
    if args.len() < 2 {
        return Err("usage: seal resolve <recipes_dir> <pkg...>".into());
    }
    let recipes_dir = Path::new(&args[0]);
    let targets = &args[1..];
    let order = recipe::resolve_order(recipes_dir, targets)?;
    for (idx, r) in order.iter().enumerate() {
        println!("{}. {} {}-{}  ({})", idx + 1, r.name, r.version, r.release, r.path.display());
    }
    Ok(())
}

fn main() {
    let args: Vec<String> = env::args().collect();
    let mut root = PathBuf::from("/");
    let mut force = false;
    let mut idx = 1;

    while idx < args.len() {
        match args[idx].as_str() {
            "--root" => {
                idx += 1;
                if idx >= args.len() {
                    eprintln!("seal: --root requires a path");
                    process::exit(2);
                }
                root = PathBuf::from(&args[idx]);
                idx += 1;
            }
            "--force" => {
                force = true;
                idx += 1;
            }
            "-V" | "--version" => {
                println!("seal {}", VERSION);
                return;
            }
            "-h" | "--help" => {
                print_usage();
                return;
            }
            _ => break,
        }
    }

    if idx >= args.len() {
        print_usage();
        process::exit(2);
    }

    let cmd = args[idx].as_str();
    let rest = &args[idx + 1..];
    let db = SealDb::new(root);

    let res = match cmd {
        "pack" => cmd_pack(rest),
        "build" => cmd_build(&db, force, rest),
        "build-tree" => cmd_build_tree(&db, force, rest),
        "install" => cmd_install(&db, force, rest),
        "remove" | "rm" => cmd_remove(&db, force, rest),
        "list" | "ls" => cmd_list(&db),
        "info" => cmd_info(&db, rest),
        "files" => cmd_files(&db, rest),
        "owns" => cmd_owns(&db, rest),
        "verify" => cmd_verify(&db, rest),
        "resolve" => cmd_resolve(rest),
        "version" => {
            println!("seal {}", VERSION);
            Ok(())
        }
        "help" => {
            print_usage();
            Ok(())
        }
        other => Err(format!("unknown command '{}' (try 'seal --help')", other)),
    };

    if let Err(err) = res {
        eprintln!("seal: {}", err);
        process::exit(1);
    }
}
__LFS_AIO_EOF__
    mkdir -p "${_ees_dst}/seal/src"
    cat > "${_ees_dst}/seal/src/meta.rs" << '__LFS_AIO_EOF__'
//! Package metadata (.SEALINFO) and file manifest (.SEALFILES) serialization.

use std::fmt;

pub const SEALINFO_NAME: &str = ".SEALINFO";
pub const SEALFILES_NAME: &str = ".SEALFILES";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FileKind {
    File,
    Symlink,
    Dir,
}

impl FileKind {
    pub fn as_tag(self) -> &'static str {
        match self {
            FileKind::File => "f",
            FileKind::Symlink => "l",
            FileKind::Dir => "d",
        }
    }

    pub fn from_tag(s: &str) -> Result<Self, String> {
        match s {
            "f" => Ok(FileKind::File),
            "l" => Ok(FileKind::Symlink),
            "d" => Ok(FileKind::Dir),
            _ => Err(format!("unknown manifest file kind '{}'", s)),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FileEntry {
    pub kind: FileKind,
    pub sha256: String,
    pub path: String,
}

#[derive(Debug, Clone)]
pub struct PackageMeta {
    pub name: String,
    pub version: String,
    pub release: u32,
    pub arch: String,
    pub description: String,
    pub depends: Vec<String>,
    pub conflicts: Vec<String>,
    pub build_time: u64,
    pub installed_size: u64,
}

impl PackageMeta {
    pub fn archive_filename(&self) -> String {
        format!(
            "{}-{}-{}-{}.seal.tar.xz",
            self.name, self.version, self.release, self.arch
        )
    }

    pub fn to_sealinfo(&self) -> String {
        let mut out = String::new();
        out.push_str(&format!("name={}\n", self.name));
        out.push_str(&format!("version={}\n", self.version));
        out.push_str(&format!("release={}\n", self.release));
        out.push_str(&format!("arch={}\n", self.arch));
        out.push_str(&format!(
            "description={}\n",
            self.description.replace('\n', " ")
        ));
        out.push_str(&format!("depends={}\n", self.depends.join(",")));
        out.push_str(&format!("conflicts={}\n", self.conflicts.join(",")));
        out.push_str(&format!("build_time={}\n", self.build_time));
        out.push_str(&format!("installed_size={}\n", self.installed_size));
        out
    }

    pub fn from_sealinfo(text: &str) -> Result<Self, String> {
        let mut name = String::new();
        let mut version = String::new();
        let mut release: u32 = 1;
        let mut arch = "x86_64".to_string();
        let mut description = String::new();
        let mut depends = Vec::new();
        let mut conflicts = Vec::new();
        let mut build_time: u64 = 0;
        let mut installed_size: u64 = 0;

        for line in text.lines() {
            let line = line.trim();
            if line.is_empty() || line.starts_with('#') {
                continue;
            }
            if let Some((k, v)) = line.split_once('=') {
                let k = k.trim();
                let v = v.trim();
                match k {
                    "name" => name = v.to_string(),
                    "version" => version = v.to_string(),
                    "release" => {
                        release = v
                            .parse::<u32>()
                            .map_err(|_| format!("invalid release '{}'", v))?;
                    }
                    "arch" => arch = v.to_string(),
                    "description" => description = v.to_string(),
                    "depends" => depends = split_list(v),
                    "conflicts" => conflicts = split_list(v),
                    "build_time" => {
                        build_time = v.parse::<u64>().unwrap_or(0);
                    }
                    "installed_size" => {
                        installed_size = v.parse::<u64>().unwrap_or(0);
                    }
                    _ => {}
                }
            }
        }

        if name.is_empty() {
            return Err("missing 'name' in .SEALINFO".into());
        }
        if version.is_empty() {
            return Err("missing 'version' in .SEALINFO".into());
        }

        Ok(Self {
            name,
            version,
            release,
            arch,
            description,
            depends,
            conflicts,
            build_time,
            installed_size,
        })
    }
}

impl fmt::Display for PackageMeta {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        writeln!(f, "Name:           {}", self.name)?;
        writeln!(f, "Version:        {}-{}", self.version, self.release)?;
        writeln!(f, "Architecture:   {}", self.arch)?;
        writeln!(f, "Description:    {}", self.description)?;
        writeln!(
            f,
            "Depends:        {}",
            if self.depends.is_empty() {
                "(none)".to_string()
            } else {
                self.depends.join(", ")
            }
        )?;
        writeln!(
            f,
            "Conflicts:      {}",
            if self.conflicts.is_empty() {
                "(none)".to_string()
            } else {
                self.conflicts.join(", ")
            }
        )?;
        writeln!(f, "Installed Size: {} bytes", self.installed_size)
    }
}

pub fn split_list(raw: &str) -> Vec<String> {
    raw.split(|c: char| c == ',' || c.is_whitespace())
        .map(|s| s.trim())
        .filter(|s| !s.is_empty())
        .map(|s| s.to_string())
        .collect()
}

pub fn format_manifest(entries: &[FileEntry]) -> String {
    let mut out = String::new();
    for e in entries {
        out.push_str(&format!("{}\t{}\t{}\n", e.kind.as_tag(), e.sha256, e.path));
    }
    out
}

pub fn parse_manifest(text: &str) -> Result<Vec<FileEntry>, String> {
    let mut entries = Vec::new();
    for (idx, raw_line) in text.lines().enumerate() {
        let line = raw_line.trim_end_matches(&['\r', '\n'][..]);
        if line.is_empty() {
            continue;
        }
        let mut parts = line.splitn(3, '\t');
        let kind_str = parts
            .next()
            .ok_or_else(|| format!("malformed manifest line {}", idx + 1))?;
        let sha256 = parts
            .next()
            .ok_or_else(|| format!("malformed manifest line {}", idx + 1))?
            .to_string();
        let path = parts
            .next()
            .ok_or_else(|| format!("malformed manifest line {}", idx + 1))?
            .to_string();
        let kind = FileKind::from_tag(kind_str)?;
        entries.push(FileEntry { kind, sha256, path });
    }
    Ok(entries)
}
__LFS_AIO_EOF__
    mkdir -p "${_ees_dst}/seal/src"
    cat > "${_ees_dst}/seal/src/db.rs" << '__LFS_AIO_EOF__'
//! Local package database stored under <root>/var/lib/seal/db/<pkg>/.

use std::collections::{BTreeMap, HashSet};
use std::fs::{self, OpenOptions};
use std::io::Write;
use std::path::{Path, PathBuf};

use crate::meta::{format_manifest, parse_manifest, FileEntry, FileKind, PackageMeta};
use crate::sha256;

pub struct DbLock {
    path: PathBuf,
}

impl Drop for DbLock {
    fn drop(&mut self) {
        let _ = fs::remove_file(&self.path);
    }
}

pub struct SealDb {
    root: PathBuf,
}

impl SealDb {
    pub fn new(root: PathBuf) -> Self {
        Self { root }
    }

    pub fn root(&self) -> &Path {
        &self.root
    }

    fn base_dir(&self) -> PathBuf {
        self.root.join("var/lib/seal")
    }

    fn db_dir(&self) -> PathBuf {
        self.base_dir().join("db")
    }

    fn pkg_dir(&self, name: &str) -> PathBuf {
        self.db_dir().join(name)
    }

    pub fn lock(&self) -> Result<DbLock, String> {
        let base = self.base_dir();
        fs::create_dir_all(&base)
            .map_err(|e| format!("failed to create {}: {}", base.display(), e))?;
        let lock_path = base.join("lock");
        let mut f = OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&lock_path)
            .map_err(|_| {
                format!(
                    "database is locked ({}); if no other seal process is running, remove it",
                    lock_path.display()
                )
            })?;
        let _ = writeln!(f, "{}", std::process::id());
        Ok(DbLock { path: lock_path })
    }

    pub fn is_installed(&self, name: &str) -> bool {
        self.pkg_dir(name).join("meta").is_file()
    }

    pub fn read_pkg(&self, name: &str) -> Result<(PackageMeta, Vec<FileEntry>), String> {
        let dir = self.pkg_dir(name);
        let meta_text = fs::read_to_string(dir.join("meta"))
            .map_err(|_| format!("package '{}' is not installed", name))?;
        let files_text = fs::read_to_string(dir.join("files"))
            .map_err(|e| format!("failed reading manifest for '{}': {}", name, e))?;
        let meta = PackageMeta::from_sealinfo(&meta_text)?;
        let files = parse_manifest(&files_text)?;
        Ok((meta, files))
    }

    pub fn write_pkg(&self, meta: &PackageMeta, files: &[FileEntry]) -> Result<(), String> {
        let dir = self.pkg_dir(&meta.name);
        fs::create_dir_all(&dir)
            .map_err(|e| format!("failed creating db entry {}: {}", dir.display(), e))?;
        fs::write(dir.join("meta"), meta.to_sealinfo())
            .map_err(|e| format!("failed writing meta: {}", e))?;
        fs::write(dir.join("files"), format_manifest(files))
            .map_err(|e| format!("failed writing files manifest: {}", e))?;
        Ok(())
    }

    pub fn delete_pkg(&self, name: &str) -> Result<(), String> {
        let dir = self.pkg_dir(name);
        if dir.exists() {
            fs::remove_dir_all(&dir)
                .map_err(|e| format!("failed removing db entry {}: {}", dir.display(), e))?;
        }
        Ok(())
    }

    pub fn list_installed_names(&self) -> Result<Vec<String>, String> {
        let dir = self.db_dir();
        if !dir.exists() {
            return Ok(Vec::new());
        }
        let mut names = Vec::new();
        let entries = fs::read_dir(&dir)
            .map_err(|e| format!("failed reading db dir {}: {}", dir.display(), e))?;
        for entry in entries {
            let entry = entry.map_err(|e| format!("db dir entry error: {}", e))?;
            if entry.path().is_dir() {
                if let Some(name) = entry.file_name().to_str() {
                    if entry.path().join("meta").is_file() {
                        names.push(name.to_string());
                    }
                }
            }
        }
        names.sort();
        Ok(names)
    }

    pub fn read_meta_only(&self, name: &str) -> Result<PackageMeta, String> {
        let meta_text = fs::read_to_string(self.pkg_dir(name).join("meta"))
            .map_err(|_| format!("package '{}' is not installed", name))?;
        PackageMeta::from_sealinfo(&meta_text)
    }

    pub fn read_files_only(&self, name: &str) -> Result<Vec<FileEntry>, String> {
        let files_text = fs::read_to_string(self.pkg_dir(name).join("files"))
            .map_err(|e| format!("failed reading manifest for '{}': {}", name, e))?;
        parse_manifest(&files_text)
    }

    pub fn list_installed(&self) -> Result<Vec<(PackageMeta, usize)>, String> {
        let mut by_name: BTreeMap<String, (PackageMeta, usize)> = BTreeMap::new();
        for name in self.list_installed_names()? {
            if let Ok((meta, files)) = self.read_pkg(&name) {
                by_name.insert(meta.name.clone(), (meta, files.len()));
            }
        }
        Ok(by_name.into_values().collect())
    }

    pub fn missing_depends(&self, meta: &PackageMeta) -> Vec<String> {
        meta.depends
            .iter()
            .filter(|dep| !self.is_installed(dep))
            .cloned()
            .collect()
    }

    pub fn installed_conflicts(&self, meta: &PackageMeta) -> Result<Vec<String>, String> {
        let mut hits = Vec::new();
        for c in &meta.conflicts {
            if c != &meta.name && self.is_installed(c) {
                hits.push(c.clone());
            }
        }
        for name in self.list_installed_names()? {
            if name != meta.name {
                if let Ok(installed) = self.read_meta_only(&name) {
                    if installed.conflicts.iter().any(|c| c == &meta.name) {
                        hits.push(installed.name);
                    }
                }
            }
        }
        Ok(hits)
    }

    pub fn reverse_depends(&self, pkg_name: &str) -> Result<Vec<String>, String> {
        let mut rdeps = Vec::new();
        for name in self.list_installed_names()? {
            if name != pkg_name {
                if let Ok(meta) = self.read_meta_only(&name) {
                    if meta.depends.iter().any(|d| d == pkg_name) {
                        rdeps.push(meta.name);
                    }
                }
            }
        }
        Ok(rdeps)
    }

    /// Returns `(path, owning_package)` for any regular file or symlink already owned
    /// by a different installed package.
    pub fn check_file_conflicts(
        &self,
        pkg_name: &str,
        new_files: &[FileEntry],
    ) -> Result<Vec<(String, String)>, String> {
        let wanted: HashSet<&str> = new_files
            .iter()
            .filter(|e| e.kind != FileKind::Dir)
            .map(|e| e.path.as_str())
            .collect();

        let mut conflicts = Vec::new();
        for name in self.list_installed_names()? {
            if name == pkg_name {
                continue;
            }
            if let Ok(files) = self.read_files_only(&name) {
                for f in files {
                    if f.kind != FileKind::Dir && wanted.contains(f.path.as_str()) {
                        conflicts.push((f.path, name.clone()));
                    }
                }
            }
        }
        Ok(conflicts)
    }

    pub fn find_owner(&self, query: &str) -> Result<Vec<String>, String> {
        let norm = query.trim_start_matches('/').trim_end_matches('/');
        let mut owners = Vec::new();
        for name in self.list_installed_names()? {
            if let Ok(files) = self.read_files_only(&name) {
                if files.iter().any(|f| f.path == norm) {
                    owners.push(name);
                }
            }
        }
        Ok(owners)
    }

    pub fn verify_pkg(&self, name: &str) -> Result<(usize, usize, usize), String> {
        let (_, files) = self.read_pkg(name)?;
        let mut ok = 0usize;
        let mut modified = 0usize;
        let mut missing = 0usize;

        for entry in &files {
            let full = self.root.join(&entry.path);
            match entry.kind {
                FileKind::Dir => {
                    if full.is_dir() {
                        ok += 1;
                    } else {
                        println!("MISSING  /{}", entry.path);
                        missing += 1;
                    }
                }
                FileKind::Symlink => {
                    if fs::symlink_metadata(&full).is_ok() {
                        ok += 1;
                    } else {
                        println!("MISSING  /{}", entry.path);
                        missing += 1;
                    }
                }
                FileKind::File => match sha256::hash_file(&full) {
                    Ok(actual) if actual == entry.sha256 => ok += 1,
                    Ok(_) => {
                        println!("MODIFIED /{}", entry.path);
                        modified += 1;
                    }
                    Err(_) => {
                        println!("MISSING  /{}", entry.path);
                        missing += 1;
                    }
                },
            }
        }
        Ok((ok, modified, missing))
    }
}
__LFS_AIO_EOF__
    mkdir -p "${_ees_dst}/seal/src"
    cat > "${_ees_dst}/seal/src/archive.rs" << '__LFS_AIO_EOF__'
//! Archive packing (.seal.tar.xz), inspection, installation, upgrades, and removal.

use std::collections::HashSet;
use std::env;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::{SystemTime, UNIX_EPOCH};

use crate::db::SealDb;
use crate::meta::{
    format_manifest, parse_manifest, FileEntry, FileKind, PackageMeta, SEALFILES_NAME,
    SEALINFO_NAME,
};
use crate::sha256;

pub struct TempDir {
    path: PathBuf,
}

impl TempDir {
    pub fn new(prefix: &str) -> Result<Self, String> {
        let pid = std::process::id();
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|d| d.as_nanos())
            .unwrap_or(0);
        let path = env::temp_dir().join(format!("{}-{}-{}", prefix, pid, nanos));
        fs::create_dir_all(&path)
            .map_err(|e| format!("failed to create temp dir {}: {}", path.display(), e))?;
        Ok(Self { path })
    }

    pub fn path(&self) -> &Path {
        &self.path
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.path);
    }
}

struct FileCleanup {
    paths: Vec<PathBuf>,
}

impl Drop for FileCleanup {
    fn drop(&mut self) {
        for p in &self.paths {
            let _ = fs::remove_file(p);
        }
    }
}

fn to_abs_path(p: &Path) -> Result<PathBuf, String> {
    if p.is_absolute() {
        Ok(p.to_path_buf())
    } else {
        env::current_dir()
            .map(|cwd| cwd.join(p))
            .map_err(|e| format!("failed to determine current directory: {}", e))
    }
}

fn walk_dir_rec(
    base: &Path,
    cur: &Path,
    out: &mut Vec<FileEntry>,
    total_size: &mut u64,
) -> Result<(), String> {
    let mut entries: Vec<PathBuf> = Vec::new();
    let rd = fs::read_dir(cur)
        .map_err(|e| format!("failed to read directory {}: {}", cur.display(), e))?;
    for item in rd {
        let item = item.map_err(|e| format!("dir entry error: {}", e))?;
        entries.push(item.path());
    }
    entries.sort();

    for path in entries {
        let rel = path
            .strip_prefix(base)
            .map_err(|_| "strip_prefix failed".to_string())?;
        let rel_str = rel.to_string_lossy().replace('\\', "/");
        if rel_str == SEALINFO_NAME || rel_str == SEALFILES_NAME {
            continue;
        }

        let meta = fs::symlink_metadata(&path)
            .map_err(|e| format!("failed to stat {}: {}", path.display(), e))?;
        let ft = meta.file_type();

        if ft.is_symlink() {
            out.push(FileEntry {
                kind: FileKind::Symlink,
                sha256: "-".to_string(),
                path: rel_str,
            });
        } else if ft.is_dir() {
            out.push(FileEntry {
                kind: FileKind::Dir,
                sha256: "-".to_string(),
                path: rel_str,
            });
            walk_dir_rec(base, &path, out, total_size)?;
        } else if ft.is_file() {
            let digest = sha256::hash_file(&path)
                .map_err(|e| format!("failed hashing {}: {}", path.display(), e))?;
            *total_size = total_size.saturating_add(meta.len());
            out.push(FileEntry {
                kind: FileKind::File,
                sha256: digest,
                path: rel_str,
            });
        }
    }
    Ok(())
}

pub fn pack_directory(
    stage_dir: &Path,
    mut meta: PackageMeta,
    out_path: &Path,
) -> Result<(PackageMeta, usize), String> {
    if !stage_dir.is_dir() {
        return Err(format!(
            "staging directory does not exist: {}",
            stage_dir.display()
        ));
    }

    let mut files = Vec::new();
    let mut total_size = 0u64;
    walk_dir_rec(stage_dir, stage_dir, &mut files, &mut total_size)?;

    meta.installed_size = total_size;
    meta.build_time = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0);

    let info_path = stage_dir.join(SEALINFO_NAME);
    let files_path = stage_dir.join(SEALFILES_NAME);
    let _cleanup = FileCleanup {
        paths: vec![info_path.clone(), files_path.clone()],
    };

    fs::write(&info_path, meta.to_sealinfo())
        .map_err(|e| format!("failed writing {}: {}", info_path.display(), e))?;
    fs::write(&files_path, format_manifest(&files))
        .map_err(|e| format!("failed writing {}: {}", files_path.display(), e))?;

    let abs_out = to_abs_path(out_path)?;
    if let Some(parent) = abs_out.parent() {
        fs::create_dir_all(parent)
            .map_err(|e| format!("failed creating output dir {}: {}", parent.display(), e))?;
    }

    let status = Command::new("tar")
        .arg("-C")
        .arg(stage_dir)
        .arg("--numeric-owner")
        .arg("-cJf")
        .arg(&abs_out)
        .arg(".")
        .status()
        .map_err(|e| format!("failed to run tar: {}", e))?;

    if !status.success() {
        return Err(format!(
            "tar failed while creating package archive {}",
            abs_out.display()
        ));
    }

    Ok((meta, files.len()))
}

pub fn inspect_archive(pkg_path: &Path) -> Result<(PackageMeta, Vec<FileEntry>), String> {
    if !pkg_path.is_file() {
        return Err(format!("package archive not found: {}", pkg_path.display()));
    }
    let tmp = TempDir::new("seal-inspect")?;
    let status = Command::new("tar")
        .arg("-xf")
        .arg(pkg_path)
        .arg("-C")
        .arg(tmp.path())
        .status()
        .map_err(|e| format!("failed to execute tar: {}", e))?;
    if !status.success() {
        return Err(format!("failed to extract archive {}", pkg_path.display()));
    }

    let info_text = fs::read_to_string(tmp.path().join(SEALINFO_NAME))
        .map_err(|_| format!("{} is not a valid seal archive (missing .SEALINFO)", pkg_path.display()))?;
    let files_text = fs::read_to_string(tmp.path().join(SEALFILES_NAME))
        .map_err(|_| format!("{} is not a valid seal archive (missing .SEALFILES)", pkg_path.display()))?;

    let meta = PackageMeta::from_sealinfo(&info_text)?;
    let files = parse_manifest(&files_text)?;
    Ok((meta, files))
}

fn has_shared_libs(files: &[FileEntry]) -> bool {
    files.iter().any(|f| {
        f.kind != FileKind::Dir
            && (f.path.ends_with(".so") || f.path.contains(".so."))
    })
}

fn has_desktop_files(files: &[FileEntry]) -> bool {
    files
        .iter()
        .any(|f| f.path.starts_with("usr/share/applications/") && f.path.ends_with(".desktop"))
}

fn run_post_hooks(root: &Path, files: &[FileEntry]) {
    if root != Path::new("/") {
        return;
    }
    if has_shared_libs(files) {
        if Path::new("/sbin/ldconfig").exists() {
            let _ = Command::new("/sbin/ldconfig").status();
        } else {
            let _ = Command::new("ldconfig").status();
        }
    }
    if has_desktop_files(files) {
        let _ = Command::new("update-desktop-database")
            .arg("/usr/share/applications")
            .status();
    }
}

pub fn install_archive(db: &SealDb, pkg_path: &Path, force: bool) -> Result<(), String> {
    let _lock = db.lock()?;
    let (meta, new_files) = inspect_archive(pkg_path)?;

    if !force {
        let missing = db.missing_depends(&meta);
        if !missing.is_empty() {
            return Err(format!(
                "missing dependencies for '{}': {} (install them first or pass --force)",
                meta.name,
                missing.join(", ")
            ));
        }

        let pkg_conflicts = db.installed_conflicts(&meta)?;
        if !pkg_conflicts.is_empty() {
            return Err(format!(
                "package '{}' conflicts with installed package(s): {}",
                meta.name,
                pkg_conflicts.join(", ")
            ));
        }

        let file_conflicts = db.check_file_conflicts(&meta.name, &new_files)?;
        if !file_conflicts.is_empty() {
            let preview: Vec<String> = file_conflicts
                .iter()
                .take(10)
                .map(|(p, owner)| format!("  /{} (owned by {})", p, owner))
                .collect();
            return Err(format!(
                "file conflicts detected for '{}':\n{}\n(use --force to overwrite)",
                meta.name,
                preview.join("\n")
            ));
        }
    }

    let previous = if db.is_installed(&meta.name) {
        Some(db.read_pkg(&meta.name)?)
    } else {
        None
    };

    fs::create_dir_all(db.root())
        .map_err(|e| format!("failed to ensure root {}: {}", db.root().display(), e))?;

    // Extract directly into <root>, preserving merged-/usr directory symlinks on LFS.
    let status = Command::new("tar")
        .arg("--exclude=.SEALINFO")
        .arg("--exclude=./.SEALINFO")
        .arg("--exclude=.SEALFILES")
        .arg("--exclude=./.SEALFILES")
        .arg("--keep-directory-symlink")
        .arg("-C")
        .arg(db.root())
        .arg("-xf")
        .arg(pkg_path)
        .status()
        .map_err(|e| format!("failed to execute tar: {}", e))?;

    if !status.success() {
        return Err(format!(
            "tar failed while installing {} into {}",
            pkg_path.display(),
            db.root().display()
        ));
    }

    // If upgrading, prune obsolete files that no longer belong to the new version.
    if let Some((old_meta, old_files)) = previous {
        let new_set: HashSet<&str> = new_files.iter().map(|e| e.path.as_str()).collect();
        let mut obsolete_dirs: Vec<&str> = Vec::new();
        for old in &old_files {
            if new_set.contains(old.path.as_str()) {
                continue;
            }
            let target = db.root().join(&old.path);
            match old.kind {
                FileKind::File | FileKind::Symlink => {
                    let _ = fs::remove_file(&target);
                }
                FileKind::Dir => {
                    obsolete_dirs.push(old.path.as_str());
                }
            }
        }
        obsolete_dirs.sort_by(|a, b| b.len().cmp(&a.len()));
        for d in obsolete_dirs {
            let _ = fs::remove_dir(db.root().join(d));
        }
        println!(
            "Upgraded {} ({}-{} -> {}-{}, {} entries)",
            meta.name,
            old_meta.version,
            old_meta.release,
            meta.version,
            meta.release,
            new_files.len()
        );
    } else {
        println!(
            "Installed {} {}-{} ({} entries, {} bytes)",
            meta.name,
            meta.version,
            meta.release,
            new_files.len(),
            meta.installed_size
        );
    }

    db.write_pkg(&meta, &new_files)?;
    run_post_hooks(db.root(), &new_files);
    Ok(())
}

pub fn remove_package(db: &SealDb, pkg_name: &str, force: bool) -> Result<(), String> {
    let _lock = db.lock()?;
    let (meta, files) = db.read_pkg(pkg_name)?;

    if !force {
        let rdeps = db.reverse_depends(pkg_name)?;
        if !rdeps.is_empty() {
            return Err(format!(
                "cannot remove '{}': required by installed package(s): {} (use --force to override)",
                pkg_name,
                rdeps.join(", ")
            ));
        }
    }

    // Build set of non-directory paths still owned by other packages (zero redundant meta reads).
    let mut other_owned: HashSet<String> = HashSet::new();
    for other_name in db.list_installed_names()? {
        if other_name == pkg_name {
            continue;
        }
        if let Ok(ofiles) = db.read_files_only(&other_name) {
            for f in ofiles {
                if f.kind != FileKind::Dir {
                    other_owned.insert(f.path);
                }
            }
        }
    }

    let mut dirs: Vec<&str> = Vec::new();
    for entry in &files {
        match entry.kind {
            FileKind::File | FileKind::Symlink => {
                if !other_owned.contains(&entry.path) {
                    let target = db.root().join(&entry.path);
                    let _ = fs::remove_file(&target);
                }
            }
            FileKind::Dir => dirs.push(entry.path.as_str()),
        }
    }

    // Prune directories deepest-first; fs::remove_dir safely skips non-empty dirs.
    dirs.sort_by(|a, b| b.len().cmp(&a.len()));
    for d in dirs {
        let _ = fs::remove_dir(db.root().join(d));
    }

    db.delete_pkg(pkg_name)?;
    run_post_hooks(db.root(), &files);
    println!("Removed {} {}-{}", meta.name, meta.version, meta.release);
    Ok(())
}
__LFS_AIO_EOF__
    mkdir -p "${_ees_dst}/seal/src"
    cat > "${_ees_dst}/seal/src/recipe.rs" << '__LFS_AIO_EOF__'
//! Sealfile recipe parser, isolated DESTDIR builder, and topological dependency resolver.

use std::collections::BTreeMap;
use std::env;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

use crate::archive::{pack_directory, TempDir};
use crate::meta::{split_list, PackageMeta};

#[derive(Debug, Clone)]
pub struct Recipe {
    pub name: String,
    pub version: String,
    pub release: u32,
    pub arch: String,
    pub description: String,
    pub depends: Vec<String>,
    pub conflicts: Vec<String>,
    pub path: PathBuf,
}

fn unquote(raw: &str) -> String {
    let s = raw.trim();
    if (s.starts_with('"') && s.ends_with('"') && s.len() >= 2)
        || (s.starts_with('\'') && s.ends_with('\'') && s.len() >= 2)
    {
        s[1..s.len() - 1].to_string()
    } else {
        s.to_string()
    }
}

pub fn parse_recipe(path: &Path) -> Result<Recipe, String> {
    let text = fs::read_to_string(path)
        .map_err(|e| format!("failed to read recipe {}: {}", path.display(), e))?;

    let mut name = String::new();
    let mut version = String::new();
    let mut release: u32 = 1;
    let mut arch = "x86_64".to_string();
    let mut description = String::new();
    let mut depends = Vec::new();
    let mut conflicts = Vec::new();

    for line in text.lines() {
        let trimmed = line.trim();
        if trimmed.is_empty() || trimmed.starts_with('#') {
            continue;
        }
        // Stop parsing header fields once build() starts
        if trimmed.starts_with("build()") || trimmed.starts_with("build ()") {
            break;
        }
        if let Some((k, v)) = trimmed.split_once('=') {
            let key = k.trim();
            let val = unquote(v);
            match key {
                "name" => name = val,
                "version" => version = val,
                "release" => {
                    release = val
                        .parse::<u32>()
                        .map_err(|_| format!("invalid release '{}' in {}", val, path.display()))?;
                }
                "arch" => arch = val,
                "description" => description = val,
                "depends" => depends = split_list(&val),
                "conflicts" => conflicts = split_list(&val),
                _ => {}
            }
        }
    }

    if name.is_empty() {
        return Err(format!("recipe {} is missing 'name='", path.display()));
    }
    if version.is_empty() {
        return Err(format!("recipe {} is missing 'version='", path.display()));
    }

    Ok(Recipe {
        name,
        version,
        release,
        arch,
        description,
        depends,
        conflicts,
        path: path.to_path_buf(),
    })
}

pub fn build_recipe(recipe_path: &Path, out_dir: &Path) -> Result<(PackageMeta, PathBuf), String> {
    let abs_recipe = if recipe_path.is_absolute() {
        recipe_path.to_path_buf()
    } else {
        env::current_dir()
            .map_err(|e| format!("cwd error: {}", e))?
            .join(recipe_path)
    };
    let recipe = parse_recipe(&abs_recipe)?;
    let src_dir = abs_recipe
        .parent()
        .map(|p| p.to_path_buf())
        .unwrap_or_else(|| PathBuf::from("."));

    let work = TempDir::new(&format!("seal-build-{}", recipe.name))?;
    let build_dir = work.path().join("build");
    let dest_dir = work.path().join("dest");
    fs::create_dir_all(&build_dir)
        .map_err(|e| format!("failed creating build dir: {}", e))?;
    fs::create_dir_all(&dest_dir)
        .map_err(|e| format!("failed creating dest dir: {}", e))?;

    let jobs = env::var("JOBS").unwrap_or_else(|_| "1".to_string());
    let prefix = env::var("PREFIX").unwrap_or_else(|_| "/usr".to_string());

    println!(
        "==> [seal] Building {} {}-{} from {}",
        recipe.name,
        recipe.version,
        recipe.release,
        abs_recipe.display()
    );

    let status = Command::new("sh")
        .arg("-eu")
        .arg("-c")
        .arg(". \"$1\" && build")
        .arg("seal-build")
        .arg(&abs_recipe)
        .current_dir(&build_dir)
        .env("SRCDIR", &src_dir)
        .env("BUILDDIR", &build_dir)
        .env("DESTDIR", &dest_dir)
        .env("PREFIX", &prefix)
        .env("JOBS", &jobs)
        .status()
        .map_err(|e| format!("failed launching sh for recipe: {}", e))?;

    if !status.success() {
        return Err(format!(
            "recipe build() failed for {} (exit code {:?})",
            recipe.name,
            status.code()
        ));
    }

    let meta = PackageMeta {
        name: recipe.name,
        version: recipe.version,
        release: recipe.release,
        arch: recipe.arch,
        description: recipe.description,
        depends: recipe.depends,
        conflicts: recipe.conflicts,
        build_time: 0,
        installed_size: 0,
    };

    let out_file = out_dir.join(meta.archive_filename());
    let (final_meta, count) = pack_directory(&dest_dir, meta, &out_file)?;
    println!(
        "==> [seal] Packed {} ({} entries, {} bytes)",
        out_file.display(),
        count,
        final_meta.installed_size
    );
    Ok((final_meta, out_file))
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Mark {
    Visiting,
    Done,
}

fn load_recipe_repo(dir: &Path) -> Result<BTreeMap<String, Recipe>, String> {
    if !dir.is_dir() {
        return Err(format!("recipes directory not found: {}", dir.display()));
    }
    let mut map = BTreeMap::new();
    let entries = fs::read_dir(dir)
        .map_err(|e| format!("failed reading recipes dir {}: {}", dir.display(), e))?;
    for entry in entries {
        let entry = entry.map_err(|e| format!("dir entry error: {}", e))?;
        let p = entry.path();
        let candidate = if p.is_dir() {
            let sf = p.join("Sealfile");
            if sf.is_file() {
                Some(sf)
            } else {
                None
            }
        } else if p.extension().and_then(|s| s.to_str()) == Some("sealfile") {
            Some(p)
        } else {
            None
        };

        if let Some(rf) = candidate {
            let r = parse_recipe(&rf)?;
            map.insert(r.name.clone(), r);
        }
    }
    Ok(map)
}

fn visit(
    name: &str,
    repo: &BTreeMap<String, Recipe>,
    marks: &mut BTreeMap<String, Mark>,
    stack: &mut Vec<String>,
    order: &mut Vec<Recipe>,
) -> Result<(), String> {
    if let Some(&m) = marks.get(name) {
        if m == Mark::Done {
            return Ok(());
        }
        let mut cycle = stack.clone();
        cycle.push(name.to_string());
        return Err(format!("dependency cycle detected: {}", cycle.join(" -> ")));
    }

    let recipe = match repo.get(name) {
        Some(r) => r,
        None => return Ok(()), // External/base system dependency (e.g., glibc, libX11)
    };

    marks.insert(name.to_string(), Mark::Visiting);
    stack.push(name.to_string());

    for dep in &recipe.depends {
        visit(dep, repo, marks, stack, order)?;
    }

    stack.pop();
    marks.insert(name.to_string(), Mark::Done);
    order.push(recipe.clone());
    Ok(())
}

pub fn resolve_order(recipes_dir: &Path, targets: &[String]) -> Result<Vec<Recipe>, String> {
    let repo = load_recipe_repo(recipes_dir)?;
    let mut marks = BTreeMap::new();
    let mut stack = Vec::new();
    let mut order = Vec::new();

    for t in targets {
        if !repo.contains_key(t) {
            return Err(format!(
                "recipe '{}' not found in {}",
                t,
                recipes_dir.display()
            ));
        }
        visit(t, &repo, &mut marks, &mut stack, &mut order)?;
    }

    Ok(order)
}
__LFS_AIO_EOF__
    mkdir -p "${_ees_dst}/seal/src"
    cat > "${_ees_dst}/seal/src/sha256.rs" << '__LFS_AIO_EOF__'
//! Pure-Rust FIPS 180-4 SHA-256 implementation (zero external crates).

use std::fs::File;
use std::io::{self, Read};
use std::path::Path;

const H0: [u32; 8] = [
    0x6a09_e667, 0xbb67_ae85, 0x3c6e_f372, 0xa54f_f53a,
    0x510e_527f, 0x9b05_688c, 0x1f83_d9ab, 0x5be0_cd19,
];

const K: [u32; 64] = [
    0x428a_2f98, 0x7137_4491, 0xb5c0_fbcf, 0xe9b5_dba5,
    0x3956_c25b, 0x59f1_11f1, 0x923f_82a4, 0xab1c_5ed5,
    0xd807_aa98, 0x1283_5b01, 0x2431_85be, 0x550c_7dc3,
    0x72be_5d74, 0x80de_b1fe, 0x9bdc_06a7, 0xc19b_f174,
    0xe49b_69c1, 0xefbe_4786, 0x0fc1_9dc6, 0x240c_a1cc,
    0x2de9_2c6f, 0x4a74_84aa, 0x5cb0_a9dc, 0x76f9_88da,
    0x983e_5152, 0xa831_c66d, 0xb003_27c8, 0xbf59_7fc7,
    0xc6e0_0bf3, 0xd5a7_9147, 0x06ca_6351, 0x1429_2967,
    0x27b7_0a85, 0x2e1b_2138, 0x4d2c_6dfc, 0x5338_0d13,
    0x650a_7354, 0x766a_0abb, 0x81c2_c92e, 0x9272_2c85,
    0xa2bf_e8a1, 0xa81a_664b, 0xc24b_8b70, 0xc76c_51a3,
    0xd192_e819, 0xd699_0624, 0xf40e_3585, 0x106a_a070,
    0x19a4_c116, 0x1e37_6c08, 0x2748_774c, 0x34b0_bcb5,
    0x391c_0cb3, 0x4ed8_aa4a, 0x5b9c_ca4f, 0x682e_6ff3,
    0x748f_82ee, 0x78a5_636f, 0x84c8_7814, 0x8cc7_0208,
    0x90be_fffa, 0xa450_6ceb, 0xbef9_a3f7, 0xc671_78f2,
];

pub struct Sha256 {
    state: [u32; 8],
    buf: [u8; 64],
    buf_len: usize,
    total_len: u64,
}

impl Sha256 {
    pub fn new() -> Self {
        Self {
            state: H0,
            buf: [0u8; 64],
            buf_len: 0,
            total_len: 0,
        }
    }

    pub fn update(&mut self, mut data: &[u8]) {
        self.total_len = self.total_len.wrapping_add(data.len() as u64);

        if self.buf_len > 0 {
            let need = 64 - self.buf_len;
            let take = data.len().min(need);
            self.buf[self.buf_len..self.buf_len + take].copy_from_slice(&data[..take]);
            self.buf_len += take;
            data = &data[take..];
            if self.buf_len == 64 {
                let block = self.buf;
                self.compress(&block);
                self.buf_len = 0;
            }
        }

        while data.len() >= 64 {
            let mut block = [0u8; 64];
            block.copy_from_slice(&data[..64]);
            self.compress(&block);
            data = &data[64..];
        }

        if !data.is_empty() {
            self.buf[..data.len()].copy_from_slice(data);
            self.buf_len = data.len();
        }
    }

    #[inline(always)]
    fn compress(&mut self, block: &[u8; 64]) {
        let mut w = [0u32; 64];
        for i in 0..16 {
            w[i] = u32::from_be_bytes([
                block[i * 4],
                block[i * 4 + 1],
                block[i * 4 + 2],
                block[i * 4 + 3],
            ]);
        }
        for i in 16..64 {
            let s0 = w[i - 15].rotate_right(7) ^ w[i - 15].rotate_right(18) ^ (w[i - 15] >> 3);
            let s1 = w[i - 2].rotate_right(17) ^ w[i - 2].rotate_right(19) ^ (w[i - 2] >> 10);
            w[i] = w[i - 16]
                .wrapping_add(s0)
                .wrapping_add(w[i - 7])
                .wrapping_add(s1);
        }

        let [mut a, mut b, mut c, mut d, mut e, mut f, mut g, mut h] = self.state;

        for i in 0..64 {
            let s1 = e.rotate_right(6) ^ e.rotate_right(11) ^ e.rotate_right(25);
            let ch = (e & f) ^ ((!e) & g);
            let temp1 = h
                .wrapping_add(s1)
                .wrapping_add(ch)
                .wrapping_add(K[i])
                .wrapping_add(w[i]);
            let s0 = a.rotate_right(2) ^ a.rotate_right(13) ^ a.rotate_right(22);
            let maj = (a & b) ^ (a & c) ^ (b & c);
            let temp2 = s0.wrapping_add(maj);

            h = g;
            g = f;
            f = e;
            e = d.wrapping_add(temp1);
            d = c;
            c = b;
            b = a;
            a = temp1.wrapping_add(temp2);
        }

        self.state[0] = self.state[0].wrapping_add(a);
        self.state[1] = self.state[1].wrapping_add(b);
        self.state[2] = self.state[2].wrapping_add(c);
        self.state[3] = self.state[3].wrapping_add(d);
        self.state[4] = self.state[4].wrapping_add(e);
        self.state[5] = self.state[5].wrapping_add(f);
        self.state[6] = self.state[6].wrapping_add(g);
        self.state[7] = self.state[7].wrapping_add(h);
    }

    pub fn finalize_hex(mut self) -> String {
        let bit_len = self.total_len.wrapping_mul(8);
        self.update(&[0x80]);
        if self.buf_len > 56 {
            let pad = [0u8; 64];
            let rem = 64 - self.buf_len;
            self.update(&pad[..rem]);
        }
        let pad = [0u8; 56];
        let rem = 56 - self.buf_len;
        if rem > 0 {
            self.update(&pad[..rem]);
        }
        self.update(&bit_len.to_be_bytes());

        let mut out = String::with_capacity(64);
        for word in &self.state {
            out.push_str(&format!("{:08x}", word));
        }
        out
    }
}

pub fn hash_file(path: &Path) -> io::Result<String> {
    let mut file = File::open(path)?;
    let mut hasher = Sha256::new();
    let mut buf = [0u8; 65536];
    loop {
        let n = file.read(&mut buf)?;
        if n == 0 {
            break;
        }
        hasher.update(&buf[..n]);
    }
    Ok(hasher.finalize_hex())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_sha256_vectors() {
        let h = Sha256::new();
        assert_eq!(
            h.finalize_hex(),
            "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855"
        );
        let mut h2 = Sha256::new();
        h2.update(b"abc");
        assert_eq!(
            h2.finalize_hex(),
            "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
        );
    }
}
__LFS_AIO_EOF__
    mkdir -p "${_ees_dst}/seal/recipes/seal"
    cat > "${_ees_dst}/seal/recipes/seal/Sealfile" << '__LFS_AIO_EOF__'
name=seal
version=0.1.0
release=1
arch=x86_64
description="seal — Zero-dependency Rust package manager for LFS/BLFS"
depends=""

build() {
    SRC_ROOT="${SEAL_REPO_ROOT:-/opt/src/lfs-peloader}/seal"
    mkdir -p "${BUILDDIR}/out"
    if command -v cargo >/dev/null 2>&1; then
        (cd "${SRC_ROOT}" && cargo build --release --offline --target-dir "${BUILDDIR}/target")
        BIN="${BUILDDIR}/target/release/seal"
    else
        rustc --edition 2021 -O "${SRC_ROOT}/src/main.rs" -o "${BUILDDIR}/out/seal"
        BIN="${BUILDDIR}/out/seal"
    fi
    install -vdm755 "${DESTDIR}${PREFIX}/bin" "${DESTDIR}/var/lib/seal/db"
    install -vm755 "${BIN}" "${DESTDIR}${PREFIX}/bin/seal"
}
__LFS_AIO_EOF__
    mkdir -p "${_ees_dst}/seal/recipes/sealinstall"
    cat > "${_ees_dst}/seal/recipes/sealinstall/Sealfile" << '__LFS_AIO_EOF__'
name=sealinstall
version=0.1.0
release=1
arch=x86_64
description="Archinstall-style guided installer and config manager for Seal Linux"
depends="seal"

build() {
    SRC_ROOT="${SEAL_REPO_ROOT:-/opt/src/lfs-peloader}/sealinstall"
    mkdir -p "${BUILDDIR}/out"
    if command -v cargo >/dev/null 2>&1; then
        (cd "${SRC_ROOT}" && cargo build --release --offline --target-dir "${BUILDDIR}/target")
        BIN="${BUILDDIR}/target/release/sealinstall"
    else
        rustc --edition 2021 -O "${SRC_ROOT}/src/main.rs" -o "${BUILDDIR}/out/sealinstall"
        BIN="${BUILDDIR}/out/sealinstall"
    fi
    install -vdm755 "${DESTDIR}${PREFIX}/bin" "${DESTDIR}/etc/sealinstall"
    install -vm755 "${BIN}" "${DESTDIR}${PREFIX}/bin/sealinstall"
}
__LFS_AIO_EOF__
    mkdir -p "${_ees_dst}/seal/recipes/sealflash"
    cat > "${_ees_dst}/seal/recipes/sealflash/Sealfile" << '__LFS_AIO_EOF__'
name=sealflash
version=0.1.0
release=1
arch=x86_64
description="Cross-platform Rust bootable USB flasher with SHA-256 verification"
depends=""

build() {
    SRC_ROOT="${SEAL_REPO_ROOT:-/opt/src/lfs-peloader}/sealflash"
    if command -v cargo >/dev/null 2>&1; then
        (cd "${SRC_ROOT}" && cargo build --release --offline --target-dir "${BUILDDIR}/target")
        BIN="${BUILDDIR}/target/release/sealflash"
    else
        rustc --edition 2021 -O "${SRC_ROOT}/src/main.rs" -o "${BUILDDIR}/sealflash"
        BIN="${BUILDDIR}/sealflash"
    fi
    install -vdm755 "${DESTDIR}${PREFIX}/bin"
    install -vm755 "${BIN}" "${DESTDIR}${PREFIX}/bin/sealflash"
}
__LFS_AIO_EOF__
    mkdir -p "${_ees_dst}/seal/recipes/sealboot"
    cat > "${_ees_dst}/seal/recipes/sealboot/Sealfile" << '__LFS_AIO_EOF__'
name=sealboot
version=0.1.0
release=1
arch=x86_64
description="Custom #![no_std] Rust x86-64 UEFI bootloader (BOOTX64.EFI) for Seal Linux"
depends=""

build() {
    SRC_ROOT="${SEAL_REPO_ROOT:-/opt/src/lfs-peloader}/sealboot"
    (cd "${SRC_ROOT}" && cargo build --release --target x86_64-unknown-uefi --offline --target-dir "${BUILDDIR}/target")
    install -vdm755 "${DESTDIR}${PREFIX}/share/seal"
    install -vm644 "${BUILDDIR}/target/x86_64-unknown-uefi/release/sealboot.efi" \
        "${DESTDIR}${PREFIX}/share/seal/sealboot.efi"
    install -vm644 "${SRC_ROOT}/sealboot.conf.example" \
        "${DESTDIR}${PREFIX}/share/seal/sealboot.conf.example"
}
__LFS_AIO_EOF__
    mkdir -p "${_ees_dst}/seal/recipes/sealstore"
    cat > "${_ees_dst}/seal/recipes/sealstore/Sealfile" << '__LFS_AIO_EOF__'
name=sealstore
version=0.1.0
release=1
arch=x86_64
description="Unified Software Center for Seal Linux (Discover/Flathub + seal + winget-pkgs + LiberNT)"
depends="seal"

build() {
    SRC_ROOT="${SEAL_REPO_ROOT:-/opt/src/lfs-peloader}/sealstore"
    if command -v cargo >/dev/null 2>&1; then
        (cd "${SRC_ROOT}" && cargo build --release --offline --target-dir "${BUILDDIR}/target")
        BIN="${BUILDDIR}/target/release/seal-store"
    else
        rustc --edition 2021 -O "${SRC_ROOT}/src/main.rs" -o "${BUILDDIR}/seal-store"
        BIN="${BUILDDIR}/seal-store"
    fi
    install -vdm755 "${DESTDIR}${PREFIX}/bin"
    install -vm755 "${BIN}" "${DESTDIR}${PREFIX}/bin/seal-store"
}
__LFS_AIO_EOF__
    mkdir -p "${_ees_dst}/seal/recipes/sealsettings"
    cat > "${_ees_dst}/seal/recipes/sealsettings/Sealfile" << '__LFS_AIO_EOF__'
# Sealfile recipe: seal-settings (Display, Audio, Network, Bluetooth, Power, Appearance, Bootloader, Win32)
# Zero-dependency Rust crate -> builds 100% offline.

PKGNAME="sealsettings"
PKGVER="0.1.0"
PKGDESC="Seal Linux System Settings Center CLI/TUI and KDE System Settings bridge"
DEPENDS=""

build() {
    SRC_ROOT="${SEAL_REPO_ROOT:-/opt/src/lfs-peloader}/sealsettings"
    if command -v cargo >/dev/null 2>&1; then
        (cd "${SRC_ROOT}" && cargo build --release --offline --target-dir "${BUILDDIR}/target")
        cp "${BUILDDIR}/target/release/seal-settings" "${BUILDDIR}/seal-settings"
    else
        rustc --edition 2021 -O "${SRC_ROOT}/src/main.rs" -o "${BUILDDIR}/seal-settings"
    fi
}

package() {
    REPO_ROOT="${SEAL_REPO_ROOT:-/opt/src/lfs-peloader}"
    install -vdm755 "${PKGDIR}/usr/bin" "${PKGDIR}/usr/share/applications"
    install -vm755 "${BUILDDIR}/seal-settings" "${PKGDIR}/usr/bin/seal-settings"
    if [ -f "${REPO_ROOT}/lfs-pkg/seal-settings.desktop" ]; then
        install -vm644 "${REPO_ROOT}/lfs-pkg/seal-settings.desktop" "${PKGDIR}/usr/share/applications/seal-settings.desktop"
    fi
}
__LFS_AIO_EOF__
    mkdir -p "${_ees_dst}/seal/recipes/libernt-dlls"
    cat > "${_ees_dst}/seal/recipes/libernt-dlls/Sealfile" << '__LFS_AIO_EOF__'
name=libernt-dlls
version=0.1.0
release=1
arch=x86_64
description="LiberNT x86-64 Windows-compatible userspace DLLs (GPL-3.0) installed to /usr/lib/peloader/sys32"
depends="peloader"

build() {
    REPO_ROOT="${SEAL_REPO_ROOT:-/opt/src/lfs-peloader}"
    sh "${REPO_ROOT}/lfs-pkg/libernt-dlls.sh" --prefix "${PREFIX}" --destdir "${DESTDIR}"
}
__LFS_AIO_EOF__
    mkdir -p "${_ees_dst}/seal/recipes/papirus-icon-theme"
    cat > "${_ees_dst}/seal/recipes/papirus-icon-theme/Sealfile" << '__LFS_AIO_EOF__'
# Sealfile recipe: Official Papirus Icon Theme (Papirus + Papirus-Dark)
# Upstream: https://github.com/PapirusDevelopmentTeam/papirus-icon-theme (GPL-3.0)

PKGNAME="papirus-icon-theme"
PKGVER="latest"
PKGDESC="Papirus and Papirus-Dark icon themes for Seal Linux KDE Plasma"
DEPENDS=""

build() {
    REPO_ROOT="${SEAL_REPO_ROOT:-/opt/src/lfs-peloader}"
    sh "${REPO_ROOT}/lfs-pkg/papirus-icons.sh" --dry-run
}

package() {
    REPO_ROOT="${SEAL_REPO_ROOT:-/opt/src/lfs-peloader}"
    DESTDIR="${PKGDIR}" PREFIX="/usr" sh "${REPO_ROOT}/lfs-pkg/papirus-icons.sh"
}
__LFS_AIO_EOF__
    mkdir -p "${_ees_dst}/seal/recipes/modern-desktop"
    cat > "${_ees_dst}/seal/recipes/modern-desktop/Sealfile" << '__LFS_AIO_EOF__'
name = "modern-desktop"
version = "1.0.0"
release = "1"
arch = "x86_64"
summary = "Inter + JetBrains Mono + Noto Emoji fonts, Bibata-Modern-Ice cursors, and modern GTK/Konsole/Dolphin configs"
license = "OFL-1.1 AND GPL-3.0-only AND MIT"
depends = ["papirus-icon-theme"]

build() {
    :
}

package() {
    DESTDIR="${PKGDIR}" PREFIX="/usr" sh "${SEAL_REPO_ROOT}/lfs-pkg/modern-desktop.sh"
}
__LFS_AIO_EOF__
    mkdir -p "${_ees_dst}/seal/recipes/wifi-firmware"
    cat > "${_ees_dst}/seal/recipes/wifi-firmware/Sealfile" << '__LFS_AIO_EOF__'
# Sealfile recipe: wifi-firmware (wireless-regdb + Linux Wi-Fi & Bluetooth firmware blobs)

PKGNAME="wifi-firmware"
PKGVER="20261019"
PKGDESC="Official Linux wireless-regdb and Wi-Fi/Bluetooth hardware firmware (Intel, Realtek, Qualcomm, MediaTek, Broadcom)"
DEPENDS=""

build() {
    : # Firmware blobs are architecture-independent binary data installed in package()
}

package() {
    REPO_ROOT="${SEAL_REPO_ROOT:-/opt/src/lfs-peloader}"
    DESTDIR="${PKGDIR}" sh "${REPO_ROOT}/lfs-pkg/wifi-firmware.sh"
}
__LFS_AIO_EOF__
    mkdir -p "${_ees_dst}/seal/recipes/google-chrome"
    cat > "${_ees_dst}/seal/recipes/google-chrome/Sealfile" << '__LFS_AIO_EOF__'
# Sealfile recipe: google-chrome (Official Google Chrome Stable x86_64 + Default Browser config)

PKGNAME="google-chrome"
PKGVER="stable"
PKGDESC="Google Chrome Stable web browser configured as Seal Linux default browser"
DEPENDS=""

build() {
    :
}

package() {
    REPO_ROOT="${SEAL_REPO_ROOT:-/opt/src/lfs-peloader}"
    DESTDIR="${PKGDIR}" sh "${REPO_ROOT}/lfs-pkg/google-chrome.sh"
}
__LFS_AIO_EOF__
    mkdir -p "${_ees_dst}/sealstore"
    cat > "${_ees_dst}/sealstore/Cargo.toml" << '__LFS_AIO_EOF__'
[package]
name = "sealstore"
version = "0.1.0"
edition = "2021"
description = "seal-store — Unified Software Manager for Seal Linux (KDE Discover/Flathub + seal recipes + Microsoft winget-pkgs + LiberNT DLLs)"
license = "MIT"

[[bin]]
name = "seal-store"
path = "src/main.rs"

[profile.release]
opt-level = "z"
lto = true
codegen-units = 1
strip = true
panic = "abort"
__LFS_AIO_EOF__
    mkdir -p "${_ees_dst}/sealstore/src"
    cat > "${_ees_dst}/sealstore/src/main.rs" << '__LFS_AIO_EOF__'
//! `seal-store` — Unified Linux & Windows Software Center for Seal Linux.
//!
//! Bridges:
//!   - Linux GUI Software Manager (KDE Discover + Flatpak / Flathub)
//!   - Native `seal` LFS/BLFS package recipes (/usr/share/seal/recipes)
//!   - Windows Win32 app catalog via Microsoft's public `microsoft/winget-pkgs` repository
//!   - LiberNT x86-64 DLLs (/usr/lib/peloader/sys32) for `peloader`

use std::env;
use std::io::{self, Write};
use std::path::Path;
use std::process::{self, Command};

const VERSION: &str = "0.1.0";
const CYAN: &str = "\x1b[38;2;56;189;248m";
const ORANGE: &str = "\x1b[38;2;249;115;22m";
const DIM: &str = "\x1b[2m";
const BOLD: &str = "\x1b[1m";
const RESET: &str = "\x1b[0m";

fn print_usage() {
    println!(
        "seal-store {} — Unified Software Center (Linux Discover/Flathub + seal + Windows winget-pkgs)",
        VERSION
    );
    println!();
    println!("USAGE:");
    println!("    seal-store                        Launch interactive Software Center menu");
    println!("    seal-store gui                    Launch Linux Software Manager (KDE Discover)");
    println!("    seal-store search <query>         Search Flathub + seal recipes + winget-pkgs");
    println!("    seal-store install-linux <id>     Install a Linux app from Flathub (Flatpak)");
    println!("    seal-store install-seal <pkg>     Build & install a native Seal recipe");
    println!("    seal-store search-win <query>     Search Microsoft's public winget-pkgs catalog");
    println!("    seal-store install-libernt        Fetch & install LiberNT x86-64 DLLs for peloader");
    println!("    seal-store list                   List installed seal & Flatpak apps");
    println!("    seal-store -V | --version         Show version");
}

fn prompt(msg: &str) -> String {
    print!("{}", msg);
    let _ = io::stdout().flush();
    let mut s = String::new();
    let _ = io::stdin().read_line(&mut s);
    s.trim().to_string()
}

fn cmd_exists(name: &str) -> bool {
    if name.contains('/') {
        return Path::new(name).is_file();
    }
    if let Some(paths) = env::var_os("PATH") {
        for dir in env::split_paths(&paths) {
            if dir.join(name).is_file() {
                return true;
            }
        }
    }
    false
}

fn ensure_flathub() {
    if cmd_exists("flatpak") {
        let _ = Command::new("flatpak")
            .args([
                "remote-add",
                "--if-not-exists",
                "flathub",
                "https://dl.flathub.org/repo/flathub.flatpakrepo",
            ])
            .status();
    }
}

fn launch_gui_store() -> Result<(), String> {
    if cmd_exists("plasma-discover") {
        println!("==> Launching KDE Discover (Linux Software Manager)...");
        Command::new("plasma-discover")
            .spawn()
            .map_err(|e| format!("failed launching plasma-discover: {}", e))?;
        Ok(())
    } else if cmd_exists("gnome-software") {
        Command::new("gnome-software")
            .spawn()
            .map_err(|e| format!("failed launching gnome-software: {}", e))?;
        Ok(())
    } else {
        Err("KDE Discover (plasma-discover) is not installed on this system.".into())
    }
}

fn search_linux(query: &str) {
    println!("\n{}{}=== Linux Apps (Flathub / Flatpak) ==={}", BOLD, CYAN, RESET);
    if cmd_exists("flatpak") {
        ensure_flathub();
        let _ = Command::new("flatpak").args(["search", query]).status();
    } else {
        println!("  (flatpak not installed — install flatpak + plasma-discover for Flathub)");
    }

    println!("\n{}{}=== Native Seal Recipes (/usr/share/seal/recipes) ==={}", BOLD, CYAN, RESET);
    let mut found = 0;
    for dir in ["/usr/share/seal/recipes", "seal/recipes"] {
        if let Ok(rd) = std::fs::read_dir(dir) {
            for e in rd.flatten() {
                let name = e.file_name().to_string_lossy().into_owned();
                if query.is_empty()
                    || name.to_ascii_lowercase().contains(&query.to_ascii_lowercase())
                {
                    println!("  seal recipe: {}", name);
                    found += 1;
                }
            }
            if found > 0 {
                break;
            }
        }
    }
    if found == 0 {
        println!("  (no matching local seal recipes)");
    }
}

fn search_windows_winget(query: &str) {
    println!(
        "\n{}{}=== Windows Win32 Catalog (microsoft/winget-pkgs) ==={}",
        BOLD, ORANGE, RESET
    );
    println!(
        "{}Note: Official Microsoft Store UWP/MSIX DRM apps require Windows; searching open Win32 winget-pkgs manifests.{}",
        DIM, RESET
    );
    if !cmd_exists("python3") {
        println!("  (python3 required to query winget-pkgs GitHub catalog)");
        return;
    }

    let py = r#"
import json, sys, urllib.parse, urllib.request
q = urllib.parse.quote(sys.argv[1])
url = f"https://api.github.com/search/code?q={q}+repo:microsoft/winget-pkgs+path:manifests+extension:yaml&per_page=10"
req = urllib.request.Request(url, headers={"User-Agent": "seal-store/0.1"})
try:
    with urllib.request.urlopen(req, timeout=12) as r:
        data = json.loads(r.read())
    seen = set()
    for item in data.get("items", []):
        parts = item.get("path", "").split("/")
        if len(parts) >= 4:
            pkg_id = f"{parts[2]}.{parts[3]}"
            if pkg_id not in seen:
                seen.add(pkg_id)
                print(f"  {pkg_id:38s}  https://github.com/microsoft/winget-pkgs/tree/master/{'/'.join(parts[:4])}")
    if not seen:
        print("  (no winget-pkgs matches — GitHub search API may require auth or try a broader term)")
except Exception as e:
    print(f"  Browse Windows catalog online: https://winget.run/search?query={q}")
    print(f"  (GitHub API note: {e})")
"#;
    let _ = Command::new("python3").args(["-c", py, query]).status();
}

fn install_linux_flatpak(app_id: &str) -> Result<(), String> {
    if !cmd_exists("flatpak") {
        return Err("flatpak is not installed".into());
    }
    ensure_flathub();
    let status = Command::new("flatpak")
        .args(["install", "-y", "flathub", app_id])
        .status()
        .map_err(|e| format!("flatpak failed: {}", e))?;
    if !status.success() {
        return Err(format!("flatpak install failed for '{}'", app_id));
    }
    Ok(())
}

fn install_seal_pkg(pkg: &str) -> Result<(), String> {
    if !cmd_exists("seal") {
        return Err("seal package manager is not installed".into());
    }
    let recipes_dir = if Path::new("/usr/share/seal/recipes").is_dir() {
        "/usr/share/seal/recipes"
    } else {
        "seal/recipes"
    };
    let status = Command::new("seal")
        .args([
            "build-tree",
            recipes_dir,
            pkg,
            "--out-dir",
            "/var/cache/seal",
            "--install",
        ])
        .status()
        .map_err(|e| format!("seal failed: {}", e))?;
    if !status.success() {
        return Err(format!("seal build-tree failed for '{}'", pkg));
    }
    Ok(())
}

fn install_libernt_dlls() -> Result<(), String> {
    let script = if Path::new("/usr/share/seal/libernt-dlls.sh").is_file() {
        "/usr/share/seal/libernt-dlls.sh"
    } else if Path::new("lfs-pkg/libernt-dlls.sh").is_file() {
        "lfs-pkg/libernt-dlls.sh"
    } else {
        return Err("libernt-dlls.sh helper not found".into());
    };
    let status = Command::new("sh")
        .arg(script)
        .status()
        .map_err(|e| format!("failed launching libernt-dlls.sh: {}", e))?;
    if !status.success() {
        return Err("libernt-dlls.sh failed".into());
    }
    Ok(())
}

fn list_installed() {
    println!("{}{}=== Installed Seal Packages ==={}", BOLD, CYAN, RESET);
    if cmd_exists("seal") {
        let _ = Command::new("seal").arg("list").status();
    } else {
        println!("  (seal not in PATH)");
    }

    println!("\n{}{}=== Installed Flatpak / Flathub Apps ==={}", BOLD, CYAN, RESET);
    if cmd_exists("flatpak") {
        let _ = Command::new("flatpak").args(["list", "--app"]).status();
    } else {
        println!("  (flatpak not installed)");
    }

    let sys32 = Path::new("/usr/lib/peloader/sys32");
    let dll_count = std::fs::read_dir(sys32)
        .map(|rd| {
            rd.flatten()
                .filter(|e| {
                    e.file_name()
                        .to_string_lossy()
                        .to_ascii_lowercase()
                        .ends_with(".dll")
                })
                .count()
        })
        .unwrap_or(0);
    println!(
        "\n{}{}=== LiberNT / Windows DLLs (/usr/lib/peloader/sys32) ==={}\n  {} PE32+ DLL(s) installed",
        BOLD, ORANGE, RESET, dll_count
    );
}

fn run_interactive() {
    loop {
        println!();
        println!(
            "{}{}================================================================{}",
            BOLD, CYAN, RESET
        );
        println!(
            "{}{}  SEAL STORE {} — Linux Software Manager & Windows App Catalog{}",
            BOLD, CYAN, VERSION, RESET
        );
        println!(
            "{}{}================================================================{}",
            BOLD, CYAN, RESET
        );
        println!("  [1] Open Linux Software Manager GUI (KDE Discover + Flathub)");
        println!("  [2] Search Linux apps (Flathub + Seal recipes)");
        println!("  [3] Install a Linux app from Flathub (Flatpak ID)");
        println!("  [4] Install a native Seal package (seal recipes)");
        println!("  [5] Search Windows apps (Microsoft winget-pkgs catalog)");
        println!("  [6] Install / Update LiberNT x86-64 DLLs (/usr/lib/peloader/sys32)");
        println!("  [7] List installed apps & DLL count");
        println!("  [q] Quit");
        println!();

        match prompt("seal-store> ").as_str() {
            "1" => {
                if let Err(e) = launch_gui_store() {
                    eprintln!("Error: {}", e);
                }
            }
            "2" => {
                let q = prompt("Search Linux apps: ");
                if !q.is_empty() {
                    search_linux(&q);
                }
            }
            "3" => {
                let id = prompt("Flathub Application ID (e.g. org.mozilla.firefox): ");
                if !id.is_empty() {
                    if let Err(e) = install_linux_flatpak(&id) {
                        eprintln!("Error: {}", e);
                    }
                }
            }
            "4" => {
                let pkg = prompt("Seal recipe name (e.g. peloader-gui, libernt-dlls): ");
                if !pkg.is_empty() {
                    if let Err(e) = install_seal_pkg(&pkg) {
                        eprintln!("Error: {}", e);
                    }
                }
            }
            "5" => {
                let q = prompt("Search Windows winget-pkgs (e.g. 7zip, notepad++): ");
                if !q.is_empty() {
                    search_windows_winget(&q);
                }
            }
            "6" => {
                if let Err(e) = install_libernt_dlls() {
                    eprintln!("Error: {}", e);
                }
            }
            "7" => list_installed(),
            "q" | "Q" => break,
            _ => println!("Choose 1-7 or q."),
        }
    }
}

fn main() {
    let args: Vec<String> = env::args().collect();
    if args.len() == 1 {
        run_interactive();
        return;
    }

    let res = match args[1].as_str() {
        "-h" | "--help" | "help" => {
            print_usage();
            Ok(())
        }
        "-V" | "--version" | "version" => {
            println!("seal-store {}", VERSION);
            Ok(())
        }
        "gui" => launch_gui_store(),
        "list" | "ls" => {
            list_installed();
            Ok(())
        }
        "search" => {
            if args.len() < 3 {
                Err("usage: seal-store search <query>".into())
            } else {
                let q = args[2..].join(" ");
                search_linux(&q);
                search_windows_winget(&q);
                Ok(())
            }
        }
        "search-win" => {
            if args.len() < 3 {
                Err("usage: seal-store search-win <query>".into())
            } else {
                search_windows_winget(&args[2..].join(" "));
                Ok(())
            }
        }
        "install-linux" => {
            if args.len() != 3 {
                Err("usage: seal-store install-linux <flathub_app_id>".into())
            } else {
                install_linux_flatpak(&args[2])
            }
        }
        "install-seal" => {
            if args.len() != 3 {
                Err("usage: seal-store install-seal <recipe_name>".into())
            } else {
                install_seal_pkg(&args[2])
            }
        }
        "install-libernt" => install_libernt_dlls(),
        other => Err(format!("unknown command '{}' (try 'seal-store --help')", other)),
    };

    if let Err(e) = res {
        eprintln!("seal-store: {}", e);
        process::exit(1);
    }
}
__LFS_AIO_EOF__
    mkdir -p "${_ees_dst}/sealsettings"
    cat > "${_ees_dst}/sealsettings/Cargo.toml" << '__LFS_AIO_EOF__'
[package]
name = "sealsettings"
version = "0.1.0"
edition = "2021"
description = "Lightweight Seal Linux System Settings CLI/TUI & KDE System Settings launcher (Display, Audio, Network, Power, Appearance, Bootloader, Win32)"
license = "MIT"

[[bin]]
name = "seal-settings"
path = "src/main.rs"

[profile.release]
opt-level = "z"
lto = true
codegen-units = 1
strip = true
panic = "abort"
__LFS_AIO_EOF__
    mkdir -p "${_ees_dst}/sealsettings/src"
    cat > "${_ees_dst}/sealsettings/src/main.rs" << '__LFS_AIO_EOF__'
//! seal-settings — Lightweight zero-dependency System Settings CLI/TUI & KDE KCM bridge
//! for Seal Linux (Display, Audio, Network, Bluetooth, Power, Appearance, Bootloader, Win32).

use std::env;
use std::fs;
use std::io::{self, Write};
use std::path::Path;
use std::process::{self, Command};

const VERSION: &str = "0.1.0";

fn main() {
    let args: Vec<String> = env::args().collect();
    if args.len() == 1 {
        run_interactive_menu();
        return;
    }

    let code = match args[1].as_str() {
        "-h" | "--help" | "help" => {
            print_help();
            0
        }
        "-V" | "--version" | "version" => {
            println!("seal-settings {} (Seal Linux Settings Center)", VERSION);
            0
        }
        "gui" => cmd_gui(args.get(2).map(|s| s.as_str())),
        "display" | "monitor" | "screen" => cmd_display(&args[2..]),
        "audio" | "sound" | "volume" => cmd_audio(&args[2..]),
        "network" | "wifi" | "net" => cmd_network(&args[2..]),
        "bluetooth" | "bt" => cmd_bluetooth(&args[2..]),
        "power" | "battery" => cmd_power(&args[2..]),
        "customize" | "appearance" | "theme" | "icons" | "widgets" | "dock" | "browser" => {
            cmd_appearance(&args[2..])
        }
        "system" | "sys" | "time" | "keyboard" | "hostname" => cmd_system(&args[2..]),
        "bootloader" | "boot" => cmd_bootloader(&args[2..]),
        "win32" | "peloader" => cmd_win32(&args[2..]),
        "info" | "about" | "status" => {
            cmd_info();
            0
        }
        other => {
            eprintln!("seal-settings: unknown section '{}' (try --help)", other);
            2
        }
    };
    if code != 0 {
        process::exit(code);
    }
}

fn print_help() {
    println!("seal-settings {} — Seal Linux System Settings Center", VERSION);
    println!();
    println!("USAGE:");
    println!("    seal-settings                                 Interactive settings menu");
    println!("    seal-settings gui [panel]                     Open KDE System Settings GUI");
    println!("        panels: display | audio | network | bluetooth | power | appearance | keyboard | datetime | users | sddm | about");
    println!("    seal-settings display [list|set|scale|rotate|primary|enable|disable|brightness|nightlight|gui]");
    println!("    seal-settings audio [status|volume <0-150%>|mute|gui]");
    println!("    seal-settings network [status|wifi <on|off>|scan|connect <ssid> <pass>|saved|forget <name>|gui]");
    println!("    seal-settings bluetooth [status|on|off|scan|gui]");
    println!("    seal-settings power [status|profile <performance|balanced|power-saver>|gui]");
    println!("    seal-settings customize [status|widgets <on|off|edit>|dock <bottom|left|right>|browser [app]|icons <theme>|rice-reset|baloo <on|off>|gui]");
    println!("    seal-settings system [status|hostname [name]|timezone [tz]|keyboard [layout]|disk|services]");
    println!("    seal-settings bootloader [status|timeout <sec>|default <idx>]");
    println!("    seal-settings win32 [status|install-libernt]");
    println!("    seal-settings info                            Show hardware & Seal OS summary");
    println!("    seal-settings --version | --help");
}

fn has_cmd(name: &str) -> bool {
    if let Ok(path_var) = env::var("PATH") {
        for dir in env::split_paths(&path_var) {
            let full = dir.join(name);
            if full.is_file() {
                return true;
            }
        }
    }
    false
}

fn run_cmd(prog: &str, args: &[&str]) -> i32 {
    match Command::new(prog).args(args).status() {
        Ok(s) => s.code().unwrap_or(1),
        Err(e) => {
            eprintln!("seal-settings: failed running '{}': {}", prog, e);
            1
        }
    }
}

fn capture_cmd(prog: &str, args: &[&str]) -> Option<String> {
    let out = Command::new(prog).args(args).output().ok()?;
    if out.status.success() {
        Some(String::from_utf8_lossy(&out.stdout).into_owned())
    } else {
        None
    }
}

fn prompt(msg: &str) -> String {
    print!("{}", msg);
    let _ = io::stdout().flush();
    let mut line = String::new();
    let _ = io::stdin().read_line(&mut line);
    line.trim().to_string()
}

// ---------------------------------------------------------------------------
// KDE System Settings GUI launcher
// ---------------------------------------------------------------------------

fn cmd_gui(panel: Option<&str>) -> i32 {
    let bin = if has_cmd("systemsettings") {
        "systemsettings"
    } else if has_cmd("systemsettings5") {
        "systemsettings5"
    } else {
        eprintln!("seal-settings: KDE System Settings GUI is not installed (running in console mode).");
        eprintln!("Use `seal-settings display`, `audio`, `network`, `power`, etc. in the terminal.");
        return 1;
    };

    let kcm = match panel {
        None => return run_cmd(bin, &[]),
        Some("display") | Some("monitor") | Some("screen") => "kcm_kscreen",
        Some("audio") | Some("sound") => "kcm_pulseaudio",
        Some("network") | Some("wifi") => "kcm_networkmanagement",
        Some("bluetooth") | Some("bt") => "kcm_bluetooth",
        Some("power") | Some("battery") => "kcm_powerdevilprofilesconfig",
        Some("appearance") | Some("theme") => "kcm_lookandfeel",
        Some("icons") => "kcm_icons",
        Some("keyboard") | Some("input") => "kcm_keyboard",
        Some("mouse") | Some("touchpad") => "kcm_mouse",
        Some("datetime") | Some("time") | Some("timezone") => "kcm_clock",
        Some("users") | Some("user") => "kcm_users",
        Some("sddm") | Some("login") => "kcm_sddm",
        Some("about") | Some("info") => "kcm_about-distro",
        Some(raw) => raw,
    };
    run_cmd(bin, &[kcm])
}

// ---------------------------------------------------------------------------
// Display & Monitor Settings (kscreen-doctor / xrandr / /sys/class/drm)
// ---------------------------------------------------------------------------

fn cmd_display(args: &[String]) -> i32 {
    let sub = args.first().map(|s| s.as_str()).unwrap_or("list");
    match sub {
        "list" | "status" => {
            println!("=== Display & Monitor Settings ===");
            if has_cmd("kscreen-doctor") {
                return run_cmd("kscreen-doctor", &["-o"]);
            }
            if has_cmd("xrandr") && env::var_os("DISPLAY").is_some() {
                return run_cmd("xrandr", &["--query"]);
            }
            // Fallback: read DRM connector status directly from sysfs
            let mut found = false;
            if let Ok(entries) = fs::read_dir("/sys/class/drm") {
                for entry in entries.flatten() {
                    let name = entry.file_name().to_string_lossy().into_owned();
                    if !name.contains('-') {
                        continue;
                    }
                    let status_path = entry.path().join("status");
                    if let Ok(status) = fs::read_to_string(&status_path) {
                        let st = status.trim();
                        let modes = fs::read_to_string(entry.path().join("modes"))
                            .unwrap_or_default()
                            .lines()
                            .take(4)
                            .collect::<Vec<_>>()
                            .join(", ");
                        println!("  {:<18} status={:<12} modes=[{}]", name, st, modes);
                        found = true;
                    }
                }
            }
            if !found {
                println!("  No active graphical display detected (headless / WSL / TTY).");
                println!("  On KDE Plasma, use `seal-settings gui display` or `kscreen-doctor -o`.");
            }
            0
        }
        "set" => {
            // Usage: seal-settings display set <output> <WxH[@Hz]>
            if args.len() < 3 {
                eprintln!("Usage: seal-settings display set <output> <WxH[@Hz]>");
                eprintln!("Example: seal-settings display set DP-1 1920x1080@144");
                return 2;
            }
            let out = &args[1];
            let mode = &args[2];
            if has_cmd("kscreen-doctor") {
                let spec = format!("output.{}.mode.{}", out, mode);
                return run_cmd("kscreen-doctor", &[&spec]);
            }
            if has_cmd("xrandr") {
                if let Some((res, hz)) = mode.split_once('@') {
                    return run_cmd("xrandr", &["--output", out, "--mode", res, "--rate", hz]);
                }
                return run_cmd("xrandr", &["--output", out, "--mode", mode]);
            }
            eprintln!("seal-settings: neither kscreen-doctor nor xrandr found.");
            1
        }
        "scale" => {
            // Usage: seal-settings display scale <output> <factor e.g. 1.25>
            if args.len() < 3 {
                eprintln!("Usage: seal-settings display scale <output> <factor>");
                eprintln!("Example: seal-settings display scale eDP-1 1.25");
                return 2;
            }
            if has_cmd("kscreen-doctor") {
                let spec = format!("output.{}.scale.{}", args[1], args[2]);
                return run_cmd("kscreen-doctor", &[&spec]);
            }
            eprintln!("seal-settings: HiDPI fractional scaling requires KDE `kscreen-doctor`.");
            1
        }
        "rotate" | "rotation" => {
            // Usage: seal-settings display rotate <output> <normal|left|right|inverted>
            if args.len() < 3 {
                eprintln!("Usage: seal-settings display rotate <output> <normal|left|right|inverted>");
                return 2;
            }
            let out = &args[1];
            let dir = args[2].as_str();
            let kdir = match dir {
                "normal" | "none" | "0" => "none",
                "left" | "90" => "left",
                "inverted" | "180" => "inverted",
                "right" | "270" => "right",
                _ => {
                    eprintln!("seal-settings: rotation must be normal, left, right, or inverted");
                    return 2;
                }
            };
            if has_cmd("kscreen-doctor") {
                let spec = format!("output.{}.rotation.{}", out, kdir);
                return run_cmd("kscreen-doctor", &[&spec]);
            }
            if has_cmd("xrandr") {
                let xdir = if kdir == "none" { "normal" } else { kdir };
                return run_cmd("xrandr", &["--output", out, "--rotate", xdir]);
            }
            eprintln!("seal-settings: neither kscreen-doctor nor xrandr found.");
            1
        }
        "primary" => {
            let Some(out) = args.get(1) else {
                eprintln!("Usage: seal-settings display primary <output>");
                return 2;
            };
            if has_cmd("kscreen-doctor") {
                let spec = format!("output.{}.primary", out);
                return run_cmd("kscreen-doctor", &[&spec]);
            }
            if has_cmd("xrandr") {
                return run_cmd("xrandr", &["--output", out, "--primary"]);
            }
            eprintln!("seal-settings: neither kscreen-doctor nor xrandr found.");
            1
        }
        "enable" | "disable" => {
            let Some(out) = args.get(1) else {
                eprintln!("Usage: seal-settings display {} <output>", sub);
                return 2;
            };
            if has_cmd("kscreen-doctor") {
                let spec = format!("output.{}.{}", out, sub);
                return run_cmd("kscreen-doctor", &[&spec]);
            }
            if has_cmd("xrandr") {
                let flag = if sub == "enable" { "--auto" } else { "--off" };
                return run_cmd("xrandr", &["--output", out, flag]);
            }
            eprintln!("seal-settings: neither kscreen-doctor nor xrandr found.");
            1
        }
        "brightness" => {
            if args.len() < 2 {
                // Show backlight status
                if let Ok(entries) = fs::read_dir("/sys/class/backlight") {
                    for e in entries.flatten() {
                        let cur = fs::read_to_string(e.path().join("brightness"))
                            .ok()
                            .and_then(|s| s.trim().parse::<u64>().ok())
                            .unwrap_or(0);
                        let max = fs::read_to_string(e.path().join("max_brightness"))
                            .ok()
                            .and_then(|s| s.trim().parse::<u64>().ok())
                            .unwrap_or(1)
                            .max(1);
                        println!(
                            "  Backlight {}: {}% ({}/{})",
                            e.file_name().to_string_lossy(),
                            cur * 100 / max,
                            cur,
                            max
                        );
                    }
                } else {
                    println!("  No laptop backlight sysfs device found.");
                }
                return 0;
            }
            let pct: u64 = match args[1].trim_end_matches('%').parse() {
                Ok(v) if v <= 100 => v,
                _ => {
                    eprintln!("seal-settings: brightness must be 0..100");
                    return 2;
                }
            };
            if has_cmd("brightnessctl") {
                let arg = format!("{}%", pct);
                return run_cmd("brightnessctl", &["set", &arg]);
            }
            if let Ok(entries) = fs::read_dir("/sys/class/backlight") {
                for e in entries.flatten() {
                    let max = fs::read_to_string(e.path().join("max_brightness"))
                        .ok()
                        .and_then(|s| s.trim().parse::<u64>().ok())
                        .unwrap_or(100);
                    let target = (max * pct) / 100;
                    if let Err(err) = fs::write(e.path().join("brightness"), format!("{}\n", target)) {
                        eprintln!("seal-settings: failed setting brightness (try sudo): {}", err);
                        return 1;
                    }
                    println!("Brightness set to {}%", pct);
                    return 0;
                }
            }
            eprintln!("seal-settings: no adjustable backlight found.");
            1
        }
        "nightlight" => {
            let state = args.get(1).map(|s| s.as_str()).unwrap_or("toggle");
            let kwrite = if has_cmd("kwriteconfig6") {
                "kwriteconfig6"
            } else if has_cmd("kwriteconfig5") {
                "kwriteconfig5"
            } else {
                eprintln!("seal-settings: KDE kwriteconfig not installed.");
                return 1;
            };
            let val = match state {
                "on" | "true" | "1" => "true",
                "off" | "false" | "0" => "false",
                _ => "true",
            };
            let rc = run_cmd(
                kwrite,
                &["--file", "kwinrc", "--group", "NightColor", "--key", "Active", val],
            );
            if rc == 0 {
                println!("KDE Night Light Active={}", val);
            }
            rc
        }
        "gui" => cmd_gui(Some("display")),
        _ => {
            eprintln!("Usage: seal-settings display [list|set <out> <WxH@Hz>|scale <out> <f>|rotate <out> <dir>|primary <out>|enable|disable|brightness [0-100]|nightlight <on|off>|gui]");
            2
        }
    }
}

// ---------------------------------------------------------------------------
// Audio Settings (PipeWire wpctl / PulseAudio pactl)
// ---------------------------------------------------------------------------

fn cmd_audio(args: &[String]) -> i32 {
    let sub = args.first().map(|s| s.as_str()).unwrap_or("status");
    match sub {
        "status" => {
            println!("=== Audio Settings ===");
            if has_cmd("wpctl") {
                return run_cmd("wpctl", &["status"]);
            }
            if has_cmd("pactl") {
                return run_cmd("pactl", &["info"]);
            }
            println!("  PipeWire (`wpctl`) / PulseAudio (`pactl`) not active in this session.");
            0
        }
        "volume" => {
            let Some(val) = args.get(1) else {
                eprintln!("Usage: seal-settings audio volume <0-150%>");
                return 2;
            };
            let pct = if val.ends_with('%') {
                val.clone()
            } else {
                format!("{}%", val)
            };
            if has_cmd("wpctl") {
                return run_cmd("wpctl", &["set-volume", "@DEFAULT_AUDIO_SINK@", &pct]);
            }
            if has_cmd("pactl") {
                return run_cmd("pactl", &["set-sink-volume", "@DEFAULT_SINK@", &pct]);
            }
            eprintln!("seal-settings: neither wpctl nor pactl found.");
            1
        }
        "mute" => {
            if has_cmd("wpctl") {
                return run_cmd("wpctl", &["set-mute", "@DEFAULT_AUDIO_SINK@", "toggle"]);
            }
            if has_cmd("pactl") {
                return run_cmd("pactl", &["set-sink-mute", "@DEFAULT_SINK@", "toggle"]);
            }
            eprintln!("seal-settings: neither wpctl nor pactl found.");
            1
        }
        "gui" => cmd_gui(Some("audio")),
        _ => {
            eprintln!("Usage: seal-settings audio [status|volume <0-150%>|mute|gui]");
            2
        }
    }
}

// ---------------------------------------------------------------------------
// Network & Wi-Fi Settings (NetworkManager nmcli / ip)
// ---------------------------------------------------------------------------

fn cmd_network(args: &[String]) -> i32 {
    let sub = args.first().map(|s| s.as_str()).unwrap_or("status");
    match sub {
        "status" => {
            println!("=== Network & Wi-Fi Settings ===");
            if has_cmd("nmcli") {
                let _ = run_cmd("nmcli", &["general", "status"]);
                return run_cmd("nmcli", &["device", "status"]);
            }
            if has_cmd("ip") {
                return run_cmd("ip", &["-br", "addr"]);
            }
            println!("  No network CLI (nmcli / ip) available.");
            0
        }
        "scan" => {
            if has_cmd("nmcli") {
                return run_cmd("nmcli", &["device", "wifi", "list", "--rescan", "yes"]);
            }
            eprintln!("seal-settings: NetworkManager (`nmcli`) not installed.");
            1
        }
        "wifi" => {
            let mode = args.get(1).map(|s| s.as_str()).unwrap_or("status");
            if !has_cmd("nmcli") {
                eprintln!("seal-settings: NetworkManager (`nmcli`) not installed.");
                return 1;
            }
            match mode {
                "on" | "enable" => run_cmd("nmcli", &["radio", "wifi", "on"]),
                "off" | "disable" => run_cmd("nmcli", &["radio", "wifi", "off"]),
                "status" => run_cmd("nmcli", &["radio", "wifi"]),
                _ => {
                    eprintln!("Usage: seal-settings network wifi <on|off|status>");
                    2
                }
            }
        }
        "connect" => {
            if args.len() < 3 {
                eprintln!("Usage: seal-settings network connect <SSID> <password>");
                return 2;
            }
            if has_cmd("nmcli") {
                return run_cmd(
                    "nmcli",
                    &["device", "wifi", "connect", &args[1], "password", &args[2]],
                );
            }
            eprintln!("seal-settings: NetworkManager (`nmcli`) not installed.");
            1
        }
        "saved" | "connections" => {
            if has_cmd("nmcli") {
                return run_cmd("nmcli", &["connection", "show"]);
            }
            eprintln!("seal-settings: NetworkManager (`nmcli`) not installed.");
            1
        }
        "forget" | "delete" => {
            let Some(name) = args.get(1) else {
                eprintln!("Usage: seal-settings network forget <connection-name>");
                return 2;
            };
            if has_cmd("nmcli") {
                return run_cmd("nmcli", &["connection", "delete", name]);
            }
            eprintln!("seal-settings: NetworkManager (`nmcli`) not installed.");
            1
        }
        "gui" => cmd_gui(Some("network")),
        _ => {
            eprintln!("Usage: seal-settings network [status|wifi <on|off>|scan|connect <ssid> <pass>|saved|forget <name>|gui]");
            2
        }
    }
}

// ---------------------------------------------------------------------------
// Bluetooth Settings (bluetoothctl)
// ---------------------------------------------------------------------------

fn cmd_bluetooth(args: &[String]) -> i32 {
    let sub = args.first().map(|s| s.as_str()).unwrap_or("status");
    if sub == "gui" {
        return cmd_gui(Some("bluetooth"));
    }
    if !has_cmd("bluetoothctl") {
        println!("Bluetooth (`bluetoothctl` / BlueZ) is not installed in this session.");
        return 0;
    }
    match sub {
        "status" => run_cmd("bluetoothctl", &["show"]),
        "on" => run_cmd("bluetoothctl", &["power", "on"]),
        "off" => run_cmd("bluetoothctl", &["power", "off"]),
        "scan" => run_cmd("bluetoothctl", &["--timeout", "8", "scan", "on"]),
        _ => {
            eprintln!("Usage: seal-settings bluetooth [status|on|off|scan|gui]");
            2
        }
    }
}

// ---------------------------------------------------------------------------
// Power, CPU Governor & zram Swap Settings
// ---------------------------------------------------------------------------

fn cmd_power(args: &[String]) -> i32 {
    let sub = args.first().map(|s| s.as_str()).unwrap_or("status");
    match sub {
        "status" => {
            println!("=== Power & Performance Settings ===");
            if let Ok(gov) = fs::read_to_string("/sys/devices/system/cpu/cpu0/cpufreq/scaling_governor") {
                println!("  CPU Governor : {}", gov.trim());
            } else {
                println!("  CPU Governor : managed by firmware / host");
            }
            if has_cmd("powerprofilesctl") {
                let _ = run_cmd("powerprofilesctl", &["list"]);
            }
            if let Ok(entries) = fs::read_dir("/sys/class/power_supply") {
                for e in entries.flatten() {
                    let cap = fs::read_to_string(e.path().join("capacity"));
                    let st = fs::read_to_string(e.path().join("status"));
                    if let (Ok(c), Ok(s)) = (cap, st) {
                        println!(
                            "  Battery ({}) : {}% ({})",
                            e.file_name().to_string_lossy(),
                            c.trim(),
                            s.trim()
                        );
                    }
                }
            }
            if let Ok(swaps) = fs::read_to_string("/proc/swaps") {
                let zram_lines: Vec<&str> = swaps.lines().filter(|l| l.contains("zram")).collect();
                if zram_lines.is_empty() {
                    println!("  zram Swap    : inactive (configured in /etc/systemd/zram-generator.conf)");
                } else {
                    for l in zram_lines {
                        println!("  zram Swap    : {}", l);
                    }
                }
            }
            0
        }
        "profile" => {
            let Some(prof) = args.get(1) else {
                eprintln!("Usage: seal-settings power profile <performance|balanced|power-saver>");
                return 2;
            };
            if has_cmd("powerprofilesctl") {
                return run_cmd("powerprofilesctl", &["set", prof]);
            }
            let gov = match prof.as_str() {
                "performance" => "performance",
                "balanced" => "schedutil",
                "power-saver" | "powersave" => "powersave",
                _ => {
                    eprintln!("seal-settings: unknown profile '{}' (use performance, balanced, or power-saver)", prof);
                    return 2;
                }
            };
            let mut applied = 0usize;
            if let Ok(entries) = fs::read_dir("/sys/devices/system/cpu") {
                for e in entries.flatten() {
                    let p = e.path().join("cpufreq/scaling_governor");
                    if p.exists() && fs::write(&p, format!("{}\n", gov)).is_ok() {
                        applied += 1;
                    }
                }
            }
            if applied > 0 {
                println!("Set CPU governor '{}' on {} cores.", gov, applied);
                0
            } else {
                eprintln!("seal-settings: unable to set governor '{}' (try sudo or install power-profiles-daemon).", gov);
                1
            }
        }
        "gui" => cmd_gui(Some("power")),
        _ => {
            eprintln!("Usage: seal-settings power [status|profile <performance|balanced|power-saver>|gui]");
            2
        }
    }
}

// ---------------------------------------------------------------------------
// Customize Desktop, Widgets, Dock, Default Browser & Appearance
// ---------------------------------------------------------------------------

fn find_qdbus() -> Option<&'static str> {
    for c in &["/opt/qt6/bin/qdbus", "qdbus6", "qdbus", "qdbus-qt5"] {
        if Path::new(c).is_file() || has_cmd(c) {
            return Some(c);
        }
    }
    None
}

fn eval_plasma_js(js: &str) -> i32 {
    let Some(qdbus) = find_qdbus() else {
        eprintln!("seal-settings: Qt qdbus not found.");
        return 1;
    };
    run_cmd(
        qdbus,
        &[
            "org.kde.plasmashell",
            "/PlasmaShell",
            "org.kde.PlasmaShell.evaluateScript",
            js,
        ],
    )
}

fn cmd_appearance(args: &[String]) -> i32 {
    let sub = args.first().map(|s| s.as_str()).unwrap_or("status");
    match sub {
        "status" => {
            println!("=== Customize Desktop, Widgets, Dock & Default Browser ===");
            println!("  Color Scheme    : SealArctic (Cyan/Frost Dark)");
            println!("  Icon Theme      : Papirus-Dark");
            println!("  Desktop Layout  : Top Menu Launcher + Centered Floating App Dock (Widgets optional)");
            println!("  Default Browser : Google Chrome (google-chrome.desktop)");
            println!(
                "  Google Chrome   : {}",
                if Path::new("/opt/google/chrome/chrome").is_file() || has_cmd("google-chrome") {
                    "installed (/usr/bin/google-chrome)"
                } else {
                    "not installed (run /usr/share/seal/google-chrome.sh)"
                }
            );
            println!(
                "  Papirus Path    : {}",
                if Path::new("/usr/share/icons/Papirus-Dark").is_dir() {
                    "installed (/usr/share/icons/Papirus-Dark)"
                } else {
                    "not installed yet (run /usr/share/seal/papirus-icons.sh)"
                }
            );
            println!(
                "  Logo Image      : {}",
                if Path::new("/usr/share/pixmaps/seal-logo.jpg").is_file() {
                    "/usr/share/pixmaps/seal-logo.jpg"
                } else {
                    "not installed"
                }
            );
            0
        }
        "widgets" => {
            let mode = args.get(1).map(|s| s.as_str()).unwrap_or("on");
            match mode {
                "on" | "add" | "enable" => {
                    let js = r#"
var allDesktops = desktops();
if (allDesktops.length > 0) {
    var d = allDesktops[0];
    var olds = d.widgets();
    for (var k = 0; k < olds.length; k++) { olds[k].remove(); }
    var g = screenGeometry(d.screen);
    var wx = Math.max(60, ((g && g.width) ? g.width : 1280) - 290);
    try { d.addWidget("org.kde.plasma.analogclock", wx, 48, 240, 240); } catch (e) {}
    try { d.addWidget("org.kde.plasma.systemmonitor.cpu", wx, 304, 240, 160); } catch (e) {}
    try { d.addWidget("org.kde.plasma.systemmonitor.memory", wx, 480, 240, 160); } catch (e) {}
    try { d.addWidget("org.kde.plasma.systemmonitor.diskusage", wx, 656, 240, 140); } catch (e) {}
}
"#;
                    let rc = eval_plasma_js(js);
                    if rc == 0 {
                        println!("Enabled desktop widgets (Clock, CPU, Memory, Storage).");
                    }
                    rc
                }
                "off" | "remove" | "disable" | "clear" => {
                    let js = r#"
var allDesktops = desktops();
for (var i = 0; i < allDesktops.length; i++) {
    var ws = allDesktops[i].widgets();
    for (var j = 0; j < ws.length; j++) {
        ws[j].remove();
    }
}
"#;
                    let rc = eval_plasma_js(js);
                    if rc == 0 {
                        println!("Removed all desktop widgets.");
                    }
                    rc
                }
                "edit" | "explorer" => {
                    let js = r#"
var allDesktops = desktops();
if (allDesktops.length > 0) {
    allDesktops[0].showWidgetExplorer();
}
"#;
                    eval_plasma_js(js)
                }
                _ => {
                    eprintln!("Usage: seal-settings customize widgets <on|off|edit>");
                    2
                }
            }
        }
        "dock" => {
            let loc = args.get(1).map(|s| s.as_str()).unwrap_or("bottom");
            match loc {
                "bottom" | "left" | "right" => {
                    let js = format!(
                        "var ps = panels(); for (var i = 0; i < ps.length; i++) {{ if (ps[i].location !== 'top') {{ ps[i].location = '{}'; ps[i].floating = true; }} }}",
                        loc
                    );
                    let rc = eval_plasma_js(&js);
                    if rc == 0 {
                        println!("Moved floating app dock to '{}'.", loc);
                    }
                    rc
                }
                "floating" | "full" => {
                    let fl = if loc == "floating" { "true" } else { "false" };
                    let lm = if loc == "floating" { "fit" } else { "fill" };
                    let js = format!(
                        "var ps = panels(); for (var i = 0; i < ps.length; i++) {{ if (ps[i].location !== 'top') {{ ps[i].floating = {}; ps[i].lengthMode = '{}'; }} }}",
                        fl, lm
                    );
                    eval_plasma_js(&js)
                }
                _ => {
                    eprintln!("Usage: seal-settings customize dock <bottom|left|right|floating|full>");
                    2
                }
            }
        }
        "browser" => {
            let desktop = args.get(1).map(|s| s.as_str()).unwrap_or("google-chrome.desktop");
            let desk_file = if desktop.ends_with(".desktop") {
                desktop.to_string()
            } else {
                format!("{}.desktop", desktop)
            };
            if let Ok(home) = env::var("HOME") {
                let cfg_dir = format!("{}/.config", home);
                let _ = fs::create_dir_all(&cfg_dir);
                let mime = format!(
                    "[Default Applications]\ntext/html={d}\napplication/xhtml+xml={d}\nx-scheme-handler/http={d}\nx-scheme-handler/https={d}\n",
                    d = desk_file
                );
                let _ = fs::write(format!("{}/mimeapps.list", cfg_dir), mime);
            }
            let kwrite = if Path::new("/opt/kf6/bin/kwriteconfig6").is_file() {
                "/opt/kf6/bin/kwriteconfig6"
            } else if has_cmd("kwriteconfig6") {
                "kwriteconfig6"
            } else {
                ""
            };
            if !kwrite.is_empty() {
                let _ = run_cmd(
                    kwrite,
                    &[
                        "--file",
                        "kdeglobals",
                        "--group",
                        "General",
                        "--key",
                        "BrowserApplication",
                        &desk_file,
                    ],
                );
            }
            if has_cmd("xdg-settings") {
                let _ = run_cmd("xdg-settings", &["set", "default-web-browser", &desk_file]);
            }
            println!("Default web browser set to '{}'.", desk_file);
            0
        }
        "icons" => {
            let theme = args.get(1).map(|s| s.as_str()).unwrap_or("Papirus-Dark");
            if has_cmd("plasma-apply-icon-theme") {
                return run_cmd("plasma-apply-icon-theme", &[theme]);
            }
            let kwrite = if Path::new("/opt/kf6/bin/kwriteconfig6").is_file() {
                "/opt/kf6/bin/kwriteconfig6"
            } else if has_cmd("kwriteconfig6") {
                "kwriteconfig6"
            } else if has_cmd("kwriteconfig5") {
                "kwriteconfig5"
            } else {
                eprintln!("seal-settings: KDE kwriteconfig not installed.");
                return 1;
            };
            run_cmd(kwrite, &["--file", "kdeglobals", "--group", "Icons", "--key", "Theme", theme])
        }
        "theme" => {
            let mode = args.get(1).map(|s| s.as_str()).unwrap_or("dark");
            let lnf = if mode == "light" {
                "org.kde.breeze.desktop"
            } else {
                "org.kde.breezedark.desktop"
            };
            if Path::new("/opt/kf6/bin/plasma-apply-lookandfeel").is_file() {
                return run_cmd("/opt/kf6/bin/plasma-apply-lookandfeel", &["-a", lnf]);
            }
            if has_cmd("plasma-apply-lookandfeel") {
                return run_cmd("plasma-apply-lookandfeel", &["-a", lnf]);
            }
            1
        }
        "rice-reset" | "reset" => {
            let script = "/usr/share/seal/plasma-rice/apply-seal-rice.sh";
            if Path::new(script).is_file() {
                return run_cmd("sh", &[script, "--reset"]);
            }
            eprintln!("seal-settings: {} not found.", script);
            1
        }
        "baloo" => {
            let mode = args.get(1).map(|s| s.as_str()).unwrap_or("off");
            let val = if mode == "on" { "true" } else { "false" };
            let kwrite = if Path::new("/opt/kf6/bin/kwriteconfig6").is_file() {
                "/opt/kf6/bin/kwriteconfig6"
            } else if has_cmd("kwriteconfig6") {
                "kwriteconfig6"
            } else if has_cmd("kwriteconfig5") {
                "kwriteconfig5"
            } else {
                eprintln!("seal-settings: KDE kwriteconfig not installed.");
                return 1;
            };
            let rc = run_cmd(
                kwrite,
                &["--file", "baloofilerc", "--group", "Basic Settings", "--key", "Indexing-Enabled", val],
            );
            if rc == 0 {
                println!("KDE Baloo file indexer set to Indexing-Enabled={}", val);
            }
            rc
        }
        "gui" => cmd_gui(Some("appearance")),
        _ => {
            eprintln!("Usage: seal-settings customize [status|widgets <on|off|edit>|dock <bottom|left|right|floating|full>|browser [app]|icons <theme>|theme <dark|light>|rice-reset|baloo <on|off>|gui]");
            2
        }
    }
}

// ---------------------------------------------------------------------------
// System Settings (Hostname, Timezone, Keyboard, Disks, Services)
// ---------------------------------------------------------------------------

fn cmd_system(args: &[String]) -> i32 {
    let sub = args.first().map(|s| s.as_str()).unwrap_or("status");
    match sub {
        "status" => {
            println!("=== System Settings (Hostname / Time / Keyboard / Storage) ===");
            let host = fs::read_to_string("/etc/hostname")
                .map(|s| s.trim().to_string())
                .unwrap_or_else(|_| "seal-linux".to_string());
            let tz = fs::read_to_string("/etc/timezone")
                .map(|s| s.trim().to_string())
                .or_else(|_| {
                    fs::read_link("/etc/localtime").map(|p| {
                        let s = p.to_string_lossy().into_owned();
                        s.split("zoneinfo/").nth(1).unwrap_or(&s).to_string()
                    })
                })
                .unwrap_or_else(|_| "UTC".to_string());
            println!("  Hostname : {}", host);
            println!("  Timezone : {}", tz);
            if has_cmd("localectl") {
                if let Some(out) = capture_cmd("localectl", &["status"]) {
                    for line in out.lines().take(4) {
                        println!("  {}", line.trim());
                    }
                }
            }
            if has_cmd("df") {
                if let Some(out) = capture_cmd("df", &["-h", "/"]) {
                    for line in out.lines().skip(1).take(1) {
                        println!("  Root FS  : {}", line);
                    }
                }
            }
            0
        }
        "hostname" => {
            let Some(name) = args.get(1) else {
                let cur = fs::read_to_string("/etc/hostname")
                    .map(|s| s.trim().to_string())
                    .unwrap_or_else(|_| "seal-linux".to_string());
                println!("Hostname: {}", cur);
                return 0;
            };
            if has_cmd("hostnamectl") {
                return run_cmd("hostnamectl", &["set-hostname", name]);
            }
            if let Err(e) = fs::write("/etc/hostname", format!("{}\n", name)) {
                eprintln!("seal-settings: failed updating /etc/hostname (try sudo): {}", e);
                return 1;
            }
            println!("Hostname updated to '{}'", name);
            0
        }
        "timezone" | "tz" => {
            let Some(tz) = args.get(1) else {
                if has_cmd("timedatectl") {
                    return run_cmd("timedatectl", &["status"]);
                }
                let link = fs::read_link("/etc/localtime")
                    .map(|p| p.to_string_lossy().into_owned())
                    .unwrap_or_else(|_| "UTC".to_string());
                println!("Timezone: {}", link);
                return 0;
            };
            if has_cmd("timedatectl") {
                return run_cmd("timedatectl", &["set-timezone", tz]);
            }
            eprintln!("seal-settings: timedatectl not found; set /etc/localtime manually.");
            1
        }
        "keyboard" | "keymap" => {
            let Some(layout) = args.get(1) else {
                if has_cmd("localectl") {
                    return run_cmd("localectl", &["status"]);
                }
                println!("Keyboard: use `seal-settings system keyboard <us|gb|de|fr|...>` or KDE System Settings.");
                return 0;
            };
            if has_cmd("localectl") {
                let _ = run_cmd("localectl", &["set-x11-keymap", layout]);
                return run_cmd("localectl", &["set-keymap", layout]);
            }
            if has_cmd("setxkbmap") {
                return run_cmd("setxkbmap", &[layout]);
            }
            eprintln!("seal-settings: neither localectl nor setxkbmap found.");
            1
        }
        "disk" | "storage" => {
            if has_cmd("lsblk") {
                let _ = run_cmd("lsblk", &["-f"]);
            }
            if has_cmd("df") {
                return run_cmd("df", &["-hT", "-x", "tmpfs", "-x", "devtmpfs"]);
            }
            0
        }
        "services" => {
            if has_cmd("systemctl") {
                return run_cmd("systemctl", &["--failed", "--no-pager"]);
            }
            println!("systemd (`systemctl`) not active in this session.");
            0
        }
        "gui" => cmd_gui(Some("datetime")),
        _ => {
            eprintln!("Usage: seal-settings system [status|hostname [name]|timezone [tz]|keyboard [layout]|disk|services|gui]");
            2
        }
    }
}

// ---------------------------------------------------------------------------
// SealBoot UEFI Bootloader Settings
// ---------------------------------------------------------------------------

fn find_sealboot_conf() -> Option<&'static str> {
    for p in &[
        "/boot/efi/EFI/SealBoot/sealboot.conf",
        "/efi/EFI/SealBoot/sealboot.conf",
        "/boot/EFI/SealBoot/sealboot.conf",
    ] {
        if Path::new(p).is_file() {
            return Some(p);
        }
    }
    None
}

fn cmd_bootloader(args: &[String]) -> i32 {
    let sub = args.first().map(|s| s.as_str()).unwrap_or("status");
    let Some(conf_path) = find_sealboot_conf() else {
        println!("=== SealBoot UEFI Bootloader ===");
        println!("  sealboot.conf not found on /boot/efi (EFI partition may not be mounted).");
        return 0;
    };

    match sub {
        "status" => {
            println!("=== SealBoot UEFI Bootloader ({}) ===", conf_path);
            if let Ok(content) = fs::read_to_string(conf_path) {
                println!("{}", content);
            }
            0
        }
        "timeout" | "default" => {
            let Some(val) = args.get(1) else {
                eprintln!("Usage: seal-settings bootloader {} <number>", sub);
                return 2;
            };
            if val.parse::<u32>().is_err() {
                eprintln!("seal-settings: {} must be a non-negative integer", sub);
                return 2;
            }
            let Ok(content) = fs::read_to_string(conf_path) else {
                eprintln!("seal-settings: cannot read {}", conf_path);
                return 1;
            };
            let key_prefix = format!("{}=", sub);
            let mut replaced = false;
            let mut out = Vec::new();
            for line in content.lines() {
                if line.trim_start().starts_with(&key_prefix) {
                    out.push(format!("{}{}", key_prefix, val));
                    replaced = true;
                } else {
                    out.push(line.to_string());
                }
            }
            if !replaced {
                out.insert(0, format!("{}{}", key_prefix, val));
            }
            if let Err(e) = fs::write(conf_path, out.join("\n") + "\n") {
                eprintln!("seal-settings: failed writing {} (try sudo): {}", conf_path, e);
                return 1;
            }
            println!("Updated {} -> {}={}", conf_path, sub, val);
            0
        }
        _ => {
            eprintln!("Usage: seal-settings bootloader [status|timeout <sec>|default <idx>]");
            2
        }
    }
}

// ---------------------------------------------------------------------------
// Win32 / peloader + LiberNT DLLs Settings
// ---------------------------------------------------------------------------

fn cmd_win32(args: &[String]) -> i32 {
    let sub = args.first().map(|s| s.as_str()).unwrap_or("status");
    match sub {
        "status" => {
            println!("=== Windows PE32+ (peloader + LiberNT) ===");
            println!(
                "  peloader     : {}",
                if has_cmd("peloader") { "installed" } else { "not installed" }
            );
            println!(
                "  peloader-gui : {}",
                if Path::new("/usr/lib/peloader/libpeloader_gui.so").is_file() {
                    "installed (X11 user32/gdi32)"
                } else {
                    "not installed"
                }
            );
            let dll_count = fs::read_dir("/usr/lib/peloader/sys32")
                .map(|rd| {
                    rd.flatten()
                        .filter(|e| {
                            e.file_name()
                                .to_string_lossy()
                                .to_ascii_lowercase()
                                .ends_with(".dll")
                        })
                        .count()
                })
                .unwrap_or(0);
            println!("  LiberNT DLLs : {} PE32+ .dll files in /usr/lib/peloader/sys32", dll_count);
            println!(
                "  binfmt_misc  : {}",
                if Path::new("/proc/sys/fs/binfmt_misc/peloader").exists() {
                    "active (double-click .exe enabled)"
                } else {
                    "inactive"
                }
            );
            0
        }
        "install-libernt" => {
            let script = "/usr/share/seal/libernt-dlls.sh";
            if Path::new(script).is_file() {
                return run_cmd("sh", &[script]);
            }
            eprintln!("seal-settings: {} not found.", script);
            1
        }
        _ => {
            eprintln!("Usage: seal-settings win32 [status|install-libernt]");
            2
        }
    }
}

// ---------------------------------------------------------------------------
// About / Hardware Info
// ---------------------------------------------------------------------------

fn cmd_info() {
    println!("=== About Seal Linux ===");
    let os_name = fs::read_to_string("/etc/os-release")
        .ok()
        .and_then(|s| {
            s.lines()
                .find(|l| l.starts_with("PRETTY_NAME="))
                .map(|l| l.trim_start_matches("PRETTY_NAME=").trim_matches('"').to_string())
        })
        .unwrap_or_else(|| "Seal Linux 1.0".to_string());
    let kernel = capture_cmd("uname", &["-r"])
        .map(|s| s.trim().to_string())
        .unwrap_or_else(|| "unknown".to_string());
    let cpu = fs::read_to_string("/proc/cpuinfo")
        .ok()
        .and_then(|s| {
            s.lines()
                .find(|l| l.starts_with("model name"))
                .and_then(|l| l.split_once(':'))
                .map(|(_, v)| v.trim().to_string())
        })
        .unwrap_or_else(|| "x86_64".to_string());
    let mem_mib = fs::read_to_string("/proc/meminfo")
        .ok()
        .and_then(|s| {
            let mut total = 0u64;
            let mut avail = 0u64;
            for l in s.lines() {
                if l.starts_with("MemTotal:") {
                    total = l.split_whitespace().nth(1).and_then(|v| v.parse().ok()).unwrap_or(0);
                } else if l.starts_with("MemAvailable:") {
                    avail = l.split_whitespace().nth(1).and_then(|v| v.parse().ok()).unwrap_or(0);
                }
            }
            if total > 0 {
                Some(format!("{} MiB / {} MiB", (total.saturating_sub(avail)) / 1024, total / 1024))
            } else {
                None
            }
        })
        .unwrap_or_else(|| "unknown".to_string());

    println!("  OS          : {}", os_name);
    println!("  Kernel      : {}", kernel);
    println!("  CPU         : {}", cpu);
    println!("  Memory      : {}", mem_mib);
    println!("  Icons       : Papirus-Dark");
    println!("  Desktop     : KDE Plasma 6 (SealArctic Rice)");
}

// ---------------------------------------------------------------------------
// Interactive TUI Menu
// ---------------------------------------------------------------------------

fn run_interactive_menu() {
    loop {
        println!();
        println!("+--------------------------------------------------+");
        println!("|       Seal Linux — System Settings Center        |");
        println!("+--------------------------------------------------+");
        println!("  [1] Display & Monitor (Resolution, Hz, Scale, Brightness, Night Light)");
        println!("  [2] Audio & Sound (PipeWire / Volume / Mute)");
        println!("  [3] Network & Wi-Fi (NetworkManager)");
        println!("  [4] Bluetooth");
        println!("  [5] Power, CPU Profile & zram Swap");
        println!("  [6] Customize Desktop (Widgets On/Off, App Dock, Default Browser, Theme, Icons)");
        println!("  [7] System (Hostname, Timezone, Keyboard, Storage, Services)");
        println!("  [8] SealBoot UEFI Bootloader (Default OS & Timeout)");
        println!("  [9] Windows .exe Compatibility (peloader & LiberNT DLLs)");
        println!("  [0] About This System (Hardware & Seal Info)");
        println!("  [g] Open KDE System Settings GUI");
        println!("  [q] Quit");
        println!();

        let choice = prompt("Select a settings panel [0-9, g, q]: ");
        match choice.as_str() {
            "1" => {
                let _ = cmd_display(&["list".into()]);
                let sub = prompt("Action (enter=back, `set <out> <WxH@Hz>`, `scale <out> <f>`, `rotate <out> <dir>`, `primary <out>`, `brightness <0-100>`, `nightlight on|off`, `gui`): ");
                if !sub.is_empty() {
                    let parts: Vec<String> = sub.split_whitespace().map(|s| s.to_string()).collect();
                    let _ = cmd_display(&parts);
                }
            }
            "2" => {
                let _ = cmd_audio(&["status".into()]);
                let sub = prompt("Action (enter=back, `volume <0-150%>`, `mute`, `gui`): ");
                if !sub.is_empty() {
                    let parts: Vec<String> = sub.split_whitespace().map(|s| s.to_string()).collect();
                    let _ = cmd_audio(&parts);
                }
            }
            "3" => {
                let _ = cmd_network(&["status".into()]);
                let sub = prompt("Action (enter=back, `scan`, `connect <ssid> <pass>`, `gui`): ");
                if !sub.is_empty() {
                    let parts: Vec<String> = sub.split_whitespace().map(|s| s.to_string()).collect();
                    let _ = cmd_network(&parts);
                }
            }
            "4" => {
                let _ = cmd_bluetooth(&["status".into()]);
                let sub = prompt("Action (enter=back, `on`, `off`, `scan`, `gui`): ");
                if !sub.is_empty() {
                    let parts: Vec<String> = sub.split_whitespace().map(|s| s.to_string()).collect();
                    let _ = cmd_bluetooth(&parts);
                }
            }
            "5" => {
                let _ = cmd_power(&["status".into()]);
                let sub = prompt("Action (enter=back, `profile performance|balanced|power-saver`, `gui`): ");
                if !sub.is_empty() {
                    let parts: Vec<String> = sub.split_whitespace().map(|s| s.to_string()).collect();
                    let _ = cmd_power(&parts);
                }
            }
            "6" => {
                let _ = cmd_appearance(&["status".into()]);
                let sub = prompt("Action (enter=back, `widgets on|off|edit`, `dock bottom|left|right`, `browser google-chrome`, `icons Papirus-Dark`, `theme dark|light`, `rice-reset`, `gui`): ");
                if !sub.is_empty() {
                    let parts: Vec<String> = sub.split_whitespace().map(|s| s.to_string()).collect();
                    let _ = cmd_appearance(&parts);
                }
            }
            "7" => {
                let _ = cmd_system(&["status".into()]);
                let sub = prompt("Action (enter=back, `hostname <name>`, `timezone <tz>`, `keyboard <layout>`, `disk`, `services`): ");
                if !sub.is_empty() {
                    let parts: Vec<String> = sub.split_whitespace().map(|s| s.to_string()).collect();
                    let _ = cmd_system(&parts);
                }
            }
            "8" => {
                let _ = cmd_bootloader(&["status".into()]);
                let sub = prompt("Action (enter=back, `timeout <sec>`, `default <idx>`): ");
                if !sub.is_empty() {
                    let parts: Vec<String> = sub.split_whitespace().map(|s| s.to_string()).collect();
                    let _ = cmd_bootloader(&parts);
                }
            }
            "9" => {
                let _ = cmd_win32(&["status".into()]);
                let sub = prompt("Action (enter=back, `install-libernt`): ");
                if !sub.is_empty() {
                    let parts: Vec<String> = sub.split_whitespace().map(|s| s.to_string()).collect();
                    let _ = cmd_win32(&parts);
                }
            }
            "0" => cmd_info(),
            "g" | "G" => {
                let _ = cmd_gui(None);
            }
            "q" | "Q" | "" => break,
            _ => println!("Unknown selection."),
        }
    }
}
__LFS_AIO_EOF__
    mkdir -p "${_ees_dst}/lfs-pkg"
    cat > "${_ees_dst}/lfs-pkg/seal-settings.desktop" << '__LFS_AIO_EOF__'
[Desktop Entry]
Type=Application
Name=Seal Settings Center
Comment=Configure Display, Audio, Network, Bluetooth, Power, Appearance, System, Bootloader, and Win32
Exec=/opt/kf6/bin/konsole -e /usr/bin/seal-settings
Icon=preferences-desktop-tweaks
Terminal=false
Categories=Settings;System;
Keywords=display;monitor;resolution;refresh;scale;brightness;audio;wifi;bluetooth;power;settings;
__LFS_AIO_EOF__
    mkdir -p "${_ees_dst}/lfs-pkg"
    cat > "${_ees_dst}/lfs-pkg/libernt-dlls.sh" << '__LFS_AIO_EOF__'
#!/bin/sh
# Fetches and installs x86-64 Windows-compatible userspace DLLs from LiberNT
# (https://github.com/LiberNT/LiberNT — GPL-3.0 / LGPL) into /usr/lib/peloader/sys32/
# for use with `peloader`'s PE32+ DLL loader.
#
# Modes:
#   Default (prebuilt release): Fetches the latest official LiberNT amd64 release archive
#     from GitHub Releases, extracts all PE32+ (x86-64) .dll files (including reactos.cab),
#     and installs them into ${DESTDIR}${PREFIX}/lib/peloader/sys32/.
#   --from-source: Clones https://github.com/LiberNT/LiberNT.git (requires Clang/LLVM + Ninja + CMake).
#
# Note on kernel boundary:
#   By default, `peloader` keeps its built-in Rust Linux/X11 shims for kernel-bound
#   DLLs (ntdll, kernel32, kernelbase, user32, gdi32) and loads higher-level LiberNT
#   userspace DLLs from /usr/lib/peloader/sys32/. Use `peloader --prefer-native <dll>`
#   to test overriding a specific DLL with LiberNT's copy.

set -eu

PREFIX="${PREFIX:-/usr}"
DESTDIR="${DESTDIR:-}"
MODE="release"
DRY_RUN="${DRY_RUN:-0}"
LIBERNT_REPO="https://github.com/LiberNT/LiberNT"
LIBERNT_API="https://api.github.com/repos/LiberNT/LiberNT/releases?per_page=15"
SYS32_DIR="${DESTDIR}${PREFIX}/lib/peloader/sys32"
LICENSE_DIR="${DESTDIR}${PREFIX}/share/licenses/libernt-dlls"

usage() {
    cat << 'EOF'
libernt-dlls.sh — Fetch & install LiberNT x86-64 DLLs for peloader

OPTIONS:
    --from-source     Clone & build LiberNT DLLs from source instead of extracting release DLLs
    --prefix <path>   Install prefix (default: /usr)
    --destdir <path>  Staging directory (for `seal pack` / DESTDIR packaging)
    --dry-run         Print actions without downloading or extracting
    -h, --help        Show help
EOF
}

while [ $# -gt 0 ]; do
    case "$1" in
        --from-source) MODE="source"; shift ;;
        --prefix)      PREFIX="${2:?--prefix requires a path}"; SYS32_DIR="${DESTDIR}${PREFIX}/lib/peloader/sys32"; LICENSE_DIR="${DESTDIR}${PREFIX}/share/licenses/libernt-dlls"; shift 2 ;;
        --destdir)     DESTDIR="${2:?--destdir requires a path}"; SYS32_DIR="${DESTDIR}${PREFIX}/lib/peloader/sys32"; LICENSE_DIR="${DESTDIR}${PREFIX}/share/licenses/libernt-dlls"; shift 2 ;;
        --dry-run)     DRY_RUN=1; shift ;;
        -h|--help)     usage; exit 0 ;;
        *)             echo "error: unknown option '$1'" >&2; exit 2 ;;
    esac
done

log() { printf '==> [libernt-dlls] %s\n' "$*"; }

if [ "${DRY_RUN}" = "1" ]; then
    log "DRY-RUN (mode=${MODE}) -> ${SYS32_DIR}"
    if [ "${MODE}" = "source" ]; then
        printf '[dry-run] git clone --depth 1 %s.git && ./configure.sh -DARCH:STRING=amd64 && ninja\n' "${LIBERNT_REPO}"
    else
        printf '[dry-run] query %s for latest bootcd-iso-clang-amd64-*.zip\n' "${LIBERNT_API}"
        printf '[dry-run] extract ISO/reactos.cab PE32+ (AMD64) *.dll -> %s/\n' "${SYS32_DIR}"
        printf '[dry-run] install GPL-3.0 COPYING -> %s/COPYING\n' "${LICENSE_DIR}"
    fi
    exit 0
fi

WORK="$(mktemp -d /tmp/libernt-dlls.XXXXXX)"
trap 'rm -rf "${WORK}"' EXIT INT TERM

install -vdm755 "${SYS32_DIR}" "${LICENSE_DIR}"

# Fetch upstream GPL-3.0 license for attribution
curl -fsSL "https://raw.githubusercontent.com/LiberNT/LiberNT/master/COPYING" \
    -o "${LICENSE_DIR}/COPYING" || true

if [ "${MODE}" = "source" ]; then
    log "Cloning ${LIBERNT_REPO}.git..."
    git clone --depth 1 "${LIBERNT_REPO}.git" "${WORK}/src"
    mkdir -p "${WORK}/build"
    (
        cd "${WORK}/build"
        sh "${WORK}/src/configure.sh" -DARCH:STRING=amd64 -DCMAKE_BUILD_TYPE=Release
        ninja -j"$(nproc 2>/dev/null || echo 1)"
    )
    SEARCH_ROOT="${WORK}/build"
else
    log "Querying latest official LiberNT amd64 release from GitHub..."
    ASSET_URL="$(python3 -c '
import json, urllib.request
req = urllib.request.Request("'"${LIBERNT_API}"'", headers={"User-Agent": "seal-libernt-fetch"})
with urllib.request.urlopen(req, timeout=20) as r:
    rels = json.loads(r.read())
for rel in rels:
    for a in rel.get("assets", []):
        name = a.get("name", "")
        if "bootcd-iso-clang-amd64" in name and name.endswith(".zip"):
            print(a["browser_download_url"])
            raise SystemExit(0)
for rel in rels:
    for a in rel.get("assets", []):
        name = a.get("name", "")
        if "LiberNT-img-clang-amd64" in name and name.endswith(".zip"):
            print(a["browser_download_url"])
            raise SystemExit(0)
raise SystemExit("no LiberNT amd64 release archive found")
')"
    log "Downloading ${ASSET_URL}..."
    curl -fL --progress-bar "${ASSET_URL}" -o "${WORK}/libernt.zip"

    log "Unpacking release archive..."
    mkdir -p "${WORK}/unpacked" "${WORK}/iso" "${WORK}/cab"
    python3 -c "import zipfile; zipfile.ZipFile('${WORK}/libernt.zip').extractall('${WORK}/unpacked')"

    # Extract ISO contents if a .iso was inside the zip
    ISO_FILE="$(find "${WORK}/unpacked" -iname '*.iso' | head -n1 || true)"
    if [ -n "${ISO_FILE}" ]; then
        log "Extracting ISO: $(basename "${ISO_FILE}")"
        if command -v 7z >/dev/null 2>&1; then
            7z x -y "-o${WORK}/iso" "${ISO_FILE}" >/dev/null
        elif command -v bsdtar >/dev/null 2>&1; then
            bsdtar -xf "${ISO_FILE}" -C "${WORK}/iso"
        elif command -v xorriso >/dev/null 2>&1; then
            xorriso -osirrox on -indev "${ISO_FILE}" -extract / "${WORK}/iso" >/dev/null 2>&1
        else
            echo "error: install 7z (p7zip-full), bsdtar (libarchive-tools), or xorriso to extract LiberNT ISO" >&2
            exit 1
        fi
    fi

    # Extract any reactos.cab archives containing system32 DLLs
    for cab in $(find "${WORK}/unpacked" "${WORK}/iso" -iname '*.cab' 2>/dev/null); do
        log "Extracting CAB: $(basename "${cab}")"
        if command -v cabextract >/dev/null 2>&1; then
            cabextract -q -d "${WORK}/cab" "${cab}" || true
        elif command -v 7z >/dev/null 2>&1; then
            7z x -y "-o${WORK}/cab" "${cab}" >/dev/null || true
        fi
    done

    SEARCH_ROOT="${WORK}"
fi

# Copy only valid x86-64 (PE32+, Machine=0x8664) .dll files into sys32/
log "Filtering and installing valid PE32+ (AMD64) DLLs -> ${SYS32_DIR}"
python3 - "${SEARCH_ROOT}" "${SYS32_DIR}" << 'PYEOF'
import os, shutil, struct, sys

search_root, out_dir = sys.argv[1], sys.argv[2]
installed = 0
skipped = 0

def is_pe64_dll(path):
    try:
        with open(path, "rb") as f:
            hdr = f.read(4096)
        if len(hdr) < 0x40 or hdr[:2] != b"MZ":
            return False
        pe_off = struct.unpack_from("<I", hdr, 0x3C)[0]
        if pe_off + 26 > len(hdr) or hdr[pe_off:pe_off+4] != b"PE\x00\x00":
            return False
        machine = struct.unpack_from("<H", hdr, pe_off + 4)[0]
        opt_magic = struct.unpack_from("<H", hdr, pe_off + 24)[0]
        return machine == 0x8664 and opt_magic == 0x020B
    except Exception:
        return False

for dirpath, _dirs, files in os.walk(search_root):
    for fn in files:
        if not fn.lower().endswith(".dll"):
            continue
        full = os.path.join(dirpath, fn)
        if not os.path.isfile(full):
            continue
        if is_pe64_dll(full):
            dst = os.path.join(out_dir, fn.lower())
            shutil.copy2(full, dst)
            os.chmod(dst, 0o644)
            installed += 1
        else:
            skipped += 1

print(f"Installed {installed} PE32+ (x86-64) LiberNT DLLs into {out_dir} (skipped {skipped} non-PE64 files).")
PYEOF

log "Done! 'peloader' will automatically search ${PREFIX}/lib/peloader/sys32/ for external DLL imports."
__LFS_AIO_EOF__
    chmod 755 "${_ees_dst}/lfs-pkg/libernt-dlls.sh"
    mkdir -p "${_ees_dst}/lfs-pkg"
    cat > "${_ees_dst}/lfs-pkg/papirus-icons.sh" << '__LFS_AIO_EOF__'
#!/bin/sh
# Install official Papirus Icon Theme (Papirus + Papirus-Dark) from:
#   https://github.com/PapirusDevelopmentTeam/papirus-icon-theme
#
# License: GPL-3.0 (LICENSE preserved in /usr/share/icons/Papirus-Dark/LICENSE)
#
# Usage:
#   sh lfs-pkg/papirus-icons.sh                  # Install to /usr/share/icons
#   DESTDIR=/mnt/lfs sh lfs-pkg/papirus-icons.sh # Stage into LFS / ISO root
#   sh lfs-pkg/papirus-icons.sh --dry-run

set -eu

DESTDIR="${DESTDIR:-}"
PREFIX="${PREFIX:-/usr}"
REPO_URL="https://github.com/PapirusDevelopmentTeam/papirus-icon-theme"
TARBALL_URL="${REPO_URL}/archive/refs/heads/master.tar.gz"
DRY_RUN=0

for arg in "$@"; do
    case "${arg}" in
        --dry-run) DRY_RUN=1 ;;
        -h|--help)
            echo "Usage: $0 [--dry-run]"
            echo "Installs Papirus and Papirus-Dark icon themes from ${REPO_URL}"
            exit 0
            ;;
    esac
done

ICON_ROOT="${DESTDIR}${PREFIX}/share/icons"
echo "==> Papirus Icon Theme Installer (${REPO_URL})"
echo "    Target: ${ICON_ROOT}/Papirus-Dark (+ Papirus base)"

if [ "${DRY_RUN}" = "1" ]; then
    echo "[dry-run] Would fetch ${TARBALL_URL}"
    echo "[dry-run] Would install Papirus and Papirus-Dark to ${ICON_ROOT}"
    echo "[dry-run] Would preserve GPL-3.0 LICENSE and run gtk-update-icon-cache"
    exit 0
fi

command -v curl >/dev/null 2>&1 || { echo "error: curl is required" >&2; exit 1; }
command -v tar >/dev/null 2>&1 || { echo "error: tar is required" >&2; exit 1; }

TMP="$(mktemp -d)"
trap 'rm -rf "${TMP}"' EXIT

echo "==> Downloading latest Papirus icon theme archive..."
curl -fL --retry 3 -o "${TMP}/papirus.tar.gz" "${TARBALL_URL}"
tar -xzf "${TMP}/papirus.tar.gz" -C "${TMP}"

SRC_DIR="$(find "${TMP}" -mindepth 1 -maxdepth 1 -type d -name 'papirus-icon-theme-*' | head -n 1)"
if [ -z "${SRC_DIR}" ] || [ ! -d "${SRC_DIR}/Papirus-Dark" ]; then
    echo "error: extracted Papirus archive missing Papirus-Dark directory" >&2
    exit 1
fi

mkdir -p "${ICON_ROOT}"
rm -rf "${ICON_ROOT}/Papirus" "${ICON_ROOT}/Papirus-Dark"
cp -a "${SRC_DIR}/Papirus" "${ICON_ROOT}/Papirus"
cp -a "${SRC_DIR}/Papirus-Dark" "${ICON_ROOT}/Papirus-Dark"

if [ -f "${SRC_DIR}/LICENSE" ]; then
    install -vm644 "${SRC_DIR}/LICENSE" "${ICON_ROOT}/Papirus-Dark/LICENSE"
    install -vm644 "${SRC_DIR}/LICENSE" "${ICON_ROOT}/Papirus/LICENSE"
fi

# Ensure Papirus-Dark inherits full Papirus BEFORE breeze-dark so 16px/22px/24px apps,
# categories, places, and mimetypes resolve to genuine Papirus icons instead of Breeze!
if [ -f "${ICON_ROOT}/Papirus-Dark/index.theme" ]; then
    sed -i 's/^Inherits=.*/Inherits=Papirus,breeze-dark,hicolor/' "${ICON_ROOT}/Papirus-Dark/index.theme"
fi

# Switch default Papirus blue folder symlinks to Arctic Cyan (`folder-cyan*`, `user-cyan*`)
# to match the SealArctic modern desktop accent (#38bdf8)
SEAL_FOLDER_COLOR="${SEAL_FOLDER_COLOR:-cyan}"
if [ -n "${SEAL_FOLDER_COLOR}" ] && [ "${SEAL_FOLDER_COLOR}" != "blue" ]; then
    echo "==> Applying Papirus '${SEAL_FOLDER_COLOR}' folder palette..."
    for _pdir in "${ICON_ROOT}/Papirus"/*/places; do
        [ -d "${_pdir}" ] || continue
        for _lnk in "${_pdir}"/*.svg; do
            [ -L "${_lnk}" ] || continue
            _tgt="$(readlink "${_lnk}")"
            case "${_tgt}" in
                *-blue-*.svg|*-blue.svg)
                    _new_tgt="$(printf '%s' "${_tgt}" | sed "s/-blue/-${SEAL_FOLDER_COLOR}/")"
                    if [ -e "${_pdir}/${_new_tgt}" ]; then
                        ln -sfn "${_new_tgt}" "${_lnk}"
                    fi
                    ;;
            esac
        done
    done
fi

# Mirror symlinks into /opt/kf6/share/icons so all KF6/Plasma 6 components find Papirus directly
if [ -d "${DESTDIR}/opt/kf6/share" ]; then
    mkdir -p "${DESTDIR}/opt/kf6/share/icons"
    ln -sfn "${PREFIX}/share/icons/Papirus" "${DESTDIR}/opt/kf6/share/icons/Papirus"
    ln -sfn "${PREFIX}/share/icons/Papirus-Dark" "${DESTDIR}/opt/kf6/share/icons/Papirus-Dark"
fi

if command -v gtk-update-icon-cache >/dev/null 2>&1; then
    gtk-update-icon-cache -f -t "${ICON_ROOT}/Papirus" >/dev/null 2>&1 || true
    gtk-update-icon-cache -f -t "${ICON_ROOT}/Papirus-Dark" >/dev/null 2>&1 || true
fi

echo "==> Installed Papirus + Papirus-Dark (${SEAL_FOLDER_COLOR} folders) icon themes to ${ICON_ROOT}"
__LFS_AIO_EOF__
    chmod 755 "${_ees_dst}/lfs-pkg/papirus-icons.sh"
    mkdir -p "${_ees_dst}/lfs-pkg"
    cat > "${_ees_dst}/lfs-pkg/modern-desktop.sh" << '__LFS_AIO_EOF__'
#!/bin/sh
# Install Seal Linux Modern Desktop Typography, Cursors, GTK3/4 Dark Styling,
# Translucent Blurred Konsole Profile, Unified-Header Dolphin, & Modern Prompt:
#   - Inter v4.1 UI Font + JetBrains Mono v2.304 Monospace + Noto Color Emoji
#   - Subpixel RGB FreeType fontconfig (/etc/fonts/local.conf)
#   - Bibata-Modern-Ice v2.0.7 smooth cursor theme
#   - Seamless GTK3 & GTK4 Breeze-Dark + Papirus-Dark + Inter + Bibata config
#   - Konsole SealArctic blurred glass profile + modern 2-line cyan prompt
#
# Usage:
#   sh lfs-pkg/modern-desktop.sh
#   sudo DESTDIR=/mnt/lfs sh lfs-pkg/modern-desktop.sh

set -eu

DESTDIR="${DESTDIR:-}"
PREFIX="${PREFIX:-/usr}"
INTER_VER="${INTER_VER:-4.1}"
JBM_VER="${JBM_VER:-2.304}"
BIBATA_VER="${BIBATA_VER:-2.0.7}"
EMOJI_TAG="${EMOJI_TAG:-v2.051}"

INTER_URL="https://github.com/rsms/inter/releases/download/v${INTER_VER}/Inter-${INTER_VER}.zip"
JBM_URL="https://github.com/JetBrains/JetBrainsMono/releases/download/v${JBM_VER}/JetBrainsMono-${JBM_VER}.zip"
BIBATA_URL="https://github.com/ful1e5/Bibata_Cursor/releases/download/v${BIBATA_VER}/Bibata-Modern-Ice.tar.xz"
EMOJI_URL="https://github.com/googlefonts/noto-emoji/raw/${EMOJI_TAG}/fonts/NotoColorEmoji.ttf"
DRY_RUN="${DRY_RUN:-0}"

for arg in "$@"; do
    case "${arg}" in
        --dry-run) DRY_RUN=1 ;;
        -h|--help)
            echo "Usage: [DESTDIR=/mnt/lfs] sh $0 [--dry-run]"
            exit 0
            ;;
    esac
done

log() { printf '==> [modern-desktop] %s\n' "$*"; }

if [ "${DRY_RUN}" = "1" ]; then
    log "DRY-RUN: would install Inter ${INTER_VER}, JetBrains Mono ${JBM_VER}, Noto Color Emoji, Bibata-Modern-Ice ${BIBATA_VER}, fontconfig, GTK3/4, Konsole & Dolphin modern configs -> ${DESTDIR}${PREFIX}"
    exit 0
fi

TMP_MD="$(mktemp -d /tmp/seal-modern.XXXXXX)"
trap 'rm -rf "${TMP_MD}"' EXIT INT TERM

fetch() {
    if command -v curl >/dev/null 2>&1; then
        curl -fL --retry 3 -o "$2" "$1"
    else
        wget -T 30 -t 3 -O "$2" "$1"
    fi
}

# 1. Modern Crisp Fonts: Inter + JetBrains Mono + Noto Color Emoji
FONT_ROOT="${DESTDIR}${PREFIX}/share/fonts"
install -vdm755 "${FONT_ROOT}/inter" "${FONT_ROOT}/jetbrains-mono" "${FONT_ROOT}/noto" "${DESTDIR}/etc/fonts"

log "Installing Inter v${INTER_VER} UI font family..."
fetch "${INTER_URL}" "${TMP_MD}/inter.zip"
python3 - "${TMP_MD}/inter.zip" "${FONT_ROOT}/inter" << 'PYEOF'
import os, sys, zipfile
zpath, outdir = sys.argv[1], sys.argv[2]
with zipfile.ZipFile(zpath) as zf:
    for info in zf.infolist():
        if info.is_dir():
            continue
        base = os.path.basename(info.filename)
        # Extract static Inter-*.ttf / extras/ttf/Inter-*.ttf + InterVariable*.ttf
        if base.endswith(".ttf") and (base.startswith("Inter-") or base.startswith("InterVariable")):
            with zf.open(info) as src, open(os.path.join(outdir, base), "wb") as dst:
                dst.write(src.read())
PYEOF

log "Installing JetBrains Mono v${JBM_VER} monospace font family..."
fetch "${JBM_URL}" "${TMP_MD}/jbm.zip"
python3 - "${TMP_MD}/jbm.zip" "${FONT_ROOT}/jetbrains-mono" << 'PYEOF'
import os, sys, zipfile
zpath, outdir = sys.argv[1], sys.argv[2]
with zipfile.ZipFile(zpath) as zf:
    for info in zf.infolist():
        if info.is_dir():
            continue
        base = os.path.basename(info.filename)
        if "/ttf/" in info.filename and base.startswith("JetBrainsMono-") and base.endswith(".ttf"):
            with zf.open(info) as src, open(os.path.join(outdir, base), "wb") as dst:
                dst.write(src.read())
PYEOF

log "Installing Noto Color Emoji..."
if [ -f /usr/share/fonts/truetype/noto/NotoColorEmoji.ttf ] && [ -n "${DESTDIR}" ]; then
    cp -f /usr/share/fonts/truetype/noto/NotoColorEmoji.ttf "${FONT_ROOT}/noto/NotoColorEmoji.ttf"
else
    fetch "${EMOJI_URL}" "${FONT_ROOT}/noto/NotoColorEmoji.ttf" || true
fi

# Write crisp modern FreeType subpixel + slight-hinting + emoji fontconfig
cat > "${DESTDIR}/etc/fonts/local.conf" << 'EOF'
<?xml version="1.0"?>
<!DOCTYPE fontconfig SYSTEM "urn:fontconfig:fonts.dtd">
<fontconfig>
  <match target="font">
    <edit name="antialias" mode="assign"><bool>true</bool></edit>
    <edit name="hinting" mode="assign"><bool>true</bool></edit>
    <edit name="hintstyle" mode="assign"><const>hintslight</const></edit>
    <edit name="rgba" mode="assign"><const>rgb</const></edit>
    <edit name="lcdfilter" mode="assign"><const>lcddefault</const></edit>
    <edit name="embeddedbitmap" mode="assign"><bool>false</bool></edit>
  </match>

  <match target="font">
    <test name="family" compare="eq"><string>Noto Color Emoji</string></test>
    <edit name="embeddedbitmap" mode="assign"><bool>true</bool></edit>
    <edit name="scalable" mode="assign"><bool>true</bool></edit>
  </match>

  <alias>
    <family>system-ui</family>
    <prefer>
      <family>Inter</family>
      <family>Noto Color Emoji</family>
    </prefer>
  </alias>
  <alias>
    <family>sans-serif</family>
    <prefer>
      <family>Inter</family>
      <family>Noto Color Emoji</family>
    </prefer>
  </alias>
  <alias>
    <family>serif</family>
    <prefer>
      <family>Inter</family>
      <family>Noto Color Emoji</family>
    </prefer>
  </alias>
  <alias>
    <family>monospace</family>
    <prefer>
      <family>JetBrains Mono</family>
      <family>Noto Color Emoji</family>
    </prefer>
  </alias>
</fontconfig>
EOF

# Rebuild fontconfig cache (inside chroot if DESTDIR is mounted, else directly)
if [ -z "${DESTDIR}" ] && command -v fc-cache >/dev/null 2>&1; then
    fc-cache -fv >/dev/null 2>&1 || true
elif [ -n "${DESTDIR}" ] && [ -x "${DESTDIR}/usr/bin/fc-cache" ]; then
    chroot "${DESTDIR}" /usr/bin/fc-cache -fv >/dev/null 2>&1 || true
fi

# 2. Modern Smooth Cursor Theme: Bibata-Modern-Ice
log "Installing Bibata-Modern-Ice v${BIBATA_VER} cursor theme..."
ICON_ROOT="${DESTDIR}${PREFIX}/share/icons"
install -vdm755 "${ICON_ROOT}" "${ICON_ROOT}/default"
fetch "${BIBATA_URL}" "${TMP_MD}/bibata.tar.xz"
rm -rf "${ICON_ROOT}/Bibata-Modern-Ice"
tar -xf "${TMP_MD}/bibata.tar.xz" -C "${ICON_ROOT}"

cat > "${ICON_ROOT}/default/index.theme" << 'EOF'
[Icon Theme]
Name=Default
Comment=Seal Linux Default Cursor Theme
Inherits=Bibata-Modern-Ice
EOF

if [ -d "${DESTDIR}/opt/kf6/share" ]; then
    mkdir -p "${DESTDIR}/opt/kf6/share/icons"
    ln -sfn "${PREFIX}/share/icons/Bibata-Modern-Ice" "${DESTDIR}/opt/kf6/share/icons/Bibata-Modern-Ice"
fi

# 3. Seamless GTK3 & GTK4 Dark Theme + Papirus-Dark + Inter + Bibata
if [ -d "${DESTDIR}/opt/kf6/share/themes" ]; then
    install -vdm755 "${DESTDIR}${PREFIX}/share/themes"
    for _th in Breeze Breeze-Dark; do
        if [ -d "${DESTDIR}/opt/kf6/share/themes/${_th}" ] && [ ! -e "${DESTDIR}${PREFIX}/share/themes/${_th}" ]; then
            ln -sfn "/opt/kf6/share/themes/${_th}" "${DESTDIR}${PREFIX}/share/themes/${_th}"
        fi
    done
fi

for _gtk_dir in \
    "${DESTDIR}/etc/gtk-3.0" \
    "${DESTDIR}/etc/gtk-4.0" \
    "${DESTDIR}/etc/skel/.config/gtk-3.0" \
    "${DESTDIR}/etc/skel/.config/gtk-4.0"; do
    install -vdm755 "${_gtk_dir}"
    cat > "${_gtk_dir}/settings.ini" << 'EOF'
[Settings]
gtk-application-prefer-dark-theme=1
gtk-theme-name=Breeze-Dark
gtk-icon-theme-name=Papirus-Dark
gtk-font-name=Inter 10
gtk-cursor-theme-name=Bibata-Modern-Ice
gtk-cursor-theme-size=24
gtk-enable-animations=1
EOF
done

# 4. Modern Translucent Blurred Konsole Profile & Unified-Header Dolphin
for _kshare in "${DESTDIR}${PREFIX}/share/konsole" "${DESTDIR}/opt/kf6/share/konsole" "${DESTDIR}/etc/skel/.local/share/konsole"; do
    install -vdm755 "${_kshare}"
    cat > "${_kshare}/SealArctic.colorscheme" << 'EOF'
[Background]
Color=11,16,26

[BackgroundFaint]
Color=11,16,26

[BackgroundIntense]
Color=17,24,39

[Color0]
Color=21,29,43

[Color0Faint]
Color=15,23,42

[Color0Intense]
Color=100,116,139

[Color1]
Color=248,113,113

[Color1Faint]
Color=220,38,38

[Color1Intense]
Color=252,165,165

[Color2]
Color=52,211,153

[Color2Faint]
Color=16,185,129

[Color2Intense]
Color=110,231,183

[Color3]
Color=251,191,36

[Color3Faint]
Color=217,119,6

[Color3Intense]
Color=253,224,71

[Color4]
Color=56,189,248

[Color4Faint]
Color=2,132,199

[Color4Intense]
Color=125,211,252

[Color5]
Color=192,132,252

[Color5Faint]
Color=147,51,234

[Color5Intense]
Color=216,180,254

[Color6]
Color=34,211,238

[Color6Faint]
Color=8,145,178

[Color6Intense]
Color=103,232,249

[Color7]
Color=226,232,240

[Color7Faint]
Color=148,163,184

[Color7Intense]
Color=248,250,252

[Foreground]
Color=230,237,243

[ForegroundFaint]
Color=148,163,184

[ForegroundIntense]
Color=248,250,252

[General]
Anchor=0.5,0.5
Blur=true
ColorRandomization=false
Description=Seal Arctic Glass
FillStyle=Tile
Opacity=0.88
Wallpaper=
WallpaperFlipType=NoFlip
WallpaperOpacity=1
EOF

    cat > "${_kshare}/SealArctic.profile" << 'EOF'
[Appearance]
ColorScheme=SealArctic
Font=JetBrains Mono,10.5,-1,5,400,0,0,0,0,0,0,0,0,0,1
LineSpacing=1
UseFontLineCharacters=true

[Cursor Options]
BlinkingCursorEnabled=true
CursorShape=0
UseCustomCursorColor=true
CustomCursorColor=56,189,248
CustomCursorTextColor=11,16,26

[General]
Command=/bin/bash
Name=Seal Arctic
Parent=FALLBACK/
TerminalColumns=110
TerminalMargin=12
TerminalRows=30

[Interaction Options]
OpenLinksByDirectClickEnabled=true

[Scrolling]
HistoryMode=1
HistorySize=10000
ScrollBarPosition=2
EOF
done

for _xdg in "${DESTDIR}/etc/xdg" "${DESTDIR}/opt/kf6/etc/xdg" "${DESTDIR}/etc/skel/.config"; do
    install -vdm755 "${_xdg}"
    cat > "${_xdg}/konsolerc" << 'EOF'
[Desktop Entry]
DefaultProfile=SealArctic.profile

[KonsoleWindow]
ShowMenuBarByDefault=false
RememberWindowSize=true

[MainWindow]
MenuBar=Disabled
ToolBarsMovable=Disabled

[TabBar]
TabBarVisibility=ShowTabBarWhenNeeded
TabBarPosition=Top
EOF

    cat > "${_xdg}/dolphinrc" << 'EOF'
[General]
ShowFullPath=false
EditableUrl=false
ShowZoomSlider=false

[MainWindow]
MenuBar=Disabled
ToolBarsMovable=Disabled

[IconsMode]
IconSize=64
PreviewSize=64
EOF
done

# 5. Sleek Modern Bash Prompt & Color Aliases
install -vdm755 "${DESTDIR}/etc/profile.d"
cat > "${DESTDIR}/etc/profile.d/95-seal-modern-prompt.sh" << 'EOF'
# Seal Linux modern interactive shell prompt & color aliases
case "$-" in
    *i*)
        alias ls='ls --color=auto'
        alias ll='ls -lah --color=auto'
        alias grep='grep --color=auto'
        PS1='\[\e[38;2;56;189;248m\]╭─\[\e[0m\] \[\e[1;38;2;230;237;243m\]\u\[\e[38;2;148;163;184m\]@\[\e[38;2;56;189;248m\]\h\[\e[0m\] \[\e[38;2;125;211;252m\]\w\[\e[0m\]\n\[\e[38;2;56;189;248m\]╰─❯\[\e[0m\] '
        ;;
esac
EOF
chmod 644 "${DESTDIR}/etc/profile.d/95-seal-modern-prompt.sh"

cat > "${DESTDIR}/etc/skel/.bashrc" << 'EOF'
# Seal Linux ~/.bashrc
[ -f /etc/profile ] && . /etc/profile
for _f in /etc/profile.d/*.sh; do
    [ -r "${_f}" ] && . "${_f}"
done
unset _f
EOF

if [ -d "${DESTDIR}/home/seal" ]; then
    install -vdm755 "${DESTDIR}/home/seal/.config/gtk-3.0" "${DESTDIR}/home/seal/.config/gtk-4.0" "${DESTDIR}/home/seal/.local/share/konsole"
    cp -f "${DESTDIR}/etc/skel/.config/gtk-3.0/settings.ini" "${DESTDIR}/home/seal/.config/gtk-3.0/settings.ini"
    cp -f "${DESTDIR}/etc/skel/.config/gtk-4.0/settings.ini" "${DESTDIR}/home/seal/.config/gtk-4.0/settings.ini"
    cp -f "${DESTDIR}${PREFIX}/share/konsole/SealArctic.colorscheme" "${DESTDIR}/home/seal/.local/share/konsole/SealArctic.colorscheme"
    cp -f "${DESTDIR}${PREFIX}/share/konsole/SealArctic.profile" "${DESTDIR}/home/seal/.local/share/konsole/SealArctic.profile"
    cp -f "${DESTDIR}/etc/skel/.bashrc" "${DESTDIR}/home/seal/.bashrc"
    if [ -n "${DESTDIR}" ]; then
        chroot "${DESTDIR}" chown -R seal:seal /home/seal 2>/dev/null || chown -R 1000:1000 "${DESTDIR}/home/seal" 2>/dev/null || true
    fi
fi

log "Modern desktop fonts, Bibata cursors, GTK3/4, Konsole & Dolphin styling installed."
__LFS_AIO_EOF__
    chmod 755 "${_ees_dst}/lfs-pkg/modern-desktop.sh"
    mkdir -p "${_ees_dst}/lfs-pkg"
    cat > "${_ees_dst}/lfs-pkg/xorg-fallback-drivers.sh" << '__LFS_AIO_EOF__'
#!/bin/sh
# Install universal Xorg fallback drivers (xf86-video-fbdev + xf86-video-vesa)
# and Seal Linux automatic KMS Wayland / X11 Framebuffer session selector
# (/usr/libexec/seal-display-init) so Seal Linux boots into graphical KDE Plasma 6
# even with `nomodeset`, legacy VESA BIOS, or non-KMS VM display adapters.
#
# Usage:
#   sh lfs-pkg/xorg-fallback-drivers.sh             # Run inside LFS chroot (compiles drivers + installs service)
#   DESTDIR=/mnt/lfs sh lfs-pkg/xorg-fallback-drivers.sh --scripts-only

set -eu

DESTDIR="${DESTDIR:-}"
PREFIX="${PREFIX:-/usr}"
FBDEV_VER="${FBDEV_VER:-0.5.1}"
VESA_VER="${VESA_VER:-2.6.0}"
XORG_DRV_URL="https://www.x.org/archive/individual/driver"
SCRIPTS_ONLY=0
DRY_RUN=0

for arg in "$@"; do
    case "${arg}" in
        --scripts-only) SCRIPTS_ONLY=1 ;;
        --dry-run)      DRY_RUN=1 ;;
        -h|--help)
            echo "Usage: $0 [--scripts-only] [--dry-run]"
            exit 0
            ;;
    esac
done

log() { printf '==> [display-fallback] %s\n' "$*"; }

if [ "${DRY_RUN}" = "1" ]; then
    log "DRY-RUN: would build xf86-video-fbdev-${FBDEV_VER} + xf86-video-vesa-${VESA_VER} and install /usr/libexec/seal-display-init"
    exit 0
fi

# 1. Build xf86-video-fbdev and xf86-video-vesa when running inside target environment
if [ "${SCRIPTS_ONLY}" = "0" ] && [ -z "${DESTDIR}" ] && pkg-config --exists xorg-server 2>/dev/null; then
    TMP_XDRV="$(mktemp -d /tmp/seal-xdrv.XXXXXX)"
    trap 'rm -rf "${TMP_XDRV}"' EXIT INT TERM

    for _pkg in "xf86-video-fbdev-${FBDEV_VER}" "xf86-video-vesa-${VESA_VER}"; do
        log "Building ${_pkg}..."
        curl -fL --retry 3 -o "${TMP_XDRV}/${_pkg}.tar.xz" "${XORG_DRV_URL}/${_pkg}.tar.xz"
        tar -xf "${TMP_XDRV}/${_pkg}.tar.xz" -C "${TMP_XDRV}"
        (
            cd "${TMP_XDRV}/${_pkg}"
            ./configure --prefix="${PREFIX}" --sysconfdir=/etc --localstatedir=/var --disable-static
            make -j"$(nproc 2>/dev/null || echo 2)"
            make install
        )
    done
    rm -f "${PREFIX}/lib/xorg/modules/drivers"/*.la 2>/dev/null || true
fi

# 2. Install /usr/libexec/seal-display-init + systemd sddm drop-in + X11 fallback profile hook
install -vdm755 \
    "${DESTDIR}${PREFIX}/libexec" \
    "${DESTDIR}/etc/systemd/system/sddm.service.d" \
    "${DESTDIR}/etc/profile.d" \
    "${DESTDIR}/etc/X11/xorg.conf.d" \
    "${DESTDIR}/etc/environment.d"

cat > "${DESTDIR}${PREFIX}/libexec/seal-display-init" << 'EOF'
#!/bin/sh
# Seal Linux Universal Display Session Initializer (runs before sddm.service)
# - Uses native KDE Plasma 6 Wayland (`Session=plasma`) whenever a KMS/DRM GPU (/dev/dri/card*) is active.
# - Automatically switches to KDE Plasma 6 X11 (`Session=plasmax11`) over fbdev/vesa + LLVMpipe software GL
#   when `nomodeset` / `seal.x11=1` is passed or no KMS driver bound (e.g. legacy VESA, non-KMS hypervisor VGA).

set -u

SDDM_CFG="/etc/sddm.conf.d/10-plasma-wayland.conf"
XORG_FB_CFG="/etc/X11/xorg.conf.d/90-seal-fallback.conf"
ENV_FALLBACK="/etc/environment.d/90-seal-x11-fallback.conf"
ENV_VMCURSOR="/etc/environment.d/20-seal-vm-cursor.conf"
FLAG_FALLBACK="/run/seal-x11-fallback"

CMDLINE="$(cat /proc/cmdline 2>/dev/null || true)"
FORCE_X11=0
case " ${CMDLINE} " in
    *" seal.x11=1 "*)
        FORCE_X11=1
        ;;
esac

if [ "${FORCE_X11}" = "0" ]; then
    command -v udevadm >/dev/null 2>&1 && udevadm settle --timeout=5 >/dev/null 2>&1 || true
    _w=0
    while [ "${_w}" -lt 8 ]; do
        if [ -e /dev/dri/card0 ] || [ -e /dev/dri/card1 ]; then
            break
        fi
        sleep 0.5 2>/dev/null || sleep 1
        _w=$((_w + 1))
    done
fi

HAS_DRI=0
if [ -e /dev/dri/card0 ] || [ -e /dev/dri/card1 ]; then
    HAS_DRI=1
fi

mkdir -p /etc/sddm.conf.d /etc/X11/xorg.conf.d /etc/environment.d /run

if [ "${HAS_DRI}" = "1" ] && [ "${FORCE_X11}" = "0" ]; then
    # Native KMS/DRM path -> Plasma 6 Wayland
    rm -f "${XORG_FB_CFG}" "${ENV_FALLBACK}" "${FLAG_FALLBACK}"
    if [ -f "${SDDM_CFG}" ]; then
        sed -i 's/^Session=.*/Session=plasma/' "${SDDM_CFG}"
    fi
    # Ensure hardware cursor planes never vanish on VirtualBox / VMware KMS drivers
    _drv="$(readlink /sys/class/drm/card0/device/driver 2>/dev/null || true)"
    case "${_drv}" in
        *vboxvideo*|*vmwgfx*)
            printf 'KWIN_FORCE_SW_CURSOR=1\n' > "${ENV_VMCURSOR}"
            ;;
        *)
            rm -f "${ENV_VMCURSOR}"
            ;;
    esac
    echo "seal-display-init: KMS GPU detected (${_drv:-drm}) -> Plasma Wayland"
else
    # Universal Framebuffer / VESA Fallback path -> Plasma 6 X11 + software OpenGL
    rm -f "${ENV_VMCURSOR}"
    touch "${FLAG_FALLBACK}"
    if [ -f "${SDDM_CFG}" ]; then
        sed -i 's/^Session=.*/Session=plasmax11/' "${SDDM_CFG}"
    fi
    cat > "${ENV_FALLBACK}" << 'ENVEOF'
LIBGL_ALWAYS_SOFTWARE=1
QT_XCB_FORCE_SOFTWARE_OPENGL=1
KWIN_COMPOSE=Q
ENVEOF
    if [ -e /dev/fb0 ]; then
        cat > "${XORG_FB_CFG}" << 'XEOF'
Section "Device"
    Identifier "SealLinuxFBDev"
    Driver     "fbdev"
    Option     "fbdev" "/dev/fb0"
    Option     "ShadowFB" "true"
EndSection
XEOF
        echo "seal-display-init: No KMS GPU (force_x11=${FORCE_X11}); using /dev/fb0 fbdev -> Plasma X11"
    else
        cat > "${XORG_FB_CFG}" << 'XEOF'
Section "Device"
    Identifier "SealLinuxVESA"
    Driver     "vesa"
    Option     "ShadowFB" "true"
EndSection
XEOF
        echo "seal-display-init: No KMS GPU or /dev/fb0; using VESA -> Plasma X11"
    fi
fi
exit 0
EOF
chmod 755 "${DESTDIR}${PREFIX}/libexec/seal-display-init"

cat > "${DESTDIR}/etc/profile.d/90-seal-display-env.sh" << 'EOF'
# Export software OpenGL automatically when booted in Safe Graphics / Framebuffer X11 fallback mode
if [ -f /run/seal-x11-fallback ]; then
    export LIBGL_ALWAYS_SOFTWARE=1
    export QT_XCB_FORCE_SOFTWARE_OPENGL=1
    export KWIN_COMPOSE=Q
fi
EOF
chmod 644 "${DESTDIR}/etc/profile.d/90-seal-display-env.sh"

cat > "${DESTDIR}/etc/systemd/system/sddm.service.d/10-seal-display-init.conf" << 'EOF'
[Service]
ExecStartPre=+/usr/libexec/seal-display-init
EOF
chmod 644 "${DESTDIR}/etc/systemd/system/sddm.service.d/10-seal-display-init.conf"

# Guard vmwgfx module so it loads on real VMware Workstation/Fusion/ESXi, while leaving
# simpledrm (/dev/dri/card0) intact when QEMU/KVM emulates legacy SVGA2 (`-vga vmware`)
install -vdm755 "${DESTDIR}/etc/modprobe.d"
cat > "${DESTDIR}/etc/modprobe.d/seal-vmwgfx.conf" << 'EOF'
install vmwgfx /bin/sh -c 'grep -qi vmware /sys/class/dmi/id/sys_vendor /sys/class/dmi/id/product_name 2>/dev/null && exec /sbin/modprobe --ignore-install vmwgfx $CMDLINE_OPTS || exit 0'
EOF
chmod 644 "${DESTDIR}/etc/modprobe.d/seal-vmwgfx.conf"

log "Installed universal display fallback (/usr/libexec/seal-display-init + vmwgfx DMI guard + sddm drop-in)."
__LFS_AIO_EOF__
    chmod 755 "${_ees_dst}/lfs-pkg/xorg-fallback-drivers.sh"
    mkdir -p "${_ees_dst}/lfs-pkg"
    cat > "${_ees_dst}/lfs-pkg/seal-system-tune.sh" << '__LFS_AIO_EOF__'
#!/bin/sh
# Install Seal Linux OS-Level Performance & Clean Boot Tuning:
#   - Automatic zstd-compressed ZRAM swap (50% of RAM, priority 100) via seal-zram.service
#   - Modern desktop sysctl tuning (ZRAM swappiness, high inotify watches, fq qdisc)
#   - Clean VM/desktop systemd boot (skip power-profiles-daemon when cpufreq is absent)
#
# Usage:
#   sh lfs-pkg/seal-system-tune.sh
#   sudo DESTDIR=/mnt/lfs sh lfs-pkg/seal-system-tune.sh

set -eu

DESTDIR="${DESTDIR:-}"
PREFIX="${PREFIX:-/usr}"
DRY_RUN="${DRY_RUN:-0}"

for arg in "$@"; do
    case "${arg}" in
        --dry-run) DRY_RUN=1 ;;
        -h|--help)
            echo "Usage: [DESTDIR=/mnt/lfs] sh $0 [--dry-run]"
            exit 0
            ;;
    esac
done

log() { printf '==> [system-tune] %s\n' "$*"; }

if [ "${DRY_RUN}" = "1" ]; then
    log "DRY-RUN: would install seal-zram.service, /etc/sysctl.d/99-seal-modern.conf, and power-profiles-daemon cpufreq guard -> ${DESTDIR}"
    exit 0
fi

install -vdm755 \
    "${DESTDIR}${PREFIX}/libexec" \
    "${DESTDIR}/etc/systemd/system" \
    "${DESTDIR}/etc/systemd/system/multi-user.target.wants" \
    "${DESTDIR}/etc/systemd/system/power-profiles-daemon.service.d" \
    "${DESTDIR}/etc/sysctl.d"

# 1. ZRAM zstd compressed swap initializer (50% of physical RAM, capped at 8 GiB)
cat > "${DESTDIR}${PREFIX}/libexec/seal-zram-init" << 'EOF'
#!/bin/sh
set -eu

[ -e /dev/zram0 ] || modprobe zram num_devices=1 2>/dev/null || exit 0
[ -e /dev/zram0 ] || exit 0

# Skip if zram0 is already active as swap
if grep -q '^/dev/zram0 ' /proc/swaps 2>/dev/null; then
    exit 0
fi

MEM_KB="$(awk '/^MemTotal:/ {print $2; exit}' /proc/meminfo 2>/dev/null || echo 0)"
[ "${MEM_KB}" -gt 524288 ] || exit 0

# 50% of RAM in bytes, capped at 8 GiB
ZRAM_BYTES="$((MEM_KB * 512))"
MAX_BYTES="$((8 * 1024 * 1024 * 1024))"
[ "${ZRAM_BYTES}" -gt "${MAX_BYTES}" ] && ZRAM_BYTES="${MAX_BYTES}"

echo 1 > /sys/block/zram0/reset 2>/dev/null || true
if grep -q 'zstd' /sys/block/zram0/comp_algorithm 2>/dev/null; then
    echo zstd > /sys/block/zram0/comp_algorithm 2>/dev/null || true
fi
echo "${ZRAM_BYTES}" > /sys/block/zram0/disksize
mkswap -L SEAL_ZRAM /dev/zram0 >/dev/null
swapon -p 100 /dev/zram0
echo "seal-zram-init: enabled $((ZRAM_BYTES / 1048576)) MiB zstd ZRAM swap"
EOF
chmod 755 "${DESTDIR}${PREFIX}/libexec/seal-zram-init"

cat > "${DESTDIR}/etc/systemd/system/seal-zram.service" << 'EOF'
[Unit]
Description=Seal Linux Compressed ZRAM Swap (zstd)
After=local-fs.target

[Service]
Type=oneshot
RemainAfterExit=yes
ExecStart=/usr/libexec/seal-zram-init

[Install]
WantedBy=multi-user.target
EOF
ln -sfn /etc/systemd/system/seal-zram.service "${DESTDIR}/etc/systemd/system/multi-user.target.wants/seal-zram.service"

# 2. Modern Desktop Sysctl Tuning (ZRAM-optimized memory + high inotify watches + fq pacing)
cat > "${DESTDIR}/etc/sysctl.d/99-seal-modern.conf" << 'EOF'
# Seal Linux 1.0 modern desktop performance tuning
vm.swappiness = 180
vm.vfs_cache_pressure = 50
vm.page-cluster = 0
fs.inotify.max_user_watches = 524288
fs.inotify.max_user_instances = 1024
net.core.default_qdisc = fq
kernel.sysrq = 1
EOF

# 3. Clean systemd boot: only launch power-profiles-daemon when CPU frequency scaling exists
cat > "${DESTDIR}/etc/systemd/system/power-profiles-daemon.service.d/10-seal-condition.conf" << 'EOF'
[Unit]
ConditionPathExistsGlob=/sys/devices/system/cpu/cpufreq/policy*
EOF

log "Installed ZRAM swap service, modern sysctl tuning, and clean systemd boot guards."
__LFS_AIO_EOF__
    chmod 755 "${_ees_dst}/lfs-pkg/seal-system-tune.sh"
    mkdir -p "${_ees_dst}/lfs-pkg"
    cat > "${_ees_dst}/lfs-pkg/wifi-firmware.sh" << '__LFS_AIO_EOF__'
#!/bin/sh
# Install official Linux Wi-Fi, Bluetooth, & bare-metal GPU hardware firmware + wireless-regdb
# into ${DESTDIR}/usr/lib/firmware for Seal Linux.
#
# Installs:
#   - wireless-regdb (regulatory.db + regulatory.db.p7s)
#   - Wi-Fi & Bluetooth firmware from linux-firmware (Intel iwlwifi/ibt,
#     Realtek rtw88/rtw89/rtlwifi/rtl_bt, Qualcomm ath10k/ath11k/ath12k/qca,
#     MediaTek mediatek/mt76, Broadcom brcm)
#   - Bare-metal GPU KMS/GSP firmware (AMD amdgpu/radeon, Intel i915/xe, NVIDIA nvidia)
#
# Usage:
#   sh lfs-pkg/wifi-firmware.sh [--all] [--no-gpu] [--dry-run]
#   sudo DESTDIR=/mnt/lfs sh lfs-pkg/wifi-firmware.sh

set -eu

DESTDIR="${DESTDIR:-}"
FW_DIR="${DESTDIR}/usr/lib/firmware"
REGDB_VER="${REGDB_VER:-2026.09.03}"
LFW_VER="${LFW_VER:-20261019}"
REGDB_URL="https://mirrors.edge.kernel.org/pub/software/network/wireless-regdb/wireless-regdb-${REGDB_VER}.tar.xz"
LFW_URL="https://mirrors.edge.kernel.org/pub/linux/kernel/firmware/linux-firmware-${LFW_VER}.tar.xz"
ALL_FIRMWARE=0
WITH_GPU_FW="${WITH_GPU_FW:-1}"
DRY_RUN="${DRY_RUN:-0}"

while [ $# -gt 0 ]; do
    case "$1" in
        --all)     ALL_FIRMWARE=1; shift ;;
        --no-gpu)  WITH_GPU_FW=0; shift ;;
        --dry-run) DRY_RUN=1; shift ;;
        -h|--help)
            echo "Usage: [DESTDIR=/mnt/lfs] sh wifi-firmware.sh [--all] [--no-gpu] [--dry-run]"
            exit 0
            ;;
        *)
            echo "error: unknown option '$1'" >&2
            exit 2
            ;;
    esac
done

log() { printf '==> [hw-fw] %s\n' "$*"; }

if [ "${DRY_RUN}" = "1" ]; then
    log "DRY-RUN: would install wireless-regdb ${REGDB_VER} + linux-firmware ${LFW_VER} (all=${ALL_FIRMWARE}, gpu=${WITH_GPU_FW}) -> ${FW_DIR}"
    exit 0
fi

TMPDIR_FW="$(mktemp -d /tmp/seal-wifi-fw.XXXXXX)"
cleanup() { rm -rf "${TMPDIR_FW}"; }
trap cleanup EXIT INT TERM

mkdir -p "${FW_DIR}"

fetch_file() {
    _url="$1"
    _out="$2"
    if command -v curl >/dev/null 2>&1; then
        curl -fL --retry 3 -o "${_out}" "${_url}"
    elif command -v wget >/dev/null 2>&1; then
        wget -T 30 -t 3 -O "${_out}" "${_url}"
    else
        echo "error: neither curl nor wget found" >&2
        exit 1
    fi
}

log "Downloading wireless-regdb-${REGDB_VER}..."
fetch_file "${REGDB_URL}" "${TMPDIR_FW}/regdb.tar.xz"
tar -xf "${TMPDIR_FW}/regdb.tar.xz" -C "${TMPDIR_FW}"
install -vm644 "${TMPDIR_FW}/wireless-regdb-${REGDB_VER}/regulatory.db" "${FW_DIR}/regulatory.db"
install -vm644 "${TMPDIR_FW}/wireless-regdb-${REGDB_VER}/regulatory.db.p7s" "${FW_DIR}/regulatory.db.p7s"

LFW_TAR="${TMPDIR_FW}/linux-firmware.tar.xz"
if [ -n "${DESTDIR}" ] && [ -s "${DESTDIR}/sources/linux-firmware-${LFW_VER}.tar.xz" ]; then
    log "Using cached ${DESTDIR}/sources/linux-firmware-${LFW_VER}.tar.xz..."
    LFW_TAR="${DESTDIR}/sources/linux-firmware-${LFW_VER}.tar.xz"
elif [ -s "/var/tmp/linux-firmware-${LFW_VER}.tar.xz" ]; then
    log "Using cached /var/tmp/linux-firmware-${LFW_VER}.tar.xz..."
    LFW_TAR="/var/tmp/linux-firmware-${LFW_VER}.tar.xz"
else
    log "Downloading linux-firmware-${LFW_VER} (Wi-Fi, Bluetooth & GPU hardware blobs)..."
    fetch_file "${LFW_URL}" "/var/tmp/linux-firmware-${LFW_VER}.tar.xz"
    LFW_TAR="/var/tmp/linux-firmware-${LFW_VER}.tar.xz"
fi

if [ "${ALL_FIRMWARE}" = "1" ]; then
    log "Extracting full linux-firmware archive -> ${FW_DIR}..."
    tar -xf "${LFW_TAR}" --strip-components=1 -C "${FW_DIR}"
else
    log "Extracting Wi-Fi, Bluetooth & GPU (gpu=${WITH_GPU_FW}) firmware subsets -> ${FW_DIR}..."
    _prefix="linux-firmware-${LFW_VER}"
    if [ "${WITH_GPU_FW}" = "1" ]; then
        tar -xf "${LFW_TAR}" -C "${TMPDIR_FW}" --wildcards --no-anchored \
            "${_prefix}/iwlwifi*" \
            "${_prefix}/intel/ibt*" \
            "${_prefix}/rtw88/*" \
            "${_prefix}/rtw89/*" \
            "${_prefix}/rtlwifi/*" \
            "${_prefix}/rtl_bt/*" \
            "${_prefix}/ath10k/*" \
            "${_prefix}/ath11k/*" \
            "${_prefix}/ath12k/*" \
            "${_prefix}/qca/*" \
            "${_prefix}/brcm/*" \
            "${_prefix}/mediatek/*" \
            "${_prefix}/amdgpu/*" \
            "${_prefix}/radeon/*" \
            "${_prefix}/i915/*" \
            "${_prefix}/xe/*" \
            "${_prefix}/nvidia/*" \
            "${_prefix}/LICENCE.*" \
            "${_prefix}/LICENSE.*" 2>/dev/null || true
    else
        tar -xf "${LFW_TAR}" -C "${TMPDIR_FW}" --wildcards --no-anchored \
            "${_prefix}/iwlwifi*" \
            "${_prefix}/intel/ibt*" \
            "${_prefix}/rtw88/*" \
            "${_prefix}/rtw89/*" \
            "${_prefix}/rtlwifi/*" \
            "${_prefix}/rtl_bt/*" \
            "${_prefix}/ath10k/*" \
            "${_prefix}/ath11k/*" \
            "${_prefix}/ath12k/*" \
            "${_prefix}/qca/*" \
            "${_prefix}/brcm/*" \
            "${_prefix}/mediatek/*" \
            "${_prefix}/LICENCE.*" \
            "${_prefix}/LICENSE.*" 2>/dev/null || true
    fi
    if [ -d "${TMPDIR_FW}/${_prefix}" ]; then
        cp -a "${TMPDIR_FW}/${_prefix}/." "${FW_DIR}/"
    fi
fi

log "Hardware firmware installed in ${FW_DIR}:"
du -sh "${FW_DIR}"
__LFS_AIO_EOF__
    chmod 755 "${_ees_dst}/lfs-pkg/wifi-firmware.sh"
    mkdir -p "${_ees_dst}/lfs-pkg"
    cat > "${_ees_dst}/lfs-pkg/google-chrome.sh" << '__LFS_AIO_EOF__'
#!/bin/sh
# Install official Google Chrome Stable x86_64 into ${DESTDIR} and configure it
# as the system-wide default web browser for KDE Plasma & XDG apps.
#
# Usage:
#   sudo sh lfs-pkg/google-chrome.sh [--dry-run]
#   sudo DESTDIR=/mnt/lfs sh lfs-pkg/google-chrome.sh

set -eu

DESTDIR="${DESTDIR:-}"
CHROME_URL="${CHROME_URL:-https://dl.google.com/linux/direct/google-chrome-stable_current_amd64.deb}"
DRY_RUN="${DRY_RUN:-0}"

while [ $# -gt 0 ]; do
    case "$1" in
        --dry-run) DRY_RUN=1; shift ;;
        -h|--help)
            echo "Usage: [DESTDIR=/mnt/lfs] sh google-chrome.sh [--dry-run]"
            exit 0
            ;;
        *)
            echo "error: unknown option '$1'" >&2
            exit 2
            ;;
    esac
done

log() { printf '==> [chrome] %s\n' "$*"; }

if [ "${DRY_RUN}" = "1" ]; then
    log "DRY-RUN: would fetch ${CHROME_URL}, extract to ${DESTDIR:-/}, and set google-chrome.desktop as default browser"
    exit 0
fi

TMP_CHROME="$(mktemp -d /tmp/seal-chrome.XXXXXX)"
cleanup() { rm -rf "${TMP_CHROME}"; }
trap cleanup EXIT INT TERM

log "Downloading Google Chrome Stable (amd64)..."
if command -v curl >/dev/null 2>&1; then
    curl -fL --retry 3 -o "${TMP_CHROME}/google-chrome.deb" "${CHROME_URL}"
elif command -v wget >/dev/null 2>&1; then
    wget -T 30 -t 3 -O "${TMP_CHROME}/google-chrome.deb" "${CHROME_URL}"
else
    echo "error: curl or wget required" >&2
    exit 1
fi

log "Extracting Google Chrome -> ${DESTDIR:-/}..."
mkdir -p "${TMP_CHROME}/unpack" "${DESTDIR}/usr/bin" "${DESTDIR}/etc/xdg" "${DESTDIR}/etc/skel/.config"
(
    cd "${TMP_CHROME}/unpack"
    ar x ../google-chrome.deb
    tar -xf data.tar.* -C "${DESTDIR:-/}"
)

cat > "${DESTDIR}/usr/bin/google-chrome-stable" << 'WRAPEOF'
#!/bin/sh
# Seal Linux Google Chrome launcher: native Wayland when available + sandbox-safe on Live/OverlayFS & VMs
exec /opt/google/chrome/google-chrome \
    --ozone-platform-hint=auto \
    --no-sandbox \
    --disable-dev-shm-usage \
    --no-first-run \
    "$@"
WRAPEOF
chmod 755 "${DESTDIR}/usr/bin/google-chrome-stable"
ln -sfn /usr/bin/google-chrome-stable "${DESTDIR}/usr/bin/google-chrome"
if [ -f "${DESTDIR}/opt/google/chrome/chrome-sandbox" ]; then
    chmod 4755 "${DESTDIR}/opt/google/chrome/chrome-sandbox" || true
fi

# Configure Google Chrome as the default browser across XDG & KDE Plasma
cat > "${DESTDIR}/etc/xdg/mimeapps.list" << 'EOF'
[Default Applications]
text/html=google-chrome.desktop
application/xhtml+xml=google-chrome.desktop
x-scheme-handler/http=google-chrome.desktop
x-scheme-handler/https=google-chrome.desktop
x-scheme-handler/about=google-chrome.desktop
x-scheme-handler/unknown=google-chrome.desktop

[Added Associations]
text/html=google-chrome.desktop;
application/xhtml+xml=google-chrome.desktop;
x-scheme-handler/http=google-chrome.desktop;
x-scheme-handler/https=google-chrome.desktop;
EOF

cp -f "${DESTDIR}/etc/xdg/mimeapps.list" "${DESTDIR}/etc/skel/.config/mimeapps.list"
if [ -d "${DESTDIR}/home/seal" ]; then
    mkdir -p "${DESTDIR}/home/seal/.config"
    cp -f "${DESTDIR}/etc/xdg/mimeapps.list" "${DESTDIR}/home/seal/.config/mimeapps.list"
    chown -R 1000:1000 "${DESTDIR}/home/seal/.config" 2>/dev/null || true
fi

log "Google Chrome installed and configured as default browser (google-chrome.desktop)."
__LFS_AIO_EOF__
    chmod 755 "${_ees_dst}/lfs-pkg/google-chrome.sh"
    mkdir -p "${_ees_dst}/sealinstall"
    cat > "${_ees_dst}/sealinstall/Cargo.toml" << '__LFS_AIO_EOF__'
[package]
name = "sealinstall"
version = "0.1.0"
edition = "2021"
description = "sealinstall — Archinstall-style guided installer & configuration manager for Seal Linux"
license = "MIT"

[[bin]]
name = "sealinstall"
path = "src/main.rs"

[profile.release]
opt-level = "z"
lto = true
codegen-units = 1
strip = true
panic = "abort"
__LFS_AIO_EOF__
    mkdir -p "${_ees_dst}/sealinstall/src"
    cat > "${_ees_dst}/sealinstall/src/main.rs" << '__LFS_AIO_EOF__'
//! `sealinstall` — Archinstall-style guided installer & configuration manager for Seal Linux.

mod config;
mod installer;
mod ui;

use std::env;
use std::path::PathBuf;
use std::process;

use config::InstallConfig;

const VERSION: &str = "0.1.0";

fn print_usage() {
    println!(
        "sealinstall {} — Guided installer & config manager for Seal Linux",
        VERSION
    );
    println!();
    println!("USAGE:");
    println!("    sealinstall [OPTIONS]");
    println!();
    println!("OPTIONS:");
    println!("    --config <file>        Load configuration file (like archinstall --config)");
    println!("    --save-default <file>  Write default Seal Linux config file and exit");
    println!("    --silent               Run installation non-interactively using --config");
    println!("    --dry-run              Preview partitioning & install commands safely");
    println!("    -V, --version          Show sealinstall version");
    println!("    -h, --help             Show this help message");
}

fn main() {
    let args: Vec<String> = env::args().collect();
    let mut cfg_path: Option<PathBuf> = None;
    let mut save_default: Option<PathBuf> = None;
    let mut silent = false;
    let mut dry_run = false;

    let mut i = 1;
    while i < args.len() {
        match args[i].as_str() {
            "--config" => {
                i += 1;
                if i >= args.len() {
                    eprintln!("sealinstall: --config requires a file path");
                    process::exit(2);
                }
                cfg_path = Some(PathBuf::from(&args[i]));
            }
            "--save-default" => {
                i += 1;
                if i >= args.len() {
                    eprintln!("sealinstall: --save-default requires a file path");
                    process::exit(2);
                }
                save_default = Some(PathBuf::from(&args[i]));
            }
            "--silent" => silent = true,
            "--dry-run" => dry_run = true,
            "-V" | "--version" => {
                println!("sealinstall {}", VERSION);
                return;
            }
            "-h" | "--help" => {
                print_usage();
                return;
            }
            other => {
                eprintln!("sealinstall: unknown option '{}' (try --help)", other);
                process::exit(2);
            }
        }
        i += 1;
    }

    if let Some(out) = save_default {
        let cfg = InstallConfig::default();
        match cfg.save(&out) {
            Ok(()) => {
                println!("Wrote default sealinstall configuration to {}", out.display());
                return;
            }
            Err(e) => {
                eprintln!("sealinstall: {}", e);
                process::exit(1);
            }
        }
    }

    let cfg = match cfg_path {
        Some(p) => match InstallConfig::load(&p) {
            Ok(c) => c,
            Err(e) => {
                eprintln!("sealinstall: {}", e);
                process::exit(1);
            }
        },
        None => InstallConfig::default(),
    };

    let res = if silent {
        installer::run_install(&cfg, dry_run)
    } else {
        ui::run_interactive(cfg, dry_run)
    };

    if let Err(e) = res {
        eprintln!("sealinstall: {}", e);
        process::exit(1);
    }
}
__LFS_AIO_EOF__
    mkdir -p "${_ees_dst}/sealinstall/src"
    cat > "${_ees_dst}/sealinstall/src/config.rs" << '__LFS_AIO_EOF__'
//! Declarative Seal Linux installation configuration (load/save/validate).

use std::fs;
use std::path::Path;

#[derive(Debug, Clone)]
pub struct InstallConfig {
    pub target_mode: String,        // "erase-disk" | "partition" | "image"
    pub target_path: String,        // disk (/dev/sda), root partition (/dev/sda4), or .img path
    pub efi_partition: String,      // existing EFI partition (/dev/sda1) when target_mode="partition"
    pub format_efi: bool,           // false by default in "partition" mode (preserves Windows EFI!)
    pub image_size: String,         // e.g. "20G" (for target_mode="image")
    pub filesystem: String,         // "ext4" | "btrfs" | "xfs"
    pub hostname: String,           // default: "seal-linux"
    pub timezone: String,           // default: "UTC"
    pub locale: String,             // default: "en_US.UTF-8"
    pub username: String,           // default: "seal"
    pub user_sudo: bool,            // default: true
    pub profile: String,            // "plasma-lite" | "minimal-console" | "plasma-full"
    pub init_system: String,        // "systemd" | "sysv"
    pub bootloader: String,         // "grub-efi" | "systemd-boot"
    pub swap_mode: String,          // "zram" | "swapfile" | "none"
    pub enable_rust_userspace: bool,
    pub enable_peloader: bool,
    pub install_source: String,     // "live-clone" | "lfs-from-source"
}

impl Default for InstallConfig {
    fn default() -> Self {
        Self {
            target_mode: "erase-disk".to_string(),
            target_path: String::new(),
            efi_partition: String::new(),
            format_efi: false,
            image_size: "20G".to_string(),
            filesystem: "ext4".to_string(),
            hostname: "seal-linux".to_string(),
            timezone: "UTC".to_string(),
            locale: "en_US.UTF-8".to_string(),
            username: "seal".to_string(),
            user_sudo: true,
            profile: "plasma-lite".to_string(),
            init_system: "systemd".to_string(),
            bootloader: "grub-efi".to_string(),
            swap_mode: "zram".to_string(),
            enable_rust_userspace: true,
            enable_peloader: true,
            install_source: "live-clone".to_string(),
        }
    }
}

fn parse_bool(val: &str) -> bool {
    matches!(
        val.trim().to_ascii_lowercase().as_str(),
        "1" | "true" | "yes" | "on"
    )
}

impl InstallConfig {
    pub fn to_conf(&self) -> String {
        let mut out = String::new();
        out.push_str("# Seal Linux sealinstall configuration file\n");
        out.push_str("# target_mode: erase-disk | partition | image\n");
        out.push_str(&format!("target_mode={}\n", self.target_mode));
        out.push_str(&format!("target_path={}\n", self.target_path));
        out.push_str(&format!("efi_partition={}\n", self.efi_partition));
        out.push_str(&format!("format_efi={}\n", self.format_efi));
        out.push_str(&format!("image_size={}\n", self.image_size));
        out.push_str(&format!("filesystem={}\n", self.filesystem));
        out.push_str(&format!("hostname={}\n", self.hostname));
        out.push_str(&format!("timezone={}\n", self.timezone));
        out.push_str(&format!("locale={}\n", self.locale));
        out.push_str(&format!("username={}\n", self.username));
        out.push_str(&format!("user_sudo={}\n", self.user_sudo));
        out.push_str(&format!("profile={}\n", self.profile));
        out.push_str(&format!("init_system={}\n", self.init_system));
        out.push_str(&format!("bootloader={}\n", self.bootloader));
        out.push_str(&format!("swap_mode={}\n", self.swap_mode));
        out.push_str(&format!(
            "enable_rust_userspace={}\n",
            self.enable_rust_userspace
        ));
        out.push_str(&format!("enable_peloader={}\n", self.enable_peloader));
        out.push_str(&format!("install_source={}\n", self.install_source));
        out
    }

    pub fn save(&self, path: &Path) -> Result<(), String> {
        if let Some(parent) = path.parent() {
            if !parent.as_os_str().is_empty() {
                fs::create_dir_all(parent)
                    .map_err(|e| format!("failed creating {}: {}", parent.display(), e))?;
            }
        }
        fs::write(path, self.to_conf())
            .map_err(|e| format!("failed saving config {}: {}", path.display(), e))
    }

    pub fn load(path: &Path) -> Result<Self, String> {
        let text = fs::read_to_string(path)
            .map_err(|e| format!("failed reading config {}: {}", path.display(), e))?;
        let mut cfg = Self::default();
        for line in text.lines() {
            let line = line.trim();
            if line.is_empty() || line.starts_with('#') {
                continue;
            }
            if let Some((k, v)) = line.split_once('=') {
                let k = k.trim();
                let v = v.trim();
                match k {
                    "target_mode" => {
                        cfg.target_mode = if v == "disk" {
                            "erase-disk".to_string()
                        } else {
                            v.to_string()
                        };
                    }
                    "target_path" => cfg.target_path = v.to_string(),
                    "efi_partition" => cfg.efi_partition = v.to_string(),
                    "format_efi" => cfg.format_efi = parse_bool(v),
                    "image_size" => cfg.image_size = v.to_string(),
                    "filesystem" => cfg.filesystem = v.to_string(),
                    "hostname" => cfg.hostname = v.to_string(),
                    "timezone" => cfg.timezone = v.to_string(),
                    "locale" => cfg.locale = v.to_string(),
                    "username" => cfg.username = v.to_string(),
                    "user_sudo" => cfg.user_sudo = parse_bool(v),
                    "profile" => cfg.profile = v.to_string(),
                    "init_system" => cfg.init_system = v.to_string(),
                    "bootloader" => cfg.bootloader = v.to_string(),
                    "swap_mode" => cfg.swap_mode = v.to_string(),
                    "enable_rust_userspace" => cfg.enable_rust_userspace = parse_bool(v),
                    "enable_peloader" => cfg.enable_peloader = parse_bool(v),
                    "install_source" => cfg.install_source = v.to_string(),
                    _ => {}
                }
            }
        }
        Ok(cfg)
    }

    pub fn profile_description(&self) -> &'static str {
        match self.profile.as_str() {
            "minimal-console" => "Ultra-lightweight TTY + seal + Rust stack (~350 MB)",
            "plasma-lite" => "Lightweight KDE Plasma + Konsole + Dolphin + SDDM (no bloat)",
            "plasma-full" => "KDE Plasma + Kate + Gwenview + Ark + extra desktop tools",
            _ => "Custom profile",
        }
    }

    pub fn validate(&self) -> Result<(), String> {
        if !matches!(
            self.target_mode.as_str(),
            "erase-disk" | "partition" | "image"
        ) {
            return Err(format!(
                "invalid target_mode '{}' (expected erase-disk, partition, or image)",
                self.target_mode
            ));
        }
        if self.target_path.trim().is_empty() {
            return Err("target_path is not configured (select option [1] first)".into());
        }
        if self.target_mode == "partition" {
            if self.efi_partition.trim().is_empty() {
                return Err(
                    "efi_partition is required when target_mode=partition (select option [1])"
                        .into(),
                );
            }
            if self.efi_partition.trim() == self.target_path.trim() {
                return Err("target root partition and EFI partition cannot be the same device".into());
            }
        }
        if !matches!(self.filesystem.as_str(), "ext4" | "btrfs" | "xfs") {
            return Err(format!(
                "invalid filesystem '{}' (expected ext4, btrfs, or xfs)",
                self.filesystem
            ));
        }
        if self.hostname.trim().is_empty()
            || !self
                .hostname
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || c == '-')
        {
            return Err(format!("invalid hostname '{}'", self.hostname));
        }
        if self.username.trim().is_empty()
            || !self
                .username
                .chars()
                .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '_' || c == '-')
        {
            return Err(format!("invalid username '{}'", self.username));
        }
        if !matches!(
            self.profile.as_str(),
            "minimal-console" | "plasma-lite" | "plasma-full"
        ) {
            return Err(format!("invalid profile '{}'", self.profile));
        }
        if !matches!(self.init_system.as_str(), "systemd" | "sysv") {
            return Err(format!("invalid init_system '{}'", self.init_system));
        }
        if !matches!(
            self.bootloader.as_str(),
            "grub-efi" | "sealboot" | "systemd-boot"
        ) {
            return Err(format!(
                "invalid bootloader '{}' (expected sealboot, grub-efi, or systemd-boot)",
                self.bootloader
            ));
        }
        if !matches!(self.swap_mode.as_str(), "zram" | "swapfile" | "none") {
            return Err(format!("invalid swap_mode '{}'", self.swap_mode));
        }
        if !matches!(
            self.install_source.as_str(),
            "live-clone" | "lfs-from-source"
        ) {
            return Err(format!(
                "invalid install_source '{}'",
                self.install_source
            ));
        }
        Ok(())
    }
}
__LFS_AIO_EOF__
    mkdir -p "${_ees_dst}/sealinstall/src"
    cat > "${_ees_dst}/sealinstall/src/ui.rs" << '__LFS_AIO_EOF__'
//! Interactive archinstall-style terminal configuration UI (zero external crates).

use std::io::{self, Write};
use std::path::Path;
use std::process::Command;

use crate::config::InstallConfig;
use crate::installer;

const CYAN: &str = "\x1b[38;2;56;189;248m";
const ORANGE: &str = "\x1b[38;2;249;115;22m";
const GREEN: &str = "\x1b[32m";
const DIM: &str = "\x1b[2m";
const BOLD: &str = "\x1b[1m";
const RESET: &str = "\x1b[0m";

fn prompt(msg: &str) -> String {
    print!("{}", msg);
    let _ = io::stdout().flush();
    let mut line = String::new();
    let _ = io::stdin().read_line(&mut line);
    line.trim().to_string()
}

fn list_block_devices() -> Vec<String> {
    let out = Command::new("lsblk")
        .args(["-d", "-n", "-p", "-o", "NAME,SIZE,MODEL,TRAN"])
        .output();
    match out {
        Ok(o) if o.status.success() => String::from_utf8_lossy(&o.stdout)
            .lines()
            .map(|l| l.trim().to_string())
            .filter(|l| !l.is_empty() && !l.starts_with("/dev/loop") && !l.starts_with("/dev/sr"))
            .collect(),
        _ => Vec::new(),
    }
}

fn list_partitions() -> Vec<String> {
    let out = Command::new("lsblk")
        .args([
            "-p",
            "-n",
            "-r",
            "-o",
            "NAME,TYPE,SIZE,FSTYPE,LABEL,MOUNTPOINT",
        ])
        .output();
    match out {
        Ok(o) if o.status.success() => String::from_utf8_lossy(&o.stdout)
            .lines()
            .filter_map(|line| {
                let parts: Vec<&str> = line.split_whitespace().collect();
                if parts.len() >= 3 && parts[1] == "part" {
                    let dev = parts[0];
                    let size = parts[2];
                    let fstype = parts.get(3).copied().unwrap_or("-");
                    let label = parts.get(4).copied().unwrap_or("-");
                    let mnt = parts.get(5).copied().unwrap_or("-");
                    Some(format!(
                        "{:<18} {:>8}  fs={:<8} label={:<12} mount={}",
                        dev, size, fstype, label, mnt
                    ))
                } else {
                    None
                }
            })
            .collect(),
        _ => Vec::new(),
    }
}

fn detect_default_efi_partition(parts: &[String]) -> Option<String> {
    for line in parts {
        if line.contains("fs=vfat") {
            if let Some(dev) = line.split_whitespace().next() {
                return Some(dev.to_string());
            }
        }
    }
    None
}

fn render_menu(cfg: &InstallConfig) {
    println!();
    println!(
        "{}{}================================================================{}",
        BOLD, CYAN, RESET
    );
    println!(
        "{}{}  SEAL LINUX — Guided Installer & Config Manager (sealinstall){}",
        BOLD, CYAN, RESET
    );
    println!(
        "{}  LFS + Lightweight KDE Plasma + {}seal{} + Rust PE32+ Loader{}",
        DIM, ORANGE, DIM, RESET
    );
    println!(
        "{}{}================================================================{}",
        BOLD, CYAN, RESET
    );
    let target_disp = if cfg.target_path.is_empty() {
        format!("{}<not selected>{}", ORANGE, RESET)
    } else {
        match cfg.target_mode.as_str() {
            "erase-disk" => format!("{} {}[ERASE ENTIRE DISK]{}", cfg.target_path, ORANGE, RESET),
            "partition" => format!(
                "root={} | efi={} (format_efi={}) {}[PARTITION / DUAL-BOOT]{}",
                cfg.target_path,
                if cfg.efi_partition.is_empty() {
                    "<unset>"
                } else {
                    &cfg.efi_partition
                },
                if cfg.format_efi { "yes" } else { "no" },
                GREEN,
                RESET
            ),
            "image" => format!("{} (loop image, {})", cfg.target_path, cfg.image_size),
            _ => cfg.target_path.clone(),
        }
    };
    let stack_disp = format!(
        "seal + rust-userspace={} + peloader/gui={}",
        if cfg.enable_rust_userspace { "yes" } else { "no" },
        if cfg.enable_peloader { "yes" } else { "no" }
    );

    println!("  [1]  Install Target Mode  : {}", target_disp);
    println!("  [2]  Filesystem           : {}", cfg.filesystem);
    println!("  [3]  Hostname             : {}", cfg.hostname);
    println!("  [4]  Timezone & Locale    : {} / {}", cfg.timezone, cfg.locale);
    println!(
        "  [5]  User Account & Sudo  : {} (sudo: {})",
        cfg.username,
        if cfg.user_sudo { "yes" } else { "no" }
    );
    println!(
        "  [6]  Desktop Profile      : {} — {}",
        cfg.profile,
        cfg.profile_description()
    );
    println!("  [7]  Rust & PE32+ Stack   : {}", stack_disp);
    println!(
        "  [8]  Bootloader & Init    : {} / {}",
        cfg.bootloader, cfg.init_system
    );
    println!("  [9]  Swap                 : {}", cfg.swap_mode);
    println!("  [10] Install Source       : {}", cfg.install_source);
    println!("----------------------------------------------------------------");
    println!("  [s] Save config   [l] Load config   [p] Dry-run preview");
    println!("  {}[i] Install Seal Linux{}   [q] Quit", GREEN, RESET);
    println!();
}

fn edit_target(cfg: &mut InstallConfig) {
    println!("\nChoose installation target mode:");
    println!("  1) Erase entire disk         (wipes whole disk & creates GPT EFI + root)");
    println!("  2) Install into a partition  (dual-boot safe — preserves Windows & other partitions)");
    println!("  3) Sparse loopback .img file (safe virtual disk image, touches no real disks)");
    match prompt("Select [1-3]: ").as_str() {
        "1" => {
            cfg.target_mode = "erase-disk".to_string();
            cfg.efi_partition.clear();
            cfg.format_efi = true;
            let disks = list_block_devices();
            if !disks.is_empty() {
                println!("Detected whole disks:");
                for (i, d) in disks.iter().enumerate() {
                    println!("  {}) {}", i + 1, d);
                }
            }
            let choice = prompt("Enter disk number or device path (e.g. /dev/sda or /dev/nvme0n1): ");
            if let Ok(idx) = choice.parse::<usize>() {
                if idx >= 1 && idx <= disks.len() {
                    if let Some(dev) = disks[idx - 1].split_whitespace().next() {
                        cfg.target_path = dev.to_string();
                        return;
                    }
                }
            }
            if !choice.is_empty() {
                cfg.target_path = choice;
            }
        }
        "2" => {
            cfg.target_mode = "partition".to_string();
            let parts = list_partitions();
            if !parts.is_empty() {
                println!("Detected partitions:");
                for (i, p) in parts.iter().enumerate() {
                    println!("  {}) {}", i + 1, p);
                }
            } else {
                println!("(No partitions auto-detected; enter device paths manually, e.g. /dev/nvme0n1p5)");
            }

            let root_choice = prompt("Target ROOT partition (ONLY this partition will be formatted): ");
            if let Ok(idx) = root_choice.parse::<usize>() {
                if idx >= 1 && idx <= parts.len() {
                    if let Some(dev) = parts[idx - 1].split_whitespace().next() {
                        cfg.target_path = dev.to_string();
                    }
                }
            } else if !root_choice.is_empty() {
                cfg.target_path = root_choice;
            }

            let suggested_efi = detect_default_efi_partition(&parts).unwrap_or_default();
            let efi_prompt = if suggested_efi.is_empty() {
                "Existing EFI System Partition (FAT32, e.g. /dev/nvme0n1p1): ".to_string()
            } else {
                format!("Existing EFI System Partition [{}]: ", suggested_efi)
            };
            let efi_choice = prompt(&efi_prompt);
            if efi_choice.is_empty() && !suggested_efi.is_empty() {
                cfg.efi_partition = suggested_efi;
            } else if let Ok(idx) = efi_choice.parse::<usize>() {
                if idx >= 1 && idx <= parts.len() {
                    if let Some(dev) = parts[idx - 1].split_whitespace().next() {
                        cfg.efi_partition = dev.to_string();
                    }
                }
            } else if !efi_choice.is_empty() {
                cfg.efi_partition = efi_choice;
            }

            let fmt_efi = prompt(
                "Format EFI partition? [y/N — choose 'n' to keep Windows Boot Manager intact!]: ",
            );
            cfg.format_efi = fmt_efi.eq_ignore_ascii_case("y") || fmt_efi.eq_ignore_ascii_case("yes");
        }
        "3" => {
            cfg.target_mode = "image".to_string();
            cfg.efi_partition.clear();
            cfg.format_efi = true;
            let p = prompt("Output image path [seal-linux.img]: ");
            cfg.target_path = if p.is_empty() {
                "seal-linux.img".to_string()
            } else {
                p
            };
            let sz = prompt(&format!("Image size [{}]: ", cfg.image_size));
            if !sz.is_empty() {
                cfg.image_size = sz;
            }
        }
        _ => {}
    }
}

fn edit_filesystem(cfg: &mut InstallConfig) {
    println!("\nFilesystem:");
    println!("  1) ext4  (default, fast & reliable)");
    println!("  2) btrfs (snapshots & transparent zstd compression)");
    println!("  3) xfs");
    match prompt("Select [1-3]: ").as_str() {
        "1" => cfg.filesystem = "ext4".to_string(),
        "2" => cfg.filesystem = "btrfs".to_string(),
        "3" => cfg.filesystem = "xfs".to_string(),
        _ => {}
    }
}

fn edit_timezone_locale(cfg: &mut InstallConfig) {
    println!("\nCommon timezones: UTC, America/Los_Angeles, America/New_York, Europe/London, Asia/Tokyo");
    let tz = prompt(&format!("Timezone [{}]: ", cfg.timezone));
    if !tz.is_empty() {
        cfg.timezone = tz;
    }
    let loc = prompt(&format!("Locale [{}]: ", cfg.locale));
    if !loc.is_empty() {
        cfg.locale = loc;
    }
}

fn edit_user(cfg: &mut InstallConfig) {
    let u = prompt(&format!("Username [{}]: ", cfg.username));
    if !u.is_empty() {
        cfg.username = u;
    }
    let s = prompt(&format!(
        "Grant sudo/wheel access? [y/n, current={}]: ",
        if cfg.user_sudo { "y" } else { "n" }
    ));
    if !s.is_empty() {
        cfg.user_sudo = s.eq_ignore_ascii_case("y") || s.eq_ignore_ascii_case("yes");
    }
}

fn edit_profile(cfg: &mut InstallConfig) {
    println!("\nSelect desktop profile:");
    println!("  1) plasma-lite     — Lightweight KDE Plasma + Konsole + Dolphin + SDDM (Recommended)");
    println!("  2) minimal-console — Ultra-lightweight CLI only (~350 MB)");
    println!("  3) plasma-full     — KDE Plasma + Kate + Gwenview + Ark");
    match prompt("Select [1-3]: ").as_str() {
        "1" => cfg.profile = "plasma-lite".to_string(),
        "2" => cfg.profile = "minimal-console".to_string(),
        "3" => cfg.profile = "plasma-full".to_string(),
        _ => {}
    }
}

fn edit_stack(cfg: &mut InstallConfig) {
    let r = prompt(&format!(
        "Include Rust userspace (uutils/sudo-rs/ntpd-rs)? [y/n, current={}]: ",
        if cfg.enable_rust_userspace { "y" } else { "n" }
    ));
    if !r.is_empty() {
        cfg.enable_rust_userspace = r.eq_ignore_ascii_case("y") || r.eq_ignore_ascii_case("yes");
    }
    let p = prompt(&format!(
        "Include Rust PE32+ loader (peloader + peloader-gui + binfmt_misc)? [y/n, current={}]: ",
        if cfg.enable_peloader { "y" } else { "n" }
    ));
    if !p.is_empty() {
        cfg.enable_peloader = p.eq_ignore_ascii_case("y") || p.eq_ignore_ascii_case("yes");
    }
}

fn edit_boot_init(cfg: &mut InstallConfig) {
    println!("\nBootloader:");
    println!("  1) sealboot     (Custom Rust UEFI bootloader with Seal logo + Windows chainload)");
    println!("  2) grub-efi     (UEFI GRUB, auto-adds Windows Boot Manager if present)");
    println!("  3) systemd-boot (minimal UEFI boot manager)");
    match prompt("Select [1-3]: ").as_str() {
        "1" => cfg.bootloader = "sealboot".to_string(),
        "2" => cfg.bootloader = "grub-efi".to_string(),
        "3" => cfg.bootloader = "systemd-boot".to_string(),
        _ => {}
    }
    println!("Init system:");
    println!("  1) systemd (recommended for KDE Plasma)");
    println!("  2) sysv    (classic LFS SysVinit + elogind)");
    match prompt("Select [1-2]: ").as_str() {
        "1" => cfg.init_system = "systemd".to_string(),
        "2" => cfg.init_system = "sysv".to_string(),
        _ => {}
    }
}

fn edit_swap(cfg: &mut InstallConfig) {
    println!("\nSwap configuration:");
    println!("  1) zram     (lightweight compressed RAM swap, zero disk wear — Recommended)");
    println!("  2) swapfile (4G /swapfile)");
    println!("  3) none");
    match prompt("Select [1-3]: ").as_str() {
        "1" => cfg.swap_mode = "zram".to_string(),
        "2" => cfg.swap_mode = "swapfile".to_string(),
        "3" => cfg.swap_mode = "none".to_string(),
        _ => {}
    }
}

fn edit_source(cfg: &mut InstallConfig) {
    println!("\nInstallation source:");
    println!("  1) live-clone      — Fast (~2 min) install from running Seal Linux Live ISO");
    println!("  2) lfs-from-source — Full from-scratch LFS + KDE Plasma compile (hours)");
    match prompt("Select [1-2]: ").as_str() {
        "1" => cfg.install_source = "live-clone".to_string(),
        "2" => cfg.install_source = "lfs-from-source".to_string(),
        _ => {}
    }
}

pub fn run_interactive(mut cfg: InstallConfig, default_dry_run: bool) -> Result<(), String> {
    loop {
        render_menu(&cfg);
        match prompt("sealinstall> ").as_str() {
            "1" => edit_target(&mut cfg),
            "2" => edit_filesystem(&mut cfg),
            "3" => {
                let h = prompt(&format!("Hostname [{}]: ", cfg.hostname));
                if !h.is_empty() {
                    cfg.hostname = h;
                }
            }
            "4" => edit_timezone_locale(&mut cfg),
            "5" => edit_user(&mut cfg),
            "6" => edit_profile(&mut cfg),
            "7" => edit_stack(&mut cfg),
            "8" => edit_boot_init(&mut cfg),
            "9" => edit_swap(&mut cfg),
            "10" => edit_source(&mut cfg),
            "s" | "S" => {
                let path = prompt("Save config path [/etc/sealinstall/config.conf]: ");
                let p = if path.is_empty() {
                    "/etc/sealinstall/config.conf".to_string()
                } else {
                    path
                };
                match cfg.save(Path::new(&p)) {
                    Ok(()) => println!("Saved configuration to {}", p),
                    Err(e) => eprintln!("Error: {}", e),
                }
            }
            "l" | "L" => {
                let path = prompt("Load config path [/etc/sealinstall/config.conf]: ");
                let p = if path.is_empty() {
                    "/etc/sealinstall/config.conf".to_string()
                } else {
                    path
                };
                match InstallConfig::load(Path::new(&p)) {
                    Ok(loaded) => {
                        cfg = loaded;
                        println!("Loaded configuration from {}", p);
                    }
                    Err(e) => eprintln!("Error: {}", e),
                }
            }
            "p" | "P" => {
                if let Err(e) = cfg.validate() {
                    eprintln!("Configuration incomplete: {}", e);
                } else if let Err(e) = installer::run_install(&cfg, true) {
                    eprintln!("Preview error: {}", e);
                }
            }
            "i" | "I" => {
                if let Err(e) = cfg.validate() {
                    eprintln!("Cannot start install: {}", e);
                    continue;
                }
                if default_dry_run {
                    installer::run_install(&cfg, true)?;
                    return Ok(());
                }
                match cfg.target_mode.as_str() {
                    "erase-disk" => println!(
                        "\n{}WARNING:{} This will ERASE THE ENTIRE DISK {} and ALL partitions on it!",
                        ORANGE, RESET, cfg.target_path
                    ),
                    "partition" => println!(
                        "\n{}WARNING:{} This will format ONLY partition {} ({}). EFI {} will {}. Other partitions will NOT be modified.",
                        ORANGE,
                        RESET,
                        cfg.target_path,
                        cfg.filesystem,
                        cfg.efi_partition,
                        if cfg.format_efi {
                            "BE FORMATTED"
                        } else {
                            "be preserved (Windows Boot Manager kept intact)"
                        }
                    ),
                    _ => println!(
                        "\n{}INFO:{} Creating/overwriting sparse disk image {} ({}).",
                        CYAN, RESET, cfg.target_path, cfg.image_size
                    ),
                }
                let confirm = prompt("Type YES to proceed: ");
                if confirm == "YES" {
                    installer::run_install(&cfg, false)?;
                    return Ok(());
                } else {
                    println!("Install cancelled.");
                }
            }
            "q" | "Q" => {
                println!("Exiting sealinstall.");
                return Ok(());
            }
            _ => println!("Unknown selection. Choose 1-10, s, l, p, i, or q."),
        }
    }
}
__LFS_AIO_EOF__
    mkdir -p "${_ees_dst}/sealinstall/src"
    cat > "${_ees_dst}/sealinstall/src/installer.rs" << '__LFS_AIO_EOF__'
//! Disk partitioning (erase-disk / dual-boot partition / loopback image),
//! formatting, rootfs deployment, configuration, and UEFI bootloader setup.

use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

use crate::config::InstallConfig;

struct InstallGuard {
    mount_root: PathBuf,
    loop_dev: Option<String>,
    dry_run: bool,
}

impl Drop for InstallGuard {
    fn drop(&mut self) {
        if self.dry_run {
            return;
        }
        for sub in ["dev/pts", "dev", "proc", "sys", "run", "boot/efi", ""] {
            let mp = if sub.is_empty() {
                self.mount_root.clone()
            } else {
                self.mount_root.join(sub)
            };
            let _ = Command::new("umount")
                .args(["-l", &mp.to_string_lossy()])
                .status();
        }
        if let Some(ref dev) = self.loop_dev {
            let _ = Command::new("losetup").args(["-d", dev]).status();
        }
    }
}

fn part_path(dev: &str, num: u8) -> String {
    if dev.chars().last().map_or(false, |c| c.is_ascii_digit()) {
        format!("{}p{}", dev, num)
    } else {
        format!("{}{}", dev, num)
    }
}

fn run_step(dry_run: bool, prog: &str, args: &[&str]) -> Result<(), String> {
    if dry_run {
        println!("[dry-run] {} {}", prog, args.join(" "));
        return Ok(());
    }
    let status = Command::new(prog)
        .args(args)
        .status()
        .map_err(|e| format!("failed to run '{}': {}", prog, e))?;
    if !status.success() {
        return Err(format!(
            "command '{} {}' exited with {:?}",
            prog,
            args.join(" "),
            status.code()
        ));
    }
    Ok(())
}

fn capture_cmd(prog: &str, args: &[&str]) -> Result<String, String> {
    let out = Command::new(prog)
        .args(args)
        .output()
        .map_err(|e| format!("failed to run '{}': {}", prog, e))?;
    if !out.status.success() {
        return Err(format!("command '{} {}' failed", prog, args.join(" ")));
    }
    Ok(String::from_utf8_lossy(&out.stdout).trim().to_string())
}

fn check_is_root() -> Result<(), String> {
    let out = capture_cmd("id", &["-u"])?;
    if out != "0" {
        return Err("sealinstall must run as root (try: sudo sealinstall)".into());
    }
    Ok(())
}

fn find_kernel_in_boot(root: &Path) -> (String, Option<String>) {
    let boot = root.join("boot");
    let mut vmlinuz = "/boot/vmlinuz-seal-linux".to_string();
    let mut initrd: Option<String> = None;

    if let Ok(rd) = fs::read_dir(&boot) {
        let mut names: Vec<String> = rd
            .flatten()
            .filter_map(|e| e.file_name().into_string().ok())
            .collect();
        names.sort();
        for name in &names {
            if name.starts_with("vmlinuz") && vmlinuz == "/boot/vmlinuz-seal-linux" {
                vmlinuz = format!("/boot/{}", name);
            }
            if (name.starts_with("initrd") || name.starts_with("initramfs")) && initrd.is_none() {
                initrd = Some(format!("/boot/{}", name));
            }
        }
    }
    (vmlinuz, initrd)
}

pub fn run_install(cfg: &InstallConfig, dry_run: bool) -> Result<(), String> {
    cfg.validate()?;
    if !dry_run {
        check_is_root()?;
    }

    let mount_root = PathBuf::from("/mnt/seal-install");
    let mut guard = InstallGuard {
        mount_root: mount_root.clone(),
        loop_dev: None,
        dry_run,
    };

    println!(
        "==> [sealinstall] Starting Seal Linux installation (mode={}, dry_run={})",
        cfg.target_mode, dry_run
    );
    println!("    Target:     {}", cfg.target_path);
    if cfg.target_mode == "partition" {
        println!(
            "    EFI Part:   {} (format_efi={})",
            cfg.efi_partition, cfg.format_efi
        );
    }
    println!(
        "    Profile:    {} ({})",
        cfg.profile,
        cfg.profile_description()
    );
    println!(
        "    Filesystem: {} | Swap: {} | Bootloader: {}",
        cfg.filesystem, cfg.swap_mode, cfg.bootloader
    );

    // 1. Partition (or reuse existing partitions in dual-boot `partition` mode)
    let (efi_part, root_part, should_format_efi) = match cfg.target_mode.as_str() {
        "image" => {
            run_step(dry_run, "truncate", &["-s", &cfg.image_size, &cfg.target_path])?;
            run_step(dry_run, "parted", &["-s", &cfg.target_path, "mklabel", "gpt"])?;
            run_step(
                dry_run,
                "parted",
                &["-s", &cfg.target_path, "mkpart", "ESP", "fat32", "1MiB", "513MiB"],
            )?;
            run_step(dry_run, "parted", &["-s", &cfg.target_path, "set", "1", "esp", "on"])?;
            run_step(
                dry_run,
                "parted",
                &[
                    "-s",
                    &cfg.target_path,
                    "mkpart",
                    "SEALROOT",
                    &cfg.filesystem,
                    "513MiB",
                    "100%",
                ],
            )?;

            let ldev = if dry_run {
                println!("[dry-run] losetup --find --show --partscan {}", cfg.target_path);
                "/dev/loop0".to_string()
            } else {
                let d = capture_cmd("losetup", &["--find", "--show", "--partscan", &cfg.target_path])?;
                guard.loop_dev = Some(d.clone());
                d
            };
            (part_path(&ldev, 1), part_path(&ldev, 2), true)
        }
        "erase-disk" => {
            run_step(dry_run, "parted", &["-s", &cfg.target_path, "mklabel", "gpt"])?;
            run_step(
                dry_run,
                "parted",
                &["-s", &cfg.target_path, "mkpart", "ESP", "fat32", "1MiB", "513MiB"],
            )?;
            run_step(dry_run, "parted", &["-s", &cfg.target_path, "set", "1", "esp", "on"])?;
            run_step(
                dry_run,
                "parted",
                &[
                    "-s",
                    &cfg.target_path,
                    "mkpart",
                    "SEALROOT",
                    &cfg.filesystem,
                    "513MiB",
                    "100%",
                ],
            )?;
            let _ = run_step(dry_run, "partprobe", &[&cfg.target_path]);
            (
                part_path(&cfg.target_path, 1),
                part_path(&cfg.target_path, 2),
                true,
            )
        }
        "partition" => {
            println!(
                "==> [sealinstall] Partition mode: preserving partition table (formatting ONLY {})",
                cfg.target_path
            );
            (
                cfg.efi_partition.clone(),
                cfg.target_path.clone(),
                cfg.format_efi,
            )
        }
        other => return Err(format!("unsupported target_mode '{}'", other)),
    };

    // 2. Format EFI (only when requested / erasing whole disk!) + Target Root partition
    if should_format_efi {
        run_step(dry_run, "mkfs.vfat", &["-F32", "-n", "SEALEFI", &efi_part])?;
    } else {
        println!(
            "==> [sealinstall] Preserving existing EFI partition {} without formatting",
            efi_part
        );
    }

    match cfg.filesystem.as_str() {
        "ext4" => run_step(dry_run, "mkfs.ext4", &["-F", "-L", "SEALROOT", &root_part])?,
        "btrfs" => run_step(dry_run, "mkfs.btrfs", &["-f", "-L", "SEALROOT", &root_part])?,
        "xfs" => run_step(dry_run, "mkfs.xfs", &["-f", "-L", "SEALROOT", &root_part])?,
        _ => return Err("unsupported filesystem".into()),
    }

    // 3. Mount target partitions
    let mnt_str = mount_root.to_string_lossy().into_owned();
    let efi_mnt = mount_root.join("boot/efi");
    let efi_mnt_str = efi_mnt.to_string_lossy().into_owned();
    if dry_run {
        println!("[dry-run] mkdir -p {} && mount {} {}", mnt_str, root_part, mnt_str);
        println!("[dry-run] mkdir -p {} && mount {} {}", efi_mnt_str, efi_part, efi_mnt_str);
    } else {
        fs::create_dir_all(&mount_root).map_err(|e| format!("mkdir {}: {}", mnt_str, e))?;
        run_step(false, "mount", &[&root_part, &mnt_str])?;
        fs::create_dir_all(&efi_mnt).map_err(|e| format!("mkdir {}: {}", efi_mnt_str, e))?;
        run_step(false, "mount", &[&efi_part, &efi_mnt_str])?;
    }

    // 4. Populate rootfs
    if cfg.install_source == "live-clone" {
        println!("==> [sealinstall] Deploying Seal Linux rootfs from live environment...");
        run_step(
            dry_run,
            "rsync",
            &[
                "-aHAX",
                "--numeric-ids",
                "--exclude=/dev/*",
                "--exclude=/proc/*",
                "--exclude=/sys/*",
                "--exclude=/run/*",
                "--exclude=/tmp/*",
                "--exclude=/mnt/*",
                "--exclude=/media/*",
                "--exclude=/lib/live/*",
                "--exclude=/cdrom/*",
                "/",
                &format!("{}/", mnt_str),
            ],
        )?;
    } else {
        println!(
            "==> [sealinstall] Building LFS + KDE Plasma from source into {}...",
            mnt_str
        );
        let builder = "/usr/share/seal/build-lfs-plasma-all-in-one.sh";
        let mut args = vec![
            builder,
            "--lfs",
            &mnt_str,
            "--init",
            &cfg.init_system,
            "--yes",
        ];
        if !cfg.enable_rust_userspace {
            args.push("--no-rust-lfs");
        }
        if !cfg.enable_peloader {
            args.push("--no-peloader");
        }
        run_step(dry_run, "sh", &args)?;
    }

    // 5. Write system configuration (fstab, hostname, hosts, timezone, locale, swap, user)
    let (efi_uuid, root_uuid) = if dry_run {
        ("DRYRUN-EFI-UUID".to_string(), "DRYRUN-ROOT-UUID".to_string())
    } else {
        (
            capture_cmd("blkid", &["-s", "UUID", "-o", "value", &efi_part])?,
            capture_cmd("blkid", &["-s", "UUID", "-o", "value", &root_part])?,
        )
    };

    let fs_opts = match cfg.filesystem.as_str() {
        "btrfs" => "defaults,noatime,compress=zstd",
        _ => "defaults,noatime",
    };

    let mut fstab = format!(
        "# Seal Linux /etc/fstab (generated by sealinstall)\n\
         UUID={}  /          {}  {}  0 1\n\
         UUID={}  /boot/efi  vfat  umask=0077  0 2\n",
        root_uuid, cfg.filesystem, fs_opts, efi_uuid
    );

    if cfg.swap_mode == "swapfile" {
        run_step(dry_run, "fallocate", &["-l", "4G", &format!("{}/swapfile", mnt_str)])?;
        run_step(dry_run, "chmod", &["600", &format!("{}/swapfile", mnt_str)])?;
        run_step(dry_run, "mkswap", &[&format!("{}/swapfile", mnt_str)])?;
        fstab.push_str("/swapfile  none  swap  sw  0 0\n");
    }

    if dry_run {
        println!(
            "[dry-run] write {}/etc/fstab, /etc/hostname ({}), /etc/locale.conf ({})",
            mnt_str, cfg.hostname, cfg.locale
        );
        println!(
            "[dry-run] configure timezone={} swap={} user={} (sudo={})",
            cfg.timezone, cfg.swap_mode, cfg.username, cfg.user_sudo
        );
        if cfg.target_mode == "partition" {
            println!(
                "[dry-run] install bootloader ({}) into shared EFI {} with --bootloader-id=SealLinux (preserves Windows Boot Manager & adds chainload entry if detected)",
                cfg.bootloader, efi_part
            );
        } else {
            println!(
                "[dry-run] install bootloader ({}) into {}/boot/efi",
                cfg.bootloader, mnt_str
            );
        }
        println!("==> [sealinstall] Dry-run complete.");
        return Ok(());
    }

    for d in [
        "dev",
        "proc",
        "sys",
        "run",
        "tmp",
        "etc/sealinstall",
        "etc/sudoers.d",
    ] {
        let _ = fs::create_dir_all(mount_root.join(d));
    }
    let _ = run_step(false, "chmod", &["1777", &format!("{}/tmp", mnt_str)]);

    fs::write(mount_root.join("etc/fstab"), fstab)
        .map_err(|e| format!("failed writing fstab: {}", e))?;
    fs::write(mount_root.join("etc/hostname"), format!("{}\n", cfg.hostname))
        .map_err(|e| format!("failed writing hostname: {}", e))?;
    fs::write(
        mount_root.join("etc/hosts"),
        format!(
            "127.0.0.1 localhost\n127.0.1.1 {}\n::1 localhost\n",
            cfg.hostname
        ),
    )
    .map_err(|e| format!("failed writing hosts: {}", e))?;
    fs::write(
        mount_root.join("etc/locale.conf"),
        format!("LANG={}\n", cfg.locale),
    )
    .map_err(|e| format!("failed writing locale.conf: {}", e))?;
    cfg.save(&mount_root.join("etc/sealinstall/installed.conf"))?;

    // Lightweight zram swap configuration
    if cfg.swap_mode == "zram" {
        let _ = fs::create_dir_all(mount_root.join("etc/systemd"));
        let _ = fs::write(
            mount_root.join("etc/systemd/zram-generator.conf"),
            "[zram0]\nzram-size = min(ram / 2, 4096)\ncompression-algorithm = zstd\n",
        );
    }

    // Bind virtual filesystems for chroot configuration & bootloader install
    run_step(false, "mount", &["--bind", "/dev", &format!("{}/dev", mnt_str)])?;
    run_step(false, "mount", &["-t", "proc", "proc", &format!("{}/proc", mnt_str)])?;
    run_step(false, "mount", &["-t", "sysfs", "sysfs", &format!("{}/sys", mnt_str)])?;
    run_step(false, "mount", &["-t", "tmpfs", "tmpfs", &format!("{}/run", mnt_str)])?;

    // Timezone & user creation inside target chroot
    let tz_target = format!("/usr/share/zoneinfo/{}", cfg.timezone);
    let _ = run_step(
        false,
        "chroot",
        &[&mnt_str, "ln", "-sf", &tz_target, "/etc/localtime"],
    );

    let user_cmd = if cfg.user_sudo {
        format!(
            "id -u {u} >/dev/null 2>&1 || useradd -m -s /bin/bash {u}; \
             (getent group sudo >/dev/null 2>&1 && usermod -aG sudo {u}) || true; \
             (getent group wheel >/dev/null 2>&1 && usermod -aG wheel {u}) || true; \
             printf '%s ALL=(ALL:ALL) NOPASSWD: ALL\\n' '{u}' > /etc/sudoers.d/10-seal-user; \
             chmod 0440 /etc/sudoers.d/10-seal-user",
            u = cfg.username
        )
    } else {
        format!(
            "id -u {u} >/dev/null 2>&1 || useradd -m -s /bin/bash {u}",
            u = cfg.username
        )
    };
    let _ = run_step(false, "chroot", &[&mnt_str, "/bin/sh", "-c", &user_cmd]);

    // Profile toggle (if minimal-console, disable SDDM so system boots ultra-lean)
    if cfg.profile == "minimal-console" && cfg.init_system == "systemd" {
        let _ = run_step(false, "chroot", &[&mnt_str, "systemctl", "disable", "sddm"]);
    }

    // Install bootloader (preserving Windows Boot Manager in dual-boot partition mode!)
    let (vmlinuz_rel, initrd_rel) = find_kernel_in_boot(&mount_root);
    let has_windows_efi = mount_root
        .join("boot/efi/EFI/Microsoft/Boot/bootmgfw.efi")
        .is_file();

    if cfg.bootloader == "sealboot" {
        let efi_sb_dir = mount_root.join("boot/efi/EFI/SealBoot");
        let efi_boot_dir = mount_root.join("boot/efi/EFI/BOOT");
        let _ = fs::create_dir_all(&efi_sb_dir);
        let _ = fs::create_dir_all(&efi_boot_dir);

        // Copy kernel & initrd onto the EFI System Partition so sealboot EFI Stub can load them directly
        let src_vmlinuz = mount_root.join(vmlinuz_rel.trim_start_matches('/'));
        if src_vmlinuz.is_file() {
            let _ = fs::copy(&src_vmlinuz, mount_root.join("boot/efi/vmlinuz"));
        }
        let mut initrd_opt = String::new();
        if let Some(ref initrd) = initrd_rel {
            let src_initrd = mount_root.join(initrd.trim_start_matches('/'));
            if src_initrd.is_file() {
                let _ = fs::copy(&src_initrd, mount_root.join("boot/efi/initrd.img"));
                initrd_opt = " initrd=\\initrd.img".to_string();
            }
        }

        // Install sealboot.efi binary from /usr/share/seal/sealboot.efi
        let sb_src = mount_root.join("usr/share/seal/sealboot.efi");
        if sb_src.is_file() {
            let _ = fs::copy(&sb_src, efi_sb_dir.join("sealbootx64.efi"));
            if cfg.target_mode != "partition" {
                let _ = fs::copy(&sb_src, efi_boot_dir.join("BOOTX64.EFI"));
            }
        } else {
            println!("warning: /usr/share/seal/sealboot.efi not found in rootfs; copy sealboot.efi to /boot/efi/EFI/SealBoot/sealbootx64.efi");
        }

        let mut sb_conf = format!(
            "# SealBoot UEFI configuration (generated by sealinstall)\n\
             timeout=5\n\n\
             [entry]\n\
             title=Seal Linux 0.1.0 ({})\n\
             path=\\vmlinuz\n\
             options=root=UUID={}{} rw quiet\n\n\
             [entry]\n\
             title=Seal Linux 0.1.0 (Recovery Console)\n\
             path=\\vmlinuz\n\
             options=root=UUID={}{} rw\n",
            cfg.profile, root_uuid, initrd_opt, root_uuid, initrd_opt
        );
        if has_windows_efi {
            sb_conf.push_str(
                "\n[entry]\ntitle=Windows Boot Manager\npath=\\EFI\\Microsoft\\Boot\\bootmgfw.efi\noptions=\n",
            );
        }
        fs::write(efi_sb_dir.join("sealboot.conf"), sb_conf)
            .map_err(|e| format!("failed writing sealboot.conf: {}", e))?;
    } else if cfg.bootloader == "systemd-boot" {
        let _ = run_step(
            false,
            "chroot",
            &[&mnt_str, "bootctl", "--esp-path=/boot/efi", "install"],
        );
        let _ = fs::create_dir_all(mount_root.join("boot/efi/loader/entries"));
        let mut entry = format!("title   Seal Linux 0.1.0\nlinux   {}\n", vmlinuz_rel);
        if let Some(ref initrd) = initrd_rel {
            entry.push_str(&format!("initrd  {}\n", initrd));
        }
        entry.push_str(&format!("options root=UUID={} rw quiet\n", root_uuid));
        let _ = fs::write(mount_root.join("boot/efi/loader/entries/seal.conf"), entry);
    } else {
        let _ = fs::create_dir_all(mount_root.join("boot/grub"));
        let initrd_line = initrd_rel
            .as_ref()
            .map(|p| format!("    initrd {}\n", p))
            .unwrap_or_default();
        let mut grub_cfg = format!(
            "set default=0\nset timeout=5\n\n\
             menuentry \"Seal Linux 0.1.0 ({})\" {{\n\
             \x20   search --no-floppy --fs-uuid --set=root {}\n\
             \x20   linux {} root=UUID={} rw quiet\n\
             {}}}\n",
            cfg.profile, root_uuid, vmlinuz_rel, root_uuid, initrd_line
        );

        if has_windows_efi {
            grub_cfg.push_str(&format!(
                "\nmenuentry \"Windows Boot Manager\" {{\n\
                 \x20   insmod chain\n\
                 \x20   search --no-floppy --fs-uuid --set=root {}\n\
                 \x20   chainloader /EFI/Microsoft/Boot/bootmgfw.efi\n\
                 }}\n",
                efi_uuid
            ));
        }

        fs::write(mount_root.join("boot/grub/grub.cfg"), grub_cfg)
            .map_err(|e| format!("failed writing grub.cfg: {}", e))?;

        if cfg.target_mode == "partition" {
            // Dual-boot safe: install under \EFI\SealLinux without overwriting \EFI\Microsoft or fallback BOOTX64.EFI
            let res = run_step(
                false,
                "chroot",
                &[
                    &mnt_str,
                    "grub-install",
                    "--target=x86_64-efi",
                    "--efi-directory=/boot/efi",
                    "--boot-directory=/boot",
                    "--bootloader-id=SealLinux",
                ],
            );
            if res.is_err() {
                run_step(
                    false,
                    "chroot",
                    &[
                        &mnt_str,
                        "grub-install",
                        "--target=x86_64-efi",
                        "--efi-directory=/boot/efi",
                        "--boot-directory=/boot",
                        "--bootloader-id=SealLinux",
                        "--no-nvram",
                    ],
                )?;
            }
        } else {
            run_step(
                false,
                "chroot",
                &[
                    &mnt_str,
                    "grub-install",
                    "--target=x86_64-efi",
                    "--efi-directory=/boot/efi",
                    "--boot-directory=/boot",
                    "--removable",
                    "--no-nvram",
                ],
            )?;
        }
    }

    let _ = run_step(false, "sync", &[]);
    drop(guard);

    println!("==> [sealinstall] Seal Linux installation completed successfully!");
    if has_windows_efi {
        println!("    Detected Windows Boot Manager and added it to your GRUB boot menu.");
    }
    println!(
        "    Set a password on first boot or run: passwd {}",
        cfg.username
    );
    Ok(())
}
__LFS_AIO_EOF__
    mkdir -p "${_ees_dst}/sealflash"
    cat > "${_ees_dst}/sealflash/Cargo.toml" << '__LFS_AIO_EOF__'
[package]
name = "sealflash"
version = "0.1.0"
edition = "2021"
description = "sealflash — Cross-platform (Linux + Windows) Rust bootable USB flasher with SHA-256 verification"
license = "MIT"

[[bin]]
name = "sealflash"
path = "src/main.rs"

[profile.release]
opt-level = "z"
lto = true
codegen-units = 1
strip = true
panic = "abort"
__LFS_AIO_EOF__
    mkdir -p "${_ees_dst}/sealflash/src"
    cat > "${_ees_dst}/sealflash/src/main.rs" << '__LFS_AIO_EOF__'
//! `sealflash` — Cross-platform Rust bootable USB creator for Seal Linux ISOs & raw images.

mod devices;
mod flash;
mod sha256;

use std::env;
use std::io::{self, Write};
use std::path::Path;
use std::process;

const VERSION: &str = "0.1.0";

fn print_usage() {
    println!("sealflash {} — Bootable USB creator for Seal Linux (Linux & Windows)", VERSION);
    println!();
    println!("USAGE:");
    println!("    sealflash                                            (Interactive USB flash wizard)");
    println!("    sealflash list                                       (List removable USB drives)");
    println!("    sealflash write <image.iso|.img> <device> [OPTIONS]  (Flash image to USB)");
    println!("    sealflash verify <image.iso|.img> <device>           (Verify USB SHA-256)");
    println!();
    println!("OPTIONS:");
    println!("    --no-verify             Skip SHA-256 readback verification after flashing");
    println!("    --allow-non-removable   Allow writing to a file or non-USB device");
    println!("    --yes                   Skip interactive YES confirmation prompt");
    println!("    --dry-run               Print steps without touching target device");
    println!("    -V, --version           Show version");
    println!("    -h, --help              Show help");
}

fn prompt(msg: &str) -> String {
    print!("{}", msg);
    let _ = io::stdout().flush();
    let mut s = String::new();
    let _ = io::stdin().read_line(&mut s);
    s.trim().to_string()
}

fn cmd_list() {
    let devs = devices::list_usb_devices();
    if devs.is_empty() {
        println!("No removable USB drives detected.");
        println!("(Plug in a USB drive, or pass a path explicitly with `sealflash write`.)");
        return;
    }
    println!("Detected removable USB drives:");
    for (i, d) in devs.iter().enumerate() {
        println!("  {}) {:<20} {:>10}  {}", i + 1, d.path, d.size_human(), d.model);
    }
}

fn run_interactive() -> Result<(), String> {
    println!("==============================================================");
    println!("  SEALFLASH {} — Seal Linux Bootable USB Creator", VERSION);
    println!("==============================================================");

    let img_path = prompt("Path to .iso or .img file: ");
    if img_path.is_empty() {
        return Err("no image path provided".into());
    }

    let devs = devices::list_usb_devices();
    let target = if devs.is_empty() {
        println!("No removable USB drives auto-detected.");
        prompt("Target USB device path (e.g. /dev/sdb or \\\\.\\PhysicalDrive1): ")
    } else {
        println!("\nRemovable USB drives:");
        for (i, d) in devs.iter().enumerate() {
            println!("  {}) {:<20} {:>10}  {}", i + 1, d.path, d.size_human(), d.model);
        }
        let sel = prompt("Select drive number (or enter path): ");
        if let Ok(idx) = sel.parse::<usize>() {
            if idx >= 1 && idx <= devs.len() {
                devs[idx - 1].path.clone()
            } else {
                sel
            }
        } else {
            sel
        }
    };

    if target.is_empty() {
        return Err("no target USB device selected".into());
    }

    println!("\nWARNING: ALL DATA ON '{}' WILL BE PERMANENTLY ERASED!", target);
    if prompt("Type YES to flash: ") != "YES" {
        println!("Cancelled.");
        return Ok(());
    }

    flash::write_image(Path::new(&img_path), &target, true, false, false)
}

fn cmd_write(args: &[String]) -> Result<(), String> {
    if args.len() < 2 {
        return Err("usage: sealflash write <image.iso|.img> <device> [options]".into());
    }
    let img_path = Path::new(&args[0]);
    let dev_path = &args[1];
    let mut verify = true;
    let mut allow_non_removable = false;
    let mut yes = false;
    let mut dry_run = false;

    for flag in &args[2..] {
        match flag.as_str() {
            "--verify" => verify = true,
            "--no-verify" => verify = false,
            "--allow-non-removable" => allow_non_removable = true,
            "--yes" | "-y" => yes = true,
            "--dry-run" => dry_run = true,
            other => return Err(format!("unknown option '{}'", other)),
        }
    }

    if !yes && !dry_run {
        println!("WARNING: ALL DATA ON '{}' WILL BE ERASED!", dev_path);
        if prompt("Type YES to proceed: ") != "YES" {
            println!("Cancelled.");
            return Ok(());
        }
    }

    flash::write_image(img_path, dev_path, verify, allow_non_removable, dry_run)
}

fn main() {
    let args: Vec<String> = env::args().collect();
    if args.len() == 1 {
        if let Err(e) = run_interactive() {
            eprintln!("sealflash: {}", e);
            process::exit(1);
        }
        return;
    }

    let res = match args[1].as_str() {
        "-h" | "--help" | "help" => {
            print_usage();
            Ok(())
        }
        "-V" | "--version" | "version" => {
            println!("sealflash {}", VERSION);
            Ok(())
        }
        "list" | "ls" => {
            cmd_list();
            Ok(())
        }
        "write" | "flash" => cmd_write(&args[2..]),
        "verify" => {
            if args.len() != 4 {
                Err("usage: sealflash verify <image.iso|.img> <device>".into())
            } else {
                flash::verify_image(Path::new(&args[2]), &args[3])
            }
        }
        other => Err(format!("unknown command '{}' (try 'sealflash --help')", other)),
    };

    if let Err(e) = res {
        eprintln!("sealflash: {}", e);
        process::exit(1);
    }
}
__LFS_AIO_EOF__
    mkdir -p "${_ees_dst}/sealflash/src"
    cat > "${_ees_dst}/sealflash/src/devices.rs" << '__LFS_AIO_EOF__'
//! Removable USB drive discovery and pre-flash unmounting (Linux + Windows).

#[derive(Debug, Clone)]
pub struct UsbDevice {
    pub path: String,
    pub size_bytes: u64,
    pub model: String,
    #[allow(dead_code)]
    pub removable: bool,
}

impl UsbDevice {
    pub fn size_human(&self) -> String {
        let gb = self.size_bytes as f64 / (1024.0 * 1024.0 * 1024.0);
        if gb >= 1.0 {
            format!("{:.1} GiB", gb)
        } else {
            format!("{:.1} MiB", self.size_bytes as f64 / (1024.0 * 1024.0))
        }
    }
}

#[cfg(target_os = "linux")]
pub fn list_usb_devices() -> Vec<UsbDevice> {
    use std::fs;
    let mut out = Vec::new();
    let entries = match fs::read_dir("/sys/block") {
        Ok(rd) => rd,
        Err(_) => return out,
    };

    for entry in entries.flatten() {
        let name = entry.file_name().to_string_lossy().into_owned();
        if name.starts_with("loop")
            || name.starts_with("ram")
            || name.starts_with("dm-")
            || name.starts_with("sr")
        {
            continue;
        }
        let sys = entry.path();
        let rem = fs::read_to_string(sys.join("removable"))
            .unwrap_or_default()
            .trim()
            .to_string();
        if rem != "1" {
            continue;
        }
        let sectors: u64 = fs::read_to_string(sys.join("size"))
            .unwrap_or_default()
            .trim()
            .parse()
            .unwrap_or(0);
        if sectors == 0 {
            continue;
        }
        let vendor = fs::read_to_string(sys.join("device/vendor"))
            .unwrap_or_default()
            .trim()
            .to_string();
        let model = fs::read_to_string(sys.join("device/model"))
            .unwrap_or_default()
            .trim()
            .to_string();
        let label = format!("{} {}", vendor, model).trim().to_string();

        out.push(UsbDevice {
            path: format!("/dev/{}", name),
            size_bytes: sectors * 512,
            model: if label.is_empty() {
                "USB Drive".to_string()
            } else {
                label
            },
            removable: true,
        });
    }
    out.sort_by(|a, b| a.path.cmp(&b.path));
    out
}

#[cfg(target_os = "windows")]
pub fn list_usb_devices() -> Vec<UsbDevice> {
    use std::process::Command;
    let ps = "Get-Disk | Where-Object { $_.BusType -eq 'USB' } | ForEach-Object { \"$($_.Number)|$($_.Size)|$($_.FriendlyName)\" }";
    let mut out = Vec::new();
    let res = Command::new("powershell")
        .args(["-NoProfile", "-Command", ps])
        .output();
    if let Ok(o) = res {
        if o.status.success() {
            for line in String::from_utf8_lossy(&o.stdout).lines() {
                let parts: Vec<&str> = line.trim().splitn(3, '|').collect();
                if parts.len() == 3 {
                    let num = parts[0].trim();
                    let size: u64 = parts[1].trim().parse().unwrap_or(0);
                    let model = parts[2].trim().to_string();
                    out.push(UsbDevice {
                        path: format!(r"\\.\PhysicalDrive{}", num),
                        size_bytes: size,
                        model,
                        removable: true,
                    });
                }
            }
        }
    }
    out
}

#[cfg(not(any(target_os = "linux", target_os = "windows")))]
pub fn list_usb_devices() -> Vec<UsbDevice> {
    Vec::new()
}

#[cfg(target_os = "linux")]
pub fn is_device_removable(dev_path: &str) -> bool {
    let base = dev_path.trim_start_matches("/dev/");
    let sys_rem = format!("/sys/block/{}/removable", base);
    std::fs::read_to_string(sys_rem)
        .map(|s| s.trim() == "1")
        .unwrap_or(false)
}

#[cfg(target_os = "windows")]
pub fn is_device_removable(dev_path: &str) -> bool {
    let list = list_usb_devices();
    list.iter()
        .any(|d| d.path.eq_ignore_ascii_case(dev_path))
}

#[cfg(not(any(target_os = "linux", target_os = "windows")))]
pub fn is_device_removable(_dev_path: &str) -> bool {
    false
}

#[cfg(target_os = "linux")]
pub fn prepare_device_for_write(dev_path: &str) -> Result<(), String> {
    use std::fs;
    use std::process::Command;

    if let Ok(mounts) = fs::read_to_string("/proc/mounts") {
        for line in mounts.lines() {
            let mut cols = line.split_whitespace();
            let src = match cols.next() {
                Some(s) => s,
                None => continue,
            };
            let mnt = match cols.next() {
                Some(m) => m,
                None => continue,
            };
            if src == dev_path || src.starts_with(dev_path) {
                println!("  Unmounting {} ({})...", src, mnt);
                let _ = Command::new("umount").arg(mnt).status();
            }
        }
    }
    Ok(())
}

#[cfg(target_os = "windows")]
pub fn prepare_device_for_write(dev_path: &str) -> Result<(), String> {
    use std::process::Command;

    if let Some(num_str) = dev_path
        .to_ascii_lowercase()
        .strip_prefix(r"\\.\physicaldrive")
    {
        if let Ok(num) = num_str.parse::<u32>() {
            let ps = format!(
                "Clear-Disk -Number {} -RemoveData -RemoveOEM -Confirm:$false -ErrorAction SilentlyContinue",
                num
            );
            let _ = Command::new("powershell")
                .args(["-NoProfile", "-Command", &ps])
                .status();
        }
    }
    Ok(())
}

#[cfg(not(any(target_os = "linux", target_os = "windows")))]
pub fn prepare_device_for_write(_dev_path: &str) -> Result<(), String> {
    Ok(())
}
__LFS_AIO_EOF__
    mkdir -p "${_ees_dst}/sealflash/src"
    cat > "${_ees_dst}/sealflash/src/flash.rs" << '__LFS_AIO_EOF__'
//! Raw ISO/IMG block writer with live MB/s progress bar and SHA-256 readback verification.

use std::fs::{File, OpenOptions};
use std::io::{self, Read, Write};
use std::path::Path;
use std::time::Instant;

use crate::devices;
use crate::sha256::{self, Sha256};

const CHUNK_SIZE: usize = 4 * 1024 * 1024; // 4 MiB aligned writes

fn print_progress(done: u64, total: u64, start: Instant) {
    let pct = if total > 0 {
        (done as f64 * 100.0) / (total as f64)
    } else {
        100.0
    };
    let secs = start.elapsed().as_secs_f64().max(0.001);
    let mb_s = (done as f64 / (1024.0 * 1024.0)) / secs;
    let filled = ((pct / 100.0) * 28.0).round() as usize;
    let bar: String = (0..28)
        .map(|i| if i < filled { '#' } else { '-' })
        .collect();
    print!(
        "\r  [{}] {:5.1}%  {:.1} / {:.1} MiB  ({:.1} MiB/s)   ",
        bar,
        pct,
        done as f64 / (1024.0 * 1024.0),
        total as f64 / (1024.0 * 1024.0),
        mb_s
    );
    let _ = io::stdout().flush();
}

pub fn write_image(
    image_path: &Path,
    device_path: &str,
    verify: bool,
    allow_non_removable: bool,
    dry_run: bool,
) -> Result<(), String> {
    let meta = std::fs::metadata(image_path)
        .map_err(|e| format!("cannot read image '{}': {}", image_path.display(), e))?;
    if !meta.is_file() {
        return Err(format!("'{}' is not a regular file", image_path.display()));
    }
    let total_bytes = meta.len();
    if total_bytes == 0 {
        return Err("image file is empty (0 bytes)".into());
    }

    if !allow_non_removable && !dry_run && !devices::is_device_removable(device_path) {
        return Err(format!(
            "REFUSED: '{}' is NOT detected as a removable USB drive! \
             (Pass --allow-non-removable only if writing to a test file or explicit disk.)",
            device_path
        ));
    }

    // Fail fast if a detected USB drive is smaller than the image
    if !dry_run {
        if let Some(usb) = devices::list_usb_devices()
            .into_iter()
            .find(|d| d.path.eq_ignore_ascii_case(device_path))
        {
            if usb.size_bytes > 0 && usb.size_bytes < total_bytes {
                return Err(format!(
                    "target USB '{}' ({}) is smaller than image ({:.1} MiB)",
                    device_path,
                    usb.size_human(),
                    total_bytes as f64 / (1024.0 * 1024.0)
                ));
            }
        }
    }

    println!("==> [sealflash] Image:  {} ({:.1} MiB)", image_path.display(), total_bytes as f64 / (1024.0 * 1024.0));
    println!("==> [sealflash] Target: {}", device_path);

    if dry_run {
        println!("[dry-run] unmount partitions on {}", device_path);
        println!("[dry-run] stream {} bytes in 4 MiB chunks -> {} + fsync", total_bytes, device_path);
        if verify {
            println!("[dry-run] read back {} bytes from {} and verify SHA-256", total_bytes, device_path);
        }
        return Ok(());
    }

    devices::prepare_device_for_write(device_path)?;

    let mut src = File::open(image_path)
        .map_err(|e| format!("failed opening {}: {}", image_path.display(), e))?;

    let mut dst = OpenOptions::new()
        .write(true)
        .create(allow_non_removable)
        .open(device_path)
        .map_err(|e| {
            format!(
                "failed opening '{}' for raw write (run as root / Administrator): {}",
                device_path, e
            )
        })?;

    let mut buf = vec![0u8; CHUNK_SIZE];
    let mut written: u64 = 0;
    let mut hasher = Sha256::new();
    let start = Instant::now();

    println!("==> [sealflash] Flashing image...");
    loop {
        let n = src
            .read(&mut buf)
            .map_err(|e| format!("read error: {}", e))?;
        if n == 0 {
            break;
        }
        // Pad final partial sector to 512 bytes when writing to raw Windows/Linux block devices
        let write_len = if n % 512 != 0 {
            let aligned = (n + 511) & !511;
            for b in &mut buf[n..aligned] {
                *b = 0;
            }
            aligned
        } else {
            n
        };

        dst.write_all(&buf[..write_len])
            .map_err(|e| format!("write error on {}: {}", device_path, e))?;
        hasher.update(&buf[..n]);
        written += n as u64;
        print_progress(written, total_bytes, start);
    }
    println!();

    println!("==> [sealflash] Flushing buffers (sync)...");
    dst.sync_all()
        .map_err(|e| format!("sync failed on {}: {}", device_path, e))?;
    drop(dst);

    let src_hash = hasher.finalize_hex();
    println!("  Source SHA-256: {}", src_hash);

    if verify {
        println!("==> [sealflash] Verifying written bytes on {}...", device_path);
        let mut dev_in = File::open(device_path)
            .map_err(|e| format!("failed reopening {} for verification: {}", device_path, e))?;
        let dev_hash = sha256::hash_exact_bytes(&mut dev_in, total_bytes)
            .map_err(|e| format!("verification read failed: {}", e))?;
        println!("  USB    SHA-256: {}", dev_hash);
        if src_hash != dev_hash {
            return Err("SHA-256 MISMATCH! USB write may be corrupted — re-flash or try another drive.".into());
        }
        println!("==> [sealflash] VERIFIED OK! Bootable USB is ready.");
    } else {
        println!("==> [sealflash] Flash complete! Safely eject before rebooting.");
    }

    Ok(())
}

pub fn verify_image(image_path: &Path, device_path: &str) -> Result<(), String> {
    let meta = std::fs::metadata(image_path)
        .map_err(|e| format!("cannot read image '{}': {}", image_path.display(), e))?;
    let total = meta.len();

    println!("==> [sealflash] Hashing source image {}...", image_path.display());
    let mut src = File::open(image_path).map_err(|e| format!("open image failed: {}", e))?;
    let src_hash = sha256::hash_exact_bytes(&mut src, total)
        .map_err(|e| format!("source hash failed: {}", e))?;
    println!("  Source SHA-256: {}", src_hash);

    println!("==> [sealflash] Hashing first {} bytes of {}...", total, device_path);
    let mut dev = File::open(device_path)
        .map_err(|e| format!("open device '{}' failed (run as root/Admin): {}", device_path, e))?;
    let dev_hash = sha256::hash_exact_bytes(&mut dev, total)
        .map_err(|e| format!("device hash failed: {}", e))?;
    println!("  Target SHA-256: {}", dev_hash);

    if src_hash == dev_hash {
        println!("==> [sealflash] MATCH — USB matches source image byte-for-byte!");
        Ok(())
    } else {
        Err("SHA-256 MISMATCH between image and target device.".into())
    }
}
__LFS_AIO_EOF__
    mkdir -p "${_ees_dst}/sealflash/src"
    cat > "${_ees_dst}/sealflash/src/sha256.rs" << '__LFS_AIO_EOF__'
//! Pure-Rust FIPS 180-4 SHA-256 streaming hasher (zero external crates).

use std::io::{self, Read};

const H0: [u32; 8] = [
    0x6a09_e667, 0xbb67_ae85, 0x3c6e_f372, 0xa54f_f53a,
    0x510e_527f, 0x9b05_688c, 0x1f83_d9ab, 0x5be0_cd19,
];

const K: [u32; 64] = [
    0x428a_2f98, 0x7137_4491, 0xb5c0_fbcf, 0xe9b5_dba5,
    0x3956_c25b, 0x59f1_11f1, 0x923f_82a4, 0xab1c_5ed5,
    0xd807_aa98, 0x1283_5b01, 0x2431_85be, 0x550c_7dc3,
    0x72be_5d74, 0x80de_b1fe, 0x9bdc_06a7, 0xc19b_f174,
    0xe49b_69c1, 0xefbe_4786, 0x0fc1_9dc6, 0x240c_a1cc,
    0x2de9_2c6f, 0x4a74_84aa, 0x5cb0_a9dc, 0x76f9_88da,
    0x983e_5152, 0xa831_c66d, 0xb003_27c8, 0xbf59_7fc7,
    0xc6e0_0bf3, 0xd5a7_9147, 0x06ca_6351, 0x1429_2967,
    0x27b7_0a85, 0x2e1b_2138, 0x4d2c_6dfc, 0x5338_0d13,
    0x650a_7354, 0x766a_0abb, 0x81c2_c92e, 0x9272_2c85,
    0xa2bf_e8a1, 0xa81a_664b, 0xc24b_8b70, 0xc76c_51a3,
    0xd192_e819, 0xd699_0624, 0xf40e_3585, 0x106a_a070,
    0x19a4_c116, 0x1e37_6c08, 0x2748_774c, 0x34b0_bcb5,
    0x391c_0cb3, 0x4ed8_aa4a, 0x5b9c_ca4f, 0x682e_6ff3,
    0x748f_82ee, 0x78a5_636f, 0x84c8_7814, 0x8cc7_0208,
    0x90be_fffa, 0xa450_6ceb, 0xbef9_a3f7, 0xc671_78f2,
];

pub struct Sha256 {
    state: [u32; 8],
    buf: [u8; 64],
    buf_len: usize,
    total_len: u64,
}

impl Sha256 {
    pub fn new() -> Self {
        Self {
            state: H0,
            buf: [0u8; 64],
            buf_len: 0,
            total_len: 0,
        }
    }

    pub fn update(&mut self, mut data: &[u8]) {
        self.total_len = self.total_len.wrapping_add(data.len() as u64);

        if self.buf_len > 0 {
            let need = 64 - self.buf_len;
            let take = data.len().min(need);
            self.buf[self.buf_len..self.buf_len + take].copy_from_slice(&data[..take]);
            self.buf_len += take;
            data = &data[take..];
            if self.buf_len == 64 {
                let block = self.buf;
                self.compress(&block);
                self.buf_len = 0;
            }
        }

        while data.len() >= 64 {
            let mut block = [0u8; 64];
            block.copy_from_slice(&data[..64]);
            self.compress(&block);
            data = &data[64..];
        }

        if !data.is_empty() {
            self.buf[..data.len()].copy_from_slice(data);
            self.buf_len = data.len();
        }
    }

    #[inline(always)]
    fn compress(&mut self, block: &[u8; 64]) {
        let mut w = [0u32; 64];
        for i in 0..16 {
            w[i] = u32::from_be_bytes([
                block[i * 4],
                block[i * 4 + 1],
                block[i * 4 + 2],
                block[i * 4 + 3],
            ]);
        }
        for i in 16..64 {
            let s0 = w[i - 15].rotate_right(7) ^ w[i - 15].rotate_right(18) ^ (w[i - 15] >> 3);
            let s1 = w[i - 2].rotate_right(17) ^ w[i - 2].rotate_right(19) ^ (w[i - 2] >> 10);
            w[i] = w[i - 16]
                .wrapping_add(s0)
                .wrapping_add(w[i - 7])
                .wrapping_add(s1);
        }

        let [mut a, mut b, mut c, mut d, mut e, mut f, mut g, mut h] = self.state;
        for i in 0..64 {
            let s1 = e.rotate_right(6) ^ e.rotate_right(11) ^ e.rotate_right(25);
            let ch = (e & f) ^ ((!e) & g);
            let temp1 = h
                .wrapping_add(s1)
                .wrapping_add(ch)
                .wrapping_add(K[i])
                .wrapping_add(w[i]);
            let s0 = a.rotate_right(2) ^ a.rotate_right(13) ^ a.rotate_right(22);
            let maj = (a & b) ^ (a & c) ^ (b & c);
            let temp2 = s0.wrapping_add(maj);

            h = g;
            g = f;
            f = e;
            e = d.wrapping_add(temp1);
            d = c;
            c = b;
            b = a;
            a = temp1.wrapping_add(temp2);
        }

        self.state[0] = self.state[0].wrapping_add(a);
        self.state[1] = self.state[1].wrapping_add(b);
        self.state[2] = self.state[2].wrapping_add(c);
        self.state[3] = self.state[3].wrapping_add(d);
        self.state[4] = self.state[4].wrapping_add(e);
        self.state[5] = self.state[5].wrapping_add(f);
        self.state[6] = self.state[6].wrapping_add(g);
        self.state[7] = self.state[7].wrapping_add(h);
    }

    pub fn finalize_hex(mut self) -> String {
        let bit_len = self.total_len.wrapping_mul(8);
        self.update(&[0x80]);
        if self.buf_len > 56 {
            let pad = [0u8; 64];
            let rem = 64 - self.buf_len;
            self.update(&pad[..rem]);
        }
        let pad = [0u8; 56];
        let rem = 56 - self.buf_len;
        if rem > 0 {
            self.update(&pad[..rem]);
        }
        self.update(&bit_len.to_be_bytes());

        let mut out = String::with_capacity(64);
        for word in &self.state {
            out.push_str(&format!("{:08x}", word));
        }
        out
    }
}

pub fn hash_exact_bytes<R: Read>(reader: &mut R, mut remaining: u64) -> io::Result<String> {
    let mut hasher = Sha256::new();
    let mut buf = vec![0u8; 1024 * 1024];
    while remaining > 0 {
        let to_read = (remaining as usize).min(buf.len());
        let n = reader.read(&mut buf[..to_read])?;
        if n == 0 {
            return Err(io::Error::new(
                io::ErrorKind::UnexpectedEof,
                "device ended before expected image length",
            ));
        }
        hasher.update(&buf[..n]);
        remaining -= n as u64;
    }
    Ok(hasher.finalize_hex())
}
__LFS_AIO_EOF__
    mkdir -p "${_ees_dst}/sealboot"
    cat > "${_ees_dst}/sealboot/Cargo.toml" << '__LFS_AIO_EOF__'
[package]
name = "sealboot"
version = "0.1.0"
edition = "2021"
description = "sealboot — Custom #![no_std] Rust x86-64 UEFI bootloader for Seal Linux (Linux EFI Stub + Windows chainloading + GOP logo)"
license = "MIT"

[[bin]]
name = "sealboot"
path = "src/main.rs"

[profile.release]
opt-level = "z"
lto = true
codegen-units = 1
panic = "abort"
__LFS_AIO_EOF__
    mkdir -p "${_ees_dst}/sealboot/src"
    cat > "${_ees_dst}/sealboot/src/main.rs" << '__LFS_AIO_EOF__'
//! `sealboot` — Custom `#![no_std]` Rust x86-64 UEFI Bootloader (`BOOTX64.EFI`).
//!
//! Capabilities:
//!   - Parses `\EFI\SealBoot\sealboot.conf` from the EFI System Partition (ESP)
//!   - Auto-detects Linux kernels (`\vmlinuz`), GRUB (`\EFI\SealLinux\grubx64.efi`),
//!     and Windows Boot Manager (`\EFI\Microsoft\Boot\bootmgfw.efi`)
//!   - Renders the Seal Linux hexagonal crystal emblem via UEFI GOP + interactive boot menu
//!   - Boots Linux kernels natively via EFI Stub (`LoadImage` + UTF-16 `load_options` + `StartImage`)
//!     and chainloads Windows / GRUB seamlessly

#![no_std]
#![no_main]

mod config;
mod fs;
mod gop;
mod uefi;

use core::ffi::c_void;
use core::panic::PanicInfo;
use core::ptr;

use config::{BootConfig, BootEntry, EntryKind, FixedStr};
use uefi::{
    ascii_to_utf16, print_ascii, EfiBootServices, EfiFileProtocol, EfiHandle, EfiInputKey,
    EfiLoadedImageProtocol, EfiSimpleTextInputProtocol, EfiSimpleTextOutputProtocol,
    EfiStatus, EfiSystemTable, ATTR_BLACK_ON_CYAN, ATTR_CYAN_ON_BLACK, ATTR_GRAY_ON_BLACK,
    ATTR_WHITE_ON_BLACK, ATTR_YELLOW_ON_BLACK, EFI_LOADED_IMAGE_PROTOCOL_GUID, EFI_RESET_COLD,
    EFI_RESET_SHUTDOWN, EFI_SUCCESS, SCAN_DOWN, SCAN_UP,
};

#[panic_handler]
fn panic(_info: &PanicInfo) -> ! {
    loop {
        core::hint::spin_loop();
    }
}

fn load_config(
    bs: *mut EfiBootServices,
    root: *mut EfiFileProtocol,
) -> BootConfig {
    let mut cfg = BootConfig::new();

    if let Some((buf, len)) = fs::read_file_pool(bs, root, "\\EFI\\SealBoot\\sealboot.conf") {
        let slice = unsafe { core::slice::from_raw_parts(buf, len) };
        if let Ok(text) = core::str::from_utf8(slice) {
            cfg.parse_into(text);
        }
        unsafe { ((*bs).free_pool)(buf) };
    }

    // Auto-discover entries if sealboot.conf had none
    if cfg.count == 0 {
        if fs::file_exists(root, "\\vmlinuz") {
            cfg.push(BootEntry::image(
                "Seal Linux 0.1.0 (EFI Stub — KDE Plasma)",
                "\\vmlinuz",
                "root=LABEL=SEALROOT initrd=\\initrd.img rw quiet",
            ));
            cfg.push(BootEntry::image(
                "Seal Linux 0.1.0 (Recovery Console)",
                "\\vmlinuz",
                "root=LABEL=SEALROOT initrd=\\initrd.img rw",
            ));
        }
        if fs::file_exists(root, "\\EFI\\SealLinux\\grubx64.efi") {
            cfg.push(BootEntry::image(
                "Seal Linux (GRUB UEFI)",
                "\\EFI\\SealLinux\\grubx64.efi",
                "",
            ));
        }
        if fs::file_exists(root, "\\EFI\\Microsoft\\Boot\\bootmgfw.efi") {
            cfg.push(BootEntry::image(
                "Windows Boot Manager",
                "\\EFI\\Microsoft\\Boot\\bootmgfw.efi",
                "",
            ));
        }
    }

    // Always append Reboot & Shutdown utility entries
    cfg.push(BootEntry {
        title: FixedStr::from_str("Reboot System"),
        path: FixedStr::empty(),
        options: FixedStr::empty(),
        kind: EntryKind::Reboot,
    });
    cfg.push(BootEntry {
        title: FixedStr::from_str("Power Off"),
        path: FixedStr::empty(),
        options: FixedStr::empty(),
        kind: EntryKind::Shutdown,
    });

    cfg
}

fn draw_countdown(
    con_out: *mut EfiSimpleTextOutputProtocol,
    row: usize,
    countdown: Option<u32>,
) {
    unsafe {
        ((*con_out).set_cursor_position)(con_out, 2, row);
        if let Some(secs) = countdown {
            ((*con_out).set_attribute)(con_out, ATTR_YELLOW_ON_BLACK);
            print_ascii(con_out, "Auto-booting default entry in ");
            let digit = [b'0' + (secs.min(9) as u8)];
            if let Ok(s) = core::str::from_utf8(&digit) {
                print_ascii(con_out, s);
            }
            print_ascii(con_out, "s...        ");
        } else {
            ((*con_out).set_attribute)(con_out, ATTR_GRAY_ON_BLACK);
            print_ascii(con_out, "Auto-boot timer paused.                       ");
        }
    }
}

fn draw_menu(
    bs: *mut EfiBootServices,
    con_out: *mut EfiSimpleTextOutputProtocol,
    cfg: &BootConfig,
    selected: usize,
    countdown: Option<u32>,
) {
    unsafe {
        ((*con_out).set_attribute)(con_out, ATTR_WHITE_ON_BLACK);
        ((*con_out).clear_screen)(con_out);
        ((*con_out).enable_cursor)(con_out, false);
        ((*con_out).set_cursor_position)(con_out, 2, 1);
        ((*con_out).set_attribute)(con_out, ATTR_CYAN_ON_BLACK);
    }

    print_ascii(con_out, "========================================================\n");
    print_ascii(con_out, "  SEALBOOT 0.1.0 — Seal Linux UEFI Boot Manager (Rust)\n");
    print_ascii(con_out, "========================================================\n\n");

    for i in 0..cfg.count {
        let entry = &cfg.entries[i];
        unsafe {
            ((*con_out).set_cursor_position)(con_out, 3, 6 + i * 2);
            if i == selected {
                ((*con_out).set_attribute)(con_out, ATTR_BLACK_ON_CYAN);
            } else {
                ((*con_out).set_attribute)(con_out, ATTR_WHITE_ON_BLACK);
            }
        }
        if i == selected {
            print_ascii(con_out, " > ");
        } else {
            print_ascii(con_out, "   ");
        }
        print_ascii(con_out, entry.title.as_str());
        print_ascii(con_out, "   ");
    }

    unsafe {
        ((*con_out).set_attribute)(con_out, ATTR_GRAY_ON_BLACK);
        ((*con_out).set_cursor_position)(con_out, 2, 8 + cfg.count * 2);
    }
    print_ascii(
        con_out,
        "Controls: [Up/Down] Select  [Enter] Boot  [R] Reboot  [S] Power Off\n",
    );

    draw_countdown(con_out, 10 + cfg.count * 2, countdown);

    // Render Seal Linux hexagonal crystal emblem in top-right UEFI framebuffer
    gop::draw_seal_crest(bs);
}

fn poll_key(con_in: *mut EfiSimpleTextInputProtocol) -> Option<EfiInputKey> {
    let mut key = EfiInputKey::default();
    let st = unsafe { ((*con_in).read_key_stroke)(con_in, &mut key) };
    if st == EFI_SUCCESS {
        Some(key)
    } else {
        None
    }
}

fn boot_efi_entry(
    image_handle: EfiHandle,
    device_handle: EfiHandle,
    bs: *mut EfiBootServices,
    root: *mut EfiFileProtocol,
    con_out: *mut EfiSimpleTextOutputProtocol,
    entry: &BootEntry,
) -> EfiStatus {
    unsafe {
        ((*con_out).set_attribute)(con_out, ATTR_CYAN_ON_BLACK);
        ((*con_out).clear_screen)(con_out);
        ((*con_out).enable_cursor)(con_out, true);
    }
    print_ascii(con_out, "sealboot: loading ");
    print_ascii(con_out, entry.path.as_str());
    print_ascii(con_out, " ...\n");

    let (img_buf, img_len) = match fs::read_file_pool(bs, root, entry.path.as_str()) {
        Some(pair) => pair,
        None => {
            unsafe { ((*con_out).set_attribute)(con_out, ATTR_YELLOW_ON_BLACK) };
            print_ascii(con_out, "sealboot: ERROR — file not found on EFI System Partition!\n");
            print_ascii(con_out, "Press any key to return to menu...\n");
            return 1;
        }
    };

    let mut child_handle: EfiHandle = ptr::null_mut();
    let load_st = unsafe {
        ((*bs).load_image)(
            false,
            image_handle,
            ptr::null(),
            img_buf,
            img_len,
            &mut child_handle,
        )
    };
    unsafe { ((*bs).free_pool)(img_buf) };

    if load_st != EFI_SUCCESS || child_handle.is_null() {
        unsafe { ((*con_out).set_attribute)(con_out, ATTR_YELLOW_ON_BLACK) };
        print_ascii(con_out, "sealboot: LoadImage failed (is CONFIG_EFI_STUB=y enabled?)\n");
        return load_st;
    }

    // Bind device_handle and UTF-16 kernel command line options on child LoadedImageProtocol
    let mut child_li_ptr: *mut c_void = ptr::null_mut();
    let mut wopts = [0u16; 256];
    let li_st = unsafe {
        ((*bs).handle_protocol)(
            child_handle,
            &EFI_LOADED_IMAGE_PROTOCOL_GUID,
            &mut child_li_ptr,
        )
    };
    if li_st == EFI_SUCCESS && !child_li_ptr.is_null() {
        let child_li = child_li_ptr as *mut EfiLoadedImageProtocol;
        unsafe {
            (*child_li).device_handle = device_handle;
            if !entry.options.is_empty() {
                let chars = ascii_to_utf16(entry.options.as_str(), &mut wopts);
                (*child_li).load_options = wopts.as_mut_ptr() as *mut c_void;
                (*child_li).load_options_size = ((chars + 1) * 2) as u32;
            }
        }
    }

    print_ascii(con_out, "sealboot: transferring control via StartImage...\n");
    let start_st = unsafe { ((*bs).start_image)(child_handle, ptr::null_mut(), ptr::null_mut()) };
    if start_st != EFI_SUCCESS {
        unsafe { ((*bs).unload_image)(child_handle) };
    }
    start_st
}

#[no_mangle]
pub extern "efiapi" fn efi_main(
    image_handle: EfiHandle,
    system_table: *mut EfiSystemTable,
) -> EfiStatus {
    let st = unsafe { &*system_table };
    let bs = st.boot_services;
    let rt = st.runtime_services;
    let con_in = st.con_in;
    let con_out = st.con_out;

    // Disable UEFI 5-minute watchdog timer so menu doesn't auto-reset
    unsafe {
        ((*bs).set_watchdog_timer)(0, 0, 0, ptr::null());
    }

    // Locate our own LoadedImageProtocol to obtain the EFI System Partition device handle
    let mut self_li_ptr: *mut c_void = ptr::null_mut();
    let li_status = unsafe {
        ((*bs).handle_protocol)(
            image_handle,
            &EFI_LOADED_IMAGE_PROTOCOL_GUID,
            &mut self_li_ptr,
        )
    };
    if li_status != EFI_SUCCESS || self_li_ptr.is_null() {
        print_ascii(con_out, "sealboot: failed to locate LoadedImageProtocol\n");
        return li_status;
    }
    let device_handle = unsafe { (*(self_li_ptr as *mut EfiLoadedImageProtocol)).device_handle };

    let root = match fs::open_root_volume(bs, device_handle) {
        Some(r) => r,
        None => {
            print_ascii(con_out, "sealboot: failed to open EFI System Partition volume\n");
            return 1;
        }
    };

    let cfg = load_config(bs, root);
    let mut selected: usize = 0;
    let mut timer: Option<u32> = if cfg.timeout_secs > 0 {
        Some(cfg.timeout_secs)
    } else {
        None
    };

    let countdown_row = 10 + cfg.count * 2;
    let mut full_redraw = true;

    loop {
        if full_redraw {
            draw_menu(bs, con_out, &cfg, selected, timer);
            full_redraw = false;
        }

        // Poll keyboard in 50ms slices; flicker-free in-place countdown updates
        let mut boot_now = false;
        let mut ticks = 0u32;
        loop {
            if let Some(key) = poll_key(con_in) {
                let had_timer = timer.is_some();
                timer = None;
                if key.scan_code == SCAN_UP {
                    selected = if selected == 0 {
                        cfg.count.saturating_sub(1)
                    } else {
                        selected - 1
                    };
                    full_redraw = true;
                    break;
                } else if key.scan_code == SCAN_DOWN {
                    selected = (selected + 1) % cfg.count.max(1);
                    full_redraw = true;
                    break;
                } else if key.unicode_char == b'r' as u16 || key.unicode_char == b'R' as u16 {
                    unsafe { ((*rt).reset_system)(EFI_RESET_COLD, EFI_SUCCESS, 0, ptr::null()) };
                } else if key.unicode_char == b's' as u16 || key.unicode_char == b'S' as u16 {
                    unsafe {
                        ((*rt).reset_system)(EFI_RESET_SHUTDOWN, EFI_SUCCESS, 0, ptr::null())
                    };
                } else if key.unicode_char == b'\r' as u16 || key.unicode_char == b'\n' as u16 {
                    boot_now = true;
                    break;
                } else if had_timer {
                    draw_countdown(con_out, countdown_row, None);
                }
            }

            unsafe {
                ((*bs).stall)(50_000); // 50ms
            }
            ticks += 1;
            if ticks >= 20 {
                ticks = 0;
                if let Some(rem) = timer {
                    if rem <= 1 {
                        boot_now = true;
                        break;
                    } else {
                        timer = Some(rem - 1);
                        draw_countdown(con_out, countdown_row, timer);
                    }
                }
            }
        }

        if boot_now && selected < cfg.count {
            full_redraw = true;
            let entry = cfg.entries[selected];
            match entry.kind {
                EntryKind::Reboot => unsafe {
                    ((*rt).reset_system)(EFI_RESET_COLD, EFI_SUCCESS, 0, ptr::null());
                },
                EntryKind::Shutdown => unsafe {
                    ((*rt).reset_system)(EFI_RESET_SHUTDOWN, EFI_SUCCESS, 0, ptr::null());
                },
                EntryKind::EfiImage => {
                    let status = boot_efi_entry(
                        image_handle,
                        device_handle,
                        bs,
                        root,
                        con_out,
                        &entry,
                    );
                    if status != EFI_SUCCESS {
                        // Wait for a keypress before returning to menu
                        while poll_key(con_in).is_none() {
                            unsafe { ((*bs).stall)(50_000) };
                        }
                    }
                }
            }
        }
    }
}
__LFS_AIO_EOF__
    mkdir -p "${_ees_dst}/sealboot/src"
    cat > "${_ees_dst}/sealboot/src/uefi.rs" << '__LFS_AIO_EOF__'
//! Minimal UEFI 2.10 x86-64 protocol & table bindings in pure `#![no_std]` Rust.
#![allow(dead_code)]

use core::ffi::c_void;

pub type EfiHandle = *mut c_void;
pub type EfiEvent = *mut c_void;
pub type EfiStatus = usize;

pub const EFI_SUCCESS: EfiStatus = 0;
pub const EFI_NOT_READY: EfiStatus = (1usize << 63) | 6;

pub const EFI_FILE_MODE_READ: u64 = 0x0000_0000_0000_0001;
pub const EFI_LOADER_DATA: u32 = 2;

pub const EFI_RESET_COLD: u32 = 0;
pub const EFI_RESET_SHUTDOWN: u32 = 2;

// UEFI console color attributes: foreground | (background << 4)
pub const ATTR_WHITE_ON_BLUE: usize = 0x0F | (0x01 << 4);
pub const ATTR_CYAN_ON_BLACK: usize = 0x0B;
pub const ATTR_YELLOW_ON_BLACK: usize = 0x0E;
pub const ATTR_WHITE_ON_BLACK: usize = 0x0F;
pub const ATTR_GRAY_ON_BLACK: usize = 0x07;
pub const ATTR_BLACK_ON_CYAN: usize = 0x00 | (0x03 << 4);

// Key scan codes
pub const SCAN_UP: u16 = 0x01;
pub const SCAN_DOWN: u16 = 0x02;
pub const SCAN_ESC: u16 = 0x17;

#[repr(C)]
#[derive(Clone, Copy)]
pub struct EfiGuid {
    pub data1: u32,
    pub data2: u16,
    pub data3: u16,
    pub data4: [u8; 8],
}

pub const EFI_LOADED_IMAGE_PROTOCOL_GUID: EfiGuid = EfiGuid {
    data1: 0x5B1B_31A1,
    data2: 0x9562,
    data3: 0x11d2,
    data4: [0x8E, 0x3F, 0x00, 0xA0, 0xC9, 0x69, 0x72, 0x3B],
};

pub const EFI_SIMPLE_FILE_SYSTEM_PROTOCOL_GUID: EfiGuid = EfiGuid {
    data1: 0x964e_5b22,
    data2: 0x6459,
    data3: 0x11d2,
    data4: [0x8e, 0x39, 0x00, 0xa0, 0xc9, 0x69, 0x72, 0x3b],
};

pub const EFI_FILE_INFO_GUID: EfiGuid = EfiGuid {
    data1: 0x0957_6e92,
    data2: 0x6d3f,
    data3: 0x11d2,
    data4: [0x8e, 0x39, 0x00, 0xa0, 0xc9, 0x69, 0x72, 0x3b],
};

pub const EFI_GRAPHICS_OUTPUT_PROTOCOL_GUID: EfiGuid = EfiGuid {
    data1: 0x9042_a9de,
    data2: 0x23dc,
    data3: 0x4a38,
    data4: [0x96, 0xfb, 0x7a, 0xde, 0xd0, 0x80, 0x51, 0x6a],
};

#[repr(C)]
pub struct EfiTableHeader {
    pub signature: u64,
    pub revision: u32,
    pub header_size: u32,
    pub crc32: u32,
    pub reserved: u32,
}

#[repr(C)]
#[derive(Clone, Copy, Default)]
pub struct EfiInputKey {
    pub scan_code: u16,
    pub unicode_char: u16,
}

#[repr(C)]
pub struct EfiSimpleTextInputProtocol {
    pub reset: extern "efiapi" fn(*mut Self, bool) -> EfiStatus,
    pub read_key_stroke: extern "efiapi" fn(*mut Self, *mut EfiInputKey) -> EfiStatus,
    pub wait_for_key: EfiEvent,
}

#[repr(C)]
pub struct EfiSimpleTextOutputProtocol {
    pub reset: extern "efiapi" fn(*mut Self, bool) -> EfiStatus,
    pub output_string: extern "efiapi" fn(*mut Self, *const u16) -> EfiStatus,
    pub test_string: *const c_void,
    pub query_mode: *const c_void,
    pub set_mode: *const c_void,
    pub set_attribute: extern "efiapi" fn(*mut Self, usize) -> EfiStatus,
    pub clear_screen: extern "efiapi" fn(*mut Self) -> EfiStatus,
    pub set_cursor_position: extern "efiapi" fn(*mut Self, usize, usize) -> EfiStatus,
    pub enable_cursor: extern "efiapi" fn(*mut Self, bool) -> EfiStatus,
}

#[repr(C)]
pub struct EfiRuntimeServices {
    pub hdr: EfiTableHeader,
    pub get_time: *const c_void,
    pub set_time: *const c_void,
    pub get_wakeup_time: *const c_void,
    pub set_wakeup_time: *const c_void,
    pub set_virtual_address_map: *const c_void,
    pub convert_pointer: *const c_void,
    pub get_variable: *const c_void,
    pub get_next_variable_name: *const c_void,
    pub set_variable: *const c_void,
    pub get_next_high_mono_count: *const c_void,
    pub reset_system: extern "efiapi" fn(u32, EfiStatus, usize, *const c_void) -> !,
}

#[repr(C)]
pub struct EfiBootServices {
    pub hdr: EfiTableHeader,
    // Task Priority Services
    pub raise_tpl: *const c_void,
    pub restore_tpl: *const c_void,
    // Memory Services
    pub allocate_pages: *const c_void,
    pub free_pages: *const c_void,
    pub get_memory_map: *const c_void,
    pub allocate_pool: extern "efiapi" fn(u32, usize, *mut *mut u8) -> EfiStatus,
    pub free_pool: extern "efiapi" fn(*mut u8) -> EfiStatus,
    // Event & Timer Services
    pub create_event: *const c_void,
    pub set_timer: *const c_void,
    pub wait_for_event: extern "efiapi" fn(usize, *mut EfiEvent, *mut usize) -> EfiStatus,
    pub signal_event: *const c_void,
    pub close_event: *const c_void,
    pub check_event: *const c_void,
    // Protocol Handler Services
    pub install_protocol_interface: *const c_void,
    pub reinstall_protocol_interface: *const c_void,
    pub uninstall_protocol_interface: *const c_void,
    pub handle_protocol:
        extern "efiapi" fn(EfiHandle, *const EfiGuid, *mut *mut c_void) -> EfiStatus,
    pub reserved: *const c_void,
    pub register_protocol_notify: *const c_void,
    pub locate_handle: *const c_void,
    pub locate_device_path: *const c_void,
    pub install_configuration_table: *const c_void,
    // Image Services
    pub load_image: extern "efiapi" fn(
        bool,
        EfiHandle,
        *const c_void,
        *const u8,
        usize,
        *mut EfiHandle,
    ) -> EfiStatus,
    pub start_image:
        extern "efiapi" fn(EfiHandle, *mut usize, *mut *mut u16) -> EfiStatus,
    pub exit: *const c_void,
    pub unload_image: extern "efiapi" fn(EfiHandle) -> EfiStatus,
    pub exit_boot_services: *const c_void,
    // Misc Services
    pub get_next_monotonic_count: *const c_void,
    pub stall: extern "efiapi" fn(usize) -> EfiStatus,
    pub set_watchdog_timer:
        extern "efiapi" fn(usize, u64, usize, *const u16) -> EfiStatus,
    // DriverSupport Services
    pub connect_controller: *const c_void,
    pub disconnect_controller: *const c_void,
    // Open/Close Protocol Services
    pub open_protocol: *const c_void,
    pub close_protocol: *const c_void,
    pub open_protocol_information: *const c_void,
    // Library Services
    pub protocols_per_handle: *const c_void,
    pub locate_handle_buffer: *const c_void,
    pub locate_protocol:
        extern "efiapi" fn(*const EfiGuid, *mut c_void, *mut *mut c_void) -> EfiStatus,
}

#[repr(C)]
pub struct EfiSystemTable {
    pub hdr: EfiTableHeader,
    pub firmware_vendor: *const u16,
    pub firmware_revision: u32,
    pub console_in_handle: EfiHandle,
    pub con_in: *mut EfiSimpleTextInputProtocol,
    pub console_out_handle: EfiHandle,
    pub con_out: *mut EfiSimpleTextOutputProtocol,
    pub standard_error_handle: EfiHandle,
    pub std_err: *mut EfiSimpleTextOutputProtocol,
    pub runtime_services: *mut EfiRuntimeServices,
    pub boot_services: *mut EfiBootServices,
}

#[repr(C)]
pub struct EfiLoadedImageProtocol {
    pub revision: u32,
    pub parent_handle: EfiHandle,
    pub system_table: *mut EfiSystemTable,
    pub device_handle: EfiHandle,
    pub file_path: *mut c_void,
    pub reserved: *mut c_void,
    pub load_options_size: u32,
    pub load_options: *mut c_void,
    pub image_base: *mut c_void,
    pub image_size: u64,
}

#[repr(C)]
pub struct EfiSimpleFileSystemProtocol {
    pub revision: u64,
    pub open_volume: extern "efiapi" fn(*mut Self, *mut *mut EfiFileProtocol) -> EfiStatus,
}

#[repr(C)]
pub struct EfiFileProtocol {
    pub revision: u64,
    pub open: extern "efiapi" fn(
        *mut Self,
        *mut *mut EfiFileProtocol,
        *const u16,
        u64,
        u64,
    ) -> EfiStatus,
    pub close: extern "efiapi" fn(*mut Self) -> EfiStatus,
    pub delete: *const c_void,
    pub read: extern "efiapi" fn(*mut Self, *mut usize, *mut u8) -> EfiStatus,
    pub write: *const c_void,
    pub get_position: *const c_void,
    pub set_position: *const c_void,
    pub get_info:
        extern "efiapi" fn(*mut Self, *const EfiGuid, *mut usize, *mut u8) -> EfiStatus,
}

#[repr(C)]
pub struct EfiGraphicsOutputModeInformation {
    pub version: u32,
    pub horizontal_resolution: u32,
    pub vertical_resolution: u32,
    pub pixel_format: u32, // 0 = RGBX8, 1 = BGRX8
    pub pixel_information: [u32; 4],
    pub pixels_per_scan_line: u32,
}

#[repr(C)]
pub struct EfiGraphicsOutputProtocolMode {
    pub max_mode: u32,
    pub mode: u32,
    pub info: *mut EfiGraphicsOutputModeInformation,
    pub size_of_info: usize,
    pub frame_buffer_base: u64,
    pub frame_buffer_size: usize,
}

#[repr(C)]
pub struct EfiGraphicsOutputProtocol {
    pub query_mode: *const c_void,
    pub set_mode: *const c_void,
    pub blt: *const c_void,
    pub mode: *mut EfiGraphicsOutputProtocolMode,
}

pub fn print_ascii(con_out: *mut EfiSimpleTextOutputProtocol, s: &str) {
    let mut buf = [0u16; 128];
    let mut n = 0usize;
    for b in s.bytes() {
        if b == b'\n' {
            if n + 2 >= buf.len() {
                buf[n] = 0;
                unsafe { ((*con_out).output_string)(con_out, buf.as_ptr()) };
                n = 0;
            }
            buf[n] = b'\r' as u16;
            n += 1;
            buf[n] = b'\n' as u16;
            n += 1;
        } else {
            if n + 1 >= buf.len() {
                buf[n] = 0;
                unsafe { ((*con_out).output_string)(con_out, buf.as_ptr()) };
                n = 0;
            }
            buf[n] = b as u16;
            n += 1;
        }
    }
    if n > 0 {
        buf[n] = 0;
        unsafe { ((*con_out).output_string)(con_out, buf.as_ptr()) };
    }
}

pub fn ascii_to_utf16(src: &str, dst: &mut [u16]) -> usize {
    let mut i = 0;
    for b in src.bytes() {
        if i + 1 >= dst.len() {
            break;
        }
        dst[i] = b as u16;
        i += 1;
    }
    dst[i] = 0;
    i
}
__LFS_AIO_EOF__
    mkdir -p "${_ees_dst}/sealboot/src"
    cat > "${_ees_dst}/sealboot/src/fs.rs" << '__LFS_AIO_EOF__'
//! UEFI Simple File System helpers for reading config files & boot images from the ESP.

use core::ffi::c_void;
use core::ptr;

use crate::uefi::{
    ascii_to_utf16, EfiBootServices, EfiFileProtocol, EfiHandle, EfiSimpleFileSystemProtocol,
    EFI_FILE_INFO_GUID, EFI_FILE_MODE_READ, EFI_LOADER_DATA, EFI_SIMPLE_FILE_SYSTEM_PROTOCOL_GUID,
    EFI_SUCCESS,
};

pub fn open_root_volume(
    bs: *mut EfiBootServices,
    device_handle: EfiHandle,
) -> Option<*mut EfiFileProtocol> {
    let mut fs_ptr: *mut c_void = ptr::null_mut();
    let status = unsafe {
        ((*bs).handle_protocol)(
            device_handle,
            &EFI_SIMPLE_FILE_SYSTEM_PROTOCOL_GUID,
            &mut fs_ptr,
        )
    };
    if status != EFI_SUCCESS || fs_ptr.is_null() {
        return None;
    }
    let fs = fs_ptr as *mut EfiSimpleFileSystemProtocol;
    let mut root: *mut EfiFileProtocol = ptr::null_mut();
    let st = unsafe { ((*fs).open_volume)(fs, &mut root) };
    if st == EFI_SUCCESS && !root.is_null() {
        Some(root)
    } else {
        None
    }
}

pub fn file_exists(root: *mut EfiFileProtocol, path: &str) -> bool {
    let mut wpath = [0u16; 256];
    ascii_to_utf16(path, &mut wpath);
    let mut handle: *mut EfiFileProtocol = ptr::null_mut();
    let st = unsafe { ((*root).open)(root, &mut handle, wpath.as_ptr(), EFI_FILE_MODE_READ, 0) };
    if st == EFI_SUCCESS && !handle.is_null() {
        unsafe {
            ((*handle).close)(handle);
        }
        true
    } else {
        false
    }
}

/// Read an entire file into a UEFI pool allocation (`BootServices::allocate_pool`).
/// Caller must free the returned pointer via `BootServices::free_pool`.
pub fn read_file_pool(
    bs: *mut EfiBootServices,
    root: *mut EfiFileProtocol,
    path: &str,
) -> Option<(*mut u8, usize)> {
    let mut wpath = [0u16; 256];
    ascii_to_utf16(path, &mut wpath);

    let mut file: *mut EfiFileProtocol = ptr::null_mut();
    let st = unsafe { ((*root).open)(root, &mut file, wpath.as_ptr(), EFI_FILE_MODE_READ, 0) };
    if st != EFI_SUCCESS || file.is_null() {
        return None;
    }

    // Query EFI_FILE_INFO to get exact 64-bit FileSize (offset 8 in EFI_FILE_INFO)
    let mut info_buf = [0u8; 512];
    let mut info_len = info_buf.len();
    let info_st = unsafe {
        ((*file).get_info)(file, &EFI_FILE_INFO_GUID, &mut info_len, info_buf.as_mut_ptr())
    };
    if info_st != EFI_SUCCESS || info_len < 16 {
        unsafe { ((*file).close)(file) };
        return None;
    }

    let file_size = u64::from_le_bytes([
        info_buf[8],
        info_buf[9],
        info_buf[10],
        info_buf[11],
        info_buf[12],
        info_buf[13],
        info_buf[14],
        info_buf[15],
    ]) as usize;

    if file_size == 0 {
        unsafe { ((*file).close)(file) };
        return None;
    }

    let mut pool_ptr: *mut u8 = ptr::null_mut();
    let alloc_st = unsafe { ((*bs).allocate_pool)(EFI_LOADER_DATA, file_size, &mut pool_ptr) };
    if alloc_st != EFI_SUCCESS || pool_ptr.is_null() {
        unsafe { ((*file).close)(file) };
        return None;
    }

    let mut read_len = file_size;
    let read_st = unsafe { ((*file).read)(file, &mut read_len, pool_ptr) };
    unsafe { ((*file).close)(file) };

    if read_st != EFI_SUCCESS {
        unsafe { ((*bs).free_pool)(pool_ptr) };
        return None;
    }

    Some((pool_ptr, read_len))
}
__LFS_AIO_EOF__
    mkdir -p "${_ees_dst}/sealboot/src"
    cat > "${_ees_dst}/sealboot/src/config.rs" << '__LFS_AIO_EOF__'
//! Fixed-capacity `#![no_std]` parser for `\EFI\SealBoot\sealboot.conf`.

pub const MAX_ENTRIES: usize = 8;
pub const MAX_STR: usize = 160;

#[derive(Clone, Copy)]
pub struct FixedStr {
    buf: [u8; MAX_STR],
    len: usize,
}

impl FixedStr {
    pub const fn empty() -> Self {
        Self {
            buf: [0; MAX_STR],
            len: 0,
        }
    }

    pub fn from_str(s: &str) -> Self {
        let mut out = Self::empty();
        out.set(s);
        out
    }

    pub fn set(&mut self, s: &str) {
        let bytes = s.as_bytes();
        let n = bytes.len().min(MAX_STR);
        self.buf[..n].copy_from_slice(&bytes[..n]);
        self.len = n;
    }

    pub fn as_str(&self) -> &str {
        core::str::from_utf8(&self.buf[..self.len]).unwrap_or("")
    }

    pub fn is_empty(&self) -> bool {
        self.len == 0
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum EntryKind {
    EfiImage, // Linux EFI Stub kernel OR Windows bootmgfw.efi OR GRUB
    Reboot,
    Shutdown,
}

#[derive(Clone, Copy)]
pub struct BootEntry {
    pub title: FixedStr,
    pub path: FixedStr,
    pub options: FixedStr,
    pub kind: EntryKind,
}

impl BootEntry {
    pub const fn empty() -> Self {
        Self {
            title: FixedStr::empty(),
            path: FixedStr::empty(),
            options: FixedStr::empty(),
            kind: EntryKind::EfiImage,
        }
    }

    pub fn image(title: &str, path: &str, options: &str) -> Self {
        Self {
            title: FixedStr::from_str(title),
            path: FixedStr::from_str(path),
            options: FixedStr::from_str(options),
            kind: EntryKind::EfiImage,
        }
    }
}

pub struct BootConfig {
    pub timeout_secs: u32,
    pub entries: [BootEntry; MAX_ENTRIES],
    pub count: usize,
}

impl BootConfig {
    pub const fn new() -> Self {
        Self {
            timeout_secs: 5,
            entries: [BootEntry::empty(); MAX_ENTRIES],
            count: 0,
        }
    }

    pub fn push(&mut self, entry: BootEntry) {
        if self.count < MAX_ENTRIES {
            self.entries[self.count] = entry;
            self.count += 1;
        }
    }

    pub fn parse_into(&mut self, text: &str) {
        let mut cur: Option<BootEntry> = None;

        for raw_line in text.lines() {
            let line = raw_line.trim();
            if line.is_empty() || line.starts_with('#') {
                continue;
            }
            if line == "[entry]" {
                if let Some(e) = cur.take() {
                    if !e.title.is_empty() && !e.path.is_empty() {
                        self.push(e);
                    }
                }
                cur = Some(BootEntry::empty());
                continue;
            }

            if let Some((k, v)) = split_kv(line) {
                if let Some(ref mut e) = cur {
                    match k {
                        "title" => e.title.set(v),
                        "path" | "linux" | "efi" => e.path.set(v),
                        "options" | "cmdline" => e.options.set(v),
                        _ => {}
                    }
                } else if k == "timeout" {
                    if let Some(t) = parse_u32(v) {
                        self.timeout_secs = t;
                    }
                }
            }
        }

        if let Some(e) = cur {
            if !e.title.is_empty() && !e.path.is_empty() {
                self.push(e);
            }
        }
    }
}

fn split_kv(line: &str) -> Option<(&str, &str)> {
    let bytes = line.as_bytes();
    for (i, &b) in bytes.iter().enumerate() {
        if b == b'=' {
            return Some((line[..i].trim(), line[i + 1..].trim()));
        }
    }
    None
}

fn parse_u32(s: &str) -> Option<u32> {
    let mut val = 0u32;
    let mut any = false;
    for b in s.bytes() {
        if b.is_ascii_digit() {
            any = true;
            val = val.saturating_mul(10).saturating_add((b - b'0') as u32);
        } else {
            return None;
        }
    }
    if any { Some(val) } else { None }
}
__LFS_AIO_EOF__
    mkdir -p "${_ees_dst}/sealboot/src"
    cat > "${_ees_dst}/sealboot/src/gop.rs" << '__LFS_AIO_EOF__'
//! UEFI Graphics Output Protocol (GOP) renderer that draws the Seal Linux
//! Arctic hexagonal crystal crest & copper diamond accents directly in the framebuffer.

use core::ffi::c_void;
use core::ptr;

use crate::uefi::{
    EfiBootServices, EfiGraphicsOutputProtocol, EFI_GRAPHICS_OUTPUT_PROTOCOL_GUID, EFI_SUCCESS,
};

struct Framebuffer {
    base: *mut u32,
    width: i32,
    height: i32,
    stride: i32,
    is_bgr: bool,
}

impl Framebuffer {
    fn pack_color(&self, r: u8, g: u8, b: u8) -> u32 {
        if self.is_bgr {
            ((r as u32) << 16) | ((g as u32) << 8) | (b as u32)
        } else {
            ((b as u32) << 16) | ((g as u32) << 8) | (r as u32)
        }
    }

    fn put_pixel(&self, x: i32, y: i32, color: u32) {
        if x >= 0 && y >= 0 && x < self.width && y < self.height {
            let idx = (y as isize) * (self.stride as isize) + (x as isize);
            unsafe {
                ptr::write_volatile(self.base.offset(idx), color);
            }
        }
    }

    fn fill_diamond(&self, cx: i32, cy: i32, radius: i32, color: u32) {
        for dy in -radius..=radius {
            let span = radius - dy.abs();
            for dx in -span..=span {
                self.put_pixel(cx + dx, cy + dy, color);
            }
        }
    }

    fn fill_circle(&self, cx: i32, cy: i32, r: i32, color: u32) {
        let r2 = r * r;
        for dy in -r..=r {
            for dx in -r..=r {
                if dx * dx + dy * dy <= r2 {
                    self.put_pixel(cx + dx, cy + dy, color);
                }
            }
        }
    }

    /// Draws the Seal Linux hexagonal crystal emblem in the top-right corner of the UEFI display.
    fn draw_seal_badge(&self) {
        let rad = 58;
        let cx = self.width - rad - 44;
        let cy = rad + 36;
        if cx < 100 || cy < 60 {
            return;
        }

        let navy = self.pack_color(0x0F, 0x17, 0x2A);
        let cyan = self.pack_color(0x38, 0xBD, 0xF8);
        let deep_cyan = self.pack_color(0x02, 0x84, 0xC7);
        let white = self.pack_color(0xF8, 0xFA, 0xFC);
        let copper = self.pack_color(0xF9, 0x73, 0x16);

        // Flat-top / pointy-top hexagon test: max(|dx|, |dx|/2 + |dy|*0.866) <= R
        for dy in -rad..=rad {
            for dx in -rad..=rad {
                let ax = dx.abs();
                let ay = dy.abs();
                // Integer approximation: sqrt(3)/2 ~= 866 / 1000
                let d_hex = (ax * 1000).max(ax * 500 + ay * 866);
                if d_hex <= rad * 1000 {
                    if d_hex >= (rad - 7) * 1000 {
                        let col = if dx + dy > 0 { deep_cyan } else { cyan };
                        self.put_pixel(cx + dx, cy + dy, col);
                    } else {
                        self.put_pixel(cx + dx, cy + dy, navy);
                    }
                }
            }
        }

        // Inner circular emblem ring
        let ring_o = 40 * 40;
        let ring_i = 34 * 34;
        for dy in -40..=40 {
            for dx in -40..=40 {
                let d2 = dx * dx + dy * dy;
                if d2 <= ring_o && d2 >= ring_i {
                    self.put_pixel(cx + dx, cy + dy, white);
                }
            }
        }

        // Minimalist curving seal silhouette inside the ring
        self.fill_circle(cx + 8, cy - 12, 9, white);
        self.fill_circle(cx + 4, cy + 4, 13, white);
        self.fill_circle(cx - 10, cy + 12, 11, white);
        self.fill_circle(cx - 16, cy - 2, 7, cyan);
        self.fill_circle(cx + 10, cy - 14, 2, navy);

        // Three Rust-copper crystalline diamond accents (top, bottom, right)
        self.fill_diamond(cx, cy - 38, 7, copper);
        self.fill_diamond(cx, cy + 38, 7, copper);
        self.fill_diamond(cx + 38, cy, 6, copper);
    }
}

pub fn draw_seal_crest(bs: *mut EfiBootServices) {
    let mut gop_ptr: *mut c_void = ptr::null_mut();
    let st = unsafe {
        ((*bs).locate_protocol)(
            &EFI_GRAPHICS_OUTPUT_PROTOCOL_GUID,
            ptr::null_mut(),
            &mut gop_ptr,
        )
    };
    if st != EFI_SUCCESS || gop_ptr.is_null() {
        return;
    }

    let gop = gop_ptr as *mut EfiGraphicsOutputProtocol;
    let mode = unsafe { (*gop).mode };
    if mode.is_null() {
        return;
    }
    let info = unsafe { (*mode).info };
    if info.is_null() {
        return;
    }

    let fb_base = unsafe { (*mode).frame_buffer_base };
    let pixel_fmt = unsafe { (*info).pixel_format };
    if fb_base == 0 || (pixel_fmt != 0 && pixel_fmt != 1) {
        return;
    }

    let fb = Framebuffer {
        base: fb_base as *mut u32,
        width: unsafe { (*info).horizontal_resolution as i32 },
        height: unsafe { (*info).vertical_resolution as i32 },
        stride: unsafe { (*info).pixels_per_scan_line as i32 },
        is_bgr: pixel_fmt == 1,
    };
    fb.draw_seal_badge();
}
__LFS_AIO_EOF__
    mkdir -p "${_ees_dst}/sealboot"
    cat > "${_ees_dst}/sealboot/sealboot.conf.example" << '__LFS_AIO_EOF__'
# SealBoot UEFI configuration — place at \EFI\SealBoot\sealboot.conf on your EFI System Partition
timeout=5

[entry]
title=Seal Linux 0.1.0 (KDE Plasma Lite)
path=\vmlinuz
options=root=LABEL=SEALROOT initrd=\initrd.img rw quiet

[entry]
title=Seal Linux 0.1.0 (Recovery Console)
path=\vmlinuz
options=root=LABEL=SEALROOT initrd=\initrd.img rw

[entry]
title=Windows Boot Manager
path=\EFI\Microsoft\Boot\bootmgfw.efi
options=
__LFS_AIO_EOF__
    mkdir -p "${_ees_dst}/seal/recipes/peloader"
    cat > "${_ees_dst}/seal/recipes/peloader/Sealfile" << '__LFS_AIO_EOF__'
name=peloader
version=0.1.0
release=1
arch=x86_64
description="Educational x86-64 Windows PE32+ console loader + binfmt_misc for LFS"
depends=""

build() {
    REPO_ROOT="${SEAL_REPO_ROOT:-/opt/src/lfs-peloader}"
    if command -v cargo >/dev/null 2>&1; then
        (cd "${REPO_ROOT}/peloader" && cargo build --release --offline --target-dir "${BUILDDIR}/target")
        BIN="${BUILDDIR}/target/release/peloader"
    else
        rustc --edition 2021 -O "${REPO_ROOT}/peloader/src/main.rs" -o "${BUILDDIR}/peloader"
        BIN="${BUILDDIR}/peloader"
    fi
    install -vdm755 "${DESTDIR}${PREFIX}/bin" "${DESTDIR}${PREFIX}/lib/binfmt.d" "${DESTDIR}/etc/rc.d/init.d"
    install -vm755 "${BIN}" "${DESTDIR}${PREFIX}/bin/peloader"
    install -vm644 "${REPO_ROOT}/lfs-pkg/peloader-binfmt.conf" "${DESTDIR}${PREFIX}/lib/binfmt.d/peloader.conf"
    install -vm755 "${REPO_ROOT}/lfs-pkg/init.d/peloader-binfmt" "${DESTDIR}/etc/rc.d/init.d/peloader-binfmt"
    if command -v python3 >/dev/null 2>&1 && [ -f "${REPO_ROOT}/tools/gen_test_pe.py" ]; then
        install -vdm755 "${DESTDIR}${PREFIX}/share/peloader/examples"
        python3 "${REPO_ROOT}/tools/gen_test_pe.py" "${DESTDIR}${PREFIX}/share/peloader/examples"
    fi
}
__LFS_AIO_EOF__
    mkdir -p "${_ees_dst}/seal/recipes/peloader-gui"
    cat > "${_ees_dst}/seal/recipes/peloader-gui/Sealfile" << '__LFS_AIO_EOF__'
name=peloader-gui
version=0.1.0
release=1
arch=x86_64
description="X11 graphical Win32 (user32/gdi32) backend plugin for peloader"
depends="peloader"

build() {
    REPO_ROOT="${SEAL_REPO_ROOT:-/opt/src/lfs-peloader}"
    if command -v cargo >/dev/null 2>&1; then
        (cd "${REPO_ROOT}/peloader-gui" && cargo build --release --offline --target-dir "${BUILDDIR}/target")
        LIB="${BUILDDIR}/target/release/libpeloader_gui.so"
    else
        rustc --edition 2021 --crate-type cdylib -O -l X11 \
            "${REPO_ROOT}/peloader-gui/src/lib.rs" -o "${BUILDDIR}/libpeloader_gui.so"
        LIB="${BUILDDIR}/libpeloader_gui.so"
    fi
    install -vdm755 "${DESTDIR}${PREFIX}/lib/peloader" "${DESTDIR}${PREFIX}/share/applications"
    install -vm755 "${LIB}" "${DESTDIR}${PREFIX}/lib/peloader/libpeloader_gui.so"
    install -vm644 "${REPO_ROOT}/lfs-pkg/peloader.desktop" "${DESTDIR}${PREFIX}/share/applications/peloader.desktop"
}
__LFS_AIO_EOF__
    mkdir -p "${_ees_dst}/seal/recipes/uutils-coreutils"
    cat > "${_ees_dst}/seal/recipes/uutils-coreutils/Sealfile" << '__LFS_AIO_EOF__'
name=uutils-coreutils
version=0.0.0-git
release=1
arch=x86_64
description="Rust replacement for GNU Coreutils (MULTICALL=y)"
depends=""

build() {
    SRC="${RUST_SRC_DIR:-/sources/rust-lfs}/uutils-coreutils"
    [ -d "${SRC}" ] || git clone --depth 1 https://github.com/uutils/coreutils.git "${SRC}"
    (cd "${SRC}" && cargo build --release -j "${JOBS}" --features unix)
    (cd "${SRC}" && make MULTICALL=y PREFIX="${PREFIX}" DESTDIR="${DESTDIR}" \
        PROG_PREFIX="${PROG_PREFIX:-}" \
        SKIP_UTILS="${UUTILS_SKIP_UTILS:-hostname kill uptime groups more}" install)
}
__LFS_AIO_EOF__
    mkdir -p "${_ees_dst}/seal/recipes/sudo-rs"
    cat > "${_ees_dst}/seal/recipes/sudo-rs/Sealfile" << '__LFS_AIO_EOF__'
name=sudo-rs
version=0.0.0-git
release=1
arch=x86_64
description="Memory-safe Rust implementation of sudo, su, and visudo"
depends=""

build() {
    SRC="${RUST_SRC_DIR:-/sources/rust-lfs}/sudo-rs"
    [ -d "${SRC}" ] || git clone --depth 1 https://github.com/trifectatechfoundation/sudo-rs.git "${SRC}"
    (cd "${SRC}" && cargo build --release -j "${JOBS}" --features pam-login)
    install -vdm755 "${DESTDIR}${PREFIX}/bin"
    install -vm4755 "${SRC}/target/release/sudo" "${DESTDIR}${PREFIX}/bin/sudo"
    [ -x "${SRC}/target/release/su" ] && install -vm4755 "${SRC}/target/release/su" "${DESTDIR}${PREFIX}/bin/su"
    [ -x "${SRC}/target/release/visudo" ] && install -vm755 "${SRC}/target/release/visudo" "${DESTDIR}${PREFIX}/bin/visudo"
}
__LFS_AIO_EOF__
    mkdir -p "${_ees_dst}/seal/recipes/ntpd-rs"
    cat > "${_ees_dst}/seal/recipes/ntpd-rs/Sealfile" << '__LFS_AIO_EOF__'
name=ntpd-rs
version=0.0.0-git
release=1
arch=x86_64
description="Memory-safe Rust NTP synchronization daemon (Project Pendulum)"
depends=""

build() {
    SRC="${RUST_SRC_DIR:-/sources/rust-lfs}/ntpd-rs"
    [ -d "${SRC}" ] || git clone --depth 1 https://github.com/pendulum-project/ntpd-rs.git "${SRC}"
    (cd "${SRC}" && cargo build --release -j "${JOBS}")
    install -vdm755 "${DESTDIR}${PREFIX}/bin" "${DESTDIR}/etc/ntpd-rs"
    install -vm755 "${SRC}/target/release/ntp-daemon" "${DESTDIR}${PREFIX}/bin/ntp-daemon"
    install -vm755 "${SRC}/target/release/ntp-ctl" "${DESTDIR}${PREFIX}/bin/ntp-ctl"
    [ -x "${SRC}/target/release/ntp-metrics-exporter" ] && \
        install -vm755 "${SRC}/target/release/ntp-metrics-exporter" "${DESTDIR}${PREFIX}/bin/ntp-metrics-exporter"
}
__LFS_AIO_EOF__
    mkdir -p "${_ees_dst}/peloader"
    cat > "${_ees_dst}/peloader/Cargo.toml" << '__LFS_AIO_EOF__'
[package]
name = "peloader"
version = "0.1.0"
edition = "2021"
description = "Educational x86-64 Windows PE32+ loader with DLL support for Linux From Scratch (LFS)"
license = "MIT"

[[bin]]
name = "peloader"
path = "src/main.rs"

[profile.release]
opt-level = "z"
lto = true
codegen-units = 1
strip = true
panic = "abort"
__LFS_AIO_EOF__
    mkdir -p "${_ees_dst}/peloader/src"
    cat > "${_ees_dst}/peloader/src/main.rs" << '__LFS_AIO_EOF__'
mod loader;
mod pe;
mod sys;
mod win32;

use std::env;
use std::fs;
use std::process;

const VERSION: &str = "0.1.0";

fn print_usage() {
    println!("peloader {} — Educational x86-64 Windows PE32+ loader for LFS", VERSION);
    println!();
    println!("USAGE:");
    println!("    peloader [OPTIONS] <file.exe> [args...]");
    println!();
    println!("OPTIONS:");
    println!("    --info                   Print PE32+ header & section summary without executing");
    println!("    --trace                  Log memory mapping, relocations, DLLs, IAT, and Win32 calls");
    println!("    --headless               Disable X11 GUI plugin (text fallback for MessageBoxA)");
    println!("    --dll-dir <dir>          Prepend directory to external DLL search path (e.g. LiberNT sys32)");
    println!("    --prefer-native <dll>    Prefer loading <dll> from disk over built-in Rust stub");
    println!("    -V, --version            Show version and GUI plugin status");
    println!("    -h, --help               Show this help message");
}

fn main() {
    let args: Vec<String> = env::args().collect();

    let mut info_only = false;
    let mut trace = false;
    let mut headless = false;
    let mut exe_index: Option<usize> = None;

    let mut i = 1;
    while i < args.len() {
        match args[i].as_str() {
            "--info" => info_only = true,
            "--trace" => trace = true,
            "--headless" => headless = true,
            "--dll-dir" => {
                i += 1;
                if i >= args.len() {
                    eprintln!("peloader: --dll-dir requires a directory path");
                    process::exit(2);
                }
                loader::add_dll_search_dir(std::path::PathBuf::from(&args[i]));
            }
            "--prefer-native" => {
                i += 1;
                if i >= args.len() {
                    eprintln!("peloader: --prefer-native requires a DLL name");
                    process::exit(2);
                }
                loader::add_prefer_native(&args[i]);
            }
            "-h" | "--help" => {
                print_usage();
                return;
            }
            "-V" | "--version" => {
                println!(
                    "peloader {} (gui plugin: {})",
                    VERSION,
                    if win32::has_gui_plugin() {
                        "installed"
                    } else {
                        "not installed"
                    }
                );
                return;
            }
            "--" => {
                if i + 1 < args.len() {
                    exe_index = Some(i + 1);
                }
                break;
            }
            s if s.starts_with('-') => {
                eprintln!("peloader: unknown option '{}'", s);
                eprintln!("Try 'peloader --help' for more information.");
                process::exit(2);
            }
            _ => {
                exe_index = Some(i);
                break;
            }
        }
        i += 1;
    }

    let exe_idx = match exe_index {
        Some(idx) => idx,
        None => {
            print_usage();
            process::exit(2);
        }
    };

    let exe_path = &args[exe_idx];
    let pe_args = &args[exe_idx..];

    if let Some(parent) = std::path::Path::new(exe_path).parent() {
        if !parent.as_os_str().is_empty() {
            loader::add_dll_search_dir(parent.to_path_buf());
        }
    }

    win32::set_trace(trace);
    win32::set_headless(headless);
    win32::set_command_line(pe_args.join(" "));

    let raw = match fs::read(exe_path) {
        Ok(bytes) => bytes,
        Err(e) => {
            eprintln!("peloader: failed to read '{}': {}", exe_path, e);
            process::exit(1);
        }
    };

    let pe_file = match pe::PeFile::parse(&raw) {
        Ok(p) => p,
        Err(e) => {
            eprintln!("peloader: invalid PE32+ executable '{}': {}", exe_path, e);
            process::exit(1);
        }
    };

    if info_only {
        println!("File: {}", exe_path);
        pe_file.dump_info();
        println!(
            "  Graphical Plugin:   {}",
            if win32::has_gui_plugin() {
                "detected (libpeloader_gui.so)"
            } else {
                "not installed (install peloader-gui for GUI PE executables)"
            }
        );
        return;
    }

    if pe_file.is_gui() && !headless && !win32::has_gui_plugin() {
        eprintln!(
            "peloader: warning: '{}' targets WINDOWS_GUI subsystem, but `peloader-gui` \
             (libpeloader_gui.so) is not installed.",
            exe_path
        );
    }

    let image = match loader::LoadedImage::load(&pe_file, &raw, trace) {
        Ok(img) => img,
        Err(e) => {
            eprintln!("peloader: load failed: {}", e);
            process::exit(1);
        }
    };

    match image.execute(trace) {
        Ok(code) => process::exit(code as i32),
        Err(e) => {
            eprintln!("peloader: execution error: {}", e);
            process::exit(1);
        }
    }
}
__LFS_AIO_EOF__
    mkdir -p "${_ees_dst}/peloader/src"
    cat > "${_ees_dst}/peloader/src/pe.rs" << '__LFS_AIO_EOF__'
//! PE32+ (x86-64 Windows Portable Executable) parser.

pub const IMAGE_DOS_SIGNATURE: u16 = 0x5A4D; // "MZ"
pub const IMAGE_NT_SIGNATURE: u32 = 0x0000_4550; // "PE\0\0"
pub const IMAGE_FILE_MACHINE_AMD64: u16 = 0x8664;
pub const IMAGE_NT_OPTIONAL_HDR64_MAGIC: u16 = 0x020B;

pub const IMAGE_SUBSYSTEM_WINDOWS_GUI: u16 = 2;
pub const IMAGE_SUBSYSTEM_WINDOWS_CUI: u16 = 3;

pub const IMAGE_DIRECTORY_ENTRY_EXPORT: usize = 0;
pub const IMAGE_DIRECTORY_ENTRY_IMPORT: usize = 1;
pub const IMAGE_DIRECTORY_ENTRY_BASERELOC: usize = 5;

pub const IMAGE_FILE_DLL: u16 = 0x2000;

pub const IMAGE_SCN_MEM_EXECUTE: u32 = 0x2000_0000;
pub const IMAGE_SCN_MEM_READ: u32 = 0x4000_0000;
pub const IMAGE_SCN_MEM_WRITE: u32 = 0x8000_0000;

pub const IMAGE_REL_BASED_ABSOLUTE: u16 = 0;
pub const IMAGE_REL_BASED_HIGHLOW: u16 = 3;
pub const IMAGE_REL_BASED_DIR64: u16 = 10;

#[derive(Debug, Clone, Copy, Default)]
pub struct DataDirectory {
    pub virtual_address: u32,
    pub size: u32,
}

#[derive(Debug, Clone)]
pub struct SectionHeader {
    pub name: String,
    pub virtual_size: u32,
    pub virtual_address: u32,
    pub size_of_raw_data: u32,
    pub pointer_to_raw_data: u32,
    pub characteristics: u32,
}

#[derive(Debug, Clone)]
pub struct PeFile {
    pub machine: u16,
    pub characteristics: u16,
    pub address_of_entry_point: u32,
    pub image_base: u64,
    pub section_alignment: u32,
    pub file_alignment: u32,
    pub size_of_image: u32,
    pub size_of_headers: u32,
    pub subsystem: u16,
    pub dll_characteristics: u16,
    pub data_directories: Vec<DataDirectory>,
    pub sections: Vec<SectionHeader>,
}

fn read_u16(data: &[u8], off: usize) -> Result<u16, String> {
    let end = off.checked_add(2).ok_or("offset overflow")?;
    let bytes: [u8; 2] = data
        .get(off..end)
        .ok_or_else(|| format!("unexpected EOF reading u16 at 0x{:x}", off))?
        .try_into()
        .map_err(|_| "slice conversion failed")?;
    Ok(u16::from_le_bytes(bytes))
}

fn read_u32(data: &[u8], off: usize) -> Result<u32, String> {
    let end = off.checked_add(4).ok_or("offset overflow")?;
    let bytes: [u8; 4] = data
        .get(off..end)
        .ok_or_else(|| format!("unexpected EOF reading u32 at 0x{:x}", off))?
        .try_into()
        .map_err(|_| "slice conversion failed")?;
    Ok(u32::from_le_bytes(bytes))
}

fn read_u64(data: &[u8], off: usize) -> Result<u64, String> {
    let end = off.checked_add(8).ok_or("offset overflow")?;
    let bytes: [u8; 8] = data
        .get(off..end)
        .ok_or_else(|| format!("unexpected EOF reading u64 at 0x{:x}", off))?
        .try_into()
        .map_err(|_| "slice conversion failed")?;
    Ok(u64::from_le_bytes(bytes))
}

impl PeFile {
    pub fn parse(data: &[u8]) -> Result<Self, String> {
        if data.len() < 64 {
            return Err("file too small to contain DOS header".into());
        }

        let dos_magic = read_u16(data, 0)?;
        if dos_magic != IMAGE_DOS_SIGNATURE {
            return Err(format!(
                "invalid DOS signature: 0x{:04x} (expected 0x5A4D 'MZ')",
                dos_magic
            ));
        }

        let pe_off = read_u32(data, 0x3C)? as usize;
        let pe_sig = read_u32(data, pe_off)?;
        if pe_sig != IMAGE_NT_SIGNATURE {
            return Err(format!(
                "invalid PE signature at 0x{:x}: 0x{:08x}",
                pe_off, pe_sig
            ));
        }

        // COFF File Header (20 bytes)
        let coff_off = pe_off + 4;
        let machine = read_u16(data, coff_off)?;
        if machine != IMAGE_FILE_MACHINE_AMD64 {
            return Err(format!(
                "unsupported PE machine architecture: 0x{:04x} (only x86-64 / 0x8664 is supported)",
                machine
            ));
        }
        let number_of_sections = read_u16(data, coff_off + 2)? as usize;
        let size_of_optional_header = read_u16(data, coff_off + 16)? as usize;
        let characteristics = read_u16(data, coff_off + 18)?;

        // Optional Header (PE32+)
        let opt_off = coff_off + 20;
        if size_of_optional_header < 112 {
            return Err(format!(
                "optional header too small: {} bytes",
                size_of_optional_header
            ));
        }

        let opt_magic = read_u16(data, opt_off)?;
        if opt_magic != IMAGE_NT_OPTIONAL_HDR64_MAGIC {
            return Err(format!(
                "unsupported optional header magic: 0x{:04x} (expected PE32+ 0x020B)",
                opt_magic
            ));
        }

        let address_of_entry_point = read_u32(data, opt_off + 16)?;
        let image_base = read_u64(data, opt_off + 24)?;
        let section_alignment = read_u32(data, opt_off + 32)?;
        let file_alignment = read_u32(data, opt_off + 36)?;
        let size_of_image = read_u32(data, opt_off + 56)?;
        let size_of_headers = read_u32(data, opt_off + 60)?;
        let subsystem = read_u16(data, opt_off + 68)?;
        let dll_characteristics = read_u16(data, opt_off + 70)?;
        let number_of_rva_and_sizes = read_u32(data, opt_off + 108)? as usize;

        let dir_count = number_of_rva_and_sizes.min(16);
        let mut data_directories = Vec::with_capacity(dir_count);
        for i in 0..dir_count {
            let dir_off = opt_off + 112 + i * 8;
            if dir_off + 8 > opt_off + size_of_optional_header {
                break;
            }
            data_directories.push(DataDirectory {
                virtual_address: read_u32(data, dir_off)?,
                size: read_u32(data, dir_off + 4)?,
            });
        }

        // Section Headers (40 bytes each)
        let sec_table_off = opt_off + size_of_optional_header;
        let mut sections = Vec::with_capacity(number_of_sections);
        for i in 0..number_of_sections {
            let off = sec_table_off + i * 40;
            let raw_name = data
                .get(off..off + 8)
                .ok_or_else(|| format!("unexpected EOF reading section header {}", i))?;
            let end = raw_name.iter().position(|&b| b == 0).unwrap_or(8);
            let name = String::from_utf8_lossy(&raw_name[..end]).into_owned();

            sections.push(SectionHeader {
                name,
                virtual_size: read_u32(data, off + 8)?,
                virtual_address: read_u32(data, off + 12)?,
                size_of_raw_data: read_u32(data, off + 16)?,
                pointer_to_raw_data: read_u32(data, off + 20)?,
                characteristics: read_u32(data, off + 36)?,
            });
        }

        Ok(Self {
            machine,
            characteristics,
            address_of_entry_point,
            image_base,
            section_alignment,
            file_alignment,
            size_of_image,
            size_of_headers,
            subsystem,
            dll_characteristics,
            data_directories,
            sections,
        })
    }

    pub fn data_dir(&self, index: usize) -> Option<DataDirectory> {
        self.data_directories
            .get(index)
            .copied()
            .filter(|d| d.virtual_address != 0 && d.size != 0)
    }

    pub fn is_gui(&self) -> bool {
        self.subsystem == IMAGE_SUBSYSTEM_WINDOWS_GUI
    }

    pub fn is_dll(&self) -> bool {
        self.characteristics & IMAGE_FILE_DLL != 0
    }

    pub fn subsystem_name(&self) -> &'static str {
        match self.subsystem {
            IMAGE_SUBSYSTEM_WINDOWS_GUI => "WINDOWS_GUI (2)",
            IMAGE_SUBSYSTEM_WINDOWS_CUI => "WINDOWS_CUI (3)",
            _ => "OTHER",
        }
    }

    pub fn dump_info(&self) {
        println!("PE32+ Header Summary:");
        println!("  Machine:            0x{:04x} (AMD64)", self.machine);
        println!("  Subsystem:          {}", self.subsystem_name());
        println!("  Preferred Base:     0x{:016x}", self.image_base);
        println!("  Entry Point RVA:    0x{:08x}", self.address_of_entry_point);
        println!("  Image Size:         0x{:08x} ({} bytes)", self.size_of_image, self.size_of_image);
        println!("  Headers Size:       0x{:08x}", self.size_of_headers);
        println!("  Section Alignment:  0x{:x}", self.section_alignment);
        println!("  File Alignment:     0x{:x}", self.file_alignment);
        println!("  DLL Characteristics:0x{:04x}", self.dll_characteristics);
        println!("  Sections ({}):", self.sections.len());
        for s in &self.sections {
            let r = if s.characteristics & IMAGE_SCN_MEM_READ != 0 { 'R' } else { '-' };
            let w = if s.characteristics & IMAGE_SCN_MEM_WRITE != 0 { 'W' } else { '-' };
            let x = if s.characteristics & IMAGE_SCN_MEM_EXECUTE != 0 { 'X' } else { '-' };
            println!(
                "    {:8} VA=0x{:08x} VSize=0x{:08x} RawOff=0x{:08x} RawSize=0x{:08x} {}{}{}",
                s.name, s.virtual_address, s.virtual_size, s.pointer_to_raw_data, s.size_of_raw_data, r, w, x
            );
        }
    }
}
__LFS_AIO_EOF__
    mkdir -p "${_ees_dst}/peloader/src"
    cat > "${_ees_dst}/peloader/src/loader.rs" << '__LFS_AIO_EOF__'
//! Maps PE32+ executables and external DLLs (e.g. LiberNT/Win32 DLLs) into Linux
//! virtual memory, applies base relocations, parses Export Directories + forwarders,
//! resolves recursive IAT imports, sets page permissions, runs DllMain, and jumps to entry.

use std::collections::{HashMap, HashSet};
use std::fs;
use std::os::raw::{c_int, c_void};
use std::path::{Path, PathBuf};
use std::sync::{Mutex, OnceLock};

use crate::pe::{
    PeFile, IMAGE_DIRECTORY_ENTRY_BASERELOC, IMAGE_DIRECTORY_ENTRY_EXPORT,
    IMAGE_DIRECTORY_ENTRY_IMPORT, IMAGE_REL_BASED_ABSOLUTE, IMAGE_REL_BASED_DIR64,
    IMAGE_REL_BASED_HIGHLOW, IMAGE_SCN_MEM_EXECUTE, IMAGE_SCN_MEM_READ, IMAGE_SCN_MEM_WRITE,
};
use crate::sys;
use crate::win32;

const PAGE_SIZE: usize = 4096;
const DLL_PROCESS_ATTACH: u32 = 1;

static DLL_DIRS: OnceLock<Mutex<Vec<PathBuf>>> = OnceLock::new();
static PREFER_NATIVE: OnceLock<Mutex<HashSet<String>>> = OnceLock::new();
static MODULES: OnceLock<Mutex<ModuleRegistry>> = OnceLock::new();

#[derive(Default)]
struct ModuleRegistry {
    by_name: HashMap<String, LoadedModuleRecord>,
    by_base: HashMap<usize, String>,
}

#[derive(Clone)]
struct LoadedModuleRecord {
    base: usize,
    exports_by_name: HashMap<String, ExportTarget>,
    exports_by_ordinal: HashMap<u16, ExportTarget>,
}

#[derive(Clone)]
enum ExportTarget {
    Address(usize),
    Forwarder(String, String), // (dll_name, func_name)
}

fn align_up(val: usize, align: usize) -> usize {
    (val + align - 1) & !(align - 1)
}

fn normalize_dll_key(name: &str) -> String {
    let lower = name.to_ascii_lowercase();
    let base = lower
        .rsplit(|c| c == '/' || c == '\\')
        .next()
        .unwrap_or(&lower);
    if base.ends_with(".dll") {
        base.to_string()
    } else {
        format!("{}.dll", base)
    }
}

fn dll_dirs() -> &'static Mutex<Vec<PathBuf>> {
    DLL_DIRS.get_or_init(|| {
        let mut dirs = Vec::new();
        if let Ok(env_paths) = std::env::var("PELOADER_DLL_PATH") {
            for p in env_paths.split(':') {
                if !p.is_empty() {
                    dirs.push(PathBuf::from(p));
                }
            }
        }
        dirs.push(PathBuf::from("/usr/lib/peloader/sys32"));
        dirs.push(PathBuf::from("/usr/local/lib/peloader/sys32"));
        dirs.push(PathBuf::from("."));
        Mutex::new(dirs)
    })
}

fn prefer_native_set() -> &'static Mutex<HashSet<String>> {
    PREFER_NATIVE.get_or_init(|| Mutex::new(HashSet::new()))
}

fn modules() -> &'static Mutex<ModuleRegistry> {
    MODULES.get_or_init(|| Mutex::new(ModuleRegistry::default()))
}

pub fn add_dll_search_dir(dir: PathBuf) {
    if let Ok(mut list) = dll_dirs().lock() {
        list.insert(0, dir);
    }
}

pub fn add_prefer_native(dll_name: &str) {
    if let Ok(mut set) = prefer_native_set().lock() {
        set.insert(normalize_dll_key(dll_name));
    }
}

fn is_prefer_native(dll_name: &str) -> bool {
    let key = normalize_dll_key(dll_name);
    prefer_native_set()
        .lock()
        .map(|s| s.contains(&key))
        .unwrap_or(false)
}

fn find_dll_on_disk(dll_name: &str) -> Option<PathBuf> {
    let direct = Path::new(dll_name);
    if direct.is_file() {
        return Some(direct.to_path_buf());
    }
    let key = normalize_dll_key(dll_name);
    let dirs = dll_dirs().lock().ok()?.clone();
    for dir in dirs {
        let exact = dir.join(&key);
        if exact.is_file() {
            return Some(exact);
        }
        // Case-insensitive directory scan for Windows DLL names on Linux ext4
        if let Ok(rd) = fs::read_dir(&dir) {
            for entry in rd.flatten() {
                let fname = entry.file_name().to_string_lossy().to_ascii_lowercase();
                if fname == key && entry.path().is_file() {
                    return Some(entry.path());
                }
            }
        }
    }
    None
}

pub fn find_loaded_module_base(dll_name: &str) -> Option<usize> {
    let key = normalize_dll_key(dll_name);
    modules()
        .lock()
        .ok()
        .and_then(|reg| reg.by_name.get(&key).map(|m| m.base))
}

fn resolve_export_target(target: ExportTarget, trace: bool) -> Result<usize, String> {
    match target {
        ExportTarget::Address(addr) => Ok(addr),
        ExportTarget::Forwarder(dll, func) => resolve_symbol(&dll, &func, trace),
    }
}

pub fn get_export_by_name(module_base: usize, func_name: &str) -> Option<usize> {
    let target = {
        let reg = modules().lock().ok()?;
        let key = reg.by_base.get(&module_base)?;
        let rec = reg.by_name.get(key)?;
        rec.exports_by_name.get(func_name).cloned()?
    };
    resolve_export_target(target, false).ok()
}

pub fn get_export_by_ordinal(module_base: usize, ordinal: u16) -> Option<usize> {
    let target = {
        let reg = modules().lock().ok()?;
        let key = reg.by_base.get(&module_base)?;
        let rec = reg.by_name.get(key)?;
        rec.exports_by_ordinal.get(&ordinal).cloned()?
    };
    resolve_export_target(target, false).ok()
}

pub fn load_dll_by_name(dll_name: &str, trace: bool) -> Result<usize, String> {
    let key = normalize_dll_key(dll_name);
    if let Some(base) = find_loaded_module_base(&key) {
        return Ok(base);
    }

    let path = find_dll_on_disk(dll_name).ok_or_else(|| {
        format!(
            "DLL '{}' not found (checked --dll-dir, $PELOADER_DLL_PATH, and /usr/lib/peloader/sys32)",
            dll_name
        )
    })?;

    if trace {
        eprintln!("[peloader] loading external DLL '{}' from {}", key, path.display());
    }

    let raw = fs::read(&path)
        .map_err(|e| format!("failed reading DLL '{}': {}", path.display(), e))?;
    let pe = PeFile::parse(&raw)
        .map_err(|e| format!("invalid PE32+ DLL '{}': {}", path.display(), e))?;

    // Map headers + sections + relocations first, then register exports BEFORE resolving
    // this DLL's own imports so circular DLL dependencies (e.g. LiberNT/ReactOS DLLs) never deadlock!
    let image = LoadedImage::map_and_relocate(&pe, &raw, trace)?;
    let (exports_by_name, exports_by_ordinal) = image.parse_exports(&pe, trace)?;
    let base = image.base as usize;
    let entry_rva = image.entry_rva;
    let is_dll = pe.is_dll();

    if let Ok(mut reg) = modules().lock() {
        reg.by_name.insert(
            key.clone(),
            LoadedModuleRecord {
                base,
                exports_by_name,
                exports_by_ordinal,
            },
        );
        reg.by_base.insert(base, key.clone());
    }

    if let Err(e) = image.resolve_imports(&pe, trace).and_then(|_| image.apply_protections(&pe)) {
        if let Ok(mut reg) = modules().lock() {
            reg.by_name.remove(&key);
            reg.by_base.remove(&base);
        }
        return Err(e);
    }

    // Intentionally keep mmap alive for process lifetime (IAT / GetProcAddress pointers)
    core::mem::forget(image);

    if is_dll && entry_rva != 0 {
        let entry_addr = base + entry_rva as usize;
        if trace {
            eprintln!(
                "[peloader] calling DllMain for '{}' at 0x{:016x} (DLL_PROCESS_ATTACH)",
                key, entry_addr
            );
        }
        let dll_main: extern "win64" fn(usize, u32, usize) -> i32 =
            unsafe { core::mem::transmute(entry_addr as *const ()) };
        let ok = dll_main(base, DLL_PROCESS_ATTACH, 0);
        if ok == 0 {
            return Err(format!("DllMain for '{}' returned FALSE", key));
        }
    }

    Ok(base)
}

fn resolve_symbol(dll_name: &str, func_name: &str, trace: bool) -> Result<usize, String> {
    let prefer_native = is_prefer_native(dll_name);

    if !prefer_native {
        if let Some(res) = win32::resolve_builtin(dll_name, func_name) {
            return res;
        }
    }

    // Try loading real PE32+ DLL from search path (e.g. LiberNT DLLs in /usr/lib/peloader/sys32)
    match load_dll_by_name(dll_name, trace) {
        Ok(base) => {
            if let Some(addr) = get_export_by_name(base, func_name) {
                return Ok(addr);
            }
            if prefer_native {
                if let Some(Ok(addr)) = win32::resolve_builtin(dll_name, func_name) {
                    return Ok(addr);
                }
            }
            Err(format!(
                "function '{}' not exported by loaded DLL '{}'",
                func_name, dll_name
            ))
        }
        Err(disk_err) => {
            if prefer_native {
                if let Some(res) = win32::resolve_builtin(dll_name, func_name) {
                    return res;
                }
            }
            Err(format!(
                "cannot resolve {}!{}: {}",
                dll_name, func_name, disk_err
            ))
        }
    }
}

fn resolve_ordinal(dll_name: &str, ordinal: u16, trace: bool) -> Result<usize, String> {
    let base = load_dll_by_name(dll_name, trace)?;
    get_export_by_ordinal(base, ordinal)
        .ok_or_else(|| format!("ordinal #{} not exported by '{}'", ordinal, dll_name))
}

pub struct LoadedImage {
    base: *mut u8,
    size: usize,
    entry_rva: u32,
}

impl Drop for LoadedImage {
    fn drop(&mut self) {
        if !self.base.is_null() && self.size > 0 {
            unsafe {
                sys::munmap(self.base as *mut c_void, self.size);
            }
        }
    }
}

impl LoadedImage {
    pub fn load(pe: &PeFile, raw: &[u8], trace: bool) -> Result<Self, String> {
        let image = Self::map_and_relocate(pe, raw, trace)?;
        image.resolve_imports(pe, trace)?;
        image.apply_protections(pe)?;
        Ok(image)
    }

    fn map_and_relocate(pe: &PeFile, raw: &[u8], trace: bool) -> Result<Self, String> {
        if pe.size_of_image == 0 {
            return Err("PE image has SizeOfImage == 0".into());
        }
        let image_size = align_up(pe.size_of_image as usize, PAGE_SIZE);

        let mapped = unsafe {
            sys::mmap(
                pe.image_base as *mut c_void,
                image_size,
                sys::PROT_READ | sys::PROT_WRITE,
                sys::MAP_PRIVATE | sys::MAP_ANONYMOUS,
                -1,
                0,
            )
        };
        if mapped == sys::map_failed() {
            return Err("mmap failed while allocating PE image memory".into());
        }

        let image = LoadedImage {
            base: mapped as *mut u8,
            size: image_size,
            entry_rva: pe.address_of_entry_point,
        };

        if trace {
            eprintln!(
                "[peloader] mapped {} bytes at 0x{:016x} (preferred 0x{:016x})",
                image.size, image.base as usize, pe.image_base
            );
        }

        let hdr_len = (pe.size_of_headers as usize).min(raw.len()).min(image.size);
        unsafe {
            core::ptr::copy_nonoverlapping(raw.as_ptr(), image.base, hdr_len);
        }

        for sec in &pe.sections {
            let va = sec.virtual_address as usize;
            let raw_off = sec.pointer_to_raw_data as usize;
            let raw_size = sec.size_of_raw_data as usize;

            if va >= image.size {
                return Err(format!(
                    "section '{}' VirtualAddress 0x{:x} outside image size 0x{:x}",
                    sec.name, va, image.size
                ));
            }
            if raw_size == 0 {
                continue;
            }
            let copy_len = raw_size.min(image.size - va);
            if raw_off.checked_add(copy_len).map_or(true, |end| end > raw.len()) {
                return Err(format!(
                    "section '{}' raw data [0x{:x}..0x{:x}] exceeds file length 0x{:x}",
                    sec.name,
                    raw_off,
                    raw_off.saturating_add(copy_len),
                    raw.len()
                ));
            }

            unsafe {
                core::ptr::copy_nonoverlapping(
                    raw.as_ptr().add(raw_off),
                    image.base.add(va),
                    copy_len,
                );
            }
            if trace {
                eprintln!(
                    "[peloader] section {:8} -> 0x{:016x} ({} raw bytes)",
                    sec.name,
                    image.base as usize + va,
                    copy_len
                );
            }
        }

        image.apply_relocations(pe, trace)?;
        Ok(image)
    }

    fn read_u16(&self, rva: usize) -> Result<u16, String> {
        if rva.checked_add(2).map_or(true, |end| end > self.size) {
            return Err(format!("RVA 0x{:x} out of bounds for u16", rva));
        }
        unsafe { Ok(core::ptr::read_unaligned(self.base.add(rva) as *const u16)) }
    }

    fn read_u32(&self, rva: usize) -> Result<u32, String> {
        if rva.checked_add(4).map_or(true, |end| end > self.size) {
            return Err(format!("RVA 0x{:x} out of bounds for u32", rva));
        }
        unsafe { Ok(core::ptr::read_unaligned(self.base.add(rva) as *const u32)) }
    }

    fn read_u64(&self, rva: usize) -> Result<u64, String> {
        if rva.checked_add(8).map_or(true, |end| end > self.size) {
            return Err(format!("RVA 0x{:x} out of bounds for u64", rva));
        }
        unsafe { Ok(core::ptr::read_unaligned(self.base.add(rva) as *const u64)) }
    }

    fn write_u32(&self, rva: usize, val: u32) -> Result<(), String> {
        if rva.checked_add(4).map_or(true, |end| end > self.size) {
            return Err(format!("RVA 0x{:x} out of bounds for u32 write", rva));
        }
        unsafe {
            core::ptr::write_unaligned(self.base.add(rva) as *mut u32, val);
        }
        Ok(())
    }

    fn write_u64(&self, rva: usize, val: u64) -> Result<(), String> {
        if rva.checked_add(8).map_or(true, |end| end > self.size) {
            return Err(format!("RVA 0x{:x} out of bounds for u64 write", rva));
        }
        unsafe {
            core::ptr::write_unaligned(self.base.add(rva) as *mut u64, val);
        }
        Ok(())
    }

    fn read_cstr(&self, rva: usize) -> Result<String, String> {
        if rva >= self.size {
            return Err(format!("string RVA 0x{:x} out of image bounds", rva));
        }
        let mut bytes = Vec::new();
        let mut cur = rva;
        while cur < self.size {
            let b = unsafe { *self.base.add(cur) };
            if b == 0 {
                return Ok(String::from_utf8_lossy(&bytes).into_owned());
            }
            bytes.push(b);
            cur += 1;
        }
        Err(format!("unterminated string at RVA 0x{:x}", rva))
    }

    fn parse_exports(
        &self,
        pe: &PeFile,
        trace: bool,
    ) -> Result<(HashMap<String, ExportTarget>, HashMap<u16, ExportTarget>), String> {
        let mut by_name = HashMap::new();
        let mut by_ord = HashMap::new();

        let dir = match pe.data_dir(IMAGE_DIRECTORY_ENTRY_EXPORT) {
            Some(d) => d,
            None => return Ok((by_name, by_ord)),
        };

        let exp_start = dir.virtual_address as usize;
        let exp_end = exp_start.saturating_add(dir.size as usize);

        let ord_base = self.read_u32(exp_start + 16)?;
        let num_funcs = self.read_u32(exp_start + 20)? as usize;
        let num_names = self.read_u32(exp_start + 24)? as usize;
        let addr_funcs = self.read_u32(exp_start + 28)? as usize;
        let addr_names = self.read_u32(exp_start + 32)? as usize;
        let addr_ords = self.read_u32(exp_start + 36)? as usize;

        let make_target = |fn_rva: usize| -> Result<ExportTarget, String> {
            if fn_rva >= exp_start && fn_rva < exp_end {
                let fwd = self.read_cstr(fn_rva)?;
                if let Some((dll, sym)) = fwd.split_once('.') {
                    return Ok(ExportTarget::Forwarder(dll.to_string(), sym.to_string()));
                }
            }
            Ok(ExportTarget::Address(self.base as usize + fn_rva))
        };

        for idx in 0..num_funcs {
            let fn_rva = self.read_u32(addr_funcs + idx * 4)? as usize;
            if fn_rva != 0 {
                let ord = (ord_base as usize + idx) as u16;
                by_ord.insert(ord, make_target(fn_rva)?);
            }
        }

        for i in 0..num_names {
            let name_rva = self.read_u32(addr_names + i * 4)? as usize;
            let ord_idx = self.read_u16(addr_ords + i * 2)? as usize;
            if ord_idx < num_funcs {
                let fn_rva = self.read_u32(addr_funcs + ord_idx * 4)? as usize;
                if fn_rva != 0 {
                    let name = self.read_cstr(name_rva)?;
                    by_name.insert(name, make_target(fn_rva)?);
                }
            }
        }

        if trace {
            eprintln!(
                "[peloader] parsed {} named exports ({} ordinals) from module at 0x{:016x}",
                by_name.len(),
                by_ord.len(),
                self.base as usize
            );
        }

        Ok((by_name, by_ord))
    }

    fn apply_relocations(&self, pe: &PeFile, trace: bool) -> Result<(), String> {
        let delta = (self.base as u64).wrapping_sub(pe.image_base);
        if delta == 0 {
            return Ok(());
        }

        let dir = match pe.data_dir(IMAGE_DIRECTORY_ENTRY_BASERELOC) {
            Some(d) => d,
            None => {
                if trace {
                    eprintln!(
                        "[peloader] warning: relocated by 0x{:016x} but PE has no .reloc directory",
                        delta
                    );
                }
                return Ok(());
            }
        };

        let mut offset = dir.virtual_address as usize;
        let end = offset
            .checked_add(dir.size as usize)
            .ok_or("relocation directory overflow")?;
        if end > self.size {
            return Err("relocation directory extends past image end".into());
        }

        let mut applied = 0usize;
        while offset + 8 <= end {
            let page_rva = self.read_u32(offset)? as usize;
            let block_size = self.read_u32(offset + 4)? as usize;
            if block_size < 8 {
                break;
            }
            let block_end = (offset + block_size).min(end);
            let mut entry_off = offset + 8;

            while entry_off + 2 <= block_end {
                let entry = self.read_u16(entry_off)?;
                let rel_type = entry >> 12;
                let rel_off = (entry & 0x0FFF) as usize;
                let target_rva = page_rva + rel_off;

                match rel_type {
                    IMAGE_REL_BASED_ABSOLUTE => {}
                    IMAGE_REL_BASED_HIGHLOW => {
                        let old = self.read_u32(target_rva)?;
                        self.write_u32(target_rva, old.wrapping_add(delta as u32))?;
                        applied += 1;
                    }
                    IMAGE_REL_BASED_DIR64 => {
                        let old = self.read_u64(target_rva)?;
                        self.write_u64(target_rva, old.wrapping_add(delta))?;
                        applied += 1;
                    }
                    other => {
                        return Err(format!("unsupported base relocation type: {}", other));
                    }
                }
                entry_off += 2;
            }
            offset += block_size;
        }

        if trace {
            eprintln!(
                "[peloader] applied {} base relocations (delta=0x{:016x})",
                applied, delta
            );
        }
        Ok(())
    }

    fn resolve_imports(&self, pe: &PeFile, trace: bool) -> Result<(), String> {
        let dir = match pe.data_dir(IMAGE_DIRECTORY_ENTRY_IMPORT) {
            Some(d) => d,
            None => return Ok(()),
        };

        let mut desc_rva = dir.virtual_address as usize;
        loop {
            let orig_first_thunk = self.read_u32(desc_rva)?;
            let name_rva = self.read_u32(desc_rva + 12)?;
            let first_thunk = self.read_u32(desc_rva + 16)?;

            if orig_first_thunk == 0 && name_rva == 0 && first_thunk == 0 {
                break;
            }

            let dll_name = self.read_cstr(name_rva as usize)?;
            let mut ilt_rva = if orig_first_thunk != 0 {
                orig_first_thunk as usize
            } else {
                first_thunk as usize
            };
            let mut iat_rva = first_thunk as usize;

            loop {
                let entry = self.read_u64(ilt_rva)?;
                if entry == 0 {
                    break;
                }
                let (label, addr) = if entry & (1u64 << 63) != 0 {
                    let ordinal = (entry & 0xFFFF) as u16;
                    let a = resolve_ordinal(&dll_name, ordinal, trace)?;
                    (format!("#{}", ordinal), a)
                } else {
                    let hint_name_rva = (entry & 0x7FFF_FFFF) as usize;
                    let func_name = self.read_cstr(hint_name_rva + 2)?;
                    let a = resolve_symbol(&dll_name, &func_name, trace)?;
                    (func_name, a)
                };
                self.write_u64(iat_rva, addr as u64)?;

                if trace {
                    eprintln!(
                        "[peloader] IAT[0x{:06x}] {}!{} -> 0x{:016x}",
                        iat_rva, dll_name, label, addr
                    );
                }

                ilt_rva += 8;
                iat_rva += 8;
            }

            desc_rva += 20;
        }
        Ok(())
    }

    fn apply_protections(&self, pe: &PeFile) -> Result<(), String> {
        let num_pages = self.size / PAGE_SIZE;
        let mut page_prots: Vec<c_int> = vec![sys::PROT_NONE; num_pages];

        let hdr_pages = align_up(pe.size_of_headers as usize, PAGE_SIZE) / PAGE_SIZE;
        for p in 0..hdr_pages.min(num_pages) {
            page_prots[p] |= sys::PROT_READ;
        }

        for sec in &pe.sections {
            let mut prot: c_int = sys::PROT_NONE;
            if sec.characteristics & IMAGE_SCN_MEM_READ != 0 {
                prot |= sys::PROT_READ;
            }
            if sec.characteristics & IMAGE_SCN_MEM_WRITE != 0 {
                prot |= sys::PROT_WRITE;
            }
            if sec.characteristics & IMAGE_SCN_MEM_EXECUTE != 0 {
                prot |= sys::PROT_EXEC;
            }

            let start = sec.virtual_address as usize;
            let span = (sec.virtual_size as usize).max(sec.size_of_raw_data as usize);
            if span == 0 {
                continue;
            }
            let first_page = start / PAGE_SIZE;
            let last_page = align_up(start + span, PAGE_SIZE) / PAGE_SIZE;
            for p in first_page..last_page.min(num_pages) {
                page_prots[p] |= prot;
            }
        }

        // Coalesce contiguous runs of identical page protections into single mprotect syscalls
        let mut p = 0;
        while p < num_pages {
            let prot = page_prots[p];
            let start = p;
            while p < num_pages && page_prots[p] == prot {
                p += 1;
            }
            let len = (p - start) * PAGE_SIZE;
            let rc = unsafe {
                sys::mprotect(self.base.add(start * PAGE_SIZE) as *mut c_void, len, prot)
            };
            if rc != 0 {
                return Err(format!(
                    "mprotect failed for pages {}..{} (prot=0x{:x})",
                    start, p, prot
                ));
            }
        }
        Ok(())
    }

    pub fn execute(&self, trace: bool) -> Result<u32, String> {
        let entry_off = self.entry_rva as usize;
        if entry_off == 0 || entry_off >= self.size {
            return Err(format!("invalid entry point RVA: 0x{:x}", self.entry_rva));
        }

        win32::set_image_base(self.base as usize);
        let entry_addr = self.base as usize + entry_off;
        if trace {
            eprintln!("[peloader] jumping to entry point 0x{:016x}", entry_addr);
        }

        let entry: extern "win64" fn() -> u32 =
            unsafe { core::mem::transmute(entry_addr as *const ()) };
        Ok(entry())
    }
}
__LFS_AIO_EOF__
    mkdir -p "${_ees_dst}/peloader/src"
    cat > "${_ees_dst}/peloader/src/win32.rs" << '__LFS_AIO_EOF__'
//! Minimal Win32 API compatibility layer (kernel32.dll, msvcrt.dll)
//! plus dynamic plugin loader for the optional graphical package (`libpeloader_gui.so`).

use std::collections::HashMap;
use std::ffi::{CStr, CString};
use std::os::raw::{c_char, c_int, c_void};
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicUsize, Ordering};
use std::sync::{Mutex, OnceLock};
use std::time::{Duration, Instant};

use crate::sys;

static TRACE: AtomicBool = AtomicBool::new(false);
static HEADLESS: AtomicBool = AtomicBool::new(false);
static LAST_ERROR: AtomicU32 = AtomicU32::new(0);
static IMAGE_BASE: AtomicUsize = AtomicUsize::new(0);

static START_TIME: OnceLock<Instant> = OnceLock::new();
static CMD_LINE: OnceLock<CString> = OnceLock::new();
static VALLOC_MAP: OnceLock<Mutex<HashMap<usize, usize>>> = OnceLock::new();
static GUI_PLUGIN: OnceLock<Option<GuiPlugin>> = OnceLock::new();

type GuiResolveFn = extern "C" fn(*const c_char, *const c_char) -> usize;
type GuiSetTraceFn = extern "C" fn(c_int);

#[derive(Clone, Copy)]
struct GuiPlugin {
    resolve: GuiResolveFn,
}

pub fn set_trace(enabled: bool) {
    TRACE.store(enabled, Ordering::Relaxed);
}

pub fn set_headless(enabled: bool) {
    HEADLESS.store(enabled, Ordering::Relaxed);
}

pub fn set_image_base(base: usize) {
    IMAGE_BASE.store(base, Ordering::Relaxed);
}

pub fn set_command_line(cmdline: String) {
    let sanitized = cmdline.replace('\0', " ");
    if let Ok(cstr) = CString::new(sanitized) {
        let _ = CMD_LINE.set(cstr);
    }
    let _ = START_TIME.set(Instant::now());
}

fn trace_enabled() -> bool {
    TRACE.load(Ordering::Relaxed)
}

fn elapsed() -> Duration {
    START_TIME.get_or_init(Instant::now).elapsed()
}

fn valloc_map() -> &'static Mutex<HashMap<usize, usize>> {
    VALLOC_MAP.get_or_init(|| Mutex::new(HashMap::new()))
}

unsafe fn read_cstr(ptr: *const c_char) -> String {
    if ptr.is_null() {
        return String::new();
    }
    CStr::from_ptr(ptr).to_string_lossy().into_owned()
}

fn load_gui_plugin() -> Option<GuiPlugin> {
    *GUI_PLUGIN.get_or_init(|| {
        let mut candidates: Vec<String> = Vec::new();
        if let Ok(custom) = std::env::var("PELOADER_GUI_LIB") {
            if !custom.is_empty() {
                candidates.push(custom);
            }
        }
        if let Ok(exe) = std::env::current_exe() {
            if let Some(dir) = exe.parent() {
                candidates.push(dir.join("libpeloader_gui.so").to_string_lossy().into_owned());
                candidates.push(
                    dir.join("../lib/peloader/libpeloader_gui.so")
                        .to_string_lossy()
                        .into_owned(),
                );
            }
        }
        candidates.push("/usr/lib/peloader/libpeloader_gui.so".to_string());
        candidates.push("/usr/local/lib/peloader/libpeloader_gui.so".to_string());
        candidates.push("./libpeloader_gui.so".to_string());

        for path in candidates {
            let cpath = match CString::new(path.as_str()) {
                Ok(c) => c,
                Err(_) => continue,
            };
            unsafe {
                let handle = sys::dlopen(cpath.as_ptr(), sys::RTLD_NOW | sys::RTLD_LOCAL);
                if handle.is_null() {
                    continue;
                }
                let sym_name = CString::new("peloader_gui_resolve").unwrap();
                let sym = sys::dlsym(handle, sym_name.as_ptr());
                if sym.is_null() {
                    continue;
                }
                let resolve: GuiResolveFn = core::mem::transmute(sym);

                let trace_sym_name = CString::new("peloader_gui_set_trace").unwrap();
                let trace_sym = sys::dlsym(handle, trace_sym_name.as_ptr());
                if !trace_sym.is_null() {
                    let set_gui_trace: GuiSetTraceFn = core::mem::transmute(trace_sym);
                    set_gui_trace(if trace_enabled() { 1 } else { 0 });
                }

                if trace_enabled() {
                    eprintln!("[peloader] loaded graphical plugin: {}", path);
                }
                return Some(GuiPlugin { resolve });
            }
        }
        None
    })
}

pub fn has_gui_plugin() -> bool {
    load_gui_plugin().is_some()
}

pub fn resolve_builtin(dll_name: &str, func_name: &str) -> Option<Result<usize, String>> {
    let dll = dll_name.to_ascii_lowercase();
    let dll_stem = dll.strip_suffix(".dll").unwrap_or(&dll);

    match dll_stem {
        "kernel32" | "kernelbase" => Some(resolve_kernel32(func_name)),
        "ntdll" => Some(resolve_ntdll(func_name)),
        "msvcrt" | "ucrtbase" | "api-ms-win-crt-stdio-l1-1-0" | "api-ms-win-crt-heap-l1-1-0"
        | "api-ms-win-crt-string-l1-1-0" | "api-ms-win-crt-runtime-l1-1-0" => {
            Some(resolve_msvcrt(func_name))
        }
        "user32" | "gdi32" => Some(resolve_gui_dll(dll_stem, func_name)),
        _ => None,
    }
}

fn resolve_ntdll(func: &str) -> Result<usize, String> {
    let addr = match func {
        "RtlZeroMemory" => nt_rtl_zero_memory as *const () as usize,
        "RtlCopyMemory" => crt_memcpy as *const () as usize,
        "RtlMoveMemory" => nt_rtl_move_memory as *const () as usize,
        "RtlFillMemory" => nt_rtl_fill_memory as *const () as usize,
        "RtlAllocateHeap" => k32_heap_alloc as *const () as usize,
        "RtlFreeHeap" => k32_heap_free as *const () as usize,
        "RtlGetLastWin32Error" => k32_get_last_error as *const () as usize,
        "RtlSetLastWin32Error" => k32_set_last_error as *const () as usize,
        "NtTerminateProcess" => nt_terminate_process as *const () as usize,
        "NtDelayExecution" => nt_delay_execution as *const () as usize,
        "NtQueryPerformanceCounter" => nt_query_performance_counter as *const () as usize,
        "NtClose" => nt_close as *const () as usize,
        "DbgPrint" => nt_dbg_print as *const () as usize,
        _ => return Err(format!("unimplemented ntdll.dll function: {}", func)),
    };
    Ok(addr)
}

fn resolve_kernel32(func: &str) -> Result<usize, String> {
    let addr = match func {
        "GetStdHandle" => k32_get_std_handle as *const () as usize,
        "WriteFile" => k32_write_file as *const () as usize,
        "WriteConsoleA" => k32_write_console_a as *const () as usize,
        "ReadFile" => k32_read_file as *const () as usize,
        "ExitProcess" => k32_exit_process as *const () as usize,
        "GetLastError" => k32_get_last_error as *const () as usize,
        "SetLastError" => k32_set_last_error as *const () as usize,
        "GetProcessHeap" => k32_get_process_heap as *const () as usize,
        "HeapAlloc" => k32_heap_alloc as *const () as usize,
        "HeapFree" => k32_heap_free as *const () as usize,
        "VirtualAlloc" => k32_virtual_alloc as *const () as usize,
        "VirtualFree" => k32_virtual_free as *const () as usize,
        "Sleep" => k32_sleep as *const () as usize,
        "GetTickCount" => k32_get_tick_count as *const () as usize,
        "GetTickCount64" => k32_get_tick_count64 as *const () as usize,
        "QueryPerformanceCounter" => k32_query_performance_counter as *const () as usize,
        "QueryPerformanceFrequency" => k32_query_performance_frequency as *const () as usize,
        "GetCommandLineA" => k32_get_command_line_a as *const () as usize,
        "GetModuleHandleA" => k32_get_module_handle_a as *const () as usize,
        "LoadLibraryA" => k32_load_library_a as *const () as usize,
        "GetProcAddress" => k32_get_proc_address as *const () as usize,
        "FreeLibrary" => k32_free_library as *const () as usize,
        "lstrlenA" => k32_lstrlen_a as *const () as usize,
        _ => return Err(format!("unimplemented kernel32.dll function: {}", func)),
    };
    Ok(addr)
}

fn resolve_msvcrt(func: &str) -> Result<usize, String> {
    let addr = match func {
        "puts" => crt_puts as *const () as usize,
        "putchar" => crt_putchar as *const () as usize,
        "exit" | "_exit" => crt_exit as *const () as usize,
        "malloc" => crt_malloc as *const () as usize,
        "calloc" => crt_calloc as *const () as usize,
        "free" => crt_free as *const () as usize,
        "strlen" => crt_strlen as *const () as usize,
        "memcpy" => crt_memcpy as *const () as usize,
        "memset" => crt_memset as *const () as usize,
        _ => return Err(format!("unimplemented msvcrt.dll function: {}", func)),
    };
    Ok(addr)
}

fn resolve_gui_dll(dll_stem: &str, func: &str) -> Result<usize, String> {
    if !HEADLESS.load(Ordering::Relaxed) {
        if let Some(plugin) = load_gui_plugin() {
            let c_dll = CString::new(dll_stem).map_err(|_| "invalid dll name")?;
            let c_func = CString::new(func).map_err(|_| "invalid func name")?;
            let addr = (plugin.resolve)(c_dll.as_ptr(), c_func.as_ptr());
            if addr != 0 {
                return Ok(addr);
            }
            return Err(format!(
                "unimplemented {}.dll function in peloader-gui: {}",
                dll_stem, func
            ));
        }
    }

    if HEADLESS.load(Ordering::Relaxed) && dll_stem == "user32" && func == "MessageBoxA" {
        return Ok(headless_message_box_a as *const () as usize);
    }

    Err(format!(
        "PE imports {}.dll!{}, which requires the graphical BLFS add-on package `peloader-gui` \
         (install /usr/lib/peloader/libpeloader_gui.so or pass --headless for text-only MessageBoxA)",
        dll_stem, func
    ))
}

// ---------------------------------------------------------------------------
// kernel32.dll implementations (Windows x64 ABI: extern "win64")
// ---------------------------------------------------------------------------

const STD_INPUT_HANDLE: u32 = (-10i32) as u32;
const STD_OUTPUT_HANDLE: u32 = (-11i32) as u32;
const STD_ERROR_HANDLE: u32 = (-12i32) as u32;
const INVALID_HANDLE_VALUE: isize = -1;

const HEAP_ZERO_MEMORY: u32 = 0x0000_0008;

const PAGE_NOACCESS: u32 = 0x01;
const PAGE_READONLY: u32 = 0x02;
const PAGE_READWRITE: u32 = 0x04;
const PAGE_EXECUTE: u32 = 0x10;
const PAGE_EXECUTE_READ: u32 = 0x20;
const PAGE_EXECUTE_READWRITE: u32 = 0x40;

extern "win64" fn k32_get_std_handle(n_std_handle: u32) -> isize {
    if trace_enabled() {
        eprintln!("[win32] GetStdHandle(0x{:x})", n_std_handle);
    }
    match n_std_handle {
        STD_INPUT_HANDLE => 0,
        STD_OUTPUT_HANDLE => 1,
        STD_ERROR_HANDLE => 2,
        _ => INVALID_HANDLE_VALUE,
    }
}

extern "win64" fn k32_write_file(
    handle: isize,
    buf: *const u8,
    len: u32,
    written: *mut u32,
    _overlapped: *mut c_void,
) -> i32 {
    if trace_enabled() {
        eprintln!("[win32] WriteFile(handle={}, len={})", handle, len);
    }
    if handle < 0 || buf.is_null() {
        LAST_ERROR.store(6, Ordering::Relaxed); // ERROR_INVALID_HANDLE
        return 0;
    }
    let n = unsafe { sys::write(handle as c_int, buf as *const c_void, len as usize) };
    if n < 0 {
        LAST_ERROR.store(29, Ordering::Relaxed); // ERROR_WRITE_FAULT
        return 0;
    }
    if !written.is_null() {
        unsafe {
            *written = n as u32;
        }
    }
    1
}

extern "win64" fn k32_write_console_a(
    handle: isize,
    buf: *const u8,
    len: u32,
    written: *mut u32,
    reserved: *mut c_void,
) -> i32 {
    k32_write_file(handle, buf, len, written, reserved)
}

extern "win64" fn k32_read_file(
    handle: isize,
    buf: *mut u8,
    len: u32,
    read_out: *mut u32,
    _overlapped: *mut c_void,
) -> i32 {
    if trace_enabled() {
        eprintln!("[win32] ReadFile(handle={}, len={})", handle, len);
    }
    if handle < 0 || buf.is_null() {
        LAST_ERROR.store(6, Ordering::Relaxed);
        return 0;
    }
    let n = unsafe { sys::read(handle as c_int, buf as *mut c_void, len as usize) };
    if n < 0 {
        LAST_ERROR.store(30, Ordering::Relaxed); // ERROR_READ_FAULT
        return 0;
    }
    if !read_out.is_null() {
        unsafe {
            *read_out = n as u32;
        }
    }
    1
}

extern "win64" fn k32_exit_process(exit_code: u32) -> ! {
    if trace_enabled() {
        eprintln!("[win32] ExitProcess({})", exit_code);
    }
    std::process::exit(exit_code as i32);
}

extern "win64" fn k32_get_last_error() -> u32 {
    LAST_ERROR.load(Ordering::Relaxed)
}

extern "win64" fn k32_set_last_error(err: u32) {
    LAST_ERROR.store(err, Ordering::Relaxed);
}

extern "win64" fn k32_get_process_heap() -> usize {
    1
}

extern "win64" fn k32_heap_alloc(_heap: usize, flags: u32, bytes: usize) -> *mut c_void {
    let size = bytes.max(1);
    unsafe {
        if flags & HEAP_ZERO_MEMORY != 0 {
            sys::calloc(1, size)
        } else {
            sys::malloc(size)
        }
    }
}

extern "win64" fn k32_heap_free(_heap: usize, _flags: u32, mem: *mut c_void) -> i32 {
    if !mem.is_null() {
        unsafe { sys::free(mem) };
    }
    1
}

extern "win64" fn k32_virtual_alloc(
    addr: *mut c_void,
    size: usize,
    _alloc_type: u32,
    protect: u32,
) -> *mut c_void {
    if size == 0 {
        return core::ptr::null_mut();
    }
    let aligned = (size + 4095) & !4095;
    let prot = match protect & 0xFF {
        PAGE_NOACCESS => sys::PROT_NONE,
        PAGE_READONLY => sys::PROT_READ,
        PAGE_READWRITE => sys::PROT_READ | sys::PROT_WRITE,
        PAGE_EXECUTE => sys::PROT_EXEC,
        PAGE_EXECUTE_READ => sys::PROT_READ | sys::PROT_EXEC,
        PAGE_EXECUTE_READWRITE => sys::PROT_READ | sys::PROT_WRITE | sys::PROT_EXEC,
        _ => sys::PROT_READ | sys::PROT_WRITE,
    };

    let ptr = unsafe {
        sys::mmap(
            addr,
            aligned,
            prot,
            sys::MAP_PRIVATE | sys::MAP_ANONYMOUS,
            -1,
            0,
        )
    };
    if ptr == sys::map_failed() {
        LAST_ERROR.store(8, Ordering::Relaxed); // ERROR_NOT_ENOUGH_MEMORY
        return core::ptr::null_mut();
    }
    if let Ok(mut map) = valloc_map().lock() {
        map.insert(ptr as usize, aligned);
    }
    ptr
}

extern "win64" fn k32_virtual_free(addr: *mut c_void, size: usize, _free_type: u32) -> i32 {
    if addr.is_null() {
        return 0;
    }
    let len = valloc_map()
        .lock()
        .ok()
        .and_then(|mut map| map.remove(&(addr as usize)))
        .unwrap_or(size);
    if len == 0 {
        return 0;
    }
    unsafe { if sys::munmap(addr, len) == 0 { 1 } else { 0 } }
}

extern "win64" fn k32_sleep(ms: u32) {
    if trace_enabled() {
        eprintln!("[win32] Sleep({}ms)", ms);
    }
    std::thread::sleep(Duration::from_millis(ms as u64));
}

extern "win64" fn k32_get_tick_count() -> u32 {
    elapsed().as_millis() as u32
}

extern "win64" fn k32_get_tick_count64() -> u64 {
    elapsed().as_millis() as u64
}

extern "win64" fn k32_query_performance_counter(out: *mut i64) -> i32 {
    if out.is_null() {
        return 0;
    }
    unsafe {
        *out = elapsed().as_nanos() as i64;
    }
    1
}

extern "win64" fn k32_query_performance_frequency(out: *mut i64) -> i32 {
    if out.is_null() {
        return 0;
    }
    unsafe {
        *out = 1_000_000_000;
    }
    1
}

extern "win64" fn k32_get_command_line_a() -> *const c_char {
    CMD_LINE
        .get_or_init(|| CString::new("program.exe").unwrap())
        .as_ptr()
}

extern "win64" fn k32_get_module_handle_a(module_name: *const c_char) -> usize {
    if module_name.is_null() {
        return IMAGE_BASE.load(Ordering::Relaxed);
    }
    let name = unsafe { read_cstr(module_name) };
    crate::loader::find_loaded_module_base(&name).unwrap_or(0)
}

extern "win64" fn k32_load_library_a(lib_name: *const c_char) -> usize {
    if lib_name.is_null() {
        LAST_ERROR.store(87, Ordering::Relaxed);
        return 0;
    }
    let name = unsafe { read_cstr(lib_name) };
    if trace_enabled() {
        eprintln!("[win32] LoadLibraryA({:?})", name);
    }
    match crate::loader::load_dll_by_name(&name, trace_enabled()) {
        Ok(base) => base,
        Err(e) => {
            if trace_enabled() {
                eprintln!("[win32] LoadLibraryA({:?}) failed: {}", name, e);
            }
            LAST_ERROR.store(126, Ordering::Relaxed); // ERROR_MOD_NOT_FOUND
            0
        }
    }
}

extern "win64" fn k32_get_proc_address(module: usize, proc_name: *const c_char) -> usize {
    if module == 0 || proc_name.is_null() {
        return 0;
    }
    let raw = proc_name as usize;
    if raw <= 0xFFFF {
        let ord = raw as u16;
        if trace_enabled() {
            eprintln!("[win32] GetProcAddress(0x{:x}, #{})", module, ord);
        }
        crate::loader::get_export_by_ordinal(module, ord).unwrap_or(0)
    } else {
        let name = unsafe { read_cstr(proc_name) };
        if trace_enabled() {
            eprintln!("[win32] GetProcAddress(0x{:x}, {:?})", module, name);
        }
        crate::loader::get_export_by_name(module, &name).unwrap_or(0)
    }
}

extern "win64" fn k32_free_library(_module: usize) -> i32 {
    1
}

// ---------------------------------------------------------------------------
// ntdll.dll shims (bridge for LiberNT / ReactOS / MinGW userspace DLLs)
// ---------------------------------------------------------------------------

extern "win64" fn nt_rtl_zero_memory(dst: *mut u8, len: usize) {
    if !dst.is_null() && len > 0 {
        unsafe { core::ptr::write_bytes(dst, 0, len) };
    }
}

extern "win64" fn nt_rtl_move_memory(dst: *mut u8, src: *const u8, len: usize) {
    if !dst.is_null() && !src.is_null() && len > 0 {
        unsafe { core::ptr::copy(src, dst, len) };
    }
}

extern "win64" fn nt_rtl_fill_memory(dst: *mut u8, len: usize, fill: u8) {
    if !dst.is_null() && len > 0 {
        unsafe { core::ptr::write_bytes(dst, fill, len) };
    }
}

extern "win64" fn nt_terminate_process(_handle: isize, exit_status: i32) -> i32 {
    std::process::exit(exit_status);
}

extern "win64" fn nt_delay_execution(_alertable: u8, interval: *const i64) -> i32 {
    if !interval.is_null() {
        let ticks = unsafe { *interval };
        // Negative values are relative intervals in 100-nanosecond units
        if ticks < 0 {
            let nanos = (-ticks) as u64 * 100;
            std::thread::sleep(Duration::from_nanos(nanos));
        }
    }
    0 // STATUS_SUCCESS
}

extern "win64" fn nt_query_performance_counter(counter: *mut i64, freq: *mut i64) -> i32 {
    if !counter.is_null() {
        unsafe { *counter = elapsed().as_nanos() as i64 };
    }
    if !freq.is_null() {
        unsafe { *freq = 1_000_000_000 };
    }
    0
}

extern "win64" fn nt_close(_handle: isize) -> i32 {
    0
}

extern "win64" fn nt_dbg_print(msg: *const c_char) -> u32 {
    if !msg.is_null() {
        let text = unsafe { read_cstr(msg) };
        eprint!("[ntdll::DbgPrint] {}", text);
    }
    0
}

extern "win64" fn k32_lstrlen_a(s: *const c_char) -> i32 {
    if s.is_null() {
        return 0;
    }
    unsafe { CStr::from_ptr(s).to_bytes().len() as i32 }
}

// ---------------------------------------------------------------------------
// msvcrt.dll implementations (Windows x64 ABI: extern "win64")
// ---------------------------------------------------------------------------

extern "win64" fn crt_puts(s: *const c_char) -> i32 {
    if s.is_null() {
        return -1;
    }
    let text = unsafe { read_cstr(s) };
    println!("{}", text);
    0
}

extern "win64" fn crt_putchar(c: i32) -> i32 {
    let b = c as u8;
    unsafe {
        sys::write(1, &b as *const u8 as *const c_void, 1);
    }
    c
}

extern "win64" fn crt_exit(code: i32) -> ! {
    std::process::exit(code);
}

extern "win64" fn crt_malloc(size: usize) -> *mut c_void {
    unsafe { sys::malloc(size.max(1)) }
}

extern "win64" fn crt_calloc(n: usize, size: usize) -> *mut c_void {
    unsafe { sys::calloc(n.max(1), size.max(1)) }
}

extern "win64" fn crt_free(ptr: *mut c_void) {
    if !ptr.is_null() {
        unsafe { sys::free(ptr) };
    }
}

extern "win64" fn crt_strlen(s: *const c_char) -> usize {
    if s.is_null() {
        return 0;
    }
    unsafe { CStr::from_ptr(s).to_bytes().len() }
}

extern "win64" fn crt_memcpy(dst: *mut u8, src: *const u8, n: usize) -> *mut u8 {
    if !dst.is_null() && !src.is_null() && n > 0 {
        unsafe { core::ptr::copy_nonoverlapping(src, dst, n) };
    }
    dst
}

extern "win64" fn crt_memset(dst: *mut u8, val: i32, n: usize) -> *mut u8 {
    if !dst.is_null() && n > 0 {
        unsafe { core::ptr::write_bytes(dst, val as u8, n) };
    }
    dst
}

// ---------------------------------------------------------------------------
// Headless fallback for MessageBoxA when --headless is passed
// ---------------------------------------------------------------------------

extern "win64" fn headless_message_box_a(
    _hwnd: usize,
    text: *const c_char,
    caption: *const c_char,
    _u_type: u32,
) -> i32 {
    let title = unsafe { read_cstr(caption) };
    let body = unsafe { read_cstr(text) };
    println!("+--------------------------------------------------+");
    println!("| [MessageBoxA] {}", title);
    println!("+--------------------------------------------------+");
    println!("| {}", body);
    println!("+--------------------------------------------------+");
    1 // IDOK
}
__LFS_AIO_EOF__
    mkdir -p "${_ees_dst}/peloader/src"
    cat > "${_ees_dst}/peloader/src/sys.rs" << '__LFS_AIO_EOF__'
//! Minimal Linux x86-64 libc / libdl FFI bindings (zero external crates).
#![allow(dead_code)]

use std::os::raw::{c_char, c_int, c_void};

pub const PROT_NONE: c_int = 0x0;
pub const PROT_READ: c_int = 0x1;
pub const PROT_WRITE: c_int = 0x2;
pub const PROT_EXEC: c_int = 0x4;

pub const MAP_PRIVATE: c_int = 0x02;
pub const MAP_ANONYMOUS: c_int = 0x20;

pub const RTLD_NOW: c_int = 2;
pub const RTLD_LOCAL: c_int = 0;

pub fn map_failed() -> *mut c_void {
    (!0usize) as *mut c_void
}

extern "C" {
    pub fn mmap(
        addr: *mut c_void,
        length: usize,
        prot: c_int,
        flags: c_int,
        fd: c_int,
        offset: isize,
    ) -> *mut c_void;

    pub fn munmap(addr: *mut c_void, length: usize) -> c_int;

    pub fn mprotect(addr: *mut c_void, len: usize, prot: c_int) -> c_int;

    pub fn write(fd: c_int, buf: *const c_void, count: usize) -> isize;
    pub fn read(fd: c_int, buf: *mut c_void, count: usize) -> isize;

    pub fn malloc(size: usize) -> *mut c_void;
    pub fn calloc(nmemb: usize, size: usize) -> *mut c_void;
    pub fn free(ptr: *mut c_void);
}

#[link(name = "dl")]
extern "C" {
    pub fn dlopen(filename: *const c_char, flag: c_int) -> *mut c_void;
    pub fn dlsym(handle: *mut c_void, symbol: *const c_char) -> *mut c_void;
    pub fn dlerror() -> *const c_char;
}
__LFS_AIO_EOF__
    mkdir -p "${_ees_dst}/peloader-gui"
    cat > "${_ees_dst}/peloader-gui/Cargo.toml" << '__LFS_AIO_EOF__'
[package]
name = "peloader-gui"
version = "0.1.0"
edition = "2021"
description = "BLFS X11 graphical Win32 (user32/gdi32) backend plugin for peloader"
license = "MIT"

[lib]
name = "peloader_gui"
crate-type = ["cdylib"]
path = "src/lib.rs"

[profile.release]
opt-level = "z"
lto = true
codegen-units = 1
strip = "debuginfo"
panic = "abort"
__LFS_AIO_EOF__
    mkdir -p "${_ees_dst}/peloader-gui/src"
    cat > "${_ees_dst}/peloader-gui/src/lib.rs" << '__LFS_AIO_EOF__'
//! X11 graphical Win32 (`user32.dll` / `gdi32.dll`) backend plugin for `peloader`.
//!
//! Built as a separate BLFS graphical package (`libpeloader_gui.so`) so the base LFS
//! `peloader` package remains free of X11 dependencies.

mod x11;

use std::collections::{HashMap, VecDeque};
use std::ffi::{CStr, CString};
use std::os::raw::{c_char, c_int, c_uint, c_ulong, c_void};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Mutex, OnceLock};

static TRACE: AtomicBool = AtomicBool::new(false);
static GUI_STATE: OnceLock<Mutex<GuiState>> = OnceLock::new();

// Win32 message constants
const WM_CREATE: u32 = 0x0001;
const WM_DESTROY: u32 = 0x0002;
const WM_SIZE: u32 = 0x0005;
const WM_PAINT: u32 = 0x000F;
const WM_CLOSE: u32 = 0x0010;
const WM_QUIT: u32 = 0x0012;
const WM_KEYDOWN: u32 = 0x0100;
const WM_LBUTTONDOWN: u32 = 0x0201;

const SW_HIDE: i32 = 0;
const CW_USEDEFAULT: i32 = i32::MIN;
const IDOK: i32 = 1;

// Stock GDI objects
const WHITE_BRUSH: usize = 0;
const LTGRAY_BRUSH: usize = 1;
const GRAY_BRUSH: usize = 2;
const DKGRAY_BRUSH: usize = 3;
const BLACK_BRUSH: usize = 4;
const STOCK_BASE: usize = 0x8000_0000;

pub type WndProc = extern "win64" fn(hwnd: usize, msg: u32, wparam: usize, lparam: isize) -> isize;

#[repr(C)]
#[derive(Clone, Copy, Default)]
pub struct Point {
    pub x: i32,
    pub y: i32,
}

#[repr(C)]
#[derive(Clone, Copy, Default)]
pub struct Rect {
    pub left: i32,
    pub top: i32,
    pub right: i32,
    pub bottom: i32,
}

#[repr(C)]
#[derive(Clone, Copy, Default)]
pub struct Msg {
    pub hwnd: usize,
    pub message: u32,
    pub wparam: usize,
    pub lparam: isize,
    pub time: u32,
    pub pt: Point,
}

#[repr(C)]
#[derive(Clone, Copy)]
pub struct PaintStruct {
    pub hdc: usize,
    pub f_erase: i32,
    pub rc_paint: Rect,
    pub f_restore: i32,
    pub f_inc_update: i32,
    pub rgb_reserved: [u8; 32],
}

#[repr(C)]
pub struct WndClassExA {
    pub cb_size: u32,
    pub style: u32,
    pub lpfn_wnd_proc: usize,
    pub cb_cls_extra: i32,
    pub cb_wnd_extra: i32,
    pub h_instance: usize,
    pub h_icon: usize,
    pub h_cursor: usize,
    pub hbr_background: usize,
    pub lpsz_menu_name: *const c_char,
    pub lpsz_class_name: *const c_char,
    pub h_icon_sm: usize,
}

#[repr(C)]
pub struct WndClassA {
    pub style: u32,
    pub lpfn_wnd_proc: usize,
    pub cb_cls_extra: i32,
    pub cb_wnd_extra: i32,
    pub h_instance: usize,
    pub h_icon: usize,
    pub h_cursor: usize,
    pub hbr_background: usize,
    pub lpsz_menu_name: *const c_char,
    pub lpsz_class_name: *const c_char,
}

#[derive(Clone)]
struct WindowClass {
    wnd_proc: usize,
    bg_brush: usize,
}

#[derive(Clone)]
struct WindowInfo {
    xwin: x11::Window,
    wnd_proc: usize,
    bg_color: c_ulong,
    width: i32,
    height: i32,
}

#[derive(Clone)]
struct DeviceContext {
    xwin: x11::Window,
    gc: usize,
    text_color: c_ulong,
    bk_color: c_ulong,
    bk_mode: i32,
    pen_x: i32,
    pen_y: i32,
}

struct GuiState {
    display: usize,
    screen: c_int,
    wm_delete_window: x11::Atom,
    next_hwnd: usize,
    next_gdi: usize,
    next_hdc: usize,
    classes: HashMap<String, WindowClass>,
    windows: HashMap<usize, WindowInfo>,
    xwin_to_hwnd: HashMap<x11::Window, usize>,
    brushes: HashMap<usize, c_ulong>,
    dcs: HashMap<usize, DeviceContext>,
    queue: VecDeque<Msg>,
}

impl GuiState {
    fn new() -> Self {
        Self {
            display: 0,
            screen: 0,
            wm_delete_window: 0,
            next_hwnd: 0x1000,
            next_gdi: 0x2000,
            next_hdc: 0x3000,
            classes: HashMap::new(),
            windows: HashMap::new(),
            xwin_to_hwnd: HashMap::new(),
            brushes: HashMap::new(),
            dcs: HashMap::new(),
            queue: VecDeque::new(),
        }
    }

    fn ensure_display(&mut self) -> Result<*mut x11::Display, &'static str> {
        if self.display != 0 {
            return Ok(self.display as *mut x11::Display);
        }
        unsafe {
            let dpy = x11::XOpenDisplay(core::ptr::null());
            if dpy.is_null() {
                return Err("failed to open X11 display (is $DISPLAY set?)");
            }
            let screen = x11::XDefaultScreen(dpy);
            let atom_name = CString::new("WM_DELETE_WINDOW").unwrap();
            let wm_del = x11::XInternAtom(dpy, atom_name.as_ptr(), 0);
            self.display = dpy as usize;
            self.screen = screen;
            self.wm_delete_window = wm_del;
            Ok(dpy)
        }
    }

    fn resolve_brush_color(&self, hbrush: usize) -> c_ulong {
        if let Some(&color) = self.brushes.get(&hbrush) {
            return color;
        }
        if hbrush >= STOCK_BASE {
            return match hbrush - STOCK_BASE {
                WHITE_BRUSH => 0x00FF_FFFF,
                LTGRAY_BRUSH => 0x00C0_C0C0,
                GRAY_BRUSH => 0x0080_8080,
                DKGRAY_BRUSH => 0x0040_4040,
                BLACK_BRUSH => 0x0000_0000,
                _ => 0x00FF_FFFF,
            };
        }
        // Standard Win32 (HBRUSH)(COLOR_* + 1) values
        match hbrush {
            6 => 0x00FF_FFFF,  // COLOR_WINDOW + 1
            16 => 0x00F0_F0F0, // COLOR_BTNFACE + 1
            _ => 0x00FF_FFFF,
        }
    }
}

fn state() -> &'static Mutex<GuiState> {
    GUI_STATE.get_or_init(|| Mutex::new(GuiState::new()))
}

fn trace_enabled() -> bool {
    TRACE.load(Ordering::Relaxed)
}

fn colorref_to_x11(colorref: u32) -> c_ulong {
    let r = (colorref & 0xFF) as c_ulong;
    let g = ((colorref >> 8) & 0xFF) as c_ulong;
    let b = ((colorref >> 16) & 0xFF) as c_ulong;
    (r << 16) | (g << 8) | b
}

unsafe fn read_cstr(ptr: *const c_char) -> String {
    if ptr.is_null() {
        return String::new();
    }
    CStr::from_ptr(ptr).to_string_lossy().into_owned()
}

fn call_wnd_proc(proc_addr: usize, hwnd: usize, msg: u32, wparam: usize, lparam: isize) -> isize {
    if proc_addr == 0 {
        return u32_def_window_proc_a(hwnd, msg, wparam, lparam);
    }
    let f: WndProc = unsafe { core::mem::transmute(proc_addr as *const ()) };
    f(hwnd, msg, wparam, lparam)
}

// ---------------------------------------------------------------------------
// Plugin entry points exported to `peloader`
// ---------------------------------------------------------------------------

#[no_mangle]
pub extern "C" fn peloader_gui_set_trace(enabled: c_int) {
    TRACE.store(enabled != 0, Ordering::Relaxed);
}

#[no_mangle]
pub extern "C" fn peloader_gui_resolve(
    dll_name: *const c_char,
    func_name: *const c_char,
) -> usize {
    if dll_name.is_null() || func_name.is_null() {
        return 0;
    }
    let dll = unsafe { read_cstr(dll_name) }.to_ascii_lowercase();
    let func = unsafe { read_cstr(func_name) };

    match dll.as_str() {
        "user32" => match func.as_str() {
            "MessageBoxA" => u32_message_box_a as *const () as usize,
            "RegisterClassExA" => u32_register_class_ex_a as *const () as usize,
            "RegisterClassA" => u32_register_class_a as *const () as usize,
            "CreateWindowExA" => u32_create_window_ex_a as *const () as usize,
            "ShowWindow" => u32_show_window as *const () as usize,
            "UpdateWindow" => u32_update_window as *const () as usize,
            "GetMessageA" => u32_get_message_a as *const () as usize,
            "TranslateMessage" => u32_translate_message as *const () as usize,
            "DispatchMessageA" => u32_dispatch_message_a as *const () as usize,
            "DefWindowProcA" => u32_def_window_proc_a as *const () as usize,
            "DestroyWindow" => u32_destroy_window as *const () as usize,
            "PostQuitMessage" => u32_post_quit_message as *const () as usize,
            "BeginPaint" => u32_begin_paint as *const () as usize,
            "EndPaint" => u32_end_paint as *const () as usize,
            "FillRect" => u32_fill_rect as *const () as usize,
            "InvalidateRect" => u32_invalidate_rect as *const () as usize,
            "GetClientRect" => u32_get_client_rect as *const () as usize,
            "LoadCursorA" => u32_load_cursor_a as *const () as usize,
            "LoadIconA" => u32_load_icon_a as *const () as usize,
            _ => 0,
        },
        "gdi32" => match func.as_str() {
            "CreateSolidBrush" => gdi_create_solid_brush as *const () as usize,
            "DeleteObject" => gdi_delete_object as *const () as usize,
            "GetStockObject" => gdi_get_stock_object as *const () as usize,
            "SetTextColor" => gdi_set_text_color as *const () as usize,
            "SetBkColor" => gdi_set_bk_color as *const () as usize,
            "SetBkMode" => gdi_set_bk_mode as *const () as usize,
            "TextOutA" => gdi_text_out_a as *const () as usize,
            "Rectangle" => gdi_rectangle as *const () as usize,
            "MoveToEx" => gdi_move_to_ex as *const () as usize,
            "LineTo" => gdi_line_to as *const () as usize,
            _ => 0,
        },
        _ => 0,
    }
}

// ---------------------------------------------------------------------------
// user32.dll implementations (Windows x64 ABI: extern "win64")
// ---------------------------------------------------------------------------

extern "win64" fn u32_message_box_a(
    _hwnd: usize,
    text: *const c_char,
    caption: *const c_char,
    _u_type: u32,
) -> i32 {
    let body = unsafe { read_cstr(text) };
    let title = {
        let t = unsafe { read_cstr(caption) };
        if t.is_empty() {
            "Message".to_string()
        } else {
            t
        }
    };

    if trace_enabled() {
        eprintln!("[peloader-gui] MessageBoxA(title={:?}, body={:?})", title, body);
    }

    let (dpy, screen, wm_del) = {
        let mut st = state().lock().unwrap();
        match st.ensure_display() {
            Ok(d) => (d, st.screen, st.wm_delete_window),
            Err(err) => {
                eprintln!("[peloader-gui] {}: falling back to stdout", err);
                println!("[MessageBoxA: {}] {}", title, body);
                return IDOK;
            }
        }
    };

    let lines: Vec<&str> = body.lines().collect();
    let max_chars = lines.iter().map(|l| l.len()).max().unwrap_or(10);
    let win_w: c_uint = ((max_chars * 7 + 60).clamp(320, 760)) as c_uint;
    let win_h: c_uint = ((lines.len().max(1) * 20 + 100).clamp(130, 480)) as c_uint;

    let btn_w: c_int = 84;
    let btn_h: c_int = 28;
    let btn_x: c_int = (win_w as c_int - btn_w) / 2;
    let btn_y: c_int = win_h as c_int - 46;

    unsafe {
        let root = x11::XRootWindow(dpy, screen);
        let black = x11::XBlackPixel(dpy, screen);
        let xwin = x11::XCreateSimpleWindow(dpy, root, 200, 200, win_w, win_h, 1, black, 0x00F0_F0F0);

        if let Ok(ctitle) = CString::new(title.as_str()) {
            x11::XStoreName(dpy, xwin, ctitle.as_ptr());
        }
        let mut del_atom = wm_del;
        x11::XSetWMProtocols(dpy, xwin, &mut del_atom, 1);
        x11::XSelectInput(
            dpy,
            xwin,
            x11::EXPOSURE_MASK | x11::KEY_PRESS_MASK | x11::BUTTON_PRESS_MASK,
        );
        x11::XMapWindow(dpy, xwin);

        let gc = x11::XCreateGC(dpy, xwin, 0, core::ptr::null());
        let ok_label = CString::new("OK").unwrap();

        let mut ev = x11::XEvent::default();
        loop {
            x11::XNextEvent(dpy, &mut ev);
            match ev.event_type() {
                x11::EXPOSE => {
                    // Dialog background
                    x11::XSetForeground(dpy, gc, 0x00F0_F0F0);
                    x11::XFillRectangle(dpy, xwin, gc, 0, 0, win_w, win_h);

                    // Message text
                    x11::XSetForeground(dpy, gc, 0x0018_1818);
                    for (idx, line) in lines.iter().enumerate() {
                        if let Ok(cline) = CString::new(*line) {
                            x11::XDrawString(
                                dpy,
                                xwin,
                                gc,
                                24,
                                36 + (idx as c_int) * 20,
                                cline.as_ptr(),
                                line.len() as c_int,
                            );
                        }
                    }

                    // OK button
                    x11::XSetForeground(dpy, gc, 0x00E1_E1E1);
                    x11::XFillRectangle(dpy, xwin, gc, btn_x, btn_y, btn_w as c_uint, btn_h as c_uint);
                    x11::XSetForeground(dpy, gc, 0x0060_6060);
                    x11::XDrawRectangle(dpy, xwin, gc, btn_x, btn_y, btn_w as c_uint, btn_h as c_uint);
                    x11::XSetForeground(dpy, gc, 0x0000_0000);
                    x11::XDrawString(dpy, xwin, gc, btn_x + 34, btn_y + 18, ok_label.as_ptr(), 2);
                    x11::XFlush(dpy);
                }
                x11::BUTTON_PRESS => {
                    let bev = &*(&ev as *const x11::XEvent as *const x11::XButtonEvent);
                    if bev.window == xwin
                        && bev.x >= btn_x
                        && bev.x <= btn_x + btn_w
                        && bev.y >= btn_y
                        && bev.y <= btn_y + btn_h
                    {
                        break;
                    }
                }
                x11::KEY_PRESS => {
                    let kev = &*(&ev as *const x11::XEvent as *const x11::XKeyEvent);
                    if kev.window == xwin {
                        break;
                    }
                }
                x11::CLIENT_MESSAGE => {
                    let cev = &*(&ev as *const x11::XEvent as *const x11::XClientMessageEvent);
                    if cev.window == xwin && (cev.data_l[0] as x11::Atom) == wm_del {
                        break;
                    }
                }
                _ => {}
            }
        }

        x11::XFreeGC(dpy, gc);
        x11::XDestroyWindow(dpy, xwin);
        x11::XFlush(dpy);
    }

    IDOK
}

extern "win64" fn u32_register_class_ex_a(wc: *const WndClassExA) -> u16 {
    if wc.is_null() {
        return 0;
    }
    let (name, proc_addr, bg_brush) = unsafe {
        let w = &*wc;
        (
            read_cstr(w.lpsz_class_name).to_ascii_lowercase(),
            w.lpfn_wnd_proc,
            w.hbr_background,
        )
    };
    if trace_enabled() {
        eprintln!(
            "[peloader-gui] RegisterClassExA(class={:?}, wndproc=0x{:x})",
            name, proc_addr
        );
    }
    let mut st = state().lock().unwrap();
    st.classes.insert(
        name,
        WindowClass {
            wnd_proc: proc_addr,
            bg_brush,
        },
    );
    1
}

extern "win64" fn u32_register_class_a(wc: *const WndClassA) -> u16 {
    if wc.is_null() {
        return 0;
    }
    let (name, proc_addr, bg_brush) = unsafe {
        let w = &*wc;
        (
            read_cstr(w.lpsz_class_name).to_ascii_lowercase(),
            w.lpfn_wnd_proc,
            w.hbr_background,
        )
    };
    if trace_enabled() {
        eprintln!(
            "[peloader-gui] RegisterClassA(class={:?}, wndproc=0x{:x})",
            name, proc_addr
        );
    }
    let mut st = state().lock().unwrap();
    st.classes.insert(
        name,
        WindowClass {
            wnd_proc: proc_addr,
            bg_brush,
        },
    );
    1
}

extern "win64" fn u32_create_window_ex_a(
    _ex_style: u32,
    class_name: *const c_char,
    window_name: *const c_char,
    _style: u32,
    x: i32,
    y: i32,
    width: i32,
    height: i32,
    _parent: usize,
    _menu: usize,
    _instance: usize,
    _param: *mut c_void,
) -> usize {
    let cls = unsafe { read_cstr(class_name) }.to_ascii_lowercase();
    let title = unsafe { read_cstr(window_name) };
    let wx = if x == CW_USEDEFAULT { 120 } else { x };
    let wy = if y == CW_USEDEFAULT { 120 } else { y };
    let ww = if width == CW_USEDEFAULT || width <= 0 {
        640
    } else {
        width
    };
    let wh = if height == CW_USEDEFAULT || height <= 0 {
        480
    } else {
        height
    };

    if trace_enabled() {
        eprintln!(
            "[peloader-gui] CreateWindowExA(class={:?}, title={:?}, {}x{})",
            cls, title, ww, wh
        );
    }

    let (hwnd, wnd_proc) = {
        let mut st = state().lock().unwrap();
        let dpy = match st.ensure_display() {
            Ok(d) => d,
            Err(err) => {
                eprintln!("[peloader-gui] {}", err);
                return 0;
            }
        };
        let screen = st.screen;
        let wm_del = st.wm_delete_window;

        let (wnd_proc, bg_color) = match st.classes.get(&cls).cloned() {
            Some(c) => (c.wnd_proc, st.resolve_brush_color(c.bg_brush)),
            None => (0, 0x00FF_FFFF),
        };

        let xwin = unsafe {
            let root = x11::XRootWindow(dpy, screen);
            let black = x11::XBlackPixel(dpy, screen);
            let w = x11::XCreateSimpleWindow(
                dpy,
                root,
                wx as c_int,
                wy as c_int,
                ww as c_uint,
                wh as c_uint,
                1,
                black,
                bg_color,
            );
            if let Ok(ctitle) = CString::new(title.as_str()) {
                x11::XStoreName(dpy, w, ctitle.as_ptr());
            }
            let mut del_atom = wm_del;
            x11::XSetWMProtocols(dpy, w, &mut del_atom, 1);
            x11::XSelectInput(
                dpy,
                w,
                x11::EXPOSURE_MASK
                    | x11::KEY_PRESS_MASK
                    | x11::BUTTON_PRESS_MASK
                    | x11::STRUCTURE_NOTIFY_MASK,
            );
            x11::XFlush(dpy);
            w
        };

        let hwnd = st.next_hwnd;
        st.next_hwnd += 1;
        st.windows.insert(
            hwnd,
            WindowInfo {
                xwin,
                wnd_proc,
                bg_color,
                width: ww,
                height: wh,
            },
        );
        st.xwin_to_hwnd.insert(xwin, hwnd);
        (hwnd, wnd_proc)
    };

    // Deliver WM_CREATE outside the GuiState lock to avoid recursive deadlock.
    call_wnd_proc(wnd_proc, hwnd, WM_CREATE, 0, 0);
    hwnd
}

extern "win64" fn u32_show_window(hwnd: usize, cmd_show: i32) -> i32 {
    if trace_enabled() {
        eprintln!("[peloader-gui] ShowWindow(hwnd=0x{:x}, cmd={})", hwnd, cmd_show);
    }
    let st = state().lock().unwrap();
    if st.display == 0 {
        return 0;
    }
    if let Some(win) = st.windows.get(&hwnd) {
        let dpy = st.display as *mut x11::Display;
        unsafe {
            if cmd_show == SW_HIDE {
                x11::XUnmapWindow(dpy, win.xwin);
            } else {
                x11::XMapWindow(dpy, win.xwin);
            }
            x11::XFlush(dpy);
        }
        1
    } else {
        0
    }
}

extern "win64" fn u32_update_window(hwnd: usize) -> i32 {
    let mut st = state().lock().unwrap();
    if st.windows.contains_key(&hwnd) {
        st.queue.push_back(Msg {
            hwnd,
            message: WM_PAINT,
            wparam: 0,
            lparam: 0,
            time: 0,
            pt: Point::default(),
        });
        1
    } else {
        0
    }
}

extern "win64" fn u32_get_message_a(
    msg_out: *mut Msg,
    _hwnd: usize,
    _filter_min: u32,
    _filter_max: u32,
) -> i32 {
    if msg_out.is_null() {
        return -1;
    }

    loop {
        let (dpy, wm_del) = {
            let mut st = state().lock().unwrap();
            if let Some(m) = st.queue.pop_front() {
                unsafe {
                    *msg_out = m;
                }
                return if m.message == WM_QUIT { 0 } else { 1 };
            }
            if st.display == 0 {
                return 0;
            }
            (st.display as *mut x11::Display, st.wm_delete_window)
        };

        let mut xev = x11::XEvent::default();
        unsafe {
            x11::XNextEvent(dpy, &mut xev);
        }

        let maybe_msg = match xev.event_type() {
            x11::EXPOSE => {
                let e = unsafe { &*(&xev as *const x11::XEvent as *const x11::XExposeEvent) };
                if e.count == 0 {
                    let st = state().lock().unwrap();
                    st.xwin_to_hwnd.get(&e.window).copied().map(|hwnd| Msg {
                        hwnd,
                        message: WM_PAINT,
                        ..Default::default()
                    })
                } else {
                    None
                }
            }
            x11::CLIENT_MESSAGE => {
                let e =
                    unsafe { &*(&xev as *const x11::XEvent as *const x11::XClientMessageEvent) };
                if (e.data_l[0] as x11::Atom) == wm_del {
                    let st = state().lock().unwrap();
                    st.xwin_to_hwnd.get(&e.window).copied().map(|hwnd| Msg {
                        hwnd,
                        message: WM_CLOSE,
                        ..Default::default()
                    })
                } else {
                    None
                }
            }
            x11::KEY_PRESS => {
                let e = unsafe { &*(&xev as *const x11::XEvent as *const x11::XKeyEvent) };
                let st = state().lock().unwrap();
                st.xwin_to_hwnd.get(&e.window).copied().map(|hwnd| Msg {
                    hwnd,
                    message: WM_KEYDOWN,
                    wparam: e.keycode as usize,
                    ..Default::default()
                })
            }
            x11::BUTTON_PRESS => {
                let e = unsafe { &*(&xev as *const x11::XEvent as *const x11::XButtonEvent) };
                let st = state().lock().unwrap();
                st.xwin_to_hwnd.get(&e.window).copied().map(|hwnd| Msg {
                    hwnd,
                    message: WM_LBUTTONDOWN,
                    wparam: 1,
                    lparam: (((e.y as isize) & 0xFFFF) << 16) | ((e.x as isize) & 0xFFFF),
                    pt: Point { x: e.x, y: e.y },
                    ..Default::default()
                })
            }
            x11::CONFIGURE_NOTIFY => {
                let e = unsafe { &*(&xev as *const x11::XEvent as *const x11::XConfigureEvent) };
                let mut st = state().lock().unwrap();
                if let Some(&hwnd) = st.xwin_to_hwnd.get(&e.window) {
                    if let Some(win) = st.windows.get_mut(&hwnd) {
                        win.width = e.width;
                        win.height = e.height;
                    }
                    Some(Msg {
                        hwnd,
                        message: WM_SIZE,
                        lparam: (((e.height as isize) & 0xFFFF) << 16)
                            | ((e.width as isize) & 0xFFFF),
                        ..Default::default()
                    })
                } else {
                    None
                }
            }
            x11::DESTROY_NOTIFY => None,
            _ => None,
        };

        if let Some(m) = maybe_msg {
            unsafe {
                *msg_out = m;
            }
            return if m.message == WM_QUIT { 0 } else { 1 };
        }
    }
}

extern "win64" fn u32_translate_message(_msg: *const Msg) -> i32 {
    1
}

extern "win64" fn u32_dispatch_message_a(msg: *const Msg) -> isize {
    if msg.is_null() {
        return 0;
    }
    let m = unsafe { *msg };
    let proc_addr = {
        let st = state().lock().unwrap();
        st.windows.get(&m.hwnd).map(|w| w.wnd_proc).unwrap_or(0)
    };
    call_wnd_proc(proc_addr, m.hwnd, m.message, m.wparam, m.lparam)
}

extern "win64" fn u32_def_window_proc_a(
    hwnd: usize,
    msg: u32,
    _wparam: usize,
    _lparam: isize,
) -> isize {
    if msg == WM_CLOSE {
        u32_destroy_window(hwnd);
        return 0;
    }
    0
}

extern "win64" fn u32_destroy_window(hwnd: usize) -> i32 {
    if trace_enabled() {
        eprintln!("[peloader-gui] DestroyWindow(hwnd=0x{:x})", hwnd);
    }
    let info = {
        let st = state().lock().unwrap();
        st.windows.get(&hwnd).cloned()
    };
    let win = match info {
        Some(w) => w,
        None => return 0,
    };

    // Invoke WM_DESTROY outside the lock so WndProc can call PostQuitMessage.
    call_wnd_proc(win.wnd_proc, hwnd, WM_DESTROY, 0, 0);

    let mut st = state().lock().unwrap();
    st.windows.remove(&hwnd);
    st.xwin_to_hwnd.remove(&win.xwin);
    if st.display != 0 {
        let dpy = st.display as *mut x11::Display;
        unsafe {
            x11::XDestroyWindow(dpy, win.xwin);
            x11::XFlush(dpy);
        }
    }
    1
}

extern "win64" fn u32_post_quit_message(exit_code: i32) {
    if trace_enabled() {
        eprintln!("[peloader-gui] PostQuitMessage({})", exit_code);
    }
    let mut st = state().lock().unwrap();
    st.queue.push_back(Msg {
        hwnd: 0,
        message: WM_QUIT,
        wparam: exit_code as usize,
        lparam: 0,
        time: 0,
        pt: Point::default(),
    });
}

extern "win64" fn u32_begin_paint(hwnd: usize, ps: *mut PaintStruct) -> usize {
    let mut st = state().lock().unwrap();
    if st.display == 0 {
        return 0;
    }
    let win = match st.windows.get(&hwnd).cloned() {
        Some(w) => w,
        None => return 0,
    };
    let dpy = st.display as *mut x11::Display;
    let gc = unsafe {
        let gc = x11::XCreateGC(dpy, win.xwin, 0, core::ptr::null());
        x11::XSetForeground(dpy, gc, win.bg_color);
        x11::XFillRectangle(
            dpy,
            win.xwin,
            gc,
            0,
            0,
            win.width.max(1) as c_uint,
            win.height.max(1) as c_uint,
        );
        x11::XSetForeground(dpy, gc, 0x0000_0000);
        gc
    };

    let hdc = st.next_hdc;
    st.next_hdc += 1;
    st.dcs.insert(
        hdc,
        DeviceContext {
            xwin: win.xwin,
            gc: gc as usize,
            text_color: 0x0000_0000,
            bk_color: win.bg_color,
            bk_mode: 1,
            pen_x: 0,
            pen_y: 0,
        },
    );

    if !ps.is_null() {
        unsafe {
            (*ps).hdc = hdc;
            (*ps).f_erase = 1;
            (*ps).rc_paint = Rect {
                left: 0,
                top: 0,
                right: win.width,
                bottom: win.height,
            };
            (*ps).f_restore = 0;
            (*ps).f_inc_update = 0;
            (*ps).rgb_reserved = [0; 32];
        }
    }
    hdc
}

extern "win64" fn u32_end_paint(_hwnd: usize, ps: *const PaintStruct) -> i32 {
    if ps.is_null() {
        return 0;
    }
    let hdc = unsafe { (*ps).hdc };
    let mut st = state().lock().unwrap();
    if st.display == 0 {
        return 0;
    }
    let dpy = st.display as *mut x11::Display;
    if let Some(dc) = st.dcs.remove(&hdc) {
        unsafe {
            x11::XFreeGC(dpy, dc.gc as x11::GC);
            x11::XFlush(dpy);
        }
        1
    } else {
        0
    }
}

extern "win64" fn u32_fill_rect(hdc: usize, rect: *const Rect, hbrush: usize) -> i32 {
    if rect.is_null() {
        return 0;
    }
    let r = unsafe { *rect };
    let st = state().lock().unwrap();
    if st.display == 0 {
        return 0;
    }
    let dc = match st.dcs.get(&hdc) {
        Some(d) => d,
        None => return 0,
    };
    let color = st.resolve_brush_color(hbrush);
    let w = (r.right - r.left).max(0) as c_uint;
    let h = (r.bottom - r.top).max(0) as c_uint;
    let dpy = st.display as *mut x11::Display;
    unsafe {
        x11::XSetForeground(dpy, dc.gc as x11::GC, color);
        x11::XFillRectangle(dpy, dc.xwin, dc.gc as x11::GC, r.left, r.top, w, h);
    }
    1
}

extern "win64" fn u32_invalidate_rect(hwnd: usize, _rect: *const Rect, erase: i32) -> i32 {
    let mut st = state().lock().unwrap();
    if let Some(win) = st.windows.get(&hwnd).cloned() {
        if erase != 0 && st.display != 0 {
            let dpy = st.display as *mut x11::Display;
            unsafe {
                x11::XClearWindow(dpy, win.xwin);
            }
        }
        st.queue.push_back(Msg {
            hwnd,
            message: WM_PAINT,
            ..Default::default()
        });
        1
    } else {
        0
    }
}

extern "win64" fn u32_get_client_rect(hwnd: usize, rect: *mut Rect) -> i32 {
    if rect.is_null() {
        return 0;
    }
    let st = state().lock().unwrap();
    if let Some(win) = st.windows.get(&hwnd) {
        unsafe {
            *rect = Rect {
                left: 0,
                top: 0,
                right: win.width,
                bottom: win.height,
            };
        }
        1
    } else {
        0
    }
}

extern "win64" fn u32_load_cursor_a(_instance: usize, _name: *const c_char) -> usize {
    1
}

extern "win64" fn u32_load_icon_a(_instance: usize, _name: *const c_char) -> usize {
    1
}

// ---------------------------------------------------------------------------
// gdi32.dll implementations (Windows x64 ABI: extern "win64")
// ---------------------------------------------------------------------------

extern "win64" fn gdi_create_solid_brush(color: u32) -> usize {
    let mut st = state().lock().unwrap();
    let handle = st.next_gdi;
    st.next_gdi += 1;
    st.brushes.insert(handle, colorref_to_x11(color));
    handle
}

extern "win64" fn gdi_delete_object(obj: usize) -> i32 {
    let mut st = state().lock().unwrap();
    st.brushes.remove(&obj);
    1
}

extern "win64" fn gdi_get_stock_object(index: i32) -> usize {
    STOCK_BASE + (index.max(0) as usize)
}

extern "win64" fn gdi_set_text_color(hdc: usize, color: u32) -> u32 {
    let mut st = state().lock().unwrap();
    if let Some(dc) = st.dcs.get_mut(&hdc) {
        let prev = dc.text_color as u32;
        dc.text_color = colorref_to_x11(color);
        prev
    } else {
        0
    }
}

extern "win64" fn gdi_set_bk_color(hdc: usize, color: u32) -> u32 {
    let mut st = state().lock().unwrap();
    if let Some(dc) = st.dcs.get_mut(&hdc) {
        let prev = dc.bk_color as u32;
        dc.bk_color = colorref_to_x11(color);
        prev
    } else {
        0
    }
}

extern "win64" fn gdi_set_bk_mode(hdc: usize, mode: i32) -> i32 {
    let mut st = state().lock().unwrap();
    if let Some(dc) = st.dcs.get_mut(&hdc) {
        let prev = dc.bk_mode;
        dc.bk_mode = mode;
        prev
    } else {
        0
    }
}

extern "win64" fn gdi_text_out_a(
    hdc: usize,
    x: i32,
    y: i32,
    text: *const c_char,
    len: i32,
) -> i32 {
    if text.is_null() || len <= 0 {
        return 0;
    }
    let st = state().lock().unwrap();
    if st.display == 0 {
        return 0;
    }
    let dc = match st.dcs.get(&hdc) {
        Some(d) => d,
        None => return 0,
    };
    let dpy = st.display as *mut x11::Display;
    unsafe {
        x11::XSetForeground(dpy, dc.gc as x11::GC, dc.text_color);
        x11::XSetBackground(dpy, dc.gc as x11::GC, dc.bk_color);
        // XDrawString uses the font baseline; shift down ~14px to match Win32 top-left origin.
        x11::XDrawString(dpy, dc.xwin, dc.gc as x11::GC, x, y + 14, text, len as c_int);
    }
    1
}

extern "win64" fn gdi_rectangle(
    hdc: usize,
    left: i32,
    top: i32,
    right: i32,
    bottom: i32,
) -> i32 {
    let st = state().lock().unwrap();
    if st.display == 0 {
        return 0;
    }
    let dc = match st.dcs.get(&hdc) {
        Some(d) => d,
        None => return 0,
    };
    let dpy = st.display as *mut x11::Display;
    let w = (right - left).max(0) as c_uint;
    let h = (bottom - top).max(0) as c_uint;
    unsafe {
        x11::XSetForeground(dpy, dc.gc as x11::GC, dc.text_color);
        x11::XDrawRectangle(dpy, dc.xwin, dc.gc as x11::GC, left, top, w, h);
    }
    1
}

extern "win64" fn gdi_move_to_ex(hdc: usize, x: i32, y: i32, prev: *mut Point) -> i32 {
    let mut st = state().lock().unwrap();
    if let Some(dc) = st.dcs.get_mut(&hdc) {
        if !prev.is_null() {
            unsafe {
                *prev = Point {
                    x: dc.pen_x,
                    y: dc.pen_y,
                };
            }
        }
        dc.pen_x = x;
        dc.pen_y = y;
        1
    } else {
        0
    }
}

extern "win64" fn gdi_line_to(hdc: usize, x: i32, y: i32) -> i32 {
    let mut st = state().lock().unwrap();
    if st.display == 0 {
        return 0;
    }
    let dpy = st.display as *mut x11::Display;
    if let Some(dc) = st.dcs.get_mut(&hdc) {
        unsafe {
            x11::XSetForeground(dpy, dc.gc as x11::GC, dc.text_color);
            x11::XDrawLine(dpy, dc.xwin, dc.gc as x11::GC, dc.pen_x, dc.pen_y, x, y);
        }
        dc.pen_x = x;
        dc.pen_y = y;
        1
    } else {
        0
    }
}
__LFS_AIO_EOF__
    mkdir -p "${_ees_dst}/peloader-gui/src"
    cat > "${_ees_dst}/peloader-gui/src/x11.rs" << '__LFS_AIO_EOF__'
//! Minimal Xlib (libX11) FFI bindings for Linux x86-64 (zero external crates).
#![allow(dead_code)]

use std::os::raw::{c_char, c_int, c_long, c_uint, c_ulong, c_void};

pub type Display = c_void;
pub type Window = c_ulong;
pub type Drawable = c_ulong;
pub type Atom = c_ulong;
pub type GC = *mut c_void;

pub const KEY_PRESS: c_int = 2;
pub const BUTTON_PRESS: c_int = 4;
pub const EXPOSE: c_int = 12;
pub const DESTROY_NOTIFY: c_int = 17;
pub const CONFIGURE_NOTIFY: c_int = 22;
pub const CLIENT_MESSAGE: c_int = 33;

pub const KEY_PRESS_MASK: c_long = 1 << 0;
pub const BUTTON_PRESS_MASK: c_long = 1 << 2;
pub const EXPOSURE_MASK: c_long = 1 << 15;
pub const STRUCTURE_NOTIFY_MASK: c_long = 1 << 17;

#[repr(C)]
#[derive(Clone, Copy)]
pub struct XEvent {
    pub raw: [c_long; 24],
}

impl Default for XEvent {
    fn default() -> Self {
        Self { raw: [0; 24] }
    }
}

impl XEvent {
    pub fn event_type(&self) -> c_int {
        self.raw[0] as c_int
    }
}

#[repr(C)]
#[derive(Clone, Copy)]
pub struct XExposeEvent {
    pub type_: c_int,
    pub serial: c_ulong,
    pub send_event: c_int,
    pub display: *mut Display,
    pub window: Window,
    pub x: c_int,
    pub y: c_int,
    pub width: c_int,
    pub height: c_int,
    pub count: c_int,
}

#[repr(C)]
#[derive(Clone, Copy)]
pub struct XButtonEvent {
    pub type_: c_int,
    pub serial: c_ulong,
    pub send_event: c_int,
    pub display: *mut Display,
    pub window: Window,
    pub root: Window,
    pub subwindow: Window,
    pub time: c_ulong,
    pub x: c_int,
    pub y: c_int,
    pub x_root: c_int,
    pub y_root: c_int,
    pub state: c_uint,
    pub button: c_uint,
    pub same_screen: c_int,
}

#[repr(C)]
#[derive(Clone, Copy)]
pub struct XKeyEvent {
    pub type_: c_int,
    pub serial: c_ulong,
    pub send_event: c_int,
    pub display: *mut Display,
    pub window: Window,
    pub root: Window,
    pub subwindow: Window,
    pub time: c_ulong,
    pub x: c_int,
    pub y: c_int,
    pub x_root: c_int,
    pub y_root: c_int,
    pub state: c_uint,
    pub keycode: c_uint,
    pub same_screen: c_int,
}

#[repr(C)]
#[derive(Clone, Copy)]
pub struct XConfigureEvent {
    pub type_: c_int,
    pub serial: c_ulong,
    pub send_event: c_int,
    pub display: *mut Display,
    pub event: Window,
    pub window: Window,
    pub x: c_int,
    pub y: c_int,
    pub width: c_int,
    pub height: c_int,
    pub border_width: c_int,
    pub above: Window,
    pub override_redirect: c_int,
}

#[repr(C)]
#[derive(Clone, Copy)]
pub struct XClientMessageEvent {
    pub type_: c_int,
    pub serial: c_ulong,
    pub send_event: c_int,
    pub display: *mut Display,
    pub window: Window,
    pub message_type: Atom,
    pub format: c_int,
    pub data_l: [c_long; 5],
}

#[link(name = "X11")]
extern "C" {
    pub fn XOpenDisplay(display_name: *const c_char) -> *mut Display;
    pub fn XDefaultScreen(display: *mut Display) -> c_int;
    pub fn XRootWindow(display: *mut Display, screen: c_int) -> Window;
    pub fn XBlackPixel(display: *mut Display, screen: c_int) -> c_ulong;
    pub fn XWhitePixel(display: *mut Display, screen: c_int) -> c_ulong;

    pub fn XCreateSimpleWindow(
        display: *mut Display,
        parent: Window,
        x: c_int,
        y: c_int,
        width: c_uint,
        height: c_uint,
        border_width: c_uint,
        border: c_ulong,
        background: c_ulong,
    ) -> Window;

    pub fn XStoreName(display: *mut Display, window: Window, window_name: *const c_char) -> c_int;
    pub fn XSelectInput(display: *mut Display, window: Window, event_mask: c_long) -> c_int;
    pub fn XMapWindow(display: *mut Display, window: Window) -> c_int;
    pub fn XUnmapWindow(display: *mut Display, window: Window) -> c_int;
    pub fn XDestroyWindow(display: *mut Display, window: Window) -> c_int;
    pub fn XClearWindow(display: *mut Display, window: Window) -> c_int;
    pub fn XFlush(display: *mut Display) -> c_int;
    pub fn XNextEvent(display: *mut Display, event_return: *mut XEvent) -> c_int;

    pub fn XCreateGC(
        display: *mut Display,
        drawable: Drawable,
        valuemask: c_ulong,
        values: *const c_void,
    ) -> GC;
    pub fn XFreeGC(display: *mut Display, gc: GC) -> c_int;
    pub fn XSetForeground(display: *mut Display, gc: GC, foreground: c_ulong) -> c_int;
    pub fn XSetBackground(display: *mut Display, gc: GC, background: c_ulong) -> c_int;

    pub fn XFillRectangle(
        display: *mut Display,
        drawable: Drawable,
        gc: GC,
        x: c_int,
        y: c_int,
        width: c_uint,
        height: c_uint,
    ) -> c_int;

    pub fn XDrawRectangle(
        display: *mut Display,
        drawable: Drawable,
        gc: GC,
        x: c_int,
        y: c_int,
        width: c_uint,
        height: c_uint,
    ) -> c_int;

    pub fn XDrawLine(
        display: *mut Display,
        drawable: Drawable,
        gc: GC,
        x1: c_int,
        y1: c_int,
        x2: c_int,
        y2: c_int,
    ) -> c_int;

    pub fn XDrawString(
        display: *mut Display,
        drawable: Drawable,
        gc: GC,
        x: c_int,
        y: c_int,
        string: *const c_char,
        length: c_int,
    ) -> c_int;

    pub fn XInternAtom(
        display: *mut Display,
        atom_name: *const c_char,
        only_if_exists: c_int,
    ) -> Atom;

    pub fn XSetWMProtocols(
        display: *mut Display,
        window: Window,
        protocols: *mut Atom,
        count: c_int,
    ) -> c_int;
}
__LFS_AIO_EOF__
    mkdir -p "${_ees_dst}/lfs-pkg"
    cat > "${_ees_dst}/lfs-pkg/peloader-binfmt.conf" << '__LFS_AIO_EOF__'
# Register x86-64 Windows PE executables (magic "MZ") with peloader.
# Install to /usr/lib/binfmt.d/peloader.conf (systemd) or load via /etc/rc.d/init.d/peloader-binfmt (SysVinit).
:PE64:M::MZ::/usr/bin/peloader:
__LFS_AIO_EOF__
    mkdir -p "${_ees_dst}/lfs-pkg/init.d"
    cat > "${_ees_dst}/lfs-pkg/init.d/peloader-binfmt" << '__LFS_AIO_EOF__'
#!/bin/sh
########################################################################
# Begin /etc/rc.d/init.d/peloader-binfmt
#
# Description : Register Windows PE ("MZ") binfmt_misc handler for LFS
#
########################################################################

### BEGIN INIT INFO
# Provides:            peloader-binfmt
# Required-Start:      $local_fs
# Required-Stop:       $local_fs
# Default-Start:       3 4 5
# Default-Stop:        0 1 2 6
# Short-Description:   Register peloader in kernel binfmt_misc
### END INIT INFO

BINFMT_DIR="/proc/sys/fs/binfmt_misc"
ENTRY_NAME="PE64"
REGISTER_RULE=":${ENTRY_NAME}:M::MZ::/usr/bin/peloader:"

case "${1}" in
    start)
        if [ ! -d "${BINFMT_DIR}" ]; then
            echo "peloader-binfmt: kernel CONFIG_BINFMT_MISC is not enabled" >&2
            exit 1
        fi
        if [ ! -f "${BINFMT_DIR}/register" ]; then
            mount -t binfmt_misc binfmt_misc "${BINFMT_DIR}" || exit 1
        fi
        if [ -f "${BINFMT_DIR}/${ENTRY_NAME}" ]; then
            echo -1 > "${BINFMT_DIR}/${ENTRY_NAME}"
        fi
        echo "${REGISTER_RULE}" > "${BINFMT_DIR}/register"
        echo "Registered binfmt_misc handler '${ENTRY_NAME}' -> /usr/bin/peloader"
        ;;

    stop)
        if [ -f "${BINFMT_DIR}/${ENTRY_NAME}" ]; then
            echo -1 > "${BINFMT_DIR}/${ENTRY_NAME}"
            echo "Unregistered binfmt_misc handler '${ENTRY_NAME}'"
        fi
        ;;

    status)
        if [ -f "${BINFMT_DIR}/${ENTRY_NAME}" ]; then
            cat "${BINFMT_DIR}/${ENTRY_NAME}"
        else
            echo "peloader-binfmt is not registered"
            exit 3
        fi
        ;;

    restart)
        "${0}" stop
        "${0}" start
        ;;

    *)
        echo "Usage: ${0} {start|stop|restart|status}"
        exit 1
        ;;
esac
__LFS_AIO_EOF__
    chmod 755 "${_ees_dst}/lfs-pkg/init.d/peloader-binfmt"
    mkdir -p "${_ees_dst}/lfs-pkg"
    cat > "${_ees_dst}/lfs-pkg/peloader.desktop" << '__LFS_AIO_EOF__'
[Desktop Entry]
Type=Application
Name=LFS PE Loader (GUI)
Comment=Run minimal x86-64 Windows PE32+ graphical executables on LFS/BLFS
Exec=/usr/bin/peloader %f
Icon=wine
Terminal=false
Categories=System;Emulator;Utility;
MimeType=application/x-ms-dos-executable;application/vnd.microsoft.portable-executable;
NoDisplay=true
__LFS_AIO_EOF__
    mkdir -p "${_ees_dst}/tools"
    cat > "${_ees_dst}/tools/gen_test_pe.py" << '__LFS_AIO_EOF__'
#!/usr/bin/env python3
"""
Generates standards-compliant x86-64 Windows PE32+ test executables (console & GUI)
with proper DOS/NT headers, sections (.text, .rdata, .data, .reloc), Import Directory,
IAT, and Base Relocation Table.
"""

import os
import struct
import sys

FILE_ALIGN = 0x200
SECT_ALIGN = 0x1000
IMAGE_BASE = 0x0000000140000000


def align(val: int, a: int) -> int:
    return (val + a - 1) & ~(a - 1)


class CodeBuf:
    """Minimal x86-64 assembler helper with RIP-relative and branch fixups."""

    def __init__(self, base_rva: int):
        self.base_rva = base_rva
        self.buf = bytearray()
        self.labels = {}
        self.rip_fixups = []   # (pos_of_disp32, target_rva)
        self.lbl_fixups = []   # (pos_of_rel32, label_name)

    @property
    def rva(self) -> int:
        return self.base_rva + len(self.buf)

    def emit(self, b: bytes):
        self.buf.extend(b)

    def label(self, name: str):
        self.labels[name] = self.rva

    def sub_rsp(self, n: int):
        if n <= 0x7F:
            self.emit(bytes([0x48, 0x83, 0xEC, n]))
        else:
            self.emit(b"\x48\x81\xEC" + struct.pack("<I", n))

    def add_rsp(self, n: int):
        if n <= 0x7F:
            self.emit(bytes([0x48, 0x83, 0xC4, n]))
        else:
            self.emit(b"\x48\x81\xC4" + struct.pack("<I", n))

    def lea_rip(self, reg: str, target_rva: int):
        prefix = {
            "rcx": b"\x48\x8D\x0D",
            "rdx": b"\x48\x8D\x15",
            "r8":  b"\x4C\x8D\x05",
            "r9":  b"\x4C\x8D\x0D",
        }[reg]
        self.emit(prefix)
        self.rip_fixups.append((len(self.buf), target_rva))
        self.emit(b"\x00\x00\x00\x00")

    def mov_rdx_rip_mem(self, target_rva: int):
        self.emit(b"\x48\x8B\x15")
        self.rip_fixups.append((len(self.buf), target_rva))
        self.emit(b"\x00\x00\x00\x00")

    def call_iat(self, iat_rva: int):
        self.emit(b"\xFF\x15")
        self.rip_fixups.append((len(self.buf), iat_rva))
        self.emit(b"\x00\x00\x00\x00")

    def jmp_iat(self, iat_rva: int):
        self.emit(b"\xFF\x25")
        self.rip_fixups.append((len(self.buf), iat_rva))
        self.emit(b"\x00\x00\x00\x00")

    def je(self, label: str):
        self.emit(b"\x0F\x84")
        self.lbl_fixups.append((len(self.buf), label))
        self.emit(b"\x00\x00\x00\x00")

    def jle(self, label: str):
        self.emit(b"\x0F\x8E")
        self.lbl_fixups.append((len(self.buf), label))
        self.emit(b"\x00\x00\x00\x00")

    def jmp(self, label: str):
        self.emit(b"\xE9")
        self.lbl_fixups.append((len(self.buf), label))
        self.emit(b"\x00\x00\x00\x00")

    def mov_rsp_qword_imm32(self, disp8: int, imm32: int):
        assert 0 <= disp8 <= 0x7F
        self.emit(bytes([0x48, 0xC7, 0x44, 0x24, disp8]) + struct.pack("<i", imm32))

    def mov_rsp_dword_imm32(self, disp8: int, imm32: int):
        assert 0 <= disp8 <= 0x7F
        self.emit(bytes([0xC7, 0x44, 0x24, disp8]) + struct.pack("<i", imm32))

    def finalize(self) -> bytes:
        for pos, target_rva in self.rip_fixups:
            insn_end = self.base_rva + pos + 4
            disp = target_rva - insn_end
            struct.pack_into("<i", self.buf, pos, disp)
        for pos, label in self.lbl_fixups:
            insn_end = self.base_rva + pos + 4
            disp = self.labels[label] - insn_end
            struct.pack_into("<i", self.buf, pos, disp)
        return bytes(self.buf)


def build_rdata(rdata_rva: int, imports: list, strings: dict):
    """
    Build .rdata containing:
      - Import Directory Table (IMAGE_IMPORT_DESCRIPTOR[])
      - ILT arrays
      - IAT arrays
      - DLL name strings + IMAGE_IMPORT_BY_NAME entries
      - User strings (returned as name -> rva map)
    """
    buf = bytearray()
    num_dlls = len(imports)
    desc_table_off = 0
    buf.extend(b"\x00" * ((num_dlls + 1) * 20))

    # Align to 8 bytes
    while len(buf) % 8:
        buf.append(0)

    iat_rvas = {}
    dll_ilt_offs = []
    dll_iat_offs = []

    for dll_name, funcs in imports:
        ilt_off = len(buf)
        dll_ilt_offs.append(ilt_off)
        buf.extend(b"\x00" * ((len(funcs) + 1) * 8))

        iat_off = len(buf)
        dll_iat_offs.append(iat_off)
        for idx, fn in enumerate(funcs):
            iat_rvas[(dll_name, fn)] = rdata_rva + iat_off + idx * 8
        buf.extend(b"\x00" * ((len(funcs) + 1) * 8))

    # Strings for DLL names and Hint/Name entries
    for i, (dll_name, funcs) in enumerate(imports):
        dll_name_off = len(buf)
        buf.extend(dll_name.encode("ascii") + b"\x00")
        if len(buf) % 2:
            buf.append(0)

        ilt_off = dll_ilt_offs[i]
        iat_off = dll_iat_offs[i]

        for j, fn in enumerate(funcs):
            hn_off = len(buf)
            buf.extend(struct.pack("<H", 0))  # Hint = 0
            buf.extend(fn.encode("ascii") + b"\x00")
            if len(buf) % 2:
                buf.append(0)
            hn_rva = rdata_rva + hn_off
            struct.pack_into("<Q", buf, ilt_off + j * 8, hn_rva)
            struct.pack_into("<Q", buf, iat_off + j * 8, hn_rva)

        # Fill IMAGE_IMPORT_DESCRIPTOR
        struct.pack_into(
            "<IIIII",
            buf,
            desc_table_off + i * 20,
            rdata_rva + ilt_off,      # OriginalFirstThunk
            0,                        # TimeDateStamp
            0,                        # ForwarderChain
            rdata_rva + dll_name_off, # Name
            rdata_rva + iat_off,      # FirstThunk
        )

    str_rvas = {}
    for key, val in strings.items():
        str_rvas[key] = rdata_rva + len(buf)
        buf.extend(val)
        if not val.endswith(b"\x00"):
            buf.append(0)

    import_dir_size = (num_dlls + 1) * 20
    return bytes(buf), iat_rvas, str_rvas, import_dir_size


def build_reloc(reloc_rvas: list) -> bytes:
    """Build .reloc section from list of RVAs requiring IMAGE_REL_BASED_DIR64."""
    pages = {}
    for rva in reloc_rvas:
        page = rva & ~0xFFF
        off = rva & 0xFFF
        pages.setdefault(page, []).append(off)

    buf = bytearray()
    for page in sorted(pages.keys()):
        entries = [(10 << 12) | off for off in sorted(pages[page])]
        if len(entries) % 2 == 1:
            entries.append(0)  # IMAGE_REL_BASED_ABSOLUTE padding for 4-byte alignment
        block_size = 8 + len(entries) * 2
        buf.extend(struct.pack("<II", page, block_size))
        for e in entries:
            buf.extend(struct.pack("<H", e))
    return bytes(buf)


def assemble_pe(
    subsystem: int,
    entry_rva: int,
    sections: list,
    import_dir: tuple,
    reloc_dir: tuple,
    export_dir: tuple = (0, 0),
    is_dll: bool = False,
) -> bytes:
    """
    sections: list of (name, virtual_address, raw_bytes, characteristics)
    """
    dos_hdr = bytearray(0x80)
    struct.pack_into("<H", dos_hdr, 0, 0x5A4D)    # MZ
    struct.pack_into("<I", dos_hdr, 0x3C, 0x80)   # e_lfanew

    num_sections = len(sections)
    opt_hdr_size = 0xF0  # Standard PE32+ Optional Header (112 + 16*8 = 240)
    headers_raw_end = 0x80 + 4 + 20 + opt_hdr_size + num_sections * 40
    size_of_headers = align(headers_raw_end, FILE_ALIGN)

    # Compute raw offsets and size_of_image
    sec_meta = []
    cur_raw = size_of_headers
    max_va_end = SECT_ALIGN
    for name, va, data, chars in sections:
        vsize = len(data)
        rsize = align(len(data), FILE_ALIGN)
        sec_meta.append((name, va, vsize, cur_raw, rsize, data, chars))
        cur_raw += rsize
        max_va_end = max(max_va_end, align(va + max(vsize, 1), SECT_ALIGN))

    size_of_image = max_va_end

    # COFF File Header (20 bytes)
    coff_chars = 0x2022 if is_dll else 0x0022
    coff = struct.pack(
        "<HHIIIHH",
        0x8664,           # Machine: AMD64
        num_sections,     # NumberOfSections
        0,                # TimeDateStamp
        0,                # PointerToSymbolTable
        0,                # NumberOfSymbols
        opt_hdr_size,     # SizeOfOptionalHeader
        coff_chars,       # Characteristics: EXECUTABLE_IMAGE | LARGE_ADDRESS_AWARE [| DLL]
    )

    # Optional Header PE32+ (240 bytes)
    opt = bytearray(opt_hdr_size)
    struct.pack_into("<H", opt, 0, 0x020B)            # Magic: PE32+
    opt[2] = 14                                        # MajorLinkerVersion
    struct.pack_into("<I", opt, 16, entry_rva)        # AddressOfEntryPoint
    struct.pack_into("<Q", opt, 24, IMAGE_BASE)       # ImageBase
    struct.pack_into("<I", opt, 32, SECT_ALIGN)       # SectionAlignment
    struct.pack_into("<I", opt, 36, FILE_ALIGN)       # FileAlignment
    struct.pack_into("<H", opt, 40, 6)                # MajorOperatingSystemVersion
    struct.pack_into("<H", opt, 48, 6)                # MajorSubsystemVersion
    struct.pack_into("<I", opt, 56, size_of_image)    # SizeOfImage
    struct.pack_into("<I", opt, 60, size_of_headers)  # SizeOfHeaders
    struct.pack_into("<H", opt, 68, subsystem)        # Subsystem
    struct.pack_into("<H", opt, 70, 0x0160)           # DllCharacteristics: HIGH_ENTROPY_VA | DYNAMIC_BASE | NX_COMPAT
    struct.pack_into("<Q", opt, 72, 0x100000)         # SizeOfStackReserve
    struct.pack_into("<Q", opt, 80, 0x1000)           # SizeOfStackCommit
    struct.pack_into("<Q", opt, 88, 0x100000)         # SizeOfHeapReserve
    struct.pack_into("<Q", opt, 96, 0x1000)           # SizeOfHeapCommit
    struct.pack_into("<I", opt, 108, 16)              # NumberOfRvaAndSizes

    # Data Directory[0] = Export Table
    struct.pack_into("<II", opt, 112 + 0 * 8, export_dir[0], export_dir[1])
    # Data Directory[1] = Import Table
    struct.pack_into("<II", opt, 112 + 1 * 8, import_dir[0], import_dir[1])
    # Data Directory[5] = Base Relocation Table
    struct.pack_into("<II", opt, 112 + 5 * 8, reloc_dir[0], reloc_dir[1])

    # Section Headers
    sec_hdrs = bytearray()
    for name, va, vsize, roff, rsize, _data, chars in sec_meta:
        raw_name = name.encode("ascii")[:8].ljust(8, b"\x00")
        sec_hdrs.extend(
            raw_name
            + struct.pack("<IIIIIIHHI", vsize, va, rsize, roff, 0, 0, 0, 0, chars)
        )

    out = bytearray()
    out.extend(dos_hdr)
    out.extend(b"PE\x00\x00")
    out.extend(coff)
    out.extend(opt)
    out.extend(sec_hdrs)
    out.extend(b"\x00" * (size_of_headers - len(out)))

    for _name, _va, _vsize, roff, rsize, data, _chars in sec_meta:
        assert len(out) == roff
        out.extend(data)
        out.extend(b"\x00" * (rsize - len(data)))

    return bytes(out)


def generate_hello_console(path: str):
    text_rva = 0x1000
    rdata_rva = 0x2000
    data_rva = 0x3000
    reloc_rva = 0x4000

    msg = b"Hello from a real x86-64 Windows PE executable running on LFS!\r\n"
    imports = [("KERNEL32.dll", ["GetStdHandle", "WriteFile", "ExitProcess"])]
    rdata, iat, strs, imp_size = build_rdata(rdata_rva, imports, {"msg": msg})

    # .data holds an absolute 64-bit pointer to `msg` (relocated via .reloc!)
    data = struct.pack("<Q", IMAGE_BASE + strs["msg"])
    reloc = build_reloc([data_rva])

    c = CodeBuf(text_rva)
    c.sub_rsp(0x38)                                          # align + shadow + 5th arg + local written
    c.emit(b"\xB9" + struct.pack("<i", -11))                 # mov ecx, STD_OUTPUT_HANDLE (-11)
    c.call_iat(iat[("KERNEL32.dll", "GetStdHandle")])
    c.emit(b"\x48\x89\xC1")                                  # mov rcx, rax
    c.mov_rdx_rip_mem(data_rva)                              # mov rdx, [rip + msg_ptr] (tests .reloc!)
    c.emit(b"\x41\xB8" + struct.pack("<I", len(msg)))        # mov r8d, len(msg)
    c.emit(b"\x4C\x8D\x4C\x24\x28")                          # lea r9, [rsp + 0x28]
    c.mov_rsp_qword_imm32(0x20, 0)                           # mov qword ptr [rsp+0x20], 0
    c.call_iat(iat[("KERNEL32.dll", "WriteFile")])
    c.emit(b"\x31\xC9")                                      # xor ecx, ecx
    c.call_iat(iat[("KERNEL32.dll", "ExitProcess")])
    c.add_rsp(0x38)
    c.emit(b"\x31\xC0\xC3")                                  # xor eax, eax; ret
    text = c.finalize()

    pe = assemble_pe(
        subsystem=3,  # WINDOWS_CUI
        entry_rva=text_rva,
        sections=[
            (".text",  text_rva,  text,  0x60000020),  # R-X | CODE
            (".rdata", rdata_rva, rdata, 0x40000040),  # R-- | IDATA
            (".data",  data_rva,  data,  0xC0000040),  # RW- | IDATA
            (".reloc", reloc_rva, reloc, 0x42000040),  # R-- | DISCARDABLE
        ],
        import_dir=(rdata_rva, imp_size),
        reloc_dir=(reloc_rva, len(reloc)),
    )
    with open(path, "wb") as f:
        f.write(pe)


def generate_hello_msgbox(path: str):
    text_rva = 0x1000
    rdata_rva = 0x2000
    data_rva = 0x3000
    reloc_rva = 0x4000

    body = b"Hello from a Windows GUI PE32+ binary!\nRendered natively via peloader-gui (X11) on LFS.\x00"
    caption = b"LFS PE Loader - MessageBoxA\x00"

    imports = [
        ("USER32.dll", ["MessageBoxA"]),
        ("KERNEL32.dll", ["ExitProcess"]),
    ]
    rdata, iat, strs, imp_size = build_rdata(
        rdata_rva, imports, {"body": body, "caption": caption}
    )

    data = struct.pack("<Q", IMAGE_BASE + strs["body"])
    reloc = build_reloc([data_rva])

    c = CodeBuf(text_rva)
    c.sub_rsp(0x28)
    c.emit(b"\x31\xC9")                                      # xor ecx, ecx (hWnd=NULL)
    c.mov_rdx_rip_mem(data_rva)                              # mov rdx, [rip + body_ptr]
    c.lea_rip("r8", strs["caption"])                         # lea r8, [rip + caption]
    c.emit(b"\x45\x31\xC9")                                  # xor r9d, r9d (MB_OK)
    c.call_iat(iat[("USER32.dll", "MessageBoxA")])
    c.emit(b"\x31\xC9")                                      # xor ecx, ecx
    c.call_iat(iat[("KERNEL32.dll", "ExitProcess")])
    c.add_rsp(0x28)
    c.emit(b"\x31\xC0\xC3")
    text = c.finalize()

    pe = assemble_pe(
        subsystem=2,  # WINDOWS_GUI
        entry_rva=text_rva,
        sections=[
            (".text",  text_rva,  text,  0x60000020),
            (".rdata", rdata_rva, rdata, 0x40000040),
            (".data",  data_rva,  data,  0xC0000040),
            (".reloc", reloc_rva, reloc, 0x42000040),
        ],
        import_dir=(rdata_rva, imp_size),
        reloc_dir=(reloc_rva, len(reloc)),
    )
    with open(path, "wb") as f:
        f.write(pe)


def generate_hello_gui(path: str):
    text_rva = 0x1000
    rdata_rva = 0x2000
    data_rva = 0x3000
    reloc_rva = 0x4000

    cls_name = b"LfsPeGuiClass\x00"
    win_title = b"LFS PE Loader - Native Win32 Window\x00"
    hdr_text = b"Windows PE32+ GUI running on Linux From Scratch!"
    body_text = b"Loaded by peloader (Rust) + peloader-gui (X11). Close window to exit."

    imports = [
        ("USER32.dll", [
            "RegisterClassExA",
            "CreateWindowExA",
            "ShowWindow",
            "GetMessageA",
            "TranslateMessage",
            "DispatchMessageA",
            "DefWindowProcA",
            "BeginPaint",
            "EndPaint",
            "FillRect",
            "PostQuitMessage",
        ]),
        ("GDI32.dll", [
            "CreateSolidBrush",
            "DeleteObject",
            "SetTextColor",
            "TextOutA",
        ]),
        ("KERNEL32.dll", ["ExitProcess"]),
    ]
    rdata, iat, strs, imp_size = build_rdata(
        rdata_rva,
        imports,
        {
            "cls": cls_name,
            "title": win_title,
            "hdr": hdr_text + b"\x00",
            "body": body_text + b"\x00",
        },
    )

    c = CodeBuf(text_rva)

    # --- WndProc(rcx=hwnd, edx=msg, r8=wparam, r9=lparam) at text_rva ---
    wndproc_rva = c.rva
    c.emit(b"\x83\xFA\x0F")                                  # cmp edx, WM_PAINT (0x0F)
    c.je("on_paint")
    c.emit(b"\x83\xFA\x02")                                  # cmp edx, WM_DESTROY (0x02)
    c.je("on_destroy")
    c.jmp_iat(iat[("USER32.dll", "DefWindowProcA")])         # tail-call DefWindowProcA

    c.label("on_destroy")
    c.sub_rsp(0x28)
    c.emit(b"\x31\xC9")                                      # xor ecx, ecx
    c.call_iat(iat[("USER32.dll", "PostQuitMessage")])
    c.emit(b"\x31\xC0")                                      # xor eax, eax
    c.add_rsp(0x28)
    c.emit(b"\xC3")                                          # ret

    c.label("on_paint")
    c.emit(b"\x53\x56")                                      # push rbx; push rsi
    c.sub_rsp(0x88)                                          # 0x00..0x20 shadow, 0x20 arg5, 0x28..0x38 RECT, 0x38..0x80 PAINTSTRUCT
    c.emit(b"\x48\x89\xCB")                                  # mov rbx, rcx (hwnd)
    c.emit(b"\x48\x8D\x54\x24\x38")                          # lea rdx, [rsp+0x38] (&ps)
    c.call_iat(iat[("USER32.dll", "BeginPaint")])
    c.emit(b"\x48\x89\xC6")                                  # mov rsi, rax (hdc)

    # Header bar brush RGB(0x11, 0x44, 0xAA) -> COLORREF 0x00AA4411
    c.emit(b"\xB9" + struct.pack("<I", 0x00AA4411))          # mov ecx, 0x00AA4411
    c.call_iat(iat[("GDI32.dll", "CreateSolidBrush")])
    c.emit(b"\x49\x89\xC0")                                  # mov r8, rax (hbrush)
    c.mov_rsp_dword_imm32(0x28, 0)                           # rc.left = 0
    c.mov_rsp_dword_imm32(0x2C, 0)                           # rc.top = 0
    c.mov_rsp_dword_imm32(0x30, 520)                         # rc.right = 520
    c.mov_rsp_dword_imm32(0x34, 56)                          # rc.bottom = 56
    c.emit(b"\x48\x89\xF1")                                  # mov rcx, rsi (hdc)
    c.emit(b"\x48\x8D\x54\x24\x28")                          # lea rdx, [rsp+0x28] (&rc)
    c.call_iat(iat[("USER32.dll", "FillRect")])

    # White header text
    c.emit(b"\x48\x89\xF1")                                  # mov rcx, rsi
    c.emit(b"\xBA" + struct.pack("<I", 0x00FFFFFF))          # mov edx, white
    c.call_iat(iat[("GDI32.dll", "SetTextColor")])
    c.emit(b"\x48\x89\xF1")                                  # mov rcx, rsi
    c.emit(b"\xBA" + struct.pack("<I", 20))                  # x = 20
    c.emit(b"\x41\xB8" + struct.pack("<I", 20))              # y = 20
    c.lea_rip("r9", strs["hdr"])                             # text
    c.mov_rsp_qword_imm32(0x20, len(hdr_text))               # len
    c.call_iat(iat[("GDI32.dll", "TextOutA")])

    # Dark body text
    c.emit(b"\x48\x89\xF1")                                  # mov rcx, rsi
    c.emit(b"\xBA" + struct.pack("<I", 0x00202020))          # mov edx, dark gray
    c.call_iat(iat[("GDI32.dll", "SetTextColor")])
    c.emit(b"\x48\x89\xF1")                                  # mov rcx, rsi
    c.emit(b"\xBA" + struct.pack("<I", 20))                  # x = 20
    c.emit(b"\x41\xB8" + struct.pack("<I", 90))              # y = 90
    c.lea_rip("r9", strs["body"])                            # text
    c.mov_rsp_qword_imm32(0x20, len(body_text))              # len
    c.call_iat(iat[("GDI32.dll", "TextOutA")])

    # EndPaint(hwnd, &ps)
    c.emit(b"\x48\x89\xD9")                                  # mov rcx, rbx (hwnd)
    c.emit(b"\x48\x8D\x54\x24\x38")                          # lea rdx, [rsp+0x38]
    c.call_iat(iat[("USER32.dll", "EndPaint")])
    c.emit(b"\x31\xC0")                                      # xor eax, eax
    c.add_rsp(0x88)
    c.emit(b"\x5E\x5B\xC3")                                  # pop rsi; pop rbx; ret

    # --- Entry point (WinMain) ---
    entry_rva = c.rva
    c.sub_rsp(0x98)                                          # 0x00..0x60 args, 0x60..0x90 MSG (48 bytes)

    # RegisterClassExA(&wc) where wc lives in .data (with .reloc DIR64 fixups!)
    c.lea_rip("rcx", data_rva)
    c.call_iat(iat[("USER32.dll", "RegisterClassExA")])

    # CreateWindowExA(0, cls, title, WS_OVERLAPPEDWINDOW, 120, 120, 520, 240, 0, 0, 0, 0)
    c.emit(b"\x31\xC9")                                      # ex_style = 0
    c.lea_rip("rdx", strs["cls"])
    c.lea_rip("r8", strs["title"])
    c.emit(b"\x41\xB9" + struct.pack("<I", 0x00CF0000))      # WS_OVERLAPPEDWINDOW
    c.mov_rsp_qword_imm32(0x20, 120)                         # x
    c.mov_rsp_qword_imm32(0x28, 120)                         # y
    c.mov_rsp_qword_imm32(0x30, 520)                         # width
    c.mov_rsp_qword_imm32(0x38, 240)                         # height
    c.mov_rsp_qword_imm32(0x40, 0)                           # parent
    c.mov_rsp_qword_imm32(0x48, 0)                           # menu
    c.mov_rsp_qword_imm32(0x50, 0)                           # instance
    c.mov_rsp_qword_imm32(0x58, 0)                           # param
    c.call_iat(iat[("USER32.dll", "CreateWindowExA")])

    # ShowWindow(hwnd, SW_SHOW=5)
    c.emit(b"\x48\x89\xC1")                                  # mov rcx, rax
    c.emit(b"\xBA" + struct.pack("<I", 5))                   # SW_SHOW
    c.call_iat(iat[("USER32.dll", "ShowWindow")])

    # Message loop
    c.label("msg_loop")
    c.emit(b"\x48\x8D\x4C\x24\x60")                          # lea rcx, [rsp+0x60] (&msg)
    c.emit(b"\x31\xD2")                                      # xor edx, edx
    c.emit(b"\x45\x31\xC0")                                  # xor r8d, r8d
    c.emit(b"\x45\x31\xC9")                                  # xor r9d, r9d
    c.call_iat(iat[("USER32.dll", "GetMessageA")])
    c.emit(b"\x85\xC0")                                      # test eax, eax
    c.jle("msg_done")
    c.emit(b"\x48\x8D\x4C\x24\x60")                          # lea rcx, [rsp+0x60]
    c.call_iat(iat[("USER32.dll", "TranslateMessage")])
    c.emit(b"\x48\x8D\x4C\x24\x60")                          # lea rcx, [rsp+0x60]
    c.call_iat(iat[("USER32.dll", "DispatchMessageA")])
    c.jmp("msg_loop")

    c.label("msg_done")
    c.emit(b"\x31\xC9")                                      # xor ecx, ecx
    c.call_iat(iat[("KERNEL32.dll", "ExitProcess")])
    c.add_rsp(0x98)
    c.emit(b"\x31\xC0\xC3")
    text = c.finalize()

    # Pre-populated WNDCLASSEXA (80 bytes) in .data:
    #   +0:  cbSize = 80
    #   +8:  lpfnWndProc = IMAGE_BASE + wndproc_rva (relocated!)
    #   +48: hbrBackground = COLOR_WINDOW + 1 = 6
    #   +64: lpszClassName = IMAGE_BASE + strs["cls"] (relocated!)
    wc = bytearray(80)
    struct.pack_into("<I", wc, 0, 80)
    struct.pack_into("<Q", wc, 8, IMAGE_BASE + wndproc_rva)
    struct.pack_into("<Q", wc, 48, 6)
    struct.pack_into("<Q", wc, 64, IMAGE_BASE + strs["cls"])
    reloc = build_reloc([data_rva + 8, data_rva + 64])

    pe = assemble_pe(
        subsystem=2,  # WINDOWS_GUI
        entry_rva=entry_rva,
        sections=[
            (".text",  text_rva,  text,  0x60000020),
            (".rdata", rdata_rva, rdata, 0x40000040),
            (".data",  data_rva,  bytes(wc), 0xC0000040),
            (".reloc", reloc_rva, reloc, 0x42000040),
        ],
        import_dir=(rdata_rva, imp_size),
        reloc_dir=(reloc_rva, len(reloc)),
    )
    with open(path, "wb") as f:
        f.write(pe)


def validate_pe(path: str):
    """Independent PE32+ parser check to verify headers, imports, and relocations."""
    with open(path, "rb") as f:
        raw = f.read()

    assert struct.unpack_from("<H", raw, 0)[0] == 0x5A4D, "bad MZ"
    pe_off = struct.unpack_from("<I", raw, 0x3C)[0]
    assert raw[pe_off:pe_off + 4] == b"PE\x00\x00", "bad PE sig"
    machine, nsec = struct.unpack_from("<HH", raw, pe_off + 4)
    assert machine == 0x8664, "bad machine"
    opt_off = pe_off + 24
    opt_magic = struct.unpack_from("<H", raw, opt_off)[0]
    assert opt_magic == 0x020B, "bad PE32+ magic"
    entry_rva = struct.unpack_from("<I", raw, opt_off + 16)[0]
    img_size = struct.unpack_from("<I", raw, opt_off + 56)[0]
    subsystem = struct.unpack_from("<H", raw, opt_off + 68)[0]
    imp_rva, imp_sz = struct.unpack_from("<II", raw, opt_off + 112 + 8)
    rel_rva, rel_sz = struct.unpack_from("<II", raw, opt_off + 112 + 40)

    # Simulate virtual image mapping
    img = bytearray(img_size)
    sec_off = opt_off + struct.unpack_from("<H", raw, pe_off + 20)[0]
    for i in range(nsec):
        o = sec_off + i * 40
        vsize, va, rsize, roff = struct.unpack_from("<IIII", raw, o + 8)
        img[va:va + vsize] = raw[roff:roff + vsize]

    # Verify imports
    def cstr(rva):
        end = img.index(0, rva)
        return img[rva:end].decode("ascii")

    imp_count = 0
    d = imp_rva
    while True:
        ilt, _, _, name_rva, iat = struct.unpack_from("<IIIII", img, d)
        if ilt == 0 and name_rva == 0 and iat == 0:
            break
        dll = cstr(name_rva)
        p = ilt
        while True:
            ent = struct.unpack_from("<Q", img, p)[0]
            if ent == 0:
                break
            _fn = cstr(ent + 2)
            imp_count += 1
            p += 8
        d += 20

    # Verify relocations
    rel_count = 0
    off = rel_rva
    while off + 8 <= rel_rva + rel_sz:
        page_rva, bsz = struct.unpack_from("<II", img, off)
        for pos in range(off + 8, off + bsz, 2):
            val = struct.unpack_from("<H", img, pos)[0]
            if (val >> 12) == 10:
                rel_count += 1
        off += bsz

    sub_name = "WINDOWS_GUI" if subsystem == 2 else "WINDOWS_CUI"
    print(
        f"OK  {os.path.basename(path):20s}  {len(raw):5d}B  {sub_name:11s}  "
        f"entry=0x{entry_rva:04x}  imports={imp_count:2d}  relocs={rel_count}"
    )


def build_exports(edata_rva: int, dll_name: str, exports: list) -> bytes:
    """
    Build .edata (IMAGE_EXPORT_DIRECTORY) for a list of (func_name, func_rva).
    """
    exports = sorted(exports, key=lambda x: x[0])
    n = len(exports)
    buf = bytearray(40)  # IMAGE_EXPORT_DIRECTORY
    eat_off = len(buf)
    buf.extend(b"\x00" * (n * 4))
    enpt_off = len(buf)
    buf.extend(b"\x00" * (n * 4))
    eot_off = len(buf)
    buf.extend(b"\x00" * (n * 2))

    dll_name_off = len(buf)
    buf.extend(dll_name.encode("ascii") + b"\x00")

    for i, (fn_name, fn_rva) in enumerate(exports):
        name_off = len(buf)
        buf.extend(fn_name.encode("ascii") + b"\x00")
        struct.pack_into("<I", buf, eat_off + i * 4, fn_rva)
        struct.pack_into("<I", buf, enpt_off + i * 4, edata_rva + name_off)
        struct.pack_into("<H", buf, eot_off + i * 2, i)

    struct.pack_into(
        "<IIHHIIIIIII",
        buf,
        0,
        0,                   # Characteristics
        0,                   # TimeDateStamp
        0, 0,                # MajorVersion, MinorVersion
        edata_rva + dll_name_off,
        1,                   # Base ordinal
        n,                   # NumberOfFunctions
        n,                   # NumberOfNames
        edata_rva + eat_off,
        edata_rva + enpt_off,
        edata_rva + eot_off,
    )
    return bytes(buf)


def generate_seal_helper_dll(path: str):
    """Real PE32+ DLL with DllMain + exported SealGreet function."""
    text_rva = 0x1000
    rdata_rva = 0x2000
    edata_rva = 0x3000

    msg = b"Hello from an external PE32+ DLL loaded natively by peloader!\r\n"
    imports = [("KERNEL32.dll", ["GetStdHandle", "WriteFile"])]
    rdata, iat, strs, imp_size = build_rdata(rdata_rva, imports, {"msg": msg})

    c = CodeBuf(text_rva)
    # DllMain(hinst, reason, reserved) -> return 1 (TRUE)
    dllmain_rva = c.rva
    c.emit(b"\xB8\x01\x00\x00\x00\xC3")  # mov eax, 1; ret

    # Exported SealGreet() -> prints msg via KERNEL32!WriteFile
    greet_rva = c.rva
    c.sub_rsp(0x38)
    c.emit(b"\xB9" + struct.pack("<i", -11))
    c.call_iat(iat[("KERNEL32.dll", "GetStdHandle")])
    c.emit(b"\x48\x89\xC1")
    c.lea_rip("rdx", strs["msg"])
    c.emit(b"\x41\xB8" + struct.pack("<I", len(msg)))
    c.emit(b"\x4C\x8D\x4C\x24\x28")
    c.mov_rsp_qword_imm32(0x20, 0)
    c.call_iat(iat[("KERNEL32.dll", "WriteFile")])
    c.add_rsp(0x38)
    c.emit(b"\xB8\x2A\x00\x00\x00\xC3")  # mov eax, 42; ret
    text = c.finalize()

    edata = build_exports(edata_rva, "seal_helper.dll", [("SealGreet", greet_rva)])

    pe = assemble_pe(
        subsystem=3,
        entry_rva=dllmain_rva,
        sections=[
            (".text",  text_rva,  text,  0x60000020),
            (".rdata", rdata_rva, rdata, 0x40000040),
            (".edata", edata_rva, edata, 0x40000040),
        ],
        import_dir=(rdata_rva, imp_size),
        reloc_dir=(0, 0),
        export_dir=(edata_rva, len(edata)),
        is_dll=True,
    )
    with open(path, "wb") as f:
        f.write(pe)


def generate_hello_dll(path: str):
    """PE32+ EXE that statically imports SealGreet from seal_helper.dll AND calls LoadLibraryA/GetProcAddress."""
    text_rva = 0x1000
    rdata_rva = 0x2000

    imports = [
        ("seal_helper.dll", ["SealGreet"]),
        ("KERNEL32.dll", ["LoadLibraryA", "GetProcAddress", "ExitProcess"]),
    ]
    rdata, iat, strs, imp_size = build_rdata(
        rdata_rva,
        imports,
        {"dll": b"seal_helper.dll\x00", "fn": b"SealGreet\x00"},
    )

    c = CodeBuf(text_rva)
    c.sub_rsp(0x28)
    # 1. Static import call into seal_helper.dll!SealGreet
    c.call_iat(iat[("seal_helper.dll", "SealGreet")])
    # 2. Dynamic LoadLibraryA("seal_helper.dll") + GetProcAddress(hmod, "SealGreet")
    c.lea_rip("rcx", strs["dll"])
    c.call_iat(iat[("KERNEL32.dll", "LoadLibraryA")])
    c.emit(b"\x48\x89\xC1")  # mov rcx, rax
    c.lea_rip("rdx", strs["fn"])
    c.call_iat(iat[("KERNEL32.dll", "GetProcAddress")])
    c.emit(b"\xFF\xD0")      # call rax
    c.emit(b"\x31\xC9")      # xor ecx, ecx
    c.call_iat(iat[("KERNEL32.dll", "ExitProcess")])
    c.add_rsp(0x28)
    c.emit(b"\x31\xC0\xC3")
    text = c.finalize()

    pe = assemble_pe(
        subsystem=3,
        entry_rva=text_rva,
        sections=[
            (".text",  text_rva,  text,  0x60000020),
            (".rdata", rdata_rva, rdata, 0x40000040),
        ],
        import_dir=(rdata_rva, imp_size),
        reloc_dir=(0, 0),
    )
    with open(path, "wb") as f:
        f.write(pe)


def main():
    out_dir = sys.argv[1] if len(sys.argv) > 1 else "tests"
    os.makedirs(out_dir, exist_ok=True)
    targets = [
        (os.path.join(out_dir, "hello_console.exe"), generate_hello_console),
        (os.path.join(out_dir, "hello_msgbox.exe"), generate_hello_msgbox),
        (os.path.join(out_dir, "hello_gui.exe"), generate_hello_gui),
        (os.path.join(out_dir, "seal_helper.dll"), generate_seal_helper_dll),
        (os.path.join(out_dir, "hello_dll.exe"), generate_hello_dll),
    ]
    for path, fn in targets:
        fn(path)
        validate_pe(path)


if __name__ == "__main__":
    main()
__LFS_AIO_EOF__
    chmod 755 "${_ees_dst}/tools/gen_test_pe.py"
    mkdir -p "${_ees_dst}/tools"
    cat > "${_ees_dst}/tools/sanitize_blfs_scripts.py" << '__LFS_AIO_EOF__'
#!/usr/bin/env python3
"""Sanitize jhalfs-generated BLFS scripts for unattended chroot builds.

Fixes applied to every generated /blfs_root/scripts/* file:
  1. Rewrites dead /patches/blfs/svn/ -> /patches/blfs/<ver>/ and
     /blfs/downloads/systemd/ -> /blfs/downloads/<ver>-systemd/.
  2. Injects a `wget()` wrapper that automatically falls back to official BLFS
     release mirrors (ftp.osuosl.org / ftp2.osuosl.org / lfs-matrix.net) and
     curl with browser User-Agent whenever upstream returns 429/403/404/timeout.
  3. Comments out **EDITME...** placeholder commands (handled in Stage 04).
  4. Guards chroot-impossible runtime commands (`systemctl start/restart/...`,
     `ldapsearch`) and makes `groupadd`/`useradd`/`usermod` idempotent across
     resumed runs (including backslash-continued multiline commands).
"""

import glob
import os
import re
import sys

START_RE = re.compile(r"^\s*(?:/usr/sbin/|/sbin/)?(?:groupadd|useradd|usermod)\b")
SYS_RE = re.compile(
    r"^\s*(?:/usr/bin/|/bin/)?systemctl\s+(?:start|restart|reload|stop|daemon-reload)\b"
)
LDAP_RE = re.compile(r"^\s*ldapsearch\b")

WGET_FALLBACK_SNIPPET = r'''# [seal-mirror-fallback] Retry failed/429/404/HTML-interstitial wget downloads against official BLFS mirrors
_seal_is_html_bogus() {
    case "$1" in
        *.html|*.htm) return 1 ;;
    esac
    [ -f "$1" ] || return 0
    if head -c 512 "$1" 2>/dev/null | grep -qiE '<!doctype html|<html'; then
        return 0
    fi
    return 1
}
wget() {
    local _url="" _arg _file _first _ver="${SEAL_BLFS_VER:-13.1}" _m
    for _arg in "$@"; do
        case "$_arg" in
            http://*|https://*|ftp://*) _url="$_arg" ;;
        esac
    done
    _file="${_url##*/}"
    _file="${_file%%\?*}"
    if command wget "$@"; then
        if [ -z "$_file" ] || ! _seal_is_html_bogus "$_file"; then
            return 0
        fi
        echo "[seal-mirror-fallback] $_file looks like an HTML page, discarding & trying official BLFS ${_ver} mirrors..." >&2
        rm -f "$_file"
    fi
    [ -n "$_url" ] || return 1
    _first="$(printf '%s' "$_file" | cut -c1 | tr 'A-Z' 'a-z')"
    echo "[seal-mirror-fallback] primary wget failed for $_file; trying official BLFS ${_ver} mirrors..." >&2
    for _m in \
        "https://ftp.osuosl.org/pub/blfs/${_ver}/${_first}/${_file}" \
        "https://ftp2.osuosl.org/pub/blfs/${_ver}/${_first}/${_file}" \
        "https://ftp.osuosl.org/pub/blfs/conglomeration/${JH_PKG_DIR:-}/${_file}" \
        "https://ftp.lfs-matrix.net/pub/blfs/${_ver}/${_first}/${_file}" \
        "https://www.linuxfromscratch.org/patches/blfs/${_ver}/${_file}" \
        "https://www.linuxfromscratch.org/blfs/downloads/${_ver}-systemd/${_file}"; do
        if command wget -T 30 -t 2 -O "$_file" "$_m" && ! _seal_is_html_bogus "$_file"; then
            return 0
        fi
        rm -f "$_file"
    done
    if command -v curl >/dev/null 2>&1; then
        if curl -fL --retry 3 -A "Mozilla/5.0" -o "$_file" "$_url" && ! _seal_is_html_bogus "$_file"; then
            return 0
        fi
        rm -f "$_file"
    fi
    return 1
}
'''


def sanitize_dir(scripts_dir: str, blfs_ver: str) -> int:
    count = 0
    for path in sorted(glob.glob(os.path.join(scripts_dir, "*"))):
        if not os.path.isfile(path):
            continue
        raw = open(path, "r", errors="replace").read()
        if blfs_ver:
            raw = raw.replace("/patches/blfs/svn/", f"/patches/blfs/{blfs_ver}/")
            raw = raw.replace("/blfs/downloads/systemd/", f"/blfs/downloads/{blfs_ver}-systemd/")
        lines = raw.splitlines(True)
        out = []
        in_guard = False
        injected = "# [seal-mirror-fallback]" in raw
        for line in lines:
            s = line.strip()
            if not injected and s == "set -e":
                out.append(line)
                out.append(f'export SEAL_BLFS_VER="{blfs_ver or "13.1"}"\n')
                out.append(WGET_FALLBACK_SNIPPET)
                injected = True
                continue
            if "**EDITME" in line and not s.startswith("#"):
                out.append("# [seal-chroot-skip] " + line)
                continue
            if in_guard:
                if s.endswith("\\"):
                    out.append(line)
                else:
                    out.append(line.rstrip("\r\n") + " || true\n")
                    in_guard = False
                continue
            if not s.startswith("#") and (
                START_RE.match(line) or SYS_RE.match(line) or LDAP_RE.match(line)
            ):
                if "||" in line or "&&" in line:
                    out.append(line)
                elif s.endswith("\\"):
                    out.append(line)
                    in_guard = True
                else:
                    out.append(line.rstrip("\r\n") + " || true\n")
                continue
            out.append(line)
        with open(path, "w") as f:
            f.writelines(out)
        count += 1
    return count


if __name__ == "__main__":
    sdir = sys.argv[1] if len(sys.argv) > 1 else "/blfs_root/scripts"
    ver = sys.argv[2] if len(sys.argv) > 2 else ""
    n = sanitize_dir(sdir, ver)
    print(f"[seal-sanitize] Sanitized {n} BLFS build scripts in {sdir} (ver={ver or '13.1'})")
__LFS_AIO_EOF__
    chmod 755 "${_ees_dst}/tools/sanitize_blfs_scripts.py"
    mkdir -p "${_ees_dst}/tools"
    cat > "${_ees_dst}/tools/live_watch.py" << '__LFS_AIO_EOF__'
#!/usr/bin/env python3
"""
live_watch.py — Live Ubuntu Terminal Mirror & Auto-Error Watcher for Seal Linux LFS Builds.

Modes:
  1. Run a command in a live interactive PTY while mirroring clean terminal output + BLFS logs:
       python3 tools/live_watch.py -- sudo ./build-lfs-plasma-all-in-one.sh ...
  2. Watch live terminal & BLFS logs until an error or completion occurs (for instant agent wakeup):
       python3 tools/live_watch.py --watch
  3. Print current live terminal tail, BLFS progress, and any detected error:
       python3 tools/live_watch.py --status
"""

import argparse
import collections
import fcntl
import glob
import json
import os
import pty
import re
import select
import shutil
import signal
import struct
import sys
import termios
import time
import tty

LOG_PATH = "/tmp/seal-live-terminal.log"
STATUS_PATH = "/tmp/seal-live-status.json"
ERROR_PATH = "/tmp/seal-live-error.txt"
LFS_ROOT = "/mnt/lfs"

ANSI_RE = re.compile(r"\x1b(?:\[[0-9;?]*[ -/]*[@-~]|\][^\x07]*\x07|[@-Z\\-_])")
ERR_RE = re.compile(
    r"(make: \*\*\* \[.*\] Error \d+|error: \[lfs-aio\]|ERROR 404:|FAILED:|"
    r"No such file or directory|Temporary failure in name resolution|fatal error:)"
)
MAKE_TARGET_RE = re.compile(r"make: \*\*\* \[Makefile:\d+: ([^\]]+)\] Error (\d+)")


def strip_ansi(text: str) -> str:
    text = ANSI_RE.sub("", text)
    # Collapse carriage-return spinner/progress bar redraws to final segment per line
    cleaned = []
    for raw_line in text.splitlines():
        if "\r" in raw_line:
            parts = [p for p in raw_line.split("\r") if p.strip()]
            raw_line = parts[-1] if parts else ""
        cleaned.append(raw_line)
    return "\n".join(cleaned)


def inspect_blfs() -> dict:
    info = {"done": 0, "total": 0, "current": None, "latest_log": None, "latest_log_tail": []}
    sdir = os.path.join(LFS_ROOT, "blfs_root", "scripts")
    wdir = os.path.join(LFS_ROOT, "blfs_root", "work")
    if not os.path.isdir(sdir):
        return info
    scripts = sorted(os.path.basename(p) for p in glob.glob(os.path.join(sdir, "*")) if os.path.isfile(p))
    done = [s for s in scripts if os.path.exists(os.path.join(wdir, s))]
    rem = [s for s in scripts if not os.path.exists(os.path.join(wdir, s))]
    info["done"] = len(done)
    info["total"] = len(scripts)
    info["current"] = rem[0] if rem else "COMPLETE"
    ldir = os.path.join(wdir, "logs")
    if os.path.isdir(ldir):
        logs = sorted(glob.glob(os.path.join(ldir, "*")), key=os.path.getmtime, reverse=True)
        if logs:
            info["latest_log"] = logs[0]
            try:
                lines = open(logs[0], errors="replace").read().splitlines()
                info["latest_log_tail"] = lines[-35:]
            except OSError:
                pass
    return info


def write_status(state: dict) -> None:
    tmp = STATUS_PATH + ".tmp"
    try:
        with open(tmp, "w", encoding="utf-8") as f:
            json.dump(state, f, indent=2)
        os.replace(tmp, STATUS_PATH)
    except OSError:
        pass


def set_winsize(fd: int, src_fd: int) -> None:
    try:
        ws = fcntl.ioctl(src_fd, termios.TIOCGWINSZ, b"\x00" * 8)
        fcntl.ioctl(fd, termios.TIOCSWINSZ, ws)
    except OSError:
        pass


def run_wrapped(cmd: list[str]) -> int:
    for p in (LOG_PATH, STATUS_PATH, ERROR_PATH):
        try:
            os.remove(p)
        except OSError:
            pass

    start_ts = time.time()
    recent_lines: collections.deque[str] = collections.deque(maxlen=60)
    line_buf = ""
    last_status_ts = 0.0
    detected_err = None

    log_f = open(LOG_PATH, "w", encoding="utf-8", buffering=1)
    log_f.write(f"=== Seal Live Terminal Started: {time.strftime('%Y-%m-%d %H:%M:%S')} ===\n")
    log_f.write(f"=== Command: {' '.join(cmd)} ===\n")

    master_fd, slave_fd = pty.openpty()
    stdin_is_tty = os.isatty(sys.stdin.fileno())
    if stdin_is_tty:
        set_winsize(master_fd, sys.stdin.fileno())

    pid = os.fork()
    if pid == 0:
        log_f.close()
        os.setsid()
        fcntl.ioctl(slave_fd, termios.TIOCSCTTY, 0)
        os.dup2(slave_fd, 0)
        os.dup2(slave_fd, 1)
        os.dup2(slave_fd, 2)
        os.close(master_fd)
        os.close(slave_fd)
        os.execvp(cmd[0], cmd)

    os.close(slave_fd)
    old_tty = None
    if stdin_is_tty:
        old_tty = termios.tcgetattr(sys.stdin.fileno())
        tty.setraw(sys.stdin.fileno())

        def on_winch(_sig, _frame):
            set_winsize(master_fd, sys.stdin.fileno())

        signal.signal(signal.SIGWINCH, on_winch)

    write_status({
        "state": "running",
        "pid": pid,
        "cmd": cmd,
        "started_at": start_ts,
        "updated_at": start_ts,
        "exit_code": None,
        "error": None,
        "blfs": inspect_blfs(),
        "tail": [],
    })

    try:
        while True:
            rfds = [master_fd]
            if stdin_is_tty:
                rfds.append(sys.stdin.fileno())
            try:
                ready, _, _ = select.select(rfds, [], [], 1.0)
            except InterruptedError:
                continue

            if stdin_is_tty and sys.stdin.fileno() in ready:
                try:
                    user_bytes = os.read(sys.stdin.fileno(), 1024)
                    if user_bytes:
                        os.write(master_fd, user_bytes)
                except OSError:
                    pass

            if master_fd in ready:
                try:
                    data = os.read(master_fd, 4096)
                except OSError:
                    break
                if not data:
                    break
                os.write(sys.stdout.fileno(), data)
                sys.stdout.flush()

                text = data.decode("utf-8", errors="replace")
                line_buf += text
                while "\n" in line_buf:
                    raw_line, line_buf = line_buf.split("\n", 1)
                    clean = strip_ansi(raw_line).strip()
                    if clean:
                        log_f.write(clean + "\n")
                        recent_lines.append(clean)
                        if ERR_RE.search(clean) and not clean.startswith("[dry-run]"):
                            detected_err = clean

            now = time.time()
            if now - last_status_ts >= 3.0:
                last_status_ts = now
                write_status({
                    "state": "running",
                    "pid": pid,
                    "cmd": cmd,
                    "started_at": start_ts,
                    "updated_at": now,
                    "elapsed_sec": int(now - start_ts),
                    "exit_code": None,
                    "error": detected_err,
                    "blfs": inspect_blfs(),
                    "tail": list(recent_lines)[-30:],
                })
    finally:
        if old_tty is not None:
            termios.tcsetattr(sys.stdin.fileno(), termios.TCSADRAIN, old_tty)
        os.close(master_fd)

    _, wait_status = os.waitpid(pid, 0)
    rc = os.waitstatus_to_exitcode(wait_status)
    end_ts = time.time()
    blfs = inspect_blfs()

    # Check if a specific BLFS target failed
    fail_log_tail = blfs.get("latest_log_tail", [])
    for line in reversed(list(recent_lines)):
        m = MAKE_TARGET_RE.search(line)
        if m:
            target = m.group(1)
            tlog = os.path.join(LFS_ROOT, "blfs_root", "work", "logs", target)
            if os.path.isfile(tlog):
                fail_log_tail = open(tlog, errors="replace").read().splitlines()[-45:]
                blfs["failed_target"] = target
                blfs["failed_log"] = tlog
            break

    final_state = "success" if rc == 0 else "error"
    status_obj = {
        "state": final_state,
        "pid": pid,
        "cmd": cmd,
        "started_at": start_ts,
        "updated_at": end_ts,
        "elapsed_sec": int(end_ts - start_ts),
        "exit_code": rc,
        "error": detected_err or (f"Command exited with code {rc}" if rc != 0 else None),
        "blfs": blfs,
        "tail": list(recent_lines)[-40:],
    }
    write_status(status_obj)
    log_f.write(f"=== Seal Live Terminal Exited (code={rc}) at {time.strftime('%Y-%m-%d %H:%M:%S')} ===\n")
    log_f.close()

    if rc != 0:
        with open(ERROR_PATH, "w", encoding="utf-8") as ef:
            ef.write(f"EXIT_CODE={rc}\nERROR={status_obj['error']}\n\n")
            ef.write("=== TERMINAL TAIL ===\n")
            ef.write("\n".join(status_obj["tail"]) + "\n\n")
            if fail_log_tail:
                ef.write(f"=== BLFS LOG TAIL ({blfs.get('failed_log') or blfs.get('latest_log')}) ===\n")
                ef.write("\n".join(fail_log_tail) + "\n")

    return rc


def print_status() -> int:
    if os.path.isfile(STATUS_PATH):
        st = json.load(open(STATUS_PATH, encoding="utf-8"))
        print(f"State   : {st.get('state')} (exit={st.get('exit_code')}, elapsed={st.get('elapsed_sec', 0)}s)")
        blfs = st.get("blfs") or inspect_blfs()
        print(f"BLFS    : {blfs.get('done')}/{blfs.get('total')} done (current: {blfs.get('current')})")
        if st.get("error"):
            print(f"Error   : {st.get('error')}")
        print("\n=== Live Terminal Tail ===")
        for line in (st.get("tail") or [])[-25:]:
            print(" ", line)
        if st.get("state") == "error" and os.path.isfile(ERROR_PATH):
            print("\n" + open(ERROR_PATH, errors="replace").read())
        return 0 if st.get("state") != "error" else 1
    else:
        blfs = inspect_blfs()
        print("No live_watch session active yet.")
        print(f"BLFS on disk: {blfs.get('done')}/{blfs.get('total')} done (next: {blfs.get('current')})")
        return 0


def watch_until_event(poll_sec: float = 4.0) -> int:
    """Wait until a wrapped run starts and finishes (error or success), then print full report."""
    seen_running = False
    last_started_at = 0.0
    if os.path.isfile(STATUS_PATH):
        try:
            old = json.load(open(STATUS_PATH, encoding="utf-8"))
            if old.get("state") == "running":
                seen_running = True
                last_started_at = old.get("started_at", 0.0)
            else:
                last_started_at = old.get("started_at", 0.0)
        except Exception:
            pass

    while True:
        if os.path.isfile(STATUS_PATH):
            try:
                st = json.load(open(STATUS_PATH, encoding="utf-8"))
            except Exception:
                time.sleep(poll_sec)
                continue
            started = st.get("started_at", 0.0)
            state = st.get("state")
            if state == "running":
                seen_running = True
                last_started_at = started
            elif (seen_running or started > last_started_at) and state in ("error", "success"):
                print(f"=== LIVE WATCH EVENT: {state.upper()} (exit={st.get('exit_code')}) ===")
                print_status()
                return 0 if state == "success" else 1
        time.sleep(poll_sec)


def main() -> int:
    ap = argparse.ArgumentParser(description="Live Ubuntu terminal mirror & auto-error watcher")
    ap.add_argument("--status", action="store_true", help="Print live status snapshot")
    ap.add_argument("--watch", action="store_true", help="Block until next build error or completion")
    ap.add_argument("cmd", nargs=argparse.REMAINDER, help="Command to run (after --)")
    args = ap.parse_args()

    if args.status:
        return print_status()
    if args.watch:
        return watch_until_event()

    cmd = args.cmd
    if cmd and cmd[0] == "--":
        cmd = cmd[1:]
    if not cmd:
        ap.print_help()
        return 2
    return run_wrapped(cmd)


if __name__ == "__main__":
    sys.exit(main())
__LFS_AIO_EOF__
    chmod 755 "${_ees_dst}/tools/live_watch.py"
    mkdir -p "${_ees_dst}/kernel"
    cat > "${_ees_dst}/kernel/rust-lfs.config" << '__LFS_AIO_EOF__'
# Linux kernel configuration fragment for a Rust-heavy LFS system.
# Apply with: scripts/kconfig/merge_config.sh .config rust-lfs.config

# Enable Rust language support in the Linux kernel (requires LLVM=1 & make rustavailable)
CONFIG_RUST=y
CONFIG_SAMPLES=y
CONFIG_SAMPLES_RUST=y
CONFIG_SAMPLE_RUST_MINIMAL=m

# Transparent execution of Windows PE binaries via peloader (or Wine)
CONFIG_BINFMT_MISC=y

# Native NT synchronization primitives (Linux 6.14+, helpful if running Wine WoW64 too)
CONFIG_NTSYNC=y
__LFS_AIO_EOF__
    mkdir -p "${_ees_dst}/kernel"
    cat > "${_ees_dst}/kernel/rust-kernel-lfs.sh" << '__LFS_AIO_EOF__'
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
__LFS_AIO_EOF__
    chmod 755 "${_ees_dst}/kernel/rust-kernel-lfs.sh"
    mkdir -p "${_ees_dst}/branding"
    cat > "${_ees_dst}/branding/seal-logo.svg" << '__LFS_AIO_EOF__'
<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 512 512" width="512" height="512">
  <defs>
    <linearGradient id="bgGrad" x1="0%" y1="0%" x2="100%" y2="100%">
      <stop offset="0%" stop-color="#0F172A"/>
      <stop offset="100%" stop-color="#1E293B"/>
    </linearGradient>
    <linearGradient id="ringGrad" x1="0%" y1="0%" x2="100%" y2="100%">
      <stop offset="0%" stop-color="#38BDF8"/>
      <stop offset="55%" stop-color="#0EA5E9"/>
      <stop offset="100%" stop-color="#F97316"/>
    </linearGradient>
    <linearGradient id="sealGrad" x1="15%" y1="10%" x2="85%" y2="90%">
      <stop offset="0%" stop-color="#F8FAFC"/>
      <stop offset="55%" stop-color="#BAE6FD"/>
      <stop offset="100%" stop-color="#38BDF8"/>
    </linearGradient>
    <linearGradient id="rustGrad" x1="0%" y1="0%" x2="100%" y2="100%">
      <stop offset="0%" stop-color="#FB923C"/>
      <stop offset="100%" stop-color="#EA580C"/>
    </linearGradient>
  </defs>

  <!-- Outer hexagonal shield -->
  <polygon
    points="256,28 456,142 456,370 256,484 56,370 56,142"
    fill="url(#bgGrad)"
    stroke="url(#ringGrad)"
    stroke-width="14"
    stroke-linejoin="round"
  />

  <!-- Subtle inner hex accent -->
  <polygon
    points="256,56 432,156 432,356 256,456 80,356 80,156"
    fill="none"
    stroke="#38BDF8"
    stroke-opacity="0.18"
    stroke-width="3"
  />

  <!-- Stylized wave/crescent beneath seal -->
  <path
    d="M118,332 C164,376 238,396 314,376 C356,365 384,344 398,324 C366,342 328,348 286,342 C226,334 176,306 118,332 Z"
    fill="#0284C7"
    opacity="0.75"
  />

  <!-- Graceful curved seal silhouette -->
  <path
    d="M214,132
       C236,118 268,122 282,144
       C292,160 288,180 278,196
       C266,216 268,244 290,264
       C316,286 356,282 388,262
       C376,294 350,322 312,334
       C264,348 206,338 168,304
       C136,276 126,234 142,196
       C154,166 184,148 214,132 Z"
    fill="url(#sealGrad)"
  />

  <!-- Seal flipper accent -->
  <path
    d="M206,260 C228,266 252,286 256,312 C232,306 208,292 194,274 Z"
    fill="#0284C7"
    opacity="0.55"
  />

  <!-- Minimalist eye & nose dots -->
  <circle cx="248" cy="154" r="6" fill="#0F172A"/>
  <circle cx="282" cy="162" r="5" fill="#0F172A"/>

  <!-- Rust-copper crystalline Plasma spark -->
  <polygon
    points="344,124 358,154 388,168 358,182 344,212 330,182 300,168 330,154"
    fill="url(#rustGrad)"
  />
  <circle cx="344" cy="168" r="7" fill="#FFF7ED"/>
</svg>
__LFS_AIO_EOF__
    mkdir -p "${_ees_dst}/branding"
    cat > "${_ees_dst}/branding/seal-wallpaper.svg" << '__LFS_AIO_EOF__'
<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 1920 1080" width="1920" height="1080">
  <defs>
    <radialGradient id="bg" cx="50%" cy="48%" r="65%">
      <stop offset="0%" stop-color="#152642"/>
      <stop offset="60%" stop-color="#0F172A"/>
      <stop offset="100%" stop-color="#080E1C"/>
    </radialGradient>
    <linearGradient id="prism" x1="0%" y1="0%" x2="100%" y2="100%">
      <stop offset="0%" stop-color="#E0F2FE"/>
      <stop offset="45%" stop-color="#38BDF8"/>
      <stop offset="100%" stop-color="#0284C7"/>
    </linearGradient>
    <linearGradient id="ribbon" x1="0%" y1="50%" x2="100%" y2="50%">
      <stop offset="0%" stop-color="#0284C7" stop-opacity="0"/>
      <stop offset="35%" stop-color="#38BDF8" stop-opacity="0.7"/>
      <stop offset="65%" stop-color="#7DD3FC" stop-opacity="0.8"/>
      <stop offset="100%" stop-color="#0284C7" stop-opacity="0"/>
    </linearGradient>
  </defs>
  <rect width="1920" height="1080" fill="url(#bg)"/>
  <path d="M420,660 C660,520 820,680 990,510 C1140,360 1280,460 1480,310 C1340,510 1160,560 980,620 C780,685 600,610 420,660 Z" fill="url(#ribbon)"/>
  <polygon points="960,210 1230,365 1230,675 960,830 690,675 690,365" fill="#0F172A" fill-opacity="0.35" stroke="#38BDF8" stroke-opacity="0.45" stroke-width="3"/>
  <polygon points="960,235 1035,310 1035,765 960,815 885,765 885,310" fill="url(#prism)" opacity="0.88"/>
  <polygon points="785,365 860,440 905,765 820,730 745,455" fill="url(#prism)" opacity="0.72"/>
  <polygon points="1175,475 1110,515 1015,785 1090,745 1195,545" fill="url(#prism)" opacity="0.76"/>
  <polygon points="1075,245 1085,263 1075,281 1065,263" fill="#F97316"/>
  <polygon points="845,355 854,370 845,385 836,370" fill="#FB923C"/>
  <polygon points="1165,610 1173,624 1165,638 1157,624" fill="#F97316"/>
  <polygon points="810,775 818,788 810,801 802,788" fill="#FB923C"/>
</svg>
__LFS_AIO_EOF__
    mkdir -p "${_ees_dst}/branding"
    cat > "${_ees_dst}/branding/os-release" << '__LFS_AIO_EOF__'
NAME="Seal Linux"
VERSION="1.0 (Arctic Modern)"
ID=seal
ID_LIKE=lfs
VERSION_ID="1.0"
PRETTY_NAME="Seal Linux 1.0 (LFS + KDE Plasma 6 + Rust)"
ANSI_COLOR="38;2;56;189;248"
LOGO=seal-logo
HOME_URL="https://github.com/fguy06790-code/RUST-LFS"
__LFS_AIO_EOF__
    mkdir -p "${_ees_dst}/branding"
    cat > "${_ees_dst}/branding/seal-ascii.txt" << '__LFS_AIO_EOF__'
            .-======-.
         .-'   .--.   '-.
       .'    .'    '.  * '.
      /     /  (o)   \  +  \
     |     |      ___/      |    Seal Linux 0.1.0
     |      \    (          |    LFS + KDE Plasma 6 + Rust
      \      '.   '---.__  /     Package Manager: seal
       '.      '-._____..-'      PE32+ Loader:    peloader
         '-.    ~~~~~~ .-'
            '-======-'
__LFS_AIO_EOF__
    mkdir -p "${_ees_dst}/branding"
    cat > "${_ees_dst}/branding/neofetch-seal.ascii" << '__LFS_AIO_EOF__'
${c1}              ..::--========--::..
${c1}          .:-=+*#####${c3}<>${c1}#####*+=-:.
${c1}       .:=+*###*=-::.${c2}..${c1}.::-=*###*+=:.
${c1}     .=*###+-.  .:-=+${c2}####${c1}+=-:.  .-+###*=.
${c1}    :+##*-   .-=*${c2}########*${c1}    *=.   -*##+:
${c1}   :+##=   .=*${c2}####*=${c1}.  .${c2}=*##${c1}  ${c2}*##${c1}=.   =##+:
${c1}   *##=   :+${c2}####*${c1}        ${c2}*###*${c1} ${c2}*###${c1}+:   =##*
${c1}   *##:  .+${c2}#####${c1}          ${c2}+####*${c1} ${c2}+##+${c1}.  :##*
${c1}   *##:  .${c2}*#####${c1}         ${c2}+#####${c1}  .${c2}###.${c1}${c3}<>${c1}:##*
${c1}   *##:  .+${c2}######*${c1}.    .${c2}*#####*${c1}  .${c2}##+${c1}.  :##*
${c1}   *##=   :+${c2}########**#######${c1}  .${c2}*##+${c1}:   =##*
${c1}   :+##=   .=*${c2}#############${c1}..${c2}*###*${c1}=.   =##+:
${c1}    :+##*-   .-=+*${c2}######*${c1}..${c2}*###*${c1}=-.   -*##+:
${c1}     .=*###+-.  .:-=+**${c2}####${c1}**=-:.  .-+###*=.
${c1}       .:=+*###*=-::.${c3}<>${c1}.::-=*###*+=:.
${c1}          .:-=+*############*+=-:.
${c1}              ..::--========--::..
__LFS_AIO_EOF__
    mkdir -p "${_ees_dst}/branding"
    cat > "${_ees_dst}/branding/neofetch.conf" << '__LFS_AIO_EOF__'
# Seal Linux default Neofetch configuration
# Renders the actual Seal Linux hexagonal crystal logo image in Konsole (Sixel / Chafa)
# alongside Papirus-Dark icon theme and Arctic Frost Plasma 6 metadata.

print_info() {
    info title
    info underline

    info "OS" distro
    info "Kernel" kernel
    info "Uptime" uptime
    info "Packages" packages
    info "Shell" shell
    info "DE" de
    info "WM" wm
    info "Theme" theme
    info "Icons" icons
    info "Terminal" term
    info "CPU" cpu
    info "Memory" memory

    info cols
}

# Use the actual Seal Linux logo image (Konsole supports sixel & chafa natively)
image_backend="sixel"
image_source="/usr/share/pixmaps/seal-logo.jpg"
image_size="240px"
crop_mode="fit"
gap=3
ascii_distro="auto"
ascii_colors=(6 7 3 4 5 1)
ascii_bold="on"
color_blocks="on"
block_width=3
block_height=1
bar_char_elapsed="-"
bar_char_total="="
__LFS_AIO_EOF__
    mkdir -p "${_ees_dst}/branding"
    cat > "${_ees_dst}/branding/sealfetch.sh" << '__LFS_AIO_EOF__'
#!/bin/sh
# sealfetch — Seal Linux 1.0 fetch utility (standalone `neofetch` drop-in)
# Renders the transparent hexagonal Seal Linux crest (`/usr/share/pixmaps/seal-logo.png`)
# in truecolor half-blocks with clean alpha transparency and zero line wrapping.

set -eu

C1="$(printf '\033[1;38;2;56;189;248m')"   # Arctic Cyan
C2="$(printf '\033[1;38;2;241;245;249m')"  # Crisp Slate White
C3="$(printf '\033[1;38;2;125;211;252m')"  # Ice Sky
DIM="$(printf '\033[2m')"
RST="$(printf '\033[0m')"

SCRIPT_DIR="$(cd "$(dirname "$0")" && pwd)"
LOGO_IMG="/usr/share/pixmaps/seal-logo.png"
if [ ! -f "${LOGO_IMG}" ] && [ -f "${SCRIPT_DIR}/seal-logo.png" ]; then
    LOGO_IMG="${SCRIPT_DIR}/seal-logo.png"
fi

ASCII_FILE="/usr/share/seal/neofetch-seal.ascii"
if [ ! -f "${ASCII_FILE}" ] && [ -f "${SCRIPT_DIR}/neofetch-seal.ascii" ]; then
    ASCII_FILE="${SCRIPT_DIR}/neofetch-seal.ascii"
fi

OS_NAME="Seal Linux 1.0"
if [ -r /etc/os-release ]; then
    # shellcheck disable=SC1091
    . /etc/os-release
    OS_NAME="${NAME:-Seal Linux} ${VERSION_ID:-1.0} (LFS + Rust)"
fi

HOST_NAME="$(hostname 2>/dev/null || cat /etc/hostname 2>/dev/null || echo seal-linux)"
USER_NAME="${USER:-$(id -un 2>/dev/null || echo seal)}"
KERNEL="$(uname -r 2>/dev/null || echo unknown)"
UPTIME="$(uptime -p 2>/dev/null | sed 's/^up //' || echo unknown)"
SHELL_NAME="$(basename "${SHELL:-/bin/sh}")"
DE_NAME="KDE Plasma 6 (${XDG_SESSION_TYPE:-wayland})"
CPU_NAME="$(awk -F: '/model name/{gsub(/^ +/,"",$2); gsub(/\(R\)|\(TM\)|CPU /,"",$2); print $2; exit}' /proc/cpuinfo 2>/dev/null || uname -m)"
MEM_INFO="$(awk '/MemTotal/{t=$2} /MemAvailable/{a=$2} END{if(t>0) printf "%d MiB / %d MiB", (t-a)/1024, t/1024; else print "unknown"}' /proc/meminfo 2>/dev/null || echo unknown)"
ZRAM_INFO="off"
if [ -r /sys/block/zram0/disksize ]; then
    _zb="$(cat /sys/block/zram0/disksize 2>/dev/null || echo 0)"
    if [ "${_zb}" -gt 0 ] 2>/dev/null; then
        ZRAM_INFO="$((_zb / 1048576)) MiB (zstd)"
    fi
fi

INFO_1="${C1}${USER_NAME}${RST}@${C3}${HOST_NAME}${RST}"
INFO_2="${DIM}──────────────────────────────${RST}"
INFO_3="${C1}OS:${RST}      ${OS_NAME}"
INFO_4="${C1}Kernel:${RST}  Linux ${KERNEL}"
INFO_5="${C1}Uptime:${RST}  ${UPTIME}"
INFO_6="${C1}DE:${RST}      ${DE_NAME}"
INFO_7="${C1}Theme:${RST}   SealGlass / SealArctic"
INFO_8="${C1}Icons:${RST}   Papirus-Dark (Arctic Cyan)"
INFO_9="${C1}Font:${RST}    Inter / JetBrains Mono"
INFO_10="${C1}Cursor:${RST}  Bibata-Modern-Ice"
INFO_11="${C1}CPU:${RST}     ${CPU_NAME}"
INFO_12="${C1}Memory:${RST}  ${MEM_INFO} | ZRAM ${ZRAM_INFO}"
INFO_13="$(printf '\033[48;2;13;18;27m   \033[48;2;2;132;199m   \033[48;2;56;189;248m   \033[48;2;125;211;252m   \033[48;2;241;245;249m   \033[48;2;52;211;153m   \033[48;2;192;132;252m   \033[0m')"

TERM_NAME="${TERM:-xterm-256color}"
IMG_LINES=""
if [ -f "${LOGO_IMG}" ] && [ "${TERM_NAME}" != "dumb" ] && [ "${TERM_NAME}" != "linux" ]; then
    if command -v python3 >/dev/null 2>&1; then
        IMG_LINES="$(python3 - "${LOGO_IMG}" << 'PYEOF' 2>/dev/null || true
import ctypes, sys
try:
    gdk = ctypes.CDLL("libgdk_pixbuf-2.0.so.0")
    gdk.gdk_pixbuf_new_from_file_at_scale.argtypes = [ctypes.c_char_p, ctypes.c_int, ctypes.c_int, ctypes.c_int, ctypes.c_void_p]
    gdk.gdk_pixbuf_new_from_file_at_scale.restype = ctypes.c_void_p
    gdk.gdk_pixbuf_get_n_channels.argtypes = [ctypes.c_void_p]
    gdk.gdk_pixbuf_get_rowstride.argtypes = [ctypes.c_void_p]
    gdk.gdk_pixbuf_get_pixels.argtypes = [ctypes.c_void_p]
    gdk.gdk_pixbuf_get_pixels.restype = ctypes.c_void_p
    w, h = 26, 26
    pb = gdk.gdk_pixbuf_new_from_file_at_scale(sys.argv[1].encode(), w, h, 0, None)
    if not pb:
        sys.exit(1)
    ch = gdk.gdk_pixbuf_get_n_channels(pb)
    rs = gdk.gdk_pixbuf_get_rowstride(pb)
    raw = ctypes.string_at(gdk.gdk_pixbuf_get_pixels(pb), rs * h)
    for y in range(0, h, 2):
        row = []
        for x in range(w):
            o1 = y * rs + x * ch
            o2 = (y + 1) * rs + x * ch
            a1 = raw[o1 + 3] if ch == 4 else 255
            a2 = raw[o2 + 3] if ch == 4 else 255
            if a1 < 80 and a2 < 80:
                row.append("\033[0m ")
            elif a1 >= 80 and a2 < 80:
                row.append(f"\033[0m\033[38;2;{raw[o1]};{raw[o1+1]};{raw[o1+2]}m\u2580")
            elif a1 < 80 and a2 >= 80:
                row.append(f"\033[0m\033[38;2;{raw[o2]};{raw[o2+1]};{raw[o2+2]}m\u2584")
            else:
                row.append(f"\033[38;2;{raw[o1]};{raw[o1+1]};{raw[o1+2]}m\033[48;2;{raw[o2]};{raw[o2+1]};{raw[o2+2]}m\u2580")
        print("".join(row) + "\033[0m")
except Exception:
    sys.exit(1)
PYEOF
)"
    fi
fi

if [ -n "${IMG_LINES}" ]; then
    idx=0
    printf '\n'
    printf '%s\n' "${IMG_LINES}" | while IFS= read -r img_row; do
        idx=$((idx + 1))
        eval "info_line=\"\${INFO_${idx}:-}\""
        printf '  %s%s   %s\n' "${img_row}" "${RST}" "${info_line}"
    done
    printf '\n'
    exit 0
fi

idx=0
printf '\n'
while IFS= read -r raw_line; do
    idx=$((idx + 1))
    plain="$(printf '%s' "${raw_line}" | sed -e 's/\${c[123]}//g')"
    pad_len=$((44 - ${#plain}))
    [ "${pad_len}" -lt 2 ] && pad_len=2
    pad="$(printf "%${pad_len}s" "")"
    rendered="$(printf '%s' "${raw_line}" | sed \
        -e "s|\${c1}|${C1}|g" \
        -e "s|\${c2}|${C2}|g" \
        -e "s|\${c3}|${C3}|g")"
    eval "info_line=\"\${INFO_${idx}:-}\""
    printf ' %s%s%s%s\n' "${rendered}" "${RST}" "${pad}" "${info_line}"
done < "${ASCII_FILE}"
printf '\n'
__LFS_AIO_EOF__
    chmod 755 "${_ees_dst}/branding/sealfetch.sh"
    mkdir -p "${_ees_dst}/branding/plasma-rice"
    cat > "${_ees_dst}/branding/plasma-rice/metadata.json" << '__LFS_AIO_EOF__'
{
    "KPlugin": {
        "Authors": [
            {
                "Name": "Seal Linux"
            }
        ],
        "Id": "SealLinux",
        "License": "MIT",
        "Name": "Seal Linux Arctic Crystal"
    }
}
__LFS_AIO_EOF__
    mkdir -p "${_ees_dst}/branding/plasma-rice"
    cat > "${_ees_dst}/branding/plasma-rice/defaults" << '__LFS_AIO_EOF__'
[kdeglobals][KDE]
widgetStyle=Breeze

[kdeglobals][General]
ColorScheme=SealArctic
AccentColor=56,189,248
BrowserApplication=google-chrome.desktop
font=Inter,10,-1,5,400,0,0,0,0,0,0,0,0,0,0,1
fixed=JetBrains Mono,10,-1,5,400,0,0,0,0,0,0,0,0,0,0,1
smallestReadableFont=Inter,8.5,-1,5,400,0,0,0,0,0,0,0,0,0,0,1
toolBarFont=Inter,10,-1,5,400,0,0,0,0,0,0,0,0,0,0,1
menuFont=Inter,10,-1,5,400,0,0,0,0,0,0,0,0,0,0,1

[kdeglobals][WM]
activeFont=Inter,10,-1,5,600,0,0,0,0,0,0,0,0,0,0,1

[kdeglobals][Icons]
Theme=Papirus-Dark

[plasmarc][Theme]
name=SealGlass

[plasmarc][Theme-SealGlass]
panelOpacity=2

[Wallpaper]
Image=/usr/share/wallpapers/SealLinux/contents/images/1920x1080.jpg

[kcminputrc][Mouse]
cursorTheme=Bibata-Modern-Ice
cursorSize=24

[kwinrc][org.kde.kdecoration2]
library=org.kde.breeze
theme=Breeze
ButtonsOnLeft=XIA
ButtonsOnRight=M
BorderSize=None
__LFS_AIO_EOF__
    mkdir -p "${_ees_dst}/branding/plasma-rice"
    cat > "${_ees_dst}/branding/plasma-rice/SealArctic.colors" << '__LFS_AIO_EOF__'
[ColorEffects:Disabled]
Color=56,56,56
ColorAmount=0
ColorEffect=0
ContrastAmount=0.65
ContrastEffect=1
IntensityAmount=0.1
IntensityEffect=2

[ColorEffects:Inactive]
ChangeSelectionColor=true
Color=13,18,27
ColorAmount=0.025
ColorEffect=2
ContrastAmount=0.1
ContrastEffect=2
Enable=false
IntensityAmount=0
IntensityEffect=0

[Colors:Button]
BackgroundAlternate=30,41,59
BackgroundNormal=24,34,50
DecorationFocus=56,189,248
DecorationHover=125,211,252
ForegroundActive=56,189,248
ForegroundInactive=148,163,184
ForegroundLink=56,189,248
ForegroundNegative=248,113,113
ForegroundNeutral=251,191,36
ForegroundNormal=241,245,249
ForegroundPositive=52,211,153
ForegroundVisited=125,211,252

[Colors:Header]
BackgroundAlternate=17,24,36
BackgroundNormal=17,24,36
DecorationFocus=56,189,248
DecorationHover=125,211,252
ForegroundActive=56,189,248
ForegroundInactive=148,163,184
ForegroundLink=56,189,248
ForegroundNegative=248,113,113
ForegroundNeutral=251,191,36
ForegroundNormal=241,245,249
ForegroundPositive=52,211,153
ForegroundVisited=125,211,252

[Colors:Header][Inactive]
BackgroundAlternate=15,21,32
BackgroundNormal=15,21,32
DecorationFocus=56,189,248
DecorationHover=125,211,252
ForegroundActive=56,189,248
ForegroundInactive=100,116,139
ForegroundLink=56,189,248
ForegroundNegative=248,113,113
ForegroundNeutral=251,191,36
ForegroundNormal=148,163,184
ForegroundPositive=52,211,153
ForegroundVisited=125,211,252

[Colors:Selection]
BackgroundAlternate=2,132,199
BackgroundNormal=14,165,233
DecorationFocus=56,189,248
DecorationHover=125,211,252
ForegroundActive=248,250,252
ForegroundInactive=226,232,240
ForegroundLink=224,242,254
ForegroundNegative=254,202,202
ForegroundNeutral=254,243,199
ForegroundNormal=248,250,252
ForegroundPositive=167,243,208
ForegroundVisited=224,242,254

[Colors:Tooltip]
BackgroundAlternate=17,24,36
BackgroundNormal=13,18,27
DecorationFocus=56,189,248
DecorationHover=125,211,252
ForegroundActive=56,189,248
ForegroundInactive=148,163,184
ForegroundLink=56,189,248
ForegroundNegative=248,113,113
ForegroundNeutral=251,191,36
ForegroundNormal=241,245,249
ForegroundPositive=52,211,153
ForegroundVisited=125,211,252

[Colors:View]
BackgroundAlternate=17,24,36
BackgroundNormal=13,18,27
DecorationFocus=56,189,248
DecorationHover=125,211,252
ForegroundActive=56,189,248
ForegroundInactive=148,163,184
ForegroundLink=56,189,248
ForegroundNegative=248,113,113
ForegroundNeutral=251,191,36
ForegroundNormal=241,245,249
ForegroundPositive=52,211,153
ForegroundVisited=125,211,252

[Colors:Window]
BackgroundAlternate=22,31,46
BackgroundNormal=17,24,36
DecorationFocus=56,189,248
DecorationHover=125,211,252
ForegroundActive=56,189,248
ForegroundInactive=148,163,184
ForegroundLink=56,189,248
ForegroundNegative=248,113,113
ForegroundNeutral=251,191,36
ForegroundNormal=241,245,249
ForegroundPositive=52,211,153
ForegroundVisited=125,211,252

[General]
ColorScheme=SealArctic
Name=Seal Arctic
shadeSortColumn=true

[WM]
activeBackground=17,24,36
activeBlend=56,189,248
activeForeground=241,245,249
inactiveBackground=15,21,32
inactiveBlend=30,41,59
inactiveForeground=100,116,139
__LFS_AIO_EOF__
    mkdir -p "${_ees_dst}/branding/plasma-rice"
    cat > "${_ees_dst}/branding/plasma-rice/seal-layout.js" << '__LFS_AIO_EOF__'
// Seal Linux Modern KDE Plasma 6 Desktop Layout Script
//   - Clean Seal Linux Arctic wallpaper (NO default desktop widgets; enable anytime via `seal-settings customize widgets on`)
//   - Floating Modern Pill Top Bar with Seal Crest Menu Launcher + Global App Menu + Single-Line Date/Clock + System Tray
//   - Centered Floating App Dock with transparent Seal Crest Launcher + genuine Papirus-Dark icons for all apps & Trash

var SEAL_ICON = "/usr/share/pixmaps/seal-logo.png";
var SEAL_WALLPAPER = "/usr/share/wallpapers/SealLinux/contents/images/1920x1080.jpg";

// 1. Apply Seal Linux wallpaper & ensure clean desktop (no default widgets)
var deskList = (typeof desktopsForActivity === "function" && typeof currentActivity === "function")
    ? desktopsForActivity(currentActivity())
    : desktops();

for (var i = 0; i < deskList.length; i++) {
    var d = deskList[i];
    d.wallpaperPlugin = "org.kde.image";
    d.currentConfigGroup = ["Wallpaper", "org.kde.image", "General"];
    d.writeConfig("Image", "file://" + SEAL_WALLPAPER);
    d.writeConfig("FillMode", 2);
}

// 2. Replace any default panel with Floating Pill Top Bar + Centered Floating App Dock
var existingPanels = panels();
for (var p = 0; p < existingPanels.length; p++) {
    existingPanels[p].remove();
}

// --- Modern Floating Pill Top Bar with Seal Menu Launcher ---
var topBar = new Panel;
topBar.location = "top";
topBar.height = 32;
topBar.alignment = "center";
try { topBar.floating = true; } catch (e) {}
try { topBar.lengthMode = "fill"; } catch (e) {}

var SEAL_FAVORITES = [
    "preferred://browser",
    "org.kde.dolphin.desktop",
    "org.kde.konsole.desktop",
    "seal-store.desktop",
    "seal-settings.desktop",
    "systemsettings.desktop",
    "org.kde.kate.desktop",
    "org.kde.spectacle.desktop",
    "sealinstall.desktop"
];

var topKickoff = topBar.addWidget("org.kde.plasma.kickoff");
topKickoff.currentConfigGroup = ["General"];
topKickoff.writeConfig("icon", SEAL_ICON);
topKickoff.writeConfig("favorites", SEAL_FAVORITES);
topKickoff.writeConfig("favoritesPortedToKAstats", false);
topKickoff.writeConfig("systemApplications", [
    "systemsettings.desktop",
    "seal-settings.desktop",
    "org.kde.kinfocenter.desktop"
]);

try { topBar.addWidget("org.kde.plasma.appmenu"); } catch (e) {}
topBar.addWidget("org.kde.plasma.panelspacer");

var topClock = topBar.addWidget("org.kde.plasma.digitalclock");
topClock.currentConfigGroup = ["Appearance"];
topClock.writeConfig("showDate", true);
topClock.writeConfig("dateDisplayFormat", "BesideTime");
topClock.writeConfig("dateFormat", "custom");
topClock.writeConfig("customDateFormat", "ddd MMM d");

topBar.addWidget("org.kde.plasma.panelspacer");
topBar.addWidget("org.kde.plasma.systemtray");

// --- Bottom Centered Floating App Dock (100% Papirus Icons) ---
var dock = new Panel;
dock.location = "bottom";
dock.height = 56;
dock.alignment = "center";
try { dock.floating = true; } catch (e) {}
try { dock.lengthMode = "fit"; } catch (e) {}
try { dock.hiding = "none"; } catch (e) {}

var dockMenu = dock.addWidget("org.kde.plasma.kickoff");
dockMenu.currentConfigGroup = ["General"];
dockMenu.writeConfig("icon", SEAL_ICON);
dockMenu.writeConfig("favorites", SEAL_FAVORITES);
dockMenu.writeConfig("favoritesPortedToKAstats", false);

try { dock.addWidget("org.kde.plasma.marginsseparator"); } catch (e) {}

var tasks = dock.addWidget("org.kde.plasma.icontasks");
tasks.currentConfigGroup = ["General"];
tasks.writeConfig("launchers", [
    "applications:google-chrome.desktop",
    "applications:org.kde.dolphin.desktop",
    "applications:org.kde.konsole.desktop",
    "applications:seal-store.desktop",
    "applications:systemsettings.desktop",
    "applications:seal-settings.desktop",
    "applications:org.kde.kate.desktop",
    "applications:vlc.desktop",
    "applications:org.kde.spectacle.desktop",
    "applications:sealinstall.desktop",
    "applications:seal-trash.desktop"
]);
tasks.writeConfig("indicateAudioStreams", true);
__LFS_AIO_EOF__
    mkdir -p "${_ees_dst}/branding/plasma-rice"
    cat > "${_ees_dst}/branding/plasma-rice/apply-seal-rice.sh" << '__LFS_AIO_EOF__'
#!/bin/sh
# Applies the Seal Linux Modern KDE Plasma 6 rice (SealArctic colors, Inter + JetBrains Mono fonts,
# Bibata-Modern-Ice cursors, Papirus-Dark cyan icons, KWin blur + sleek window outlines,
# floating pill top bar + centered floating app dock).
# Runs once per user on first login (re-run with `--reset` anytime to reapply).

set -eu

export PATH="/opt/kf6/bin:/opt/qt6/bin:/usr/local/bin:/usr/bin:/bin:${PATH:-}"
export XDG_DATA_DIRS="/opt/kf6/share:/usr/local/share:/usr/share${XDG_DATA_DIRS:+:${XDG_DATA_DIRS}}"
MARKER="${HOME}/.config/.seal-riced"
LAYOUT_JS="/usr/share/seal/plasma-rice/seal-layout.js"
WALLPAPER_IMG="/usr/share/wallpapers/SealLinux/contents/images/1920x1080.jpg"

if [ "${1:-}" != "--reset" ] && [ -f "${MARKER}" ]; then
    exit 0
fi

KWRITE=""
if command -v kwriteconfig6 >/dev/null 2>&1; then
    KWRITE="kwriteconfig6"
elif command -v kwriteconfig5 >/dev/null 2>&1; then
    KWRITE="kwriteconfig5"
fi

QDBUS=""
if command -v qdbus6 >/dev/null 2>&1; then
    QDBUS="qdbus6"
elif command -v qdbus >/dev/null 2>&1; then
    QDBUS="qdbus"
elif command -v qdbus-qt5 >/dev/null 2>&1; then
    QDBUS="qdbus-qt5"
fi

if command -v plasma-apply-desktoptheme >/dev/null 2>&1; then
    plasma-apply-desktoptheme SealGlass >/dev/null 2>&1 || plasma-apply-desktoptheme breeze-dark >/dev/null 2>&1 || true
fi
if command -v plasma-apply-colorscheme >/dev/null 2>&1; then
    plasma-apply-colorscheme SealArctic >/dev/null 2>&1 || true
fi
if command -v plasma-apply-cursortheme >/dev/null 2>&1; then
    plasma-apply-cursortheme Bibata-Modern-Ice >/dev/null 2>&1 || true
fi

if [ -n "${KWRITE}" ]; then
    "${KWRITE}" --file kdeglobals --group General --key ColorScheme SealArctic
    "${KWRITE}" --file kdeglobals --group General --key AccentColor "56,189,248"
    "${KWRITE}" --file kdeglobals --group General --key BrowserApplication "google-chrome.desktop"
    "${KWRITE}" --file kdeglobals --group General --key font "Inter,10,-1,5,400,0,0,0,0,0,0,0,0,0,0,1"
    "${KWRITE}" --file kdeglobals --group General --key fixed "JetBrains Mono,10,-1,5,400,0,0,0,0,0,0,0,0,0,0,1"
    "${KWRITE}" --file kdeglobals --group General --key smallestReadableFont "Inter,8.5,-1,5,400,0,0,0,0,0,0,0,0,0,0,1"
    "${KWRITE}" --file kdeglobals --group General --key toolBarFont "Inter,10,-1,5,400,0,0,0,0,0,0,0,0,0,0,1"
    "${KWRITE}" --file kdeglobals --group General --key menuFont "Inter,10,-1,5,400,0,0,0,0,0,0,0,0,0,0,1"
    "${KWRITE}" --file kdeglobals --group WM --key activeFont "Inter,10,-1,5,600,0,0,0,0,0,0,0,0,0,0,1"
    "${KWRITE}" --file kdeglobals --group Icons --key Theme Papirus-Dark
    "${KWRITE}" --file kdeglobals --group KDE --key AnimationDurationFactor 0.5
    "${KWRITE}" --file kcminputrc --group Mouse --key cursorTheme Bibata-Modern-Ice
    "${KWRITE}" --file kcminputrc --group Mouse --key cursorSize 24
    "${KWRITE}" --file breezerc --group Common --key OutlineIntensity OutlineMedium
    "${KWRITE}" --file breezerc --group Common --key ShadowSize ShadowLarge
    "${KWRITE}" --file breezerc --group Common --key ShadowStrength 180
    "${KWRITE}" --file breezerc --group Windeco --key DrawBackgroundGradient false
    "${KWRITE}" --file breezerc --group Windeco --key DrawBorderOnMaximizedWindows false
    "${KWRITE}" --file breezerc --group Style --key MenuOpacity 88
    "${KWRITE}" --file baloofilerc --group "Basic Settings" --key Indexing-Enabled false
    "${KWRITE}" --file plasma-welcomerc --group General --key LastSeenVersion "6.7.4"
    "${KWRITE}" --file plasma-welcomerc --group General --key ShouldShow false
    "${KWRITE}" --file plasmarc --group Theme --key name SealGlass
    "${KWRITE}" --file kwinrc --group Plugins --key blurEnabled true
    "${KWRITE}" --file kwinrc --group Plugins --key contrastEnabled true
    "${KWRITE}" --file kwinrc --group Plugins --key scaleEnabled true
    "${KWRITE}" --file kwinrc --group Plugins --key slidingpopupsEnabled true
    "${KWRITE}" --file kwinrc --group Plugins --key translucencyEnabled true
    "${KWRITE}" --file kwinrc --group Plugins --key magiclampEnabled true
    "${KWRITE}" --file kwinrc --group Effect-blur --key BlurStrength 11
    "${KWRITE}" --file kwinrc --group Effect-blur --key NoiseStrength 2
    "${KWRITE}" --file kwinrc --group "org.kde.kdecoration2" --key ButtonsOnLeft "XIA"
    "${KWRITE}" --file kwinrc --group "org.kde.kdecoration2" --key ButtonsOnRight "M"
    "${KWRITE}" --file kwinrc --group "org.kde.kdecoration2" --key BorderSize "None"
fi

if command -v plasma-apply-icon-theme >/dev/null 2>&1; then
    plasma-apply-icon-theme Papirus-Dark >/dev/null 2>&1 || true
fi

_applied=0
if [ -n "${QDBUS}" ] && [ -f "${LAYOUT_JS}" ]; then
    _tries=0
    while [ "${_tries}" -lt 45 ]; do
        if "${QDBUS}" org.kde.plasmashell /PlasmaShell >/dev/null 2>&1; then
            break
        fi
        sleep 1
        _tries=$((_tries + 1))
    done

    if "${QDBUS}" org.kde.plasmashell /PlasmaShell >/dev/null 2>&1; then
        sleep 2
        "${QDBUS}" org.kde.plasmashell /PlasmaShell org.kde.PlasmaShell.evaluateScript "$(cat "${LAYOUT_JS}")" >/dev/null 2>&1 && _applied=1 || true
    fi
fi

if [ -f "${WALLPAPER_IMG}" ] && command -v plasma-apply-wallpaperimage >/dev/null 2>&1; then
    plasma-apply-wallpaperimage "${WALLPAPER_IMG}" >/dev/null 2>&1 || true
fi

if [ -n "${QDBUS}" ]; then
    "${QDBUS}" org.kde.KWin /KWin reconfigure >/dev/null 2>&1 || true
fi

if [ "${_applied}" = "1" ]; then
    mkdir -p "${HOME}/.config"
    touch "${MARKER}"
fi
__LFS_AIO_EOF__
    chmod 755 "${_ees_dst}/branding/plasma-rice/apply-seal-rice.sh"
    mkdir -p "${_ees_dst}/branding/plasma-rice"
    cat > "${_ees_dst}/branding/plasma-rice/seal-rice-setup.desktop" << '__LFS_AIO_EOF__'
[Desktop Entry]
Type=Application
Name=Seal Linux Desktop Rice Setup
Comment=Applies Seal Linux macOS dock, desktop widgets, Seal menu icon, and Arctic theme on first login
Exec=/usr/share/seal/plasma-rice/apply-seal-rice.sh
OnlyShowIn=KDE;
X-KDE-StartupNotify=false
NoDisplay=true
__LFS_AIO_EOF__
    mkdir -p "${_ees_dst}/branding"
    cat > "${_ees_dst}/branding/install-branding.sh" << '__LFS_AIO_EOF__'
#!/bin/sh
# Install complete Seal Linux branding, logo icons (Kickoff Start Menu + distributor-logo),
# Neofetch/sealfetch ASCII logo, SealArctic KDE color scheme, matching Arctic wallpaper,
# SDDM background, and macOS-style KDE Plasma dock + startup desktop widgets autostart.
#
# Usage:
#   sh branding/install-branding.sh                  # Install to /
#   DESTDIR=/mnt/lfs sh branding/install-branding.sh # Stage into LFS/ISO chroot

set -eu

DESTDIR="${DESTDIR:-}"
PREFIX="${PREFIX:-/usr}"
SCRIPT_DIR="$(cd "$(dirname "$0")" && pwd)"

echo "==> Installing Seal Linux branding, neofetch logo, & KDE Plasma rice -> ${DESTDIR}${PREFIX}"

install -vdm755 \
    "${DESTDIR}/etc" \
    "${DESTDIR}/etc/xdg" \
    "${DESTDIR}/etc/xdg/autostart" \
    "${DESTDIR}/etc/neofetch" \
    "${DESTDIR}/etc/skel/.config/neofetch" \
    "${DESTDIR}${PREFIX}/bin" \
    "${DESTDIR}${PREFIX}/share/pixmaps" \
    "${DESTDIR}${PREFIX}/share/icons/hicolor/scalable/apps" \
    "${DESTDIR}${PREFIX}/share/icons/hicolor/scalable/places" \
    "${DESTDIR}${PREFIX}/share/icons/hicolor/512x512/apps" \
    "${DESTDIR}${PREFIX}/share/seal" \
    "${DESTDIR}${PREFIX}/share/seal/plasma-rice" \
    "${DESTDIR}${PREFIX}/share/color-schemes" \
    "${DESTDIR}${PREFIX}/share/wallpapers/SealLinux/contents/images" \
    "${DESTDIR}${PREFIX}/share/sddm/themes/breeze"

# 1. Seal Linux Icons (Start Menu / Kickoff / distributor-logo)
if [ -f "${SCRIPT_DIR}/seal-logo.svg" ]; then
    install -vm644 "${SCRIPT_DIR}/seal-logo.svg" "${DESTDIR}${PREFIX}/share/pixmaps/seal-logo.svg"
    install -vm644 "${SCRIPT_DIR}/seal-logo.svg" "${DESTDIR}${PREFIX}/share/icons/hicolor/scalable/apps/seal-logo.svg"
    for _icon_alias in start-here-kde start-here-kde-plasma distributor-logo seal-logo; do
        install -vm644 "${SCRIPT_DIR}/seal-logo.svg" \
            "${DESTDIR}${PREFIX}/share/icons/hicolor/scalable/places/${_icon_alias}.svg"
    done
fi

if [ -f "${SCRIPT_DIR}/seal-logo.png" ]; then
    install -vm644 "${SCRIPT_DIR}/seal-logo.png" "${DESTDIR}${PREFIX}/share/pixmaps/seal-logo.png"
    install -vm644 "${SCRIPT_DIR}/seal-logo.png" "${DESTDIR}${PREFIX}/share/icons/hicolor/512x512/apps/seal-logo.png"
    install -vdm755 "${DESTDIR}/etc/skel" "${DESTDIR}/var/lib/AccountsService/icons" "${DESTDIR}/var/lib/AccountsService/users"
    install -vm644 "${SCRIPT_DIR}/seal-logo.png" "${DESTDIR}/etc/skel/.face.icon"
    ln -sfn .face.icon "${DESTDIR}/etc/skel/.face"
    install -vm644 "${SCRIPT_DIR}/seal-logo.png" "${DESTDIR}/var/lib/AccountsService/icons/seal"
    cat > "${DESTDIR}/var/lib/AccountsService/users/seal" << 'ACEOF'
[User]
Icon=/var/lib/AccountsService/icons/seal
SystemAccount=false
ACEOF
    if [ -d "${DESTDIR}/home/seal" ]; then
        install -vm644 "${SCRIPT_DIR}/seal-logo.png" "${DESTDIR}/home/seal/.face.icon"
        ln -sfn .face.icon "${DESTDIR}/home/seal/.face"
    fi
fi

# Dock Trash desktop entry using genuine Papirus `user-trash` icon
install -vdm755 "${DESTDIR}${PREFIX}/share/applications"
cat > "${DESTDIR}${PREFIX}/share/applications/seal-trash.desktop" << 'EOF'
[Desktop Entry]
Type=Application
Name=Trash
Comment=Open Trash in Dolphin
Exec=dolphin trash:/
Icon=user-trash
Terminal=false
Categories=System;FileTools;
NoDisplay=true
EOF

if [ -f "${SCRIPT_DIR}/seal-logo.jpg" ]; then
    install -vm644 "${SCRIPT_DIR}/seal-logo.jpg" "${DESTDIR}${PREFIX}/share/pixmaps/seal-logo.jpg"
fi

# 2. Matching Seal Linux Arctic Crystal Wallpaper + SDDM login background
if [ -f "${SCRIPT_DIR}/seal-wallpaper.jpg" ]; then
    install -vm644 "${SCRIPT_DIR}/seal-wallpaper.jpg" \
        "${DESTDIR}${PREFIX}/share/wallpapers/SealLinux/contents/images/1920x1080.jpg"
    _wp_file="${PREFIX}/share/wallpapers/SealLinux/contents/images/1920x1080.jpg"
elif [ -f "${SCRIPT_DIR}/seal-wallpaper.svg" ]; then
    install -vm644 "${SCRIPT_DIR}/seal-wallpaper.svg" \
        "${DESTDIR}${PREFIX}/share/wallpapers/SealLinux/contents/images/1920x1080.svg"
    _wp_file="${PREFIX}/share/wallpapers/SealLinux/contents/images/1920x1080.svg"
else
    _wp_file=""
fi

if [ -n "${_wp_file}" ]; then
    cat > "${DESTDIR}${PREFIX}/share/sddm/themes/breeze/theme.conf.user" << EOF
[General]
background=${_wp_file}
type=image
Font=Inter
FontSize=11
CursorTheme=Bibata-Modern-Ice
EOF
fi

if [ -f "${SCRIPT_DIR}/plasma-rice/metadata.json" ]; then
    install -vm644 "${SCRIPT_DIR}/plasma-rice/metadata.json" \
        "${DESTDIR}${PREFIX}/share/wallpapers/SealLinux/metadata.json"
fi

# 3. Neofetch & built-in zero-dependency `sealfetch` (symlinked as `neofetch` if absent)
if [ -f "${SCRIPT_DIR}/neofetch-seal.ascii" ]; then
    install -vm644 "${SCRIPT_DIR}/neofetch-seal.ascii" "${DESTDIR}${PREFIX}/share/seal/neofetch-seal.ascii"
fi
if [ -f "${SCRIPT_DIR}/neofetch.conf" ]; then
    install -vm644 "${SCRIPT_DIR}/neofetch.conf" "${DESTDIR}/etc/neofetch/config.conf"
    install -vm644 "${SCRIPT_DIR}/neofetch.conf" "${DESTDIR}/etc/skel/.config/neofetch/config.conf"
fi
if [ -f "${SCRIPT_DIR}/sealfetch.sh" ]; then
    install -vm755 "${SCRIPT_DIR}/sealfetch.sh" "${DESTDIR}${PREFIX}/bin/sealfetch"
    if [ ! -e "${DESTDIR}${PREFIX}/bin/neofetch" ]; then
        ln -svf sealfetch "${DESTDIR}${PREFIX}/bin/neofetch"
    fi
fi

# 4. KDE Plasma Rice (native org.kde.seal.arctic LookAndFeel + Floating App Dock + Menu Launcher)
LNF_REL="share/plasma/look-and-feel/org.kde.seal.arctic"
install -vdm755 "${DESTDIR}${PREFIX}/${LNF_REL}/contents/layouts"
cat > "${DESTDIR}${PREFIX}/${LNF_REL}/metadata.json" << 'EOF'
{
    "KPackageStructure": "Plasma/LookAndFeel",
    "KPlugin": {
        "Authors": [{ "Name": "Seal Linux" }],
        "Comment": "Seal Linux Arctic Dark Desktop with Top Menu Launcher & Floating App Dock",
        "Id": "org.kde.seal.arctic",
        "License": "MIT",
        "Name": "Seal Arctic"
    }
}
EOF
if [ -f "${SCRIPT_DIR}/plasma-rice/defaults" ]; then
    install -vm644 "${SCRIPT_DIR}/plasma-rice/defaults" \
        "${DESTDIR}${PREFIX}/${LNF_REL}/contents/defaults"
fi
if [ -f "${SCRIPT_DIR}/plasma-rice/SealArctic.colors" ]; then
    install -vm644 "${SCRIPT_DIR}/plasma-rice/SealArctic.colors" \
        "${DESTDIR}${PREFIX}/share/color-schemes/SealArctic.colors"
fi
if [ -f "${SCRIPT_DIR}/plasma-rice/seal-layout.js" ]; then
    install -vm644 "${SCRIPT_DIR}/plasma-rice/seal-layout.js" \
        "${DESTDIR}${PREFIX}/share/seal/plasma-rice/seal-layout.js"
    install -vm644 "${SCRIPT_DIR}/plasma-rice/seal-layout.js" \
        "${DESTDIR}${PREFIX}/${LNF_REL}/contents/layouts/org.kde.plasma.desktop-layout.js"
fi
if [ -f "${SCRIPT_DIR}/plasma-rice/apply-seal-rice.sh" ]; then
    install -vm755 "${SCRIPT_DIR}/plasma-rice/apply-seal-rice.sh" \
        "${DESTDIR}${PREFIX}/share/seal/plasma-rice/apply-seal-rice.sh"
fi
if [ -f "${SCRIPT_DIR}/plasma-rice/seal-rice-setup.desktop" ]; then
    install -vm644 "${SCRIPT_DIR}/plasma-rice/seal-rice-setup.desktop" \
        "${DESTDIR}/etc/xdg/autostart/seal-rice-setup.desktop"
fi

# 4b. Native SealGlass Frosted-Acrylic Plasma 6 Desktop Theme (inherits breeze-dark SVGs + SealArctic obsidian colors)
GLASS_REL="share/plasma/desktoptheme/SealGlass"
install -vdm755 "${DESTDIR}${PREFIX}/${GLASS_REL}"
cat > "${DESTDIR}${PREFIX}/${GLASS_REL}/metadata.json" << 'EOF'
{
    "KPlugin": {
        "Authors": [{ "Name": "Seal Linux" }],
        "Description": "Seal Linux Frosted Obsidian Glass Plasma 6 Theme",
        "EnabledByDefault": true,
        "Id": "SealGlass",
        "License": "MIT",
        "Name": "Seal Glass",
        "Version": "1.0"
    },
    "X-Plasma-API": "5.0",
    "X-Plasma-FallbackTheme": "breeze-dark"
}
EOF
cat > "${DESTDIR}${PREFIX}/${GLASS_REL}/metadata.desktop" << 'EOF'
[Desktop Entry]
Name=Seal Glass
Comment=Seal Linux Frosted Obsidian Glass Plasma 6 Theme
X-KDE-PluginInfo-Name=SealGlass
X-KDE-PluginInfo-Author=Seal Linux
X-KDE-PluginInfo-Version=1.0
X-KDE-PluginInfo-License=MIT

[Settings]
FallbackTheme=breeze-dark

[ContrastEffect]
enabled=true
contrast=0.25
intensity=0.45
saturation=1.65

[AdaptiveTransparency]
enabled=true
EOF
if [ -f "${SCRIPT_DIR}/plasma-rice/SealArctic.colors" ]; then
    install -vm644 "${SCRIPT_DIR}/plasma-rice/SealArctic.colors" \
        "${DESTDIR}${PREFIX}/${GLASS_REL}/colors"
fi

# Mirror LookAndFeel, SealGlass desktoptheme, color-scheme, wallpaper, and icons into /opt/kf6 when BLFS KF6 is in /opt/kf6
if [ -d "${DESTDIR}/opt/kf6/share" ]; then
    install -vdm755 \
        "${DESTDIR}/opt/kf6/${LNF_REL}" \
        "${DESTDIR}/opt/kf6/${GLASS_REL}" \
        "${DESTDIR}/opt/kf6/share/color-schemes" \
        "${DESTDIR}/opt/kf6/share/wallpapers" \
        "${DESTDIR}/opt/kf6/etc/xdg/autostart"
    cp -af "${DESTDIR}${PREFIX}/${LNF_REL}/." "${DESTDIR}/opt/kf6/${LNF_REL}/"
    cp -af "${DESTDIR}${PREFIX}/${GLASS_REL}/." "${DESTDIR}/opt/kf6/${GLASS_REL}/"
    [ -f "${DESTDIR}${PREFIX}/share/color-schemes/SealArctic.colors" ] && \
        cp -f "${DESTDIR}${PREFIX}/share/color-schemes/SealArctic.colors" "${DESTDIR}/opt/kf6/share/color-schemes/SealArctic.colors"
    [ -d "${DESTDIR}${PREFIX}/share/wallpapers/SealLinux" ] && \
        cp -af "${DESTDIR}${PREFIX}/share/wallpapers/SealLinux" "${DESTDIR}/opt/kf6/share/wallpapers/"
    [ -f "${DESTDIR}/etc/xdg/autostart/seal-rice-setup.desktop" ] && \
        cp -f "${DESTDIR}/etc/xdg/autostart/seal-rice-setup.desktop" "${DESTDIR}/opt/kf6/etc/xdg/autostart/seal-rice-setup.desktop"
fi

# Ensure systemd user session (plasmashell, kickoff launcher, dock, portals) sees /opt/kf6 & /opt/qt6 cleanly
install -vdm755 "${DESTDIR}/etc/systemd/user.conf.d"
cat > "${DESTDIR}/etc/systemd/user.conf.d/10-seal-env.conf" << 'EOF'
[Manager]
DefaultEnvironment="PATH=/usr/local/bin:/usr/bin:/bin:/opt/kf6/bin:/opt/qt6/bin:/opt/rustc/bin" "XDG_DATA_DIRS=/opt/kf6/share:/usr/local/share:/usr/share" "XDG_CONFIG_DIRS=/opt/kf6/etc/xdg:/etc/xdg" "QT_PLUGIN_PATH=/opt/kf6/lib/plugins:/opt/kf6/lib/plugins/kcms:/usr/lib/plugins:/opt/qt6/plugins" "QML2_IMPORT_PATH=/opt/kf6/lib/qml:/opt/qt6/qml"
EOF

# Symlink key KF6 desktop binaries into /usr/local/bin and KF6 systemd user units into /usr/lib/systemd/user
if [ -d "${DESTDIR}/opt/kf6/bin" ]; then
    install -vdm755 "${DESTDIR}/usr/local/bin"
    for _kbin in konsole dolphin kate spectacle systemsettings kioclient krunner kwriteconfig6 qdbus6; do
        if [ -x "${DESTDIR}/opt/kf6/bin/${_kbin}" ]; then
            ln -sfn "/opt/kf6/bin/${_kbin}" "${DESTDIR}/usr/local/bin/${_kbin}"
        fi
    done
fi
if [ -d "${DESTDIR}/opt/kf6/lib/systemd/user" ]; then
    install -vdm755 "${DESTDIR}/usr/lib/systemd/user"
    for _u in "${DESTDIR}/opt/kf6/lib/systemd/user"/*; do
        [ -e "${_u}" ] || continue
        _ub="$(basename "${_u}")"
        [ -e "${DESTDIR}/usr/lib/systemd/user/${_ub}" ] || ln -sfn "/opt/kf6/lib/systemd/user/${_ub}" "${DESTDIR}/usr/lib/systemd/user/${_ub}"
    done
fi

# 5. OS metadata, login banner, and KDE System Settings -> "About This System"
install -vm644 "${SCRIPT_DIR}/os-release" "${DESTDIR}/etc/os-release"
install -vm644 "${SCRIPT_DIR}/seal-ascii.txt" "${DESTDIR}${PREFIX}/share/seal/seal-ascii.txt"
install -vm644 "${SCRIPT_DIR}/seal-ascii.txt" "${DESTDIR}/etc/motd"
printf 'Seal Linux 1.0 (LFS + Modern KDE Plasma 6 + Rust) \\n \\l\n\n' > "${DESTDIR}/etc/issue"

cat > "${DESTDIR}/etc/xdg/kcm-about-distrorc" << EOF
[General]
LogoPath=${PREFIX}/share/pixmaps/seal-logo.png
Website=https://github.com/fguy06790-code/RUST-LFS
Variant=LFS + Lightweight KDE Plasma + Papirus-Dark + Rust (seal)
EOF
chmod 644 "${DESTDIR}/etc/xdg/kcm-about-distrorc"

# System-wide default KDE LookAndFeel, Inter/JetBrains fonts, Bibata cursors, Papirus-Dark icons, SealArctic dark colors, & Chrome
cat > "${DESTDIR}/etc/xdg/kdeglobals" << EOF
[KDE]
LookAndFeelPackage=org.kde.seal.arctic
widgetStyle=Breeze
AnimationDurationFactor=0.5

[Icons]
Theme=Papirus-Dark

[General]
ColorScheme=SealArctic
AccentColor=56,189,248
BrowserApplication=google-chrome.desktop
TerminalApplication=konsole
TerminalService=org.kde.konsole.desktop
font=Inter,10,-1,5,400,0,0,0,0,0,0,0,0,0,0,1
fixed=JetBrains Mono,10,-1,5,400,0,0,0,0,0,0,0,0,0,0,1
smallestReadableFont=Inter,8.5,-1,5,400,0,0,0,0,0,0,0,0,0,0,1
toolBarFont=Inter,10,-1,5,400,0,0,0,0,0,0,0,0,0,0,1
menuFont=Inter,10,-1,5,400,0,0,0,0,0,0,0,0,0,0,1

[WM]
activeFont=Inter,10,-1,5,600,0,0,0,0,0,0,0,0,0,0,1
EOF
chmod 644 "${DESTDIR}/etc/xdg/kdeglobals"

cat > "${DESTDIR}/etc/xdg/kcminputrc" << 'EOF'
[Mouse]
cursorTheme=Bibata-Modern-Ice
cursorSize=24
EOF
chmod 644 "${DESTDIR}/etc/xdg/kcminputrc"

cat > "${DESTDIR}/etc/xdg/breezerc" << 'EOF'
[Common]
OutlineIntensity=OutlineMedium
ShadowSize=ShadowLarge
ShadowStrength=180

[Style]
MenuOpacity=88

[Windeco]
DrawBackgroundGradient=false
DrawBorderOnMaximizedWindows=false
EOF
chmod 644 "${DESTDIR}/etc/xdg/breezerc"

cat > "${DESTDIR}/etc/xdg/plasmarc" << 'EOF'
[Theme]
name=SealGlass
EOF
cat > "${DESTDIR}/etc/xdg/kwinrc" << 'EOF'
[Plugins]
blurEnabled=true
contrastEnabled=true
scaleEnabled=true
slidingpopupsEnabled=true
translucencyEnabled=true
magiclampEnabled=true

[Effect-blur]
BlurStrength=11
NoiseStrength=2

[org.kde.kdecoration2]
ButtonsOnLeft=XIA
ButtonsOnRight=M
BorderSize=None
EOF

cat > "${DESTDIR}/etc/xdg/kscreenlockerrc" << EOF
[Greeter]
WallpaperPlugin=org.kde.image

[Greeter][Wallpaper][org.kde.image][General]
Image=file://${_wp_file:-/usr/share/wallpapers/SealLinux/contents/images/1920x1080.jpg}
FillMode=2
EOF

# Pre-create standard XDG user folders so Dolphin immediately shows Arctic Cyan Papirus folders
cat > "${DESTDIR}/etc/skel/.config/user-dirs.dirs" << 'EOF'
XDG_DESKTOP_DIR="$HOME/Desktop"
XDG_DOWNLOAD_DIR="$HOME/Downloads"
XDG_TEMPLATES_DIR="$HOME/Templates"
XDG_PUBLICSHARE_DIR="$HOME/Public"
XDG_DOCUMENTS_DIR="$HOME/Documents"
XDG_MUSIC_DIR="$HOME/Music"
XDG_PICTURES_DIR="$HOME/Pictures"
XDG_VIDEOS_DIR="$HOME/Videos"
EOF
for _udir in Desktop Documents Downloads Music Pictures Videos Projects; do
    install -vdm755 "${DESTDIR}/etc/skel/${_udir}"
    if [ -d "${DESTDIR}/home/seal" ]; then
        install -vdm755 "${DESTDIR}/home/seal/${_udir}"
    fi
done

# Pre-populate Kickoff Menu Launcher Favorites so opening the launcher looks rich & complete
cat > "${DESTDIR}/etc/xdg/kactivitymanagerd-statsrc" << 'EOF'
[Favorites-org.kde.plasma.kickoff.favorites.instance-1-default]
ordering=applications:google-chrome.desktop,applications:org.kde.dolphin.desktop,applications:org.kde.konsole.desktop,applications:seal-store.desktop,applications:seal-settings.desktop,applications:systemsettings.desktop,applications:org.kde.kate.desktop,applications:org.kde.spectacle.desktop,applications:sealinstall.desktop
EOF
# Suppress KDE Welcome Center wizard popup on first login so desktop opens cleanly
cat > "${DESTDIR}/etc/xdg/plasma-welcomerc" << 'EOF'
[General]
LastSeenVersion=6.7.4
ShouldShow=false
EOF
cat > "${DESTDIR}/etc/xdg/autostart/org.kde.plasma-welcome.desktop" << 'EOF'
[Desktop Entry]
Type=Application
Name=Welcome Center
Hidden=true
EOF

install -vdm755 "${DESTDIR}/etc/skel/.config" "${DESTDIR}/etc/skel/.config/autostart"
cp -f "${DESTDIR}/etc/xdg/kactivitymanagerd-statsrc" "${DESTDIR}/etc/skel/.config/kactivitymanagerd-statsrc"
cp -f "${DESTDIR}/etc/xdg/plasma-welcomerc" "${DESTDIR}/etc/skel/.config/plasma-welcomerc"
cp -f "${DESTDIR}/etc/xdg/autostart/org.kde.plasma-welcome.desktop" "${DESTDIR}/etc/skel/.config/autostart/org.kde.plasma-welcome.desktop"

if [ -d "${DESTDIR}/opt/kf6/etc/xdg" ]; then
    for _rc in kdeglobals kcminputrc breezerc plasmarc kwinrc kscreenlockerrc kactivitymanagerd-statsrc plasma-welcomerc; do
        cp -f "${DESTDIR}/etc/xdg/${_rc}" "${DESTDIR}/opt/kf6/etc/xdg/${_rc}"
    done
    rm -f "${DESTDIR}/opt/kf6/etc/xdg/autostart/org.kde.plasma-welcome.desktop"
fi

if [ -z "${DESTDIR}" ] && command -v gtk-update-icon-cache >/dev/null 2>&1; then
    gtk-update-icon-cache -f -t "${PREFIX}/share/icons/hicolor" >/dev/null 2>&1 || true
fi

echo "==> Seal Linux branding, neofetch logo, & KDE Plasma rice installed."
__LFS_AIO_EOF__
    chmod 755 "${_ees_dst}/branding/install-branding.sh"
    mkdir -p "${_ees_dst}/lfs-plasma/lib"
    cat > "${_ees_dst}/lfs-plasma/lib/env.sh" << '__LFS_AIO_EOF__'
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
__LFS_AIO_EOF__
    chmod 755 "${_ees_dst}/lfs-plasma/lib/env.sh"
    mkdir -p "${_ees_dst}/lfs-plasma"
    cat > "${_ees_dst}/lfs-plasma/05-make-image.sh" << '__LFS_AIO_EOF__'
#!/bin/sh
# Stage 05: Turn a built $LFS + KDE Plasma 6 rootfs into a bootable UEFI disk image
# (.img / .qcow2 / .vdi / .vmdk) or Live UEFI ISO (.iso) for QEMU, VirtualBox,
# VMware, or flashing to a USB drive.
#
# Usage:
#   sudo LFS=/mnt/lfs ./05-make-image.sh --format raw --out seal-linux.img --size 20G
#   sudo LFS=/mnt/lfs ./05-make-image.sh --format qcow2 --out seal-linux.qcow2 --size 20G
#   sudo LFS=/mnt/lfs ./05-make-image.sh --format vdi --out seal-linux.vdi --size 20G
#   sudo LFS=/mnt/lfs ./05-make-image.sh --format iso --out seal-linux.iso

set -eu

SCRIPT_DIR="$(cd "$(dirname "$0")" && pwd)"
# shellcheck source=lib/env.sh
. "${SCRIPT_DIR}/lib/env.sh"

IMG_FORMAT="${IMG_FORMAT:-raw}"       # raw | qcow2 | vdi | vmdk | iso
IMG_SIZE="${IMG_SIZE:-20G}"
IMG_OUT="${IMG_OUT:-seal-linux-0.1.0-x86_64.img}"
IMG_HOSTNAME="${IMG_HOSTNAME:-seal-linux}"

usage() {
    cat << 'EOF'
05-make-image.sh — Package $LFS into a bootable Seal Linux image

OPTIONS:
    --lfs <path>         Built LFS rootfs directory (default: /mnt/lfs)
    --format <fmt>       Output format: raw (default), qcow2, vdi, vmdk, or iso
    --size <size>        Disk image size for raw/qcow2/vdi/vmdk (default: 20G)
    --out <path>         Output image path (default: seal-linux-0.1.0-x86_64.<ext>)
    --hostname <name>    System hostname written to /etc/hostname (default: seal-linux)
    --dry-run            Print all steps without creating disk/loop devices
    -h, --help           Show this help
EOF
}

OUT_SET=0
while [ $# -gt 0 ]; do
    case "$1" in
        --lfs)      LFS="${2:?--lfs requires a path}"; shift 2 ;;
        --format)   IMG_FORMAT="${2:?--format requires a format}"; shift 2 ;;
        --size)     IMG_SIZE="${2:?--size requires a size}"; shift 2 ;;
        --out)      IMG_OUT="${2:?--out requires a path}"; OUT_SET=1; shift 2 ;;
        --hostname) IMG_HOSTNAME="${2:?--hostname requires a name}"; shift 2 ;;
        --dry-run)  DRY_RUN=1; shift ;;
        -h|--help)  usage; exit 0 ;;
        *)          die "unknown option: $1 (try --help)" ;;
    esac
done

case "${IMG_FORMAT}" in
    raw|qcow2|vdi|vmdk|iso) ;;
    *) die "invalid --format '${IMG_FORMAT}' (expected raw, qcow2, vdi, vmdk, or iso)" ;;
esac

if [ "${OUT_SET}" = "0" ]; then
    case "${IMG_FORMAT}" in
        raw)   IMG_OUT="seal-linux-0.1.0-x86_64.img" ;;
        qcow2) IMG_OUT="seal-linux-0.1.0-x86_64.qcow2" ;;
        vdi)   IMG_OUT="seal-linux-0.1.0-x86_64.vdi" ;;
        vmdk)  IMG_OUT="seal-linux-0.1.0-x86_64.vmdk" ;;
        iso)   IMG_OUT="seal-linux-0.1.0-x86_64.iso" ;;
    esac
fi

require_root

if [ "${DRY_RUN}" != "1" ] && [ ! -d "${LFS}/usr" ]; then
    die "LFS rootfs not found at ${LFS}/usr; complete the LFS build before creating an image."
fi

LOOP_DEV=""
IMG_MNT=""
RAW_TMP=""

cleanup_img() {
    [ "${DRY_RUN}" = "1" ] && return 0
    if [ -n "${IMG_MNT}" ] && [ -d "${IMG_MNT}" ]; then
        for sub in dev/pts dev proc sys run boot/efi ""; do
            _mp="${IMG_MNT}/${sub}"
            _mp="${_mp%/}"
            mountpoint -q "${_mp}" 2>/dev/null && umount -l "${_mp}" || true
        done
        rmdir "${IMG_MNT}" 2>/dev/null || true
    fi
    if [ -n "${LOOP_DEV}" ]; then
        losetup -d "${LOOP_DEV}" 2>/dev/null || true
    fi
    if [ -n "${RAW_TMP}" ] && [ -f "${RAW_TMP}" ]; then
        rm -f "${RAW_TMP}"
    fi
}

trap cleanup_img EXIT INT TERM

make_bootable_disk() {
    _raw_target="$1"
    log "Creating GPT UEFI disk image (${IMG_SIZE}) -> ${_raw_target}"
    run_cmd truncate -s "${IMG_SIZE}" "${_raw_target}"
    run_cmd parted -s "${_raw_target}" mklabel gpt
    run_cmd parted -s "${_raw_target}" mkpart ESP fat32 1MiB 513MiB
    run_cmd parted -s "${_raw_target}" set 1 esp on
    run_cmd parted -s "${_raw_target}" mkpart SEALROOT ext4 513MiB 100%

    if [ "${DRY_RUN}" = "1" ]; then
        printf '[dry-run] losetup --find --show --partscan %s\n' "${_raw_target}"
        printf '[dry-run] mkfs.vfat -F32 -n SEALEFI <loop>p1 && mkfs.ext4 -L SEALROOT <loop>p2\n'
        printf '[dry-run] rsync -aHAX --numeric-ids (excluding /sources, /blfs_root, virtual fs) %s/ -> <img_mnt>/\n' "${LFS}"
        printf '[dry-run] write /etc/fstab (UUIDs), /etc/hostname (%s), /boot/grub/grub.cfg\n' "${IMG_HOSTNAME}"
        printf '[dry-run] chroot <img_mnt>: grub-install --target=x86_64-efi --efi-directory=/boot/efi --removable --no-nvram\n'
        printf '[dry-run] unmount & detach loop device\n'
        return 0
    fi

    for _cmd in parted losetup mkfs.vfat mkfs.ext4 rsync blkid; do
        command -v "${_cmd}" >/dev/null 2>&1 || die "required image tool '${_cmd}' not found in PATH"
    done

    LOOP_DEV="$(losetup --find --show --partscan "${_raw_target}")"
    [ -b "${LOOP_DEV}p1" ] && [ -b "${LOOP_DEV}p2" ] || die "loop partitions ${LOOP_DEV}p{1,2} did not appear"

    mkfs.vfat -F32 -n SEALEFI "${LOOP_DEV}p1"
    mkfs.ext4 -F -L SEALROOT "${LOOP_DEV}p2"

    EFI_UUID="$(blkid -s UUID -o value "${LOOP_DEV}p1")"
    ROOT_UUID="$(blkid -s UUID -o value "${LOOP_DEV}p2")"

    IMG_MNT="$(mktemp -d /tmp/seal-img-mnt.XXXXXX)"
    mount "${LOOP_DEV}p2" "${IMG_MNT}"
    mkdir -p "${IMG_MNT}/boot/efi"
    mount "${LOOP_DEV}p1" "${IMG_MNT}/boot/efi"

    log "Copying Seal Linux rootfs from ${LFS} -> ${IMG_MNT} (excluding build caches & virtual filesystems)..."
    rsync -aHAX --numeric-ids \
        --exclude='/dev/*' --exclude='/proc/*' --exclude='/sys/*' \
        --exclude='/run/*' --exclude='/tmp/*' --exclude='/sources/*' \
        --exclude='/blfs_root/*' --exclude='/jhalfs/*' --exclude='/var/tmp/*' \
        "${LFS}/" "${IMG_MNT}/"

    mkdir -p "${IMG_MNT}/dev" "${IMG_MNT}/proc" "${IMG_MNT}/sys" "${IMG_MNT}/run" "${IMG_MNT}/tmp"
    chmod 1777 "${IMG_MNT}/tmp"

    printf '%s\n' "${IMG_HOSTNAME}" > "${IMG_MNT}/etc/hostname"
    cat > "${IMG_MNT}/etc/fstab" << EOF
# Seal Linux /etc/fstab (generated by 05-make-image.sh)
UUID=${ROOT_UUID}  /          ext4  defaults,noatime  0 1
UUID=${EFI_UUID}   /boot/efi  vfat  umask=0077        0 2
EOF

    # Locate installed kernel image inside /boot
    _vmlinuz="$(ls -1 "${IMG_MNT}"/boot/vmlinuz* 2>/dev/null | head -n1 || true)"
    if [ -z "${_vmlinuz}" ]; then
        warn "No /boot/vmlinuz* kernel found inside ${IMG_MNT}/boot."
        warn "Compile and install your Linux kernel in ${LFS}/usr/src/linux before booting this image."
        _vmlinuz_rel="/boot/vmlinuz-seal-linux"
    else
        _vmlinuz_rel="/boot/$(basename "${_vmlinuz}")"
    fi

    mkdir -p "${IMG_MNT}/boot/grub"
    cat > "${IMG_MNT}/boot/grub/grub.cfg" << EOF
set default=0
set timeout=5

menuentry "Seal Linux 0.1.0 (KDE Plasma 6)" {
    search --no-floppy --fs-uuid --set=root ${ROOT_UUID}
    linux ${_vmlinuz_rel} root=UUID=${ROOT_UUID} rw quiet splash
}

menuentry "Seal Linux 0.1.0 (Recovery / Verbose Console)" {
    search --no-floppy --fs-uuid --set=root ${ROOT_UUID}
    linux ${_vmlinuz_rel} root=UUID=${ROOT_UUID} rw
}
EOF

    # Install removable UEFI GRUB bootloader (/boot/efi/EFI/BOOT/BOOTX64.EFI)
    mount --bind /dev "${IMG_MNT}/dev"
    mount -t proc proc "${IMG_MNT}/proc"
    mount -t sysfs sysfs "${IMG_MNT}/sys"
    mount -t tmpfs tmpfs "${IMG_MNT}/run"

    if chroot "${IMG_MNT}" /bin/sh -c 'command -v grub-install >/dev/null 2>&1'; then
        log "Installing UEFI GRUB bootloader into /boot/efi/EFI/BOOT/BOOTX64.EFI..."
        chroot "${IMG_MNT}" grub-install \
            --target=x86_64-efi \
            --efi-directory=/boot/efi \
            --boot-directory=/boot \
            --removable \
            --no-nvram
    else
        warn "grub-install not found inside chroot; install GRUB (UEFI) into /boot/efi to make the image bootable."
    fi

    sync
    cleanup_img
    LOOP_DEV=""
    IMG_MNT=""
}

build_live_initrd() {
    _out_initrd="$1"
    log "Generating minimal Live ISO initramfs (SquashFS + OverlayFS) -> ${_out_initrd}"
    _ir="$(mktemp -d /tmp/seal-initrd.XXXXXX)"
    mkdir -p "${_ir}/bin" "${_ir}/sbin" "${_ir}/lib" "${_ir}/lib64" "${_ir}/proc" "${_ir}/sys" "${_ir}/dev" "${_ir}/run" "${_ir}/mnt/cdrom" "${_ir}/mnt/ro" "${_ir}/mnt/rw" "${_ir}/mnt/newroot"

    _copy_bin_and_libs() {
        _bpath="$1"
        [ -e "${LFS}${_bpath}" ] || return 0
        _real="$(readlink -f "${LFS}${_bpath}")"
        cp -a "${_real}" "${_ir}/bin/$(basename "${_bpath}")"
        (chroot "${LFS}" ldd "${_bpath}" 2>/dev/null || ldd "${_real}" 2>/dev/null || true) | \
            awk '{for(i=1;i<=NF;i++) if($i ~ /^\//) print $i}' | while read -r _lib; do
            if [ -e "${LFS}${_lib}" ]; then
                _dst="${_ir}${_lib}"
                mkdir -p "$(dirname "${_dst}")"
                [ -e "${_dst}" ] || cp -a "$(readlink -f "${LFS}${_lib}")" "${_dst}"
            fi
        done
    }

    for _bin in /usr/bin/bash /usr/bin/mount /usr/bin/umount /usr/bin/mkdir /usr/bin/sleep /usr/bin/cat /usr/bin/ls /usr/bin/grep /usr/bin/sed /usr/bin/cp /usr/bin/rm /usr/sbin/blkid /usr/sbin/losetup /usr/sbin/switch_root /usr/bin/blkid /usr/bin/losetup /usr/bin/switch_root; do
        _copy_bin_and_libs "${_bin}"
    done
    ln -sf bash "${_ir}/bin/sh"
    [ -e "${LFS}/lib64/ld-linux-x86-64.so.2" ] && cp -a "$(readlink -f "${LFS}/lib64/ld-linux-x86-64.so.2")" "${_ir}/lib64/ld-linux-x86-64.so.2"

    cat > "${_ir}/init" << 'INIT_EOF'
#!/bin/sh
export PATH=/bin:/sbin
mount -t proc proc /proc
mount -t sysfs sysfs /sys
mount -t devtmpfs devtmpfs /dev
mkdir -p /mnt/cdrom /mnt/iso /mnt/toram /mnt/ro /mnt/rw /mnt/newroot

CMDLINE="$(cat /proc/cmdline 2>/dev/null || true)"
TORAM=0
ISO_SCAN=""
for _tok in ${CMDLINE}; do
    case "${_tok}" in
        toram|seal.toram=1) TORAM=1 ;;
        iso-scan/filename=*|findiso=*) ISO_SCAN="${_tok#*=}" ;;
    esac
done

echo "==> Seal Linux Universal Live Initramfs: scanning boot media (DVD / USB / NVMe / VirtIO / Hyper-V / Ventoy / Rufus)..."
SQFS=""

probe_live_source() {
    # 1) Fast path: volume label SEAL_LINUX
    _lbl="$(blkid -L SEAL_LINUX 2>/dev/null || true)"
    if [ -n "${_lbl}" ] && mount -o ro "${_lbl}" /mnt/cdrom 2>/dev/null; then
        if [ -f /mnt/cdrom/live/filesystem.squashfs ]; then
            SQFS="/mnt/cdrom/live/filesystem.squashfs"
            return 0
        fi
        umount /mnt/cdrom 2>/dev/null || true
    fi

    # 2) Universal block-device & mapper scan (handles Rufus custom labels, Ventoy dm-*, USB-UAS, SD/eMMC, NVMe, SATA, VirtIO, Hyper-V)
    _devs=""
    for _d in /dev/mapper/* /dev/sr* /dev/sd* /dev/vd* /dev/nvme*n* /dev/mmcblk*; do
        [ -b "${_d}" ] || continue
        case "${_d}" in
            /dev/mapper/control) continue ;;
        esac
        _devs="${_devs} ${_d}"
    done

    for _cand in ${_devs}; do
        mount -o ro "${_cand}" /mnt/cdrom 2>/dev/null || continue
        if [ -f /mnt/cdrom/live/filesystem.squashfs ]; then
            echo "==> Found Seal Linux Live media on ${_cand}"
            SQFS="/mnt/cdrom/live/filesystem.squashfs"
            return 0
        fi
        # Check loopback ISO boot (Ventoy / SuperGRUB2 / ISO-on-USB)
        for _iso_rel in "${ISO_SCAN#/}" "seal-linux-1.0-lfs-x86_64.iso" "seal-linux.iso"; do
            [ -n "${_iso_rel}" ] || continue
            if [ -f "/mnt/cdrom/${_iso_rel}" ] && mount -o loop,ro "/mnt/cdrom/${_iso_rel}" /mnt/iso 2>/dev/null; then
                if [ -f /mnt/iso/live/filesystem.squashfs ]; then
                    echo "==> Found Seal Linux loopback ISO (${_iso_rel}) on ${_cand}"
                    SQFS="/mnt/iso/live/filesystem.squashfs"
                    return 0
                fi
                umount /mnt/iso 2>/dev/null || true
            fi
        done
        umount /mnt/cdrom 2>/dev/null || true
    done
    return 1
}

for _attempt in 1 2 3 4 5 6 7 8 9 10 11 12 13 14 15; do
    if probe_live_source; then
        break
    fi
    sleep 1
done

if [ -z "${SQFS}" ]; then
    echo "ERROR: Could not locate Seal Linux live filesystem.squashfs! Dropping to rescue shell."
    exec /bin/sh
fi

if [ "${TORAM}" = "1" ]; then
    echo "==> Copying Seal Linux SquashFS into RAM (toram)..."
    mount -t tmpfs -o size=80% tmpfs /mnt/toram
    cp -f "${SQFS}" /mnt/toram/filesystem.squashfs
    SQFS="/mnt/toram/filesystem.squashfs"
    umount /mnt/iso 2>/dev/null || true
    umount /mnt/cdrom 2>/dev/null || true
fi

mount -t squashfs -o loop,ro "${SQFS}" /mnt/ro
mount -t tmpfs -o size=75% tmpfs /mnt/rw
mkdir -p /mnt/rw/upper /mnt/rw/work
mount -t overlay overlay -o lowerdir=/mnt/ro,upperdir=/mnt/rw/upper,workdir=/mnt/rw/work /mnt/newroot

mkdir -p /mnt/newroot/dev /mnt/newroot/proc /mnt/newroot/sys /mnt/newroot/run /mnt/newroot/tmp
chmod 1777 /mnt/newroot/tmp
# Sanitize placeholder jhalfs EDITME fstab in live overlay so systemd never hangs waiting on nonexistent devices
if [ -f /mnt/newroot/etc/fstab ] && grep -q 'EDITME' /mnt/newroot/etc/fstab 2>/dev/null; then
    printf '# Seal Linux Live fstab\ntmpfs /tmp tmpfs defaults,nosuid,nodev 0 0\n' > /mnt/newroot/etc/fstab
fi
mount --move /dev /mnt/newroot/dev
mount --move /proc /mnt/newroot/proc
mount --move /sys /mnt/newroot/sys
exec switch_root /mnt/newroot /sbin/init
INIT_EOF
    chmod 755 "${_ir}/init"
    (cd "${_ir}" && find . -print0 | cpio --null -ov --format=newc 2>/dev/null | gzip -9 > "${_out_initrd}")
    rm -rf "${_ir}"
}

make_live_iso() {
    log "Building bootable UEFI Live ISO -> ${IMG_OUT}"
    if [ "${DRY_RUN}" = "1" ]; then
        printf '[dry-run] mksquashfs %s <iso_stage>/live/filesystem.squashfs -comp zstd -Xcompression-level 19 -e sources blfs_root jhalfs dev proc sys run tmp\n' "${LFS}"
        printf '[dry-run] copy /boot/vmlinuz* & generate live initrd.img -> <iso_stage>/boot/ and write grub.cfg\n'
        printf '[dry-run] grub-mkrescue -o %s <iso_stage>\n' "${IMG_OUT}"
        return 0
    fi

    for _cmd in mksquashfs grub-mkrescue xorriso cpio gzip; do
        command -v "${_cmd}" >/dev/null 2>&1 || die "required ISO tool '${_cmd}' not found (install squashfs-tools, grub-pc-bin/grub-efi-amd64-bin, xorriso, cpio)"
    done

    _iso_dir="$(mktemp -d /tmp/seal-iso.XXXXXX)"
    mkdir -p "${_iso_dir}/live" "${_iso_dir}/boot/grub"
    mksquashfs "${LFS}" "${_iso_dir}/live/filesystem.squashfs" \
        -comp zstd -Xcompression-level 19 -noappend \
        -e sources blfs_root jhalfs dev proc sys run tmp var/tmp

    _vmlinuz="$(ls -1 "${LFS}"/boot/vmlinuz* 2>/dev/null | head -n1 || true)"
    [ -n "${_vmlinuz}" ] || die "No kernel /boot/vmlinuz* found in ${LFS}/boot; build the kernel first."
    cp -v "${_vmlinuz}" "${_iso_dir}/boot/vmlinuz"
    _initrd="$(ls -1 "${LFS}"/boot/initr* 2>/dev/null | head -n1 || true)"
    if [ -n "${_initrd}" ]; then
        cp -v "${_initrd}" "${_iso_dir}/boot/initrd.img"
    else
        build_live_initrd "${_iso_dir}/boot/initrd.img"
    fi

    cat > "${_iso_dir}/boot/grub/grub.cfg" << 'EOF'
set default=0
set timeout=5
insmod all_video
insmod gfxterm
set gfxmode=1280x800x32,1920x1080x32,1024x768x32,auto
set gfxpayload=keep
terminal_output gfxterm
set menu_color_normal=cyan/black
set menu_color_highlight=black/cyan

menuentry "Seal Linux 1.0 Live (KDE Plasma 6 — Modern Desktop)" {
    linux /boot/vmlinuz root=live:CDLABEL=SEAL_LINUX rw
    initrd /boot/initrd.img
}

menuentry "Seal Linux 1.0 Live (Safe Graphics / Universal Fallback)" {
    linux /boot/vmlinuz root=live:CDLABEL=SEAL_LINUX rw nomodeset
    initrd /boot/initrd.img
}

menuentry "Seal Linux 1.0 Live (Copy OS to RAM — Unplug USB After Boot)" {
    linux /boot/vmlinuz root=live:CDLABEL=SEAL_LINUX rw toram
    initrd /boot/initrd.img
}
EOF

    grub-mkrescue -o "${IMG_OUT}" "${_iso_dir}" -- -volid SEAL_LINUX
    rm -rf "${_iso_dir}"
}

case "${IMG_FORMAT}" in
    raw)
        make_bootable_disk "${IMG_OUT}"
        ;;
    qcow2|vdi|vmdk)
        RAW_TMP="${IMG_OUT}.raw.tmp"
        make_bootable_disk "${RAW_TMP}"
        log "Converting raw disk image -> ${IMG_FORMAT} (${IMG_OUT}) via qemu-img..."
        if [ "${DRY_RUN}" = "1" ]; then
            printf '[dry-run] qemu-img convert -p -f raw -O %s %s %s && rm -f %s\n' \
                "${IMG_FORMAT}" "${RAW_TMP}" "${IMG_OUT}" "${RAW_TMP}"
        else
            command -v qemu-img >/dev/null 2>&1 || die "qemu-img not found (install qemu-utils)"
            qemu-img convert -p -f raw -O "${IMG_FORMAT}" "${RAW_TMP}" "${IMG_OUT}"
            rm -f "${RAW_TMP}"
            RAW_TMP=""
        fi
        ;;
    iso)
        make_live_iso
        ;;
esac

log "Image created: ${IMG_OUT} (format=${IMG_FORMAT})"
case "${IMG_FORMAT}" in
    raw)
        log "Boot in QEMU: qemu-system-x86_64 -enable-kvm -m 4G -smp 4 -bios /usr/share/OVMF/OVMF_CODE.fd -drive file=${IMG_OUT},format=raw"
        log "Or flash to USB: sudo dd if=${IMG_OUT} of=/dev/sdX bs=4M status=progress conv=fsync"
        ;;
    qcow2)
        log "Boot in QEMU: qemu-system-x86_64 -enable-kvm -m 4G -smp 4 -bios /usr/share/OVMF/OVMF_CODE.fd -drive file=${IMG_OUT},format=qcow2"
        ;;
    vdi)
        log "Attach ${IMG_OUT} in VirtualBox (Enable EFI in System -> Motherboard) and boot."
        ;;
    vmdk)
        log "Attach ${IMG_OUT} in VMware Workstation (UEFI firmware) and boot."
        ;;
    iso)
        log "Boot in QEMU: qemu-system-x86_64 -enable-kvm -m 4G -smp 4 -bios /usr/share/OVMF/OVMF_CODE.fd -cdrom ${IMG_OUT}"
        ;;
esac
__LFS_AIO_EOF__
    chmod 755 "${_ees_dst}/lfs-plasma/05-make-image.sh"
}

# =============================================================================
# MAIN PIPELINE DISPATCH
# =============================================================================
trap unmount_vkfs EXIT INT TERM

log "LFS=${LFS} INIT=${LFS_INIT} JOBS=${JOBS} SEAL=${WITH_SEAL} RUST_LFS=${WITH_RUST_LFS} PELOADER=${WITH_PELOADER} GUI=${WITH_PELOADER_GUI} MAKE_IMAGE=${MAKE_IMAGE:-none} LOOP_BUILD=${LOOP_BUILD_IMG:-none} LIVE=${LIVE_HOST} DRY_RUN=${DRY_RUN}"

setup_loop_build_disk

run_stage() {
    case "$1" in
        host)     stage_host ;;
        fetch)    stage_fetch ;;
        lfs)      stage_lfs ;;
        deps)     stage_deps ;;
        plasma)   stage_plasma ;;
        seal)     stage_seal ;;
        rust)     stage_rust ;;
        peloader) stage_peloader ;;
        image)    stage_image ;;
        *)        die "unknown stage '$1' (expected host, fetch, lfs, deps, plasma, seal, rust, peloader, or image)" ;;
    esac
}

if [ -n "${ONLY_STAGE}" ]; then
    run_stage "${ONLY_STAGE}"
else
    for _st in host fetch lfs deps plasma seal rust peloader; do
        run_stage "${_st}"
    done
    if [ -n "${MAKE_IMAGE}" ]; then
        run_stage image
    fi
fi

log "All requested stages finished."
