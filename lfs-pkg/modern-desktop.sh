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
