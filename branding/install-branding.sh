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
fi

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

# 4. KDE Plasma Rice (SealArctic colors + macOS floating dock + startup widgets + Seal menu icon)
if [ -f "${SCRIPT_DIR}/plasma-rice/SealArctic.colors" ]; then
    install -vm644 "${SCRIPT_DIR}/plasma-rice/SealArctic.colors" \
        "${DESTDIR}${PREFIX}/share/color-schemes/SealArctic.colors"
fi
if [ -f "${SCRIPT_DIR}/plasma-rice/seal-layout.js" ]; then
    install -vm644 "${SCRIPT_DIR}/plasma-rice/seal-layout.js" \
        "${DESTDIR}${PREFIX}/share/seal/plasma-rice/seal-layout.js"
fi
if [ -f "${SCRIPT_DIR}/plasma-rice/apply-seal-rice.sh" ]; then
    install -vm755 "${SCRIPT_DIR}/plasma-rice/apply-seal-rice.sh" \
        "${DESTDIR}${PREFIX}/share/seal/plasma-rice/apply-seal-rice.sh"
fi
if [ -f "${SCRIPT_DIR}/plasma-rice/seal-rice-setup.desktop" ]; then
    install -vm644 "${SCRIPT_DIR}/plasma-rice/seal-rice-setup.desktop" \
        "${DESTDIR}/etc/xdg/autostart/seal-rice-setup.desktop"
fi

# 5. OS metadata, login banner, and KDE System Settings -> "About This System"
install -vm644 "${SCRIPT_DIR}/os-release" "${DESTDIR}/etc/os-release"
install -vm644 "${SCRIPT_DIR}/seal-ascii.txt" "${DESTDIR}${PREFIX}/share/seal/seal-ascii.txt"
install -vm644 "${SCRIPT_DIR}/seal-ascii.txt" "${DESTDIR}/etc/motd"

cat > "${DESTDIR}/etc/xdg/kcm-about-distrorc" << EOF
[General]
LogoPath=${PREFIX}/share/pixmaps/seal-logo.png
Website=https://github.com/fguy06790-code/RUST-LFS
Variant=LFS + Lightweight KDE Plasma + Papirus-Dark + Rust (seal)
EOF
chmod 644 "${DESTDIR}/etc/xdg/kcm-about-distrorc"

# System-wide default KDE icon theme -> Papirus-Dark (PapirusDevelopmentTeam/papirus-icon-theme)
cat > "${DESTDIR}/etc/xdg/kdeglobals" << EOF
[Icons]
Theme=Papirus-Dark

[General]
ColorScheme=SealArctic
AccentColor=56,189,248
EOF
chmod 644 "${DESTDIR}/etc/xdg/kdeglobals"

if [ -z "${DESTDIR}" ] && command -v gtk-update-icon-cache >/dev/null 2>&1; then
    gtk-update-icon-cache -f -t "${PREFIX}/share/icons/hicolor" >/dev/null 2>&1 || true
fi

echo "==> Seal Linux branding, neofetch logo, & KDE Plasma rice installed."
