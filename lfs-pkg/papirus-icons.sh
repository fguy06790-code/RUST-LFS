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
