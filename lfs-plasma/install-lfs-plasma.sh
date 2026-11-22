#!/bin/sh
# End-to-end orchestrator to prepare host dependencies, fetch official LFS/BLFS
# sources, build LFS, install all BLFS dependencies first, and build KDE Plasma 6
# (optionally including rust-lfs + peloader/peloader-gui).

set -eu

SCRIPT_DIR="$(cd "$(dirname "$0")" && pwd)"
# shellcheck source=lib/env.sh
. "${SCRIPT_DIR}/lib/env.sh"

ONLY_STAGE=""
MAKE_IMAGE=""
IMAGE_SIZE="${IMAGE_SIZE:-20G}"
IMAGE_OUT="${IMAGE_OUT:-}"

usage() {
    cat << 'EOF'
install-lfs-plasma.sh — Build LFS + KDE Plasma 6 (dependencies first)

USAGE:
    ./install-lfs-plasma.sh [OPTIONS]

OPTIONS:
    --lfs <path>            Target LFS root mountpoint (default: /mnt/lfs)
    --init <systemd|sysv>   Init system for LFS/BLFS (default: systemd)
    --jobs <N>              Parallel build jobs (default: nproc)
    --only-stage <stage>    Run one stage: host | fetch | lfs | deps | plasma | image
    --skip-host-deps        Skip host package manager installs in stage 00
    --no-rust-lfs           Do not install rust-lfs / peloader / peloader-gui
    --rust-profile <name>   rust-lfs profile: base, desktop (default), full
    --make-image <fmt>      After building, pack a bootable image: raw | qcow2 | vdi | vmdk | iso
    --image-size <size>     Output disk image size (default: 20G)
    --image-out <path>      Output image filename
    --yes                   Set AUTO_BUILD=1 (confirm non-interactive LFS build)
    --dry-run               Print full execution plan without modifying host or disk
    -h, --help              Show this help message

STAGE ORDER (dependencies always run before KDE Plasma 6):
    1. host    Install host build tools & run LFS version-check
    2. fetch   Download official LFS wget-list/md5sums, jhalfs & BLFS XML
    3. lfs     Build base LFS system (Chapters 4-8 via jhalfs)
    4. deps    Install BLFS layers 1-4 (PAM/D-Bus -> Wayland/Mesa/Xorg -> PipeWire/NM -> Qt6/ECM)
    5. plasma  Build KDE Frameworks 6 -> KDE Plasma 6 -> SDDM -> KDE apps (+ rust-lfs)
    6. image   (Optional / --make-image) Pack bootable UEFI .img/.qcow2/.vdi/.vmdk/.iso
EOF
}

while [ $# -gt 0 ]; do
    case "$1" in
        --lfs)          LFS="${2:?--lfs requires a path}"; shift 2 ;;
        --init)         LFS_INIT="${2:?--init requires systemd or sysv}"; shift 2 ;;
        --jobs)         JOBS="${2:?--jobs requires a number}"; MAKEFLAGS="-j${JOBS}"; shift 2 ;;
        --only-stage)   ONLY_STAGE="${2:?--only-stage requires a stage}"; shift 2 ;;
        --skip-host-deps) SKIP_HOST_DEPS=1; shift ;;
        --no-rust-lfs)  WITH_RUST_LFS=0; shift ;;
        --rust-profile) RUST_LFS_PROFILE="${2:?--rust-profile requires a name}"; shift 2 ;;
        --make-image)   MAKE_IMAGE="${2:?--make-image requires raw|qcow2|vdi|vmdk|iso}"; shift 2 ;;
        --image-size)   IMAGE_SIZE="${2:?--image-size requires a size}"; shift 2 ;;
        --image-out)    IMAGE_OUT="${2:?--image-out requires a path}"; shift 2 ;;
        --yes)          AUTO_BUILD=1; shift ;;
        --dry-run)      DRY_RUN=1; shift ;;
        -h|--help)      usage; exit 0 ;;
        *)              die "unknown option: $1 (try --help)" ;;
    esac
done

case "${LFS_INIT}" in
    systemd|sysv) ;;
    *) die "invalid --init '${LFS_INIT}' (expected systemd or sysv)" ;;
esac

export LFS LFS_INIT JOBS MAKEFLAGS SKIP_HOST_DEPS WITH_RUST_LFS RUST_LFS_PROFILE AUTO_BUILD DRY_RUN

run_stage() {
    case "$1" in
        host)   sh "${SCRIPT_DIR}/00-host-deps.sh" ;;
        fetch)  sh "${SCRIPT_DIR}/01-fetch-sources.sh" ;;
        lfs)    sh "${SCRIPT_DIR}/02-build-lfs.sh" ;;
        deps)   sh "${SCRIPT_DIR}/03-install-plasma-deps.sh" ;;
        plasma) sh "${SCRIPT_DIR}/04-build-kde-plasma.sh" ;;
        image)
            _fmt="${MAKE_IMAGE:-raw}"
            if [ -n "${IMAGE_OUT}" ]; then
                sh "${SCRIPT_DIR}/05-make-image.sh" --lfs "${LFS}" --format "${_fmt}" --size "${IMAGE_SIZE}" --out "${IMAGE_OUT}"
            else
                sh "${SCRIPT_DIR}/05-make-image.sh" --lfs "${LFS}" --format "${_fmt}" --size "${IMAGE_SIZE}"
            fi
            ;;
        *)      die "unknown stage '$1' (expected host, fetch, lfs, deps, plasma, or image)" ;;
    esac
}

log "LFS=${LFS} LFS_INIT=${LFS_INIT} JOBS=${JOBS} WITH_RUST_LFS=${WITH_RUST_LFS} MAKE_IMAGE=${MAKE_IMAGE:-none} DRY_RUN=${DRY_RUN}"

if [ -n "${ONLY_STAGE}" ]; then
    run_stage "${ONLY_STAGE}"
else
    for st in host fetch lfs deps plasma; do
        run_stage "${st}"
    done
    if [ -n "${MAKE_IMAGE}" ]; then
        run_stage image
    fi
fi

log "Pipeline finished."
