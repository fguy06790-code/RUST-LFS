#!/bin/sh
# peloader-import-windows-dlls — copy user-mode DLLs from YOUR OWN Windows installation
# into peloader's C:\windows\system32, so Windows programs run with Microsoft's own C
# runtime and libraries on top of peloader's built-in kernel layer.
#
# Licensing: these DLLs belong to Microsoft. Use them only with a Windows installation
# you are licensed to use, on the same computer. Never redistribute them (do not put
# them in a Git repository, an ISO, or a package).
#
# Kernel-facing DLLs (ntdll, kernel32, kernelbase, user32, gdi32, win32u, ...) are never
# copied: they make Windows system calls that do not exist on Linux, so peloader always
# uses its own implementation of them.
#
# Usage:
#   peloader-import-windows-dlls                    # auto-detect Windows (WSL /mnt/c, mounted NTFS)
#   peloader-import-windows-dlls /path/to/Windows/System32
#   peloader-import-windows-dlls --all [path]       # every user-mode DLL instead of the runtime set
#   peloader-import-windows-dlls --list             # show what would be copied

set -eu

DEST_ROOT="${PELOADER_DRIVE_C:-${HOME}/.local/share/peloader/drive_c}"
DEST="${DEST_ROOT}/windows/system32"
MODE="runtime"
LIST_ONLY=0
SRC=""

usage() {
    sed -n '2,20p' "$0" | sed 's/^# \{0,1\}//'
}

while [ $# -gt 0 ]; do
    case "$1" in
        --all) MODE="all"; shift ;;
        --list) LIST_ONLY=1; shift ;;
        -h|--help) usage; exit 0 ;;
        -*) echo "error: unknown option '$1'" >&2; exit 2 ;;
        *) SRC="$1"; shift ;;
    esac
done

find_system32() {
    for c in /mnt/c/Windows/System32 /mnt/c/WINDOWS/System32 \
             /run/media/*/*/Windows/System32 /media/*/*/Windows/System32 /mnt/*/Windows/System32; do
        [ -f "$c/msvcrt.dll" ] && { echo "$c"; return 0; }
    done
    return 1
}

if [ -z "${SRC}" ]; then
    SRC="$(find_system32)" || {
        echo "error: no Windows installation found. Mount your Windows partition and pass its" >&2
        echo "       Windows/System32 folder, e.g.: peloader-import-windows-dlls /mnt/windows/Windows/System32" >&2
        exit 1
    }
fi
[ -d "${SRC}" ] || { echo "error: '${SRC}' is not a directory" >&2; exit 1; }

# Kernel-facing DLLs peloader implements itself (never copied).
is_kernel_facing() {
    case "$(echo "$1" | tr '[:upper:]' '[:lower:]')" in
        ntdll.dll|kernel32.dll|kernelbase.dll|user32.dll|gdi32.dll|gdi32full.dll|win32u.dll|\
        advapi32.dll|sechost.dll|bcrypt.dll|bcryptprimitives.dll|cryptbase.dll|shell32.dll|ole32.dll|\
        secur32.dll|userenv.dll|ws2_32.dll|wsock32.dll|mswsock.dll|shlwapi.dll|version.dll|\
        api-ms-win-*|ext-ms-win-*) return 0 ;;
    esac
    return 1
}

# C/C++ runtimes and common pure user-mode libraries.
RUNTIME_SET="msvcrt.dll ucrtbase.dll vcruntime140.dll vcruntime140_1.dll msvcp140.dll msvcp140_1.dll
msvcp140_2.dll msvcp140_atomic_wait.dll msvcp140_codecvt_ids.dll concrt140.dll vccorlib140.dll
msvcp_win.dll msvcr100.dll msvcr110.dll msvcr120.dll msvcp100.dll msvcp110.dll msvcp120.dll
vcomp140.dll zlib1.dll"

if [ "${MODE}" = "all" ]; then
    CANDIDATES="$(find "${SRC}" -maxdepth 1 -type f -iname '*.dll' -exec basename {} \; | sort)"
else
    CANDIDATES="${RUNTIME_SET}"
fi

echo "==> Windows DLLs from: ${SRC}"
echo "==> Into peloader's C:\\windows\\system32: ${DEST}"
echo "    These files are Microsoft's: use them only with your own licensed Windows and never redistribute them."
[ "${LIST_ONLY}" = "1" ] || mkdir -p "${DEST}"

copied=0
skipped=0
for name in ${CANDIDATES}; do
    # Windows file names are case-insensitive: KERNEL32.dll and kernel32.dll are the same file.
    src_file="$(find "${SRC}" -maxdepth 1 -type f -iname "${name}" -print 2>/dev/null | head -n1)"
    [ -n "${src_file}" ] || continue
    base="$(basename "${src_file}" | tr '[:upper:]' '[:lower:]')"
    if is_kernel_facing "${base}"; then
        skipped=$((skipped + 1))
        continue
    fi
    # Only 64-bit PE files (machine 0x8664) are useful to peloader.
    if ! od -An -tx1 -j0 -N2 "${src_file}" 2>/dev/null | grep -q '4d 5a'; then
        continue
    fi
    if [ "${LIST_ONLY}" = "1" ]; then
        echo "    ${base}"
    else
        cp -f "${src_file}" "${DEST}/${base}"
        chmod 644 "${DEST}/${base}"
    fi
    copied=$((copied + 1))
done

if [ "${LIST_ONLY}" = "1" ]; then
    echo "==> ${copied} DLL(s) would be copied (${skipped} kernel-facing DLL(s) skipped)"
else
    echo "==> Copied ${copied} DLL(s) (${skipped} kernel-facing DLL(s) skipped: peloader provides those)."
    echo "    Check with: peloader --info program.exe   (imports show 'native ...system32...')"
fi
