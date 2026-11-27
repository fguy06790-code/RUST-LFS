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
if [ -x "${DESTDIR}/usr/bin/dpkg" ]; then
    # Seal Linux on a Debian base (live ISO / sealinstall): apt, Chrome's .deb and Flatpak
    # look for ID_LIKE=debian and the release codename.
    _codename="$(sed -n 's/^VERSION_CODENAME=//p' "${DESTDIR}/usr/lib/os-release" 2>/dev/null | head -n1)"
    sed -i \
        -e 's/^ID_LIKE=.*/ID_LIKE=debian/' \
        -e 's/^PRETTY_NAME=.*/PRETTY_NAME="Seal Linux 1.0 (KDE Plasma 6 + Rust)"/' \
        "${DESTDIR}/etc/os-release"
    printf 'VERSION_CODENAME=%s\n' "${_codename:-trixie}" >> "${DESTDIR}/etc/os-release"
    _issue_name="Seal Linux 1.0 (KDE Plasma 6 + Rust)"
else
    _issue_name="Seal Linux 1.0 (LFS + Modern KDE Plasma 6 + Rust)"
fi
install -vm644 "${SCRIPT_DIR}/seal-ascii.txt" "${DESTDIR}${PREFIX}/share/seal/seal-ascii.txt"
install -vm644 "${SCRIPT_DIR}/seal-ascii.txt" "${DESTDIR}/etc/motd"
printf '%s \\n \\l\n\n' "${_issue_name}" > "${DESTDIR}/etc/issue"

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
# Lightweight defaults: the GPU-heavy effects (blur, contrast, translucency, magic lamp)
# are off; `seal-effects full` turns the glass look on for a user.
cat > "${DESTDIR}/etc/xdg/kwinrc" << 'EOF'
[Plugins]
blurEnabled=false
contrastEnabled=false
scaleEnabled=true
slidingpopupsEnabled=true
translucencyEnabled=false
magiclampEnabled=false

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
