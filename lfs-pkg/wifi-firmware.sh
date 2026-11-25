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
