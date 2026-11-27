#!/usr/bin/env python3
"""
Generates a single, 100% self-contained plaintext shell script:
  build-lfs-plasma-all-in-one.sh

Combines:
  - Stage 00: Host dependency installation (apt/dnf/pacman/zypper) + LFS version check
  - Stage 01: Official LFS wget-list/md5sums + jhalfs + BLFS XML fetch
  - Stage 02: Base LFS build (Chapters 4-8 via jhalfs) + VKFS mounts
  - Stage 03: BLFS KDE Plasma 6 dependency layers 1-4 (strictly dependencies first!)
  - Stage 04: KDE Frameworks 6 (KF6) + KDE Plasma 6 + SDDM + core KDE apps
  - Stage 05: Rust-heavy LFS userspace (uutils-coreutils, findutils, diffutils, sudo-rs, ntpd-rs, optional modern-cli) + CONFIG_RUST kernel helper
  - Stage 06: Embedded Rust PE32+ loader (`peloader` + `peloader-gui` X11 plugin + binfmt_misc + .desktop + test .exe generator)
"""

import os
import stat
import sys

ROOT = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))
OUT_PATH = os.path.join(ROOT, "build-lfs-plasma-all-in-one.sh")
DELIM = "__LFS_AIO_EOF__"

EMBED_FILES = [
    ("seal/Cargo.toml", "seal/Cargo.toml", 0o644),
    ("seal/src/main.rs", "seal/src/main.rs", 0o644),
    ("seal/src/meta.rs", "seal/src/meta.rs", 0o644),
    ("seal/src/db.rs", "seal/src/db.rs", 0o644),
    ("seal/src/archive.rs", "seal/src/archive.rs", 0o644),
    ("seal/src/recipe.rs", "seal/src/recipe.rs", 0o644),
    ("seal/src/sha256.rs", "seal/src/sha256.rs", 0o644),
    ("seal/recipes/seal/Sealfile", "seal/recipes/seal/Sealfile", 0o644),
    ("seal/recipes/sealinstall/Sealfile", "seal/recipes/sealinstall/Sealfile", 0o644),
    ("seal/recipes/sealflash/Sealfile", "seal/recipes/sealflash/Sealfile", 0o644),
    ("seal/recipes/sealboot/Sealfile", "seal/recipes/sealboot/Sealfile", 0o644),
    ("seal/recipes/sealstore/Sealfile", "seal/recipes/sealstore/Sealfile", 0o644),
    ("seal/recipes/sealsettings/Sealfile", "seal/recipes/sealsettings/Sealfile", 0o644),
    ("seal/recipes/libernt-dlls/Sealfile", "seal/recipes/libernt-dlls/Sealfile", 0o644),
    ("seal/recipes/papirus-icon-theme/Sealfile", "seal/recipes/papirus-icon-theme/Sealfile", 0o644),
    ("seal/recipes/modern-desktop/Sealfile", "seal/recipes/modern-desktop/Sealfile", 0o644),
    ("seal/recipes/wifi-firmware/Sealfile", "seal/recipes/wifi-firmware/Sealfile", 0o644),
    ("seal/recipes/google-chrome/Sealfile", "seal/recipes/google-chrome/Sealfile", 0o644),
    ("sealstore/Cargo.toml", "sealstore/Cargo.toml", 0o644),
    ("sealstore/src/main.rs", "sealstore/src/main.rs", 0o644),
    ("sealsettings/Cargo.toml", "sealsettings/Cargo.toml", 0o644),
    ("sealsettings/src/main.rs", "sealsettings/src/main.rs", 0o644),
    ("lfs-pkg/seal-settings.desktop", "lfs-pkg/seal-settings.desktop", 0o644),
    ("lfs-pkg/seal-help.sh", "lfs-pkg/seal-help.sh", 0o755),
    ("lfs-pkg/seal-shell.sh", "lfs-pkg/seal-shell.sh", 0o644),
    ("lfs-pkg/libernt-dlls.sh", "lfs-pkg/libernt-dlls.sh", 0o755),
    ("lfs-pkg/papirus-icons.sh", "lfs-pkg/papirus-icons.sh", 0o755),
    ("lfs-pkg/modern-desktop.sh", "lfs-pkg/modern-desktop.sh", 0o755),
    ("lfs-pkg/xorg-fallback-drivers.sh", "lfs-pkg/xorg-fallback-drivers.sh", 0o755),
    ("lfs-pkg/seal-system-tune.sh", "lfs-pkg/seal-system-tune.sh", 0o755),
    ("lfs-pkg/seal-lightweight.sh", "lfs-pkg/seal-lightweight.sh", 0o755),
    ("lfs-pkg/wifi-firmware.sh", "lfs-pkg/wifi-firmware.sh", 0o755),
    ("lfs-pkg/google-chrome.sh", "lfs-pkg/google-chrome.sh", 0o755),
    ("sealinstall/Cargo.toml", "sealinstall/Cargo.toml", 0o644),
    ("sealinstall/src/main.rs", "sealinstall/src/main.rs", 0o644),
    ("sealinstall/src/config.rs", "sealinstall/src/config.rs", 0o644),
    ("sealinstall/src/ui.rs", "sealinstall/src/ui.rs", 0o644),
    ("sealinstall/src/installer.rs", "sealinstall/src/installer.rs", 0o644),
    ("sealflash/Cargo.toml", "sealflash/Cargo.toml", 0o644),
    ("sealflash/src/main.rs", "sealflash/src/main.rs", 0o644),
    ("sealflash/src/devices.rs", "sealflash/src/devices.rs", 0o644),
    ("sealflash/src/flash.rs", "sealflash/src/flash.rs", 0o644),
    ("sealflash/src/sha256.rs", "sealflash/src/sha256.rs", 0o644),
    ("sealboot/Cargo.toml", "sealboot/Cargo.toml", 0o644),
    ("sealboot/src/main.rs", "sealboot/src/main.rs", 0o644),
    ("sealboot/src/uefi.rs", "sealboot/src/uefi.rs", 0o644),
    ("sealboot/src/fs.rs", "sealboot/src/fs.rs", 0o644),
    ("sealboot/src/config.rs", "sealboot/src/config.rs", 0o644),
    ("sealboot/src/gop.rs", "sealboot/src/gop.rs", 0o644),
    ("sealboot/sealboot.conf.example", "sealboot/sealboot.conf.example", 0o644),
    ("seal/recipes/peloader/Sealfile", "seal/recipes/peloader/Sealfile", 0o644),
    ("seal/recipes/peloader-gui/Sealfile", "seal/recipes/peloader-gui/Sealfile", 0o644),
    ("seal/recipes/uutils-coreutils/Sealfile", "seal/recipes/uutils-coreutils/Sealfile", 0o644),
    ("seal/recipes/sudo-rs/Sealfile", "seal/recipes/sudo-rs/Sealfile", 0o644),
    ("seal/recipes/ntpd-rs/Sealfile", "seal/recipes/ntpd-rs/Sealfile", 0o644),
    ("peloader/Cargo.toml", "peloader/Cargo.toml", 0o644),
    # peloader/src/*.rs is added automatically below (the crate has many modules).
    ("tools/peloader-import-windows-dlls.sh", "tools/peloader-import-windows-dlls.sh", 0o755),
    ("peloader-gui/Cargo.toml", "peloader-gui/Cargo.toml", 0o644),
    ("peloader-gui/src/lib.rs", "peloader-gui/src/lib.rs", 0o644),
    ("peloader-gui/src/x11.rs", "peloader-gui/src/x11.rs", 0o644),
    ("lfs-pkg/peloader-binfmt.conf", "lfs-pkg/peloader-binfmt.conf", 0o644),
    ("lfs-pkg/init.d/peloader-binfmt", "lfs-pkg/init.d/peloader-binfmt", 0o755),
    ("lfs-pkg/peloader.desktop", "lfs-pkg/peloader.desktop", 0o644),
    ("tools/gen_test_pe.py", "tools/gen_test_pe.py", 0o755),
    ("tools/sanitize_blfs_scripts.py", "tools/sanitize_blfs_scripts.py", 0o755),
    ("tools/live_watch.py", "tools/live_watch.py", 0o755),
    ("rust-lfs/kernel/rust-lfs.config", "kernel/rust-lfs.config", 0o644),
    ("rust-lfs/kernel/rust-kernel-lfs.sh", "kernel/rust-kernel-lfs.sh", 0o755),
    ("branding/seal-logo.svg", "branding/seal-logo.svg", 0o644),
    ("branding/seal-wallpaper.svg", "branding/seal-wallpaper.svg", 0o644),
    ("branding/os-release", "branding/os-release", 0o644),
    ("branding/seal-ascii.txt", "branding/seal-ascii.txt", 0o644),
    ("branding/neofetch-seal.ascii", "branding/neofetch-seal.ascii", 0o644),
    ("branding/neofetch.conf", "branding/neofetch.conf", 0o644),
    ("branding/sealfetch.sh", "branding/sealfetch.sh", 0o755),
    ("branding/plasma-rice/metadata.json", "branding/plasma-rice/metadata.json", 0o644),
    ("branding/plasma-rice/defaults", "branding/plasma-rice/defaults", 0o644),
    ("branding/plasma-rice/SealArctic.colors", "branding/plasma-rice/SealArctic.colors", 0o644),
    ("branding/plasma-rice/seal-layout.js", "branding/plasma-rice/seal-layout.js", 0o644),
    ("branding/plasma-rice/apply-seal-rice.sh", "branding/plasma-rice/apply-seal-rice.sh", 0o755),
    ("branding/plasma-rice/seal-rice-setup.desktop", "branding/plasma-rice/seal-rice-setup.desktop", 0o644),
    ("branding/install-branding.sh", "branding/install-branding.sh", 0o755),
    ("lfs-plasma/lib/env.sh", "lfs-plasma/lib/env.sh", 0o755),
    ("lfs-plasma/05-make-image.sh", "lfs-plasma/05-make-image.sh", 0o755),
]


