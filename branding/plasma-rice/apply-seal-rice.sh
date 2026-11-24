#!/bin/sh
# Applies the Seal Linux KDE Plasma rice (SealArctic colors, KWin blur + macOS-style
# window buttons, custom Seal wallpaper, macOS floating dock, Seal menu logo, and startup widgets).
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

# Detect Plasma 6 vs Plasma 5 CLI tools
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

# 1. Switch base look-and-feel to Breeze Dark, then overlay SealArctic colors & Papirus-Dark icons
if command -v plasma-apply-lookandfeel >/dev/null 2>&1; then
    plasma-apply-lookandfeel -a org.kde.breezedark.desktop >/dev/null 2>&1 || true
fi
if command -v plasma-apply-desktoptheme >/dev/null 2>&1; then
    plasma-apply-desktoptheme breeze-dark >/dev/null 2>&1 || true
fi
if command -v plasma-apply-colorscheme >/dev/null 2>&1; then
    plasma-apply-colorscheme SealArctic >/dev/null 2>&1 || true
fi

if [ -n "${KWRITE}" ]; then
    "${KWRITE}" --file kdeglobals --group General --key ColorScheme SealArctic
    "${KWRITE}" --file kdeglobals --group General --key AccentColor "56,189,248"
    "${KWRITE}" --file kdeglobals --group Icons --key Theme Papirus-Dark
    "${KWRITE}" --file kdeglobals --group KDE --key AnimationDurationFactor 0.5
    "${KWRITE}" --file baloofilerc --group "Basic Settings" --key Indexing-Enabled false
    "${KWRITE}" --file plasma-welcomerc --group General --key LastSeenVersion "6.7.4"
    "${KWRITE}" --file plasmarc --group Theme --key name breeze-dark
    "${KWRITE}" --file kwinrc --group Plugins --key blurEnabled true
    "${KWRITE}" --file kwinrc --group Plugins --key contrastEnabled true
    "${KWRITE}" --file kwinrc --group Plugins --key magiclampEnabled true
    "${KWRITE}" --file kwinrc --group "org.kde.kdecoration2" --key ButtonsOnLeft "XIA"
    "${KWRITE}" --file kwinrc --group "org.kde.kdecoration2" --key ButtonsOnRight "M"
    "${KWRITE}" --file kwinrc --group "org.kde.kdecoration2" --key BorderSize "None"
fi

if command -v plasma-apply-icon-theme >/dev/null 2>&1; then
    plasma-apply-icon-theme Papirus-Dark >/dev/null 2>&1 || true
fi

# 2. Wait briefly for plasmashell D-Bus service on first login, then evaluate layout script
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

# Reconfigure KWin if running
if [ -n "${QDBUS}" ]; then
    "${QDBUS}" org.kde.KWin /KWin reconfigure >/dev/null 2>&1 || true
fi

if [ "${_applied}" = "1" ]; then
    mkdir -p "${HOME}/.config"
    touch "${MARKER}"
fi
