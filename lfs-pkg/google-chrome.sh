#!/bin/sh
# Install official Google Chrome Stable x86_64 into ${DESTDIR} and configure it
# as the system-wide default web browser for KDE Plasma & XDG apps.
#
# Usage:
#   sudo sh lfs-pkg/google-chrome.sh [--dry-run]
#   sudo DESTDIR=/mnt/lfs sh lfs-pkg/google-chrome.sh

set -eu

DESTDIR="${DESTDIR:-}"
CHROME_URL="${CHROME_URL:-https://dl.google.com/linux/direct/google-chrome-stable_current_amd64.deb}"
DRY_RUN="${DRY_RUN:-0}"

while [ $# -gt 0 ]; do
    case "$1" in
        --dry-run) DRY_RUN=1; shift ;;
        -h|--help)
            echo "Usage: [DESTDIR=/mnt/lfs] sh google-chrome.sh [--dry-run]"
            exit 0
            ;;
        *)
            echo "error: unknown option '$1'" >&2
            exit 2
            ;;
    esac
done

log() { printf '==> [chrome] %s\n' "$*"; }

if [ "${DRY_RUN}" = "1" ]; then
    log "DRY-RUN: would fetch ${CHROME_URL}, extract to ${DESTDIR:-/}, and set google-chrome.desktop as default browser"
    exit 0
fi

TMP_CHROME="$(mktemp -d /tmp/seal-chrome.XXXXXX)"
cleanup() { rm -rf "${TMP_CHROME}"; }
trap cleanup EXIT INT TERM

log "Downloading Google Chrome Stable (amd64)..."
if command -v curl >/dev/null 2>&1; then
    curl -fL --retry 3 -o "${TMP_CHROME}/google-chrome.deb" "${CHROME_URL}"
elif command -v wget >/dev/null 2>&1; then
    wget -T 30 -t 3 -O "${TMP_CHROME}/google-chrome.deb" "${CHROME_URL}"
else
    echo "error: curl or wget required" >&2
    exit 1
fi

log "Extracting Google Chrome -> ${DESTDIR:-/}..."
mkdir -p "${TMP_CHROME}/unpack" "${DESTDIR}/usr/bin" "${DESTDIR}/etc/xdg" "${DESTDIR}/etc/skel/.config"
(
    cd "${TMP_CHROME}/unpack"
    ar x ../google-chrome.deb
    tar -xf data.tar.* -C "${DESTDIR:-/}"
)

cat > "${DESTDIR}/usr/bin/google-chrome-stable" << 'WRAPEOF'
#!/bin/sh
# Seal Linux Google Chrome launcher: native Wayland when available + sandbox-safe on Live/OverlayFS & VMs
exec /opt/google/chrome/google-chrome \
    --ozone-platform-hint=auto \
    --no-sandbox \
    --disable-dev-shm-usage \
    --no-first-run \
    "$@"
WRAPEOF
chmod 755 "${DESTDIR}/usr/bin/google-chrome-stable"
ln -sfn /usr/bin/google-chrome-stable "${DESTDIR}/usr/bin/google-chrome"
if [ -f "${DESTDIR}/opt/google/chrome/chrome-sandbox" ]; then
    chmod 4755 "${DESTDIR}/opt/google/chrome/chrome-sandbox" || true
fi

# Configure Google Chrome as the default browser across XDG & KDE Plasma
cat > "${DESTDIR}/etc/xdg/mimeapps.list" << 'EOF'
[Default Applications]
text/html=google-chrome.desktop
application/xhtml+xml=google-chrome.desktop
x-scheme-handler/http=google-chrome.desktop
x-scheme-handler/https=google-chrome.desktop
x-scheme-handler/about=google-chrome.desktop
x-scheme-handler/unknown=google-chrome.desktop

[Added Associations]
text/html=google-chrome.desktop;
application/xhtml+xml=google-chrome.desktop;
x-scheme-handler/http=google-chrome.desktop;
x-scheme-handler/https=google-chrome.desktop;
EOF

cp -f "${DESTDIR}/etc/xdg/mimeapps.list" "${DESTDIR}/etc/skel/.config/mimeapps.list"
if [ -d "${DESTDIR}/home/seal" ]; then
    mkdir -p "${DESTDIR}/home/seal/.config"
    cp -f "${DESTDIR}/etc/xdg/mimeapps.list" "${DESTDIR}/home/seal/.config/mimeapps.list"
    chown -R 1000:1000 "${DESTDIR}/home/seal/.config" 2>/dev/null || true
fi

log "Google Chrome installed and configured as default browser (google-chrome.desktop)."