def _crate_sources(crate: str):
    """Every source file of a crate (.rs, and files pulled in with include_str! such as .py),
    so new modules can never be left out of the bundle."""
    src = os.path.join(ROOT, crate, "src")
    listed = {e[0] for e in EMBED_FILES}
    return [
        (f"{crate}/src/{n}", f"{crate}/src/{n}", 0o644)
        for n in sorted(os.listdir(src))
        if n.endswith((".rs", ".py")) and f"{crate}/src/{n}" not in listed
    ]


for _crate in ("seal", "sealinstall", "sealflash", "sealboot", "sealstore", "sealsettings", "peloader", "peloader-gui"):
    EMBED_FILES += _crate_sources(_crate)


def emit_embedded_files_fn() -> str:
    lines = [
        "extract_embedded_sources() {",
        '    _ees_dst="$1"',
        '    if [ "${DRY_RUN}" = "1" ]; then',
        '        printf \'[dry-run] extract %d embedded Rust/PE-loader/kernel files -> %s\\n\' '
        f'{len(EMBED_FILES)} "${{_ees_dst}}"',
        "        return 0",
        "    fi",
        '    mkdir -p "${_ees_dst}"',
    ]
    for src_rel, dst_rel, mode in EMBED_FILES:
        src_abs = os.path.join(ROOT, src_rel)
        with open(src_abs, "r", encoding="utf-8") as f:
            content = f.read()
        assert DELIM not in content, f"Delimiter {DELIM} found inside {src_rel}"
        if not content.endswith("\n"):
            content += "\n"
        parent = os.path.dirname(dst_rel)
        if parent:
            lines.append(f'    mkdir -p "${{_ees_dst}}/{parent}"')
        lines.append(f"    cat > \"${{_ees_dst}}/{dst_rel}\" << '{DELIM}'")
        lines.append(content.rstrip("\n"))
        lines.append(DELIM)
        if mode == 0o755:
            lines.append(f'    chmod 755 "${{_ees_dst}}/{dst_rel}"')
    lines.append("}")
    return "\n".join(lines)


