#!/bin/sh
# Fetches and installs x86-64 Windows-compatible userspace DLLs from LiberNT
# (https://github.com/LiberNT/LiberNT — GPL-3.0 / LGPL) into /usr/lib/peloader/sys32/
# for use with `peloader`'s PE32+ DLL loader.
#
# Modes:
#   Default (prebuilt release): Fetches the latest official LiberNT amd64 release archive
#     from GitHub Releases, extracts all PE32+ (x86-64) .dll files (including reactos.cab),
#     and installs them into ${DESTDIR}${PREFIX}/lib/peloader/sys32/.
#   --from-source: Clones https://github.com/LiberNT/LiberNT.git (requires Clang/LLVM + Ninja + CMake).
#
# Note on kernel boundary:
#   By default, `peloader` keeps its built-in Rust Linux/X11 shims for kernel-bound
#   DLLs (ntdll, kernel32, kernelbase, user32, gdi32) and loads higher-level LiberNT
#   userspace DLLs from /usr/lib/peloader/sys32/. Use `peloader --prefer-native <dll>`
#   to test overriding a specific DLL with LiberNT's copy.

set -eu

PREFIX="${PREFIX:-/usr}"
DESTDIR="${DESTDIR:-}"
MODE="release"
DRY_RUN="${DRY_RUN:-0}"
LIBERNT_REPO="https://github.com/LiberNT/LiberNT"
LIBERNT_API="https://api.github.com/repos/LiberNT/LiberNT/releases?per_page=15"
SYS32_DIR="${DESTDIR}${PREFIX}/lib/peloader/sys32"
LICENSE_DIR="${DESTDIR}${PREFIX}/share/licenses/libernt-dlls"

usage() {
    cat << 'EOF'
libernt-dlls.sh — Fetch & install LiberNT x86-64 DLLs for peloader

OPTIONS:
    --from-source     Clone & build LiberNT DLLs from source instead of extracting release DLLs
    --prefix <path>   Install prefix (default: /usr)
    --destdir <path>  Staging directory (for `seal pack` / DESTDIR packaging)
    --dry-run         Print actions without downloading or extracting
    -h, --help        Show help
EOF
}

while [ $# -gt 0 ]; do
    case "$1" in
        --from-source) MODE="source"; shift ;;
        --prefix)      PREFIX="${2:?--prefix requires a path}"; SYS32_DIR="${DESTDIR}${PREFIX}/lib/peloader/sys32"; LICENSE_DIR="${DESTDIR}${PREFIX}/share/licenses/libernt-dlls"; shift 2 ;;
        --destdir)     DESTDIR="${2:?--destdir requires a path}"; SYS32_DIR="${DESTDIR}${PREFIX}/lib/peloader/sys32"; LICENSE_DIR="${DESTDIR}${PREFIX}/share/licenses/libernt-dlls"; shift 2 ;;
        --dry-run)     DRY_RUN=1; shift ;;
        -h|--help)     usage; exit 0 ;;
        *)             echo "error: unknown option '$1'" >&2; exit 2 ;;
    esac
done

log() { printf '==> [libernt-dlls] %s\n' "$*"; }

if [ "${DRY_RUN}" = "1" ]; then
    log "DRY-RUN (mode=${MODE}) -> ${SYS32_DIR}"
    if [ "${MODE}" = "source" ]; then
        printf '[dry-run] git clone --depth 1 %s.git && ./configure.sh -DARCH:STRING=amd64 && ninja\n' "${LIBERNT_REPO}"
    else
        printf '[dry-run] query %s for latest bootcd-iso-clang-amd64-*.zip\n' "${LIBERNT_API}"
        printf '[dry-run] extract ISO/reactos.cab PE32+ (AMD64) *.dll -> %s/\n' "${SYS32_DIR}"
        printf '[dry-run] install GPL-3.0 COPYING -> %s/COPYING\n' "${LICENSE_DIR}"
    fi
    exit 0
fi

WORK="$(mktemp -d /tmp/libernt-dlls.XXXXXX)"
trap 'rm -rf "${WORK}"' EXIT INT TERM

install -vdm755 "${SYS32_DIR}" "${LICENSE_DIR}"

# Fetch upstream GPL-3.0 license for attribution
curl -fsSL --retry 3 "https://raw.githubusercontent.com/LiberNT/LiberNT/master/COPYING" \
    -o "${LICENSE_DIR}/COPYING" || true

if [ "${MODE}" = "source" ]; then
    log "Cloning ${LIBERNT_REPO}.git..."
    git clone --depth 1 "${LIBERNT_REPO}.git" "${WORK}/src"
    mkdir -p "${WORK}/build"
    (
        cd "${WORK}/build"
        sh "${WORK}/src/configure.sh" -DARCH:STRING=amd64 -DCMAKE_BUILD_TYPE=Release
        ninja -j"$(nproc 2>/dev/null || echo 1)"
    )
    SEARCH_ROOT="${WORK}/build"
else
    log "Querying latest official LiberNT amd64 release from GitHub..."
    ASSET_URL="$(python3 -c '
