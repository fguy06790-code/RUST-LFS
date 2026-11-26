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
    # Effects follow the system profile (/etc/seal/desktop.conf: EFFECTS=lite|full).
    _effects="lite"
    [ -f /etc/seal/desktop.conf ] && _effects="$(sed -n 's/^EFFECTS=//p' /etc/seal/desktop.conf | tail -n1)"
    _fx_on=false
    [ "${_effects}" = "full" ] && _fx_on=true
    "${KWRITE}" --file kwinrc --group Plugins --key blurEnabled "${_fx_on}"
    "${KWRITE}" --file kwinrc --group Plugins --key contrastEnabled "${_fx_on}"
    "${KWRITE}" --file kwinrc --group Plugins --key scaleEnabled true
    "${KWRITE}" --file kwinrc --group Plugins --key slidingpopupsEnabled true
    "${KWRITE}" --file kwinrc --group Plugins --key translucencyEnabled "${_fx_on}"
    "${KWRITE}" --file kwinrc --group Plugins --key magiclampEnabled "${_fx_on}"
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
