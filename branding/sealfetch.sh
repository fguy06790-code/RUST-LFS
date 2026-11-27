#!/bin/sh
# sealfetch — Seal Linux 1.0 fetch utility (standalone `neofetch` drop-in)
# Renders the Seal Linux seal logo (`/usr/share/pixmaps/seal-logo.png`)
# in truecolor half-blocks with clean alpha transparency and zero line wrapping.

set -eu

C1="$(printf '\033[1;38;2;56;189;248m')"   # Arctic Cyan
C2="$(printf '\033[1;38;2;241;245;249m')"  # Crisp Slate White
C3="$(printf '\033[1;38;2;125;211;252m')"  # Ice Sky
DIM="$(printf '\033[2m')"
RST="$(printf '\033[0m')"

SCRIPT_DIR="$(cd "$(dirname "$0")" && pwd)"
LOGO_IMG="/usr/share/pixmaps/seal-logo.png"
if [ ! -f "${LOGO_IMG}" ] && [ -f "${SCRIPT_DIR}/seal-logo.png" ]; then
    LOGO_IMG="${SCRIPT_DIR}/seal-logo.png"
fi

ASCII_FILE="/usr/share/seal/neofetch-seal.ascii"
if [ ! -f "${ASCII_FILE}" ] && [ -f "${SCRIPT_DIR}/neofetch-seal.ascii" ]; then
    ASCII_FILE="${SCRIPT_DIR}/neofetch-seal.ascii"
fi

OS_NAME="Seal Linux 1.0"
if [ -r /etc/os-release ]; then
    # shellcheck disable=SC1091
    . /etc/os-release
    OS_NAME="${NAME:-Seal Linux} ${VERSION_ID:-1.0} (LFS + Rust)"
fi

HOST_NAME="$(hostname 2>/dev/null || cat /etc/hostname 2>/dev/null || echo seal-linux)"
USER_NAME="${USER:-$(id -un 2>/dev/null || echo seal)}"
KERNEL="$(uname -r 2>/dev/null || echo unknown)"
UPTIME="$(uptime -p 2>/dev/null | sed 's/^up //' || echo unknown)"
DE_NAME="KDE Plasma 6 (${XDG_SESSION_TYPE:-wayland})"
CPU_NAME="$(awk -F: '/model name/{gsub(/^ +/,"",$2); gsub(/\(R\)|\(TM\)|CPU /,"",$2); print $2; exit}' /proc/cpuinfo 2>/dev/null || uname -m)"
MEM_INFO="$(awk '/MemTotal/{t=$2} /MemAvailable/{a=$2} END{if(t>0) printf "%d MiB / %d MiB", (t-a)/1024, t/1024; else print "unknown"}' /proc/meminfo 2>/dev/null || echo unknown)"
ZRAM_INFO="off"
if [ -r /sys/block/zram0/disksize ]; then
    _zb="$(cat /sys/block/zram0/disksize 2>/dev/null || echo 0)"
    if [ "${_zb}" -gt 0 ] 2>/dev/null; then
        ZRAM_INFO="$((_zb / 1048576)) MiB (zstd)"
    fi
fi

# The text shown to the right of logo line $1 (nothing past line 13).
info_for_line() {
    case "$1" in
        1) printf '%s' "${C1}${USER_NAME}${RST}@${C3}${HOST_NAME}${RST}" ;;
        2) printf '%s' "${DIM}──────────────────────────────${RST}" ;;
        3) printf '%s' "${C1}OS:${RST}      ${OS_NAME}" ;;
        4) printf '%s' "${C1}Kernel:${RST}  Linux ${KERNEL}" ;;
        5) printf '%s' "${C1}Uptime:${RST}  ${UPTIME}" ;;
        6) printf '%s' "${C1}DE:${RST}      ${DE_NAME}" ;;
        7) printf '%s' "${C1}Theme:${RST}   SealGlass / SealArctic" ;;
        8) printf '%s' "${C1}Icons:${RST}   Papirus-Dark (Arctic Cyan)" ;;
        9) printf '%s' "${C1}Font:${RST}    Inter / JetBrains Mono" ;;
        10) printf '%s' "${C1}Cursor:${RST}  Bibata-Modern-Ice" ;;
        11) printf '%s' "${C1}CPU:${RST}     ${CPU_NAME}" ;;
        12) printf '%s' "${C1}Memory:${RST}  ${MEM_INFO} | ZRAM ${ZRAM_INFO}" ;;
        13) printf '\033[48;2;13;18;27m   \033[48;2;2;132;199m   \033[48;2;56;189;248m   \033[48;2;125;211;252m   \033[48;2;241;245;249m   \033[48;2;52;211;153m   \033[48;2;192;132;252m   \033[0m' ;;
    esac
}


