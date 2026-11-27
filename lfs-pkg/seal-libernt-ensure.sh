#!/bin/sh
# seal-libernt-ensure — make sure the LiberNT DLLs (open-source Windows libraries used by
# peloader) are installed in /usr/lib/peloader/sys32.
#
# Run at every boot by seal-libernt-dlls.service: it returns at once when the DLLs are there,
# and otherwise downloads them (for example after an install without internet). It never
# fails the boot; it simply tries again next time.
#   sudo seal-libernt-ensure            check / install now
#   sudo seal-libernt-ensure --force    download again even if DLLs are present

SYS32=/usr/lib/peloader/sys32
SCRIPT=/usr/share/seal/libernt-dlls.sh

count_dlls() { find "$SYS32" -maxdepth 1 -iname '*.dll' 2>/dev/null | wc -l; }

if [ "${1:-}" != "--force" ] && [ "$(count_dlls)" -gt 0 ]; then
    echo "LiberNT DLLs present: $(count_dlls) in $SYS32"
    exit 0
fi
[ -f "$SCRIPT" ] || { echo "seal-libernt-ensure: $SCRIPT is missing" >&2; exit 0; }

# The download is a zip holding an ISO and CAB archives: make sure there is something to
# unpack them with (Debian-based Seal systems install the tools from the package archive).
if ! command -v 7z >/dev/null 2>&1 && ! command -v bsdtar >/dev/null 2>&1 \
    && ! command -v xorriso >/dev/null 2>&1; then
    if command -v apt-get >/dev/null 2>&1; then
        echo "Installing the archive tools needed to unpack LiberNT (p7zip-full, cabextract)..."
        DEBIAN_FRONTEND=noninteractive apt-get update -qq >/dev/null 2>&1
        DEBIAN_FRONTEND=noninteractive apt-get install -y -qq p7zip-full cabextract >/dev/null 2>&1
    fi
    if ! command -v 7z >/dev/null 2>&1; then
        echo "seal-libernt-ensure: no archive tool (7z, bsdtar or xorriso) to unpack LiberNT; will try again at the next boot" >&2
        exit 0
    fi
fi

attempt=1
while [ "$attempt" -le 3 ]; do
    echo "Downloading the LiberNT DLLs (attempt $attempt of 3)..."
    if sh "$SCRIPT"; then
        echo "LiberNT DLLs installed: $(count_dlls) in $SYS32"
        exit 0
    fi
    sleep $((attempt * 20))
    attempt=$((attempt + 1))
done
echo "seal-libernt-ensure: could not download the LiberNT DLLs now; will try again at the next boot" >&2
exit 0
