#!/bin/sh
# Seal Linux lightweight KDE Plasma profile.
#
# Keeps the full Plasma 6 desktop and the Seal look, but trims what costs RAM, CPU and
# GPU time on every login:
#   - KWin "lite" effects: no blur / background contrast / translucency / magic lamp
#     (switch back any time with `seal-effects full`)
#   - no splash screen, no Baloo file indexer, no accessibility daemon (kaccess),
#     no Discover update notifier, no KDE Connect daemon
#   - kded modules that only nag or index switched off
#   - capped systemd journal, no core-dump storage (DrKonqi stays usable)
#
# Usage:
#   sh lfs-pkg/seal-lightweight.sh
#   sudo DESTDIR=/mnt/lfs sh lfs-pkg/seal-lightweight.sh
#   sh lfs-pkg/seal-lightweight.sh --dry-run

set -eu

DESTDIR="${DESTDIR:-}"
PREFIX="${PREFIX:-/usr}"
DRY_RUN="${DRY_RUN:-0}"

for arg in "$@"; do
    case "${arg}" in
        --dry-run) DRY_RUN=1 ;;
        -h|--help)
            sed -n '2,17p' "$0" | sed 's/^# \{0,1\}//'
            exit 0
            ;;
        *) echo "error: unknown option '${arg}'" >&2; exit 2 ;;
    esac
done

log() { printf '==> [lightweight] %s\n' "$*"; }

if [ "${DRY_RUN}" = "1" ]; then
    log "DRY-RUN: would install seal-effects, lite KWin/kded/ksplash/baloo defaults, autostart trims, journald + coredump caps -> ${DESTDIR:-/}"
    exit 0
fi

install -vdm755 \
    "${DESTDIR}${PREFIX}/bin" \
    "${DESTDIR}/etc/seal" \
    "${DESTDIR}/etc/xdg" \
    "${DESTDIR}/etc/skel/.config/autostart" \
    "${DESTDIR}/etc/systemd/journald.conf.d" \
    "${DESTDIR}/etc/systemd/coredump.conf.d"

cat > "${DESTDIR}/etc/seal/desktop.conf" << 'EOF'
# Seal Linux desktop profile. EFFECTS=lite (default, lightweight) or full (blur & glass).
# Change it for your own account with: seal-effects lite|full
EFFECTS=lite
EOF

# seal-effects: per-user switch between the lite and full KWin effect sets.
cat > "${DESTDIR}${PREFIX}/bin/seal-effects" << 'EOF'
#!/bin/sh
# seal-effects lite|full|status — switch KWin effects for the current user.
set -eu
export PATH="/opt/kf6/bin:/opt/qt6/bin:/usr/local/bin:/usr/bin:/bin:${PATH:-}"
MODE="${1:-status}"
KWRITE="$(command -v kwriteconfig6 || command -v kwriteconfig5 || true)"
KREAD="$(command -v kreadconfig6 || command -v kreadconfig5 || true)"
case "${MODE}" in
    status)
        if [ -n "${KREAD}" ]; then
            b="$("${KREAD}" --file kwinrc --group Plugins --key blurEnabled --default false)"
        else
            b=unknown
        fi
        [ "${b}" = "true" ] && echo "effects: full (blur on)" || echo "effects: lite (blur off)"
        exit 0
        ;;
    lite) on=false ;;
    full) on=true ;;
    *) echo "usage: seal-effects lite|full|status" >&2; exit 2 ;;
esac
[ -n "${KWRITE}" ] || { echo "error: kwriteconfig6 not found" >&2; exit 1; }
for fx in blur contrast translucency magiclamp; do
    "${KWRITE}" --file kwinrc --group Plugins --key "${fx}Enabled" "${on}"
done
# Cheap effects stay on in both modes.
"${KWRITE}" --file kwinrc --group Plugins --key scaleEnabled true
"${KWRITE}" --file kwinrc --group Plugins --key slidingpopupsEnabled true
if [ "${on}" = "true" ]; then
    "${KWRITE}" --file kdeglobals --group KDE --key AnimationDurationFactor 0.5
    "${KWRITE}" --file breezerc --group Style --key MenuOpacity 88
else
    "${KWRITE}" --file kdeglobals --group KDE --key AnimationDurationFactor 0.35
    "${KWRITE}" --file breezerc --group Style --key MenuOpacity 100
fi
QDBUS="$(command -v qdbus6 || command -v qdbus || true)"
[ -n "${QDBUS}" ] && "${QDBUS}" org.kde.KWin /KWin reconfigure >/dev/null 2>&1 || true
echo "effects: ${MODE}"
EOF
chmod 755 "${DESTDIR}${PREFIX}/bin/seal-effects"

# System-wide KDE defaults (users can still change everything in System Settings).
cat > "${DESTDIR}/etc/xdg/ksplashrc" << 'EOF'
[KSplash]
Engine=none
Theme=None
EOF

cat > "${DESTDIR}/etc/xdg/baloofilerc" << 'EOF'
[Basic Settings]
Indexing-Enabled=false

