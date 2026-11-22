#!/bin/sh
# Install Seal Linux OS branding, icons, /etc/os-release, and KDE Plasma About-This-System config.
#
# Usage:
#   sh branding/install-branding.sh                 # Install to /
#   DESTDIR=/mnt/lfs sh branding/install-branding.sh # Stage into LFS root

set -eu

DESTDIR="${DESTDIR:-}"
PREFIX="${PREFIX:-/usr}"
SCRIPT_DIR="$(cd "$(dirname "$0")" && pwd)"

echo "==> Installing Seal Linux branding -> ${DESTDIR}${PREFIX}"

install -vdm755 \
    "${DESTDIR}/etc" \
    "${DESTDIR}/etc/xdg" \
    "${DESTDIR}${PREFIX}/share/pixmaps" \
    "${DESTDIR}${PREFIX}/share/icons/hicolor/scalable/apps" \
    "${DESTDIR}${PREFIX}/share/icons/hicolor/512x512/apps" \
    "${DESTDIR}${PREFIX}/share/seal"

# Icons (SVG + PNG)
if [ -f "${SCRIPT_DIR}/seal-logo.svg" ]; then
    install -vm644 "${SCRIPT_DIR}/seal-logo.svg" "${DESTDIR}${PREFIX}/share/pixmaps/seal-logo.svg"
    install -vm644 "${SCRIPT_DIR}/seal-logo.svg" "${DESTDIR}${PREFIX}/share/icons/hicolor/scalable/apps/seal-logo.svg"
fi

if [ -f "${SCRIPT_DIR}/seal-logo.png" ]; then
    install -vm644 "${SCRIPT_DIR}/seal-logo.png" "${DESTDIR}${PREFIX}/share/pixmaps/seal-logo.png"
    install -vm644 "${SCRIPT_DIR}/seal-logo.png" "${DESTDIR}${PREFIX}/share/icons/hicolor/512x512/apps/seal-logo.png"
fi

if [ -f "${SCRIPT_DIR}/seal-logo.jpg" ]; then
    install -vm644 "${SCRIPT_DIR}/seal-logo.jpg" "${DESTDIR}${PREFIX}/share/pixmaps/seal-logo.jpg"
fi

# OS metadata & ASCII banner
install -vm644 "${SCRIPT_DIR}/os-release" "${DESTDIR}/etc/os-release"
install -vm644 "${SCRIPT_DIR}/seal-ascii.txt" "${DESTDIR}${PREFIX}/share/seal/seal-ascii.txt"
install -vm644 "${SCRIPT_DIR}/seal-ascii.txt" "${DESTDIR}/etc/motd"

# KDE Plasma System Settings -> "About This System" branding
cat > "${DESTDIR}/etc/xdg/kcm-about-distrorc" << EOF
[General]
LogoPath=${PREFIX}/share/pixmaps/seal-logo.svg
Website=https://www.linuxfromscratch.org/
Variant=LFS + KDE Plasma 6 + Rust (seal)
EOF
chmod 644 "${DESTDIR}/etc/xdg/kcm-about-distrorc"

if [ -z "${DESTDIR}" ] && command -v gtk-update-icon-cache >/dev/null 2>&1; then
    gtk-update-icon-cache -f -t "${PREFIX}/share/icons/hicolor" >/dev/null 2>&1 || true
fi

echo "==> Seal Linux branding installed."