import json, urllib.request
import time
req = urllib.request.Request("'"${LIBERNT_API}"'", headers={"User-Agent": "seal-libernt-fetch"})
rels = None
for attempt in range(4):
    try:
        with urllib.request.urlopen(req, timeout=30) as r:
            rels = json.loads(r.read())
        break
    except Exception as e:
        if attempt == 3:
            raise SystemExit(f"cannot reach the GitHub release list: {e}")
        time.sleep(5 * (attempt + 1))
for rel in rels:
    for a in rel.get("assets", []):
        name = a.get("name", "")
        if "bootcd-iso-clang-amd64" in name and name.endswith(".zip"):
            print(a["browser_download_url"])
            raise SystemExit(0)
for rel in rels:
    for a in rel.get("assets", []):
        name = a.get("name", "")
        if "LiberNT-img-clang-amd64" in name and name.endswith(".zip"):
            print(a["browser_download_url"])
            raise SystemExit(0)
raise SystemExit("no LiberNT amd64 release archive found")
')"
    log "Downloading ${ASSET_URL}..."
    curl -fL --retry 5 --retry-delay 5 --retry-all-errors --progress-bar "${ASSET_URL}" -o "${WORK}/libernt.zip"

    log "Unpacking release archive..."
    mkdir -p "${WORK}/unpacked" "${WORK}/iso" "${WORK}/cab"
    python3 -c "import zipfile; zipfile.ZipFile('${WORK}/libernt.zip').extractall('${WORK}/unpacked')"

    # Extract ISO contents if a .iso was inside the zip
    ISO_FILE="$(find "${WORK}/unpacked" -iname '*.iso' | head -n1 || true)"
    if [ -n "${ISO_FILE}" ]; then
        log "Extracting ISO: $(basename "${ISO_FILE}")"
        if command -v 7z >/dev/null 2>&1; then
            7z x -y "-o${WORK}/iso" "${ISO_FILE}" >/dev/null
        elif command -v bsdtar >/dev/null 2>&1; then
            bsdtar -xf "${ISO_FILE}" -C "${WORK}/iso"
        elif command -v xorriso >/dev/null 2>&1; then
            xorriso -osirrox on -indev "${ISO_FILE}" -extract / "${WORK}/iso" >/dev/null 2>&1
        else
            echo "error: install 7z (p7zip-full), bsdtar (libarchive-tools), or xorriso to extract LiberNT ISO" >&2
            exit 1
        fi
    fi

    # Extract any reactos.cab archives containing system32 DLLs
    find "${WORK}/unpacked" "${WORK}/iso" -iname '*.cab' 2>/dev/null | while IFS= read -r cab; do
        log "Extracting CAB: $(basename "${cab}")"
        if command -v cabextract >/dev/null 2>&1; then
            cabextract -q -d "${WORK}/cab" "${cab}" || true
        elif command -v 7z >/dev/null 2>&1; then
            7z x -y "-o${WORK}/cab" "${cab}" >/dev/null || true
        fi
    done

    SEARCH_ROOT="${WORK}"
fi

# Copy only valid x86-64 (PE32+, Machine=0x8664) .dll files into sys32/
log "Filtering and installing valid PE32+ (AMD64) DLLs -> ${SYS32_DIR}"
python3 - "${SEARCH_ROOT}" "${SYS32_DIR}" << 'PYEOF'
import os, shutil, struct, sys

search_root, out_dir = sys.argv[1], sys.argv[2]
installed = 0
skipped = 0

def is_pe64_dll(path):
    try:
        with open(path, "rb") as f:
            hdr = f.read(4096)
        if len(hdr) < 0x40 or hdr[:2] != b"MZ":
            return False
        pe_off = struct.unpack_from("<I", hdr, 0x3C)[0]
        if pe_off + 26 > len(hdr) or hdr[pe_off:pe_off+4] != b"PE\x00\x00":
            return False
        machine = struct.unpack_from("<H", hdr, pe_off + 4)[0]
        opt_magic = struct.unpack_from("<H", hdr, pe_off + 24)[0]
        return machine == 0x8664 and opt_magic == 0x020B
    except Exception:
        return False

for dirpath, _dirs, files in os.walk(search_root):
    for fn in files:
        if not fn.lower().endswith(".dll"):
            continue
        full = os.path.join(dirpath, fn)
        if not os.path.isfile(full):
            continue
        if is_pe64_dll(full):
            dst = os.path.join(out_dir, fn.lower())
            shutil.copy2(full, dst)
            os.chmod(dst, 0o644)
            installed += 1
        else:
            skipped += 1

print(f"Installed {installed} PE32+ (x86-64) LiberNT DLLs into {out_dir} (skipped {skipped} non-PE64 files).")
# Callers (seal-setup-desktop, the first-boot service) retry when nothing was installed.
sys.exit(0 if installed > 0 else 1)
PYEOF

log "Done! 'peloader' will automatically search ${PREFIX}/lib/peloader/sys32/ for external DLL imports."