TERM_NAME="${TERM:-xterm-256color}"
IMG_LINES=""
if [ -f "${LOGO_IMG}" ] && [ "${TERM_NAME}" != "dumb" ] && [ "${TERM_NAME}" != "linux" ]; then
    if command -v python3 >/dev/null 2>&1; then
        IMG_LINES="$(python3 - "${LOGO_IMG}" << 'PYEOF' 2>/dev/null || true
import ctypes, sys
try:
    gdk = ctypes.CDLL("libgdk_pixbuf-2.0.so.0")
    gdk.gdk_pixbuf_new_from_file_at_scale.argtypes = [ctypes.c_char_p, ctypes.c_int, ctypes.c_int, ctypes.c_int, ctypes.c_void_p]
    gdk.gdk_pixbuf_new_from_file_at_scale.restype = ctypes.c_void_p
    gdk.gdk_pixbuf_get_n_channels.argtypes = [ctypes.c_void_p]
    gdk.gdk_pixbuf_get_rowstride.argtypes = [ctypes.c_void_p]
    gdk.gdk_pixbuf_get_pixels.argtypes = [ctypes.c_void_p]
    gdk.gdk_pixbuf_get_pixels.restype = ctypes.c_void_p
    w, h = 26, 26
    pb = gdk.gdk_pixbuf_new_from_file_at_scale(sys.argv[1].encode(), w, h, 0, None)
    if not pb:
        sys.exit(1)
    ch = gdk.gdk_pixbuf_get_n_channels(pb)
    rs = gdk.gdk_pixbuf_get_rowstride(pb)
    raw = ctypes.string_at(gdk.gdk_pixbuf_get_pixels(pb), rs * h)
    for y in range(0, h, 2):
        row = []
        for x in range(w):
            o1 = y * rs + x * ch
            o2 = (y + 1) * rs + x * ch
            a1 = raw[o1 + 3] if ch == 4 else 255
            a2 = raw[o2 + 3] if ch == 4 else 255
            if a1 < 80 and a2 < 80:
                row.append("\033[0m ")
            elif a1 >= 80 and a2 < 80:
                row.append(f"\033[0m\033[38;2;{raw[o1]};{raw[o1+1]};{raw[o1+2]}m\u2580")
            elif a1 < 80 and a2 >= 80:
                row.append(f"\033[0m\033[38;2;{raw[o2]};{raw[o2+1]};{raw[o2+2]}m\u2584")
            else:
                row.append(f"\033[38;2;{raw[o1]};{raw[o1+1]};{raw[o1+2]}m\033[48;2;{raw[o2]};{raw[o2+1]};{raw[o2+2]}m\u2580")
        print("".join(row) + "\033[0m")
except Exception:
    sys.exit(1)
PYEOF
)"
    fi
fi

if [ -n "${IMG_LINES}" ]; then
    idx=0
    printf '\n'
    printf '%s\n' "${IMG_LINES}" | while IFS= read -r img_row; do
        idx=$((idx + 1))
        printf '  %s%s   %s\n' "${img_row}" "${RST}" "$(info_for_line "${idx}")"
    done
    printf '\n'
    exit 0
fi

idx=0
printf '\n'
while IFS= read -r raw_line; do
    idx=$((idx + 1))
    # The ASCII art uses ${c1}..${c3} as literal color placeholders.
    # shellcheck disable=SC2016
    plain="$(printf '%s' "${raw_line}" | sed -e 's/\${c[123]}//g')"
    pad_len=$((44 - ${#plain}))
    [ "${pad_len}" -lt 2 ] && pad_len=2
    pad="$(printf "%${pad_len}s" "")"
    rendered="$(printf '%s' "${raw_line}" | sed \
        -e "s|\${c1}|${C1}|g" \
        -e "s|\${c2}|${C2}|g" \
        -e "s|\${c3}|${C3}|g")"
    printf ' %s%s%s%s\n' "${rendered}" "${RST}" "${pad}" "$(info_for_line "${idx}")"
done < "${ASCII_FILE}"
printf '\n'