SCRIPT_HEADER = r'''#!/bin/sh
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
                       EXT4_FS BTRFS_FS XFS_FS VFAT_FS EXFAT_FS NTFS3_FS ISO9660_FS JOLIET ZISOFS NLS_UTF8 NLS_ISO8859_1 \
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
        DESTDIR="${LFS}" PREFIX="/usr" sh "${LFS}/opt/src/lfs-peloader/lfs-pkg/seal-lightweight.sh" || \
            warn "Lightweight Plasma profile install skipped/failed."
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
# `/help` (or `help`, `seal-help`) lists every Seal command; shell shortcuts install/remove/search/update.
install -vm755 "${SRC_ROOT}/lfs-pkg/seal-help.sh" "${DESTDIR}${PREFIX}/bin/seal-help"
ln -sfn "${PREFIX}/bin/seal-help" "${DESTDIR}/help"
install -vdm755 "${DESTDIR}/etc/seal" "${DESTDIR}/etc/profile.d"
install -vm644 "${SRC_ROOT}/lfs-pkg/seal-shell.sh" "${DESTDIR}/etc/seal/shell.sh"
printf '[ -n "${BASH_VERSION:-}" ] && [ -r /etc/seal/shell.sh ] && . /etc/seal/shell.sh\n' > "${DESTDIR}/etc/profile.d/seal-shell.sh"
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

# sealboot is a UEFI application. The LFS rustc has no x86_64-unknown-uefi target, so it is
# cross-built with the HOST's rustup toolchain and dropped into the LFS rootfs, where
# sealinstall picks it up as a ready-to-use UEFI bootloader.
build_host_sealboot() {
    _sb_src="$1"
    _sb_root="$2"
    _cargo=""
    for _c in cargo /root/.cargo/bin/cargo "${HOME:-/root}/.cargo/bin/cargo"; do
        if command -v "${_c}" >/dev/null 2>&1; then
            _cargo="$(command -v "${_c}")"
            break
        fi
    done
    if [ -z "${_cargo}" ]; then
        warn "Stage 05: no host cargo found; skipping sealboot.efi (installs will need GRUB or systemd-boot)"
        return 0
    fi
    _rustup="$(dirname "${_cargo}")/rustup"
    if [ -x "${_rustup}" ]; then
        "${_rustup}" target add x86_64-unknown-uefi >/dev/null 2>&1 || true
    fi
    if (cd "${_sb_src}" && "${_cargo}" build --release --target x86_64-unknown-uefi --offline); then
        install -vdm755 "${_sb_root}/usr/share/seal"
        install -vm644 "${_sb_src}/target/x86_64-unknown-uefi/release/sealboot.efi" \
            "${_sb_root}/usr/share/seal/sealboot.efi"
        install -vm644 "${_sb_src}/sealboot.conf.example" \
            "${_sb_root}/usr/share/seal/sealboot.conf.example"
    else
        warn "Stage 05: host sealboot.efi build failed; installs will need GRUB or systemd-boot"
    fi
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
            printf '[dry-run] host: cargo build --target x86_64-unknown-uefi sealboot -> %s/usr/share/seal/sealboot.efi\n' "${LFS}"
            return 0
        fi
        lfs_chroot "$(run_seal_body)"
        build_host_sealboot "${LFS}/opt/src/lfs-peloader/sealboot" "${LFS}"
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
install -vm755 "${SRC_ROOT}/tools/peloader-import-windows-dlls.sh" "${DESTDIR}${PREFIX}/bin/peloader-import-windows-dlls"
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
'''

SCRIPT_FOOTER = r'''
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
'''


def main():
    embedded = emit_embedded_files_fn()
    full_script = SCRIPT_HEADER + "\n" + embedded + "\n" + SCRIPT_FOOTER
    with open(OUT_PATH, "w", encoding="utf-8") as f:
        f.write(full_script)
    os.chmod(OUT_PATH, os.stat(OUT_PATH).st_mode | stat.S_IXUSR | stat.S_IXGRP | stat.S_IXOTH)
    line_count = len(full_script.splitlines())
    size_kb = len(full_script.encode("utf-8")) / 1024.0
    print(f"Generated {OUT_PATH} ({line_count} lines, {size_kb:.1f} KiB, {len(EMBED_FILES)} embedded files)")


if __name__ == "__main__":
    main()