[General]
only basic indexing=true
EOF

# KRunner's file-search plugin starts baloorunner on every search even with indexing off.
cat > "${DESTDIR}/etc/xdg/krunnerrc" << 'EOF'
[Plugins]
baloosearchEnabled=false
EOF

cat > "${DESTDIR}/etc/xdg/kded6rc" << 'EOF'
[Module-browserintegrationreminder]
autoload=false

[Module-baloosearchmodule]
autoload=false

[Module-remotenotifier]
autoload=false

[Module-wacomtablet]
autoload=false
EOF

# Background apps that start with every session: hidden for new users.
hide_autostart() {
    _f="$1"
    _name="$2"
    cat > "${DESTDIR}/etc/skel/.config/autostart/${_f}" << EOF
[Desktop Entry]
Type=Application
Name=${_name}
Hidden=true
EOF
    if [ -d "${DESTDIR}/home/seal/.config" ] || [ -d "${DESTDIR}/home/seal" ]; then
        install -vdm755 "${DESTDIR}/home/seal/.config/autostart"
        cp -f "${DESTDIR}/etc/skel/.config/autostart/${_f}" "${DESTDIR}/home/seal/.config/autostart/${_f}"
    fi
}
hide_autostart org.kde.discover.notifier.desktop "Discover update notifier"
hide_autostart kaccess.desktop "Accessibility daemon"
hide_autostart org.kde.kdeconnect.daemon.desktop "KDE Connect"
hide_autostart org.kde.plasma-welcome.desktop "Welcome Center"
if [ -d "${DESTDIR}/home/seal" ] && [ -z "${DESTDIR}" ]; then
    chown -R seal:seal /home/seal/.config 2>/dev/null || true
fi

# Plasma 6 starts some helpers as systemd user services, which an autostart entry can't
# hide: mask them for every user. kaccess (accessibility daemon, ~120 MB) and the DrKonqi
# crash reporter (core dumps are off below, so it would have nothing to report).
install -vdm755 "${DESTDIR}/etc/systemd/user"
for _u in plasma-kaccess.service drkonqi-coredump-pickup.service drkonqi-coredump-launcher.socket \
    drkonqi-sentry-postman.path drkonqi-sentry-postman.timer drkonqi-coredump-cleanup.timer; do
    ln -sfn /dev/null "${DESTDIR}/etc/systemd/user/${_u}"
done

# Ultra lightweight disk: no documentation, help files or translations are installed
# (the desktop runs in English). Manual pages stay (a few MB).
# Other languages: delete /etc/dpkg/dpkg.cfg.d/seal-slim, then reinstall the packages.
install -vdm755 "${DESTDIR}/etc/dpkg/dpkg.cfg.d"
cat > "${DESTDIR}/etc/dpkg/dpkg.cfg.d/seal-slim" << 'EOF'
# Seal Linux ultra lightweight: skip documentation, help files and translations.
# For other languages: delete this file, then run: sudo apt install --reinstall <packages>
path-exclude=/usr/share/doc/*
path-include=/usr/share/doc/*/copyright
path-exclude=/usr/share/info/*
path-exclude=/usr/share/help/*
path-exclude=/usr/share/gnome/help/*
path-exclude=/usr/share/lintian/*
path-exclude=/usr/share/locale/*
path-include=/usr/share/locale/en*
path-include=/usr/share/locale/locale.alias
EOF
# ...and remove what packages installed before this file existed.
if [ -z "${DESTDIR}" ]; then
    find /usr/share/doc -mindepth 2 ! -name copyright ! -type d -delete 2>/dev/null || true
    rm -rf /usr/share/info/* /usr/share/help/* /usr/share/gnome/help/* /usr/share/lintian/* 2>/dev/null || true
    find /usr/share/locale -mindepth 1 -maxdepth 1 -type d ! -name 'en*' -exec rm -rf {} + 2>/dev/null || true
fi

# Small journal, no core dumps written to disk.
cat > "${DESTDIR}/etc/systemd/journald.conf.d/10-seal-lightweight.conf" << 'EOF'
[Journal]
SystemMaxUse=64M
RuntimeMaxUse=32M
EOF
cat > "${DESTDIR}/etc/systemd/coredump.conf.d/10-seal-lightweight.conf" << 'EOF'
[Coredump]
Storage=none
ProcessSizeMax=0
EOF

# BLFS builds of KF6 read /opt/kf6/etc/xdg first: mirror the defaults there.
if [ -d "${DESTDIR}/opt/kf6/etc/xdg" ]; then
    for _rc in ksplashrc baloofilerc krunnerrc kded6rc; do
        cp -f "${DESTDIR}/etc/xdg/${_rc}" "${DESTDIR}/opt/kf6/etc/xdg/${_rc}"
    done
fi

log "Installed the lightweight Plasma profile (seal-effects, KWin lite effects, no splash/indexer/notifiers/kaccess/crash reporter, slim disk)."
