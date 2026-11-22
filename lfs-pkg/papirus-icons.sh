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

if [ -z "${DESTDIR}" ] && command -v gtk-update-icon-cache >/dev/null 2>&1; then
    gtk-update-icon-cache -f -t "${ICON_ROOT}/Papirus" >/dev/null 2>&1 || true
    gtk-update-icon-cache -f -t "${ICON_ROOT}/Papirus-Dark" >/dev/null 2>&1 || true
fi

echo "==> Installed Papirus + Papirus-Dark icon themes to ${ICON_ROOT}"
