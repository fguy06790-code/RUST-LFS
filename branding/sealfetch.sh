#!/bin/sh
# sealfetch — Seal Linux fetch utility (works as a standalone `neofetch` drop-in!)
# Displays the ACTUAL Seal Linux logo image (`/usr/share/pixmaps/seal-logo.jpg`)
# in truecolor using `chafa` or built-in Python/GdkPixbuf half-blocks, with clean
# fallback to `neofetch-seal.ascii` on monochrome/dumb TTYs.

set -eu

C1="$(printf '\033[1;38;2;56;189;248m')"   # Icy Cyan
C2="$(printf '\033[1;38;2;248;250;252m')"  # Crisp White
C3="$(printf '\033[1;38;2;249;115;22m')"   # Rust Copper/Orange
DIM="$(printf '\033[2m')"
RST="$(printf '\033[0m')"

SCRIPT_DIR="$(cd "$(dirname "$0")" && pwd)"
LOGO_IMG="/usr/share/pixmaps/seal-logo.jpg"
if [ ! -f "${LOGO_IMG}" ] && [ -f "${SCRIPT_DIR}/seal-logo.jpg" ]; then
    LOGO_IMG="${SCRIPT_DIR}/seal-logo.jpg"
fi

ASCII_FILE="/usr/share/seal/neofetch-seal.ascii"
if [ ! -f "${ASCII_FILE}" ] && [ -f "${SCRIPT_DIR}/neofetch-seal.ascii" ]; then
    ASCII_FILE="${SCRIPT_DIR}/neofetch-seal.ascii"
fi

OS_NAME="Seal Linux 0.1.0"
if [ -r /etc/os-release ]; then
    # shellcheck disable=SC1091
    . /etc/os-release
    OS_NAME="${PRETTY_NAME:-${NAME:-Seal Linux}}"
fi

HOST_NAME="$(hostname 2>/dev/null || cat /etc/hostname 2>/dev/null || echo seal-linux)"
USER_NAME="${USER:-$(id -un 2>/dev/null || echo seal)}"
KERNEL="$(uname -r 2>/dev/null || echo unknown)"
UPTIME="$(uptime -p 2>/dev/null | sed 's/^up //' || echo unknown)"
SHELL_NAME="$(basename "${SHELL:-/bin/sh}")"
DE_NAME="${XDG_CURRENT_DESKTOP:-KDE Plasma}"
TERM_NAME="${TERM:-xterm-256color}"
CPU_NAME="$(awk -F: '/model name/{gsub(/^ +/,"",$2); print $2; exit}' /proc/cpuinfo 2>/dev/null || uname -m)"
MEM_INFO="$(awk '/MemTotal/{t=$2} /MemAvailable/{a=$2} END{if(t>0) printf "%d MiB / %d MiB", (t-a)/1024, t/1024; else print "unknown"}' /proc/meminfo 2>/dev/null || echo unknown)"

SEAL_PKGS="0"
if [ -d /var/lib/seal/db ]; then
    SEAL_PKGS="$(find /var/lib/seal/db -mindepth 1 -maxdepth 1 -type d 2>/dev/null | wc -l | tr -d ' ')"
fi
PELOADER_STAT="not installed"
if command -v peloader >/dev/null 2>&1; then
    if [ -f /usr/lib/peloader/libpeloader_gui.so ]; then
        PELOADER_STAT="peloader + peloader-gui (X11)"
    else
        PELOADER_STAT="peloader (console)"
    fi
fi

# Build info lines
INFO_1="${C1}${USER_NAME}${RST}@${C3}${HOST_NAME}${RST}"
INFO_2="${DIM}----------------------------------------${RST}"
INFO_3="${C1}OS:${RST}        ${OS_NAME}"
INFO_4="${C1}Kernel:${RST}    ${KERNEL}"
INFO_5="${C1}Uptime:${RST}    ${UPTIME}"
INFO_6="${C1}Packages:${RST}  ${SEAL_PKGS} (seal)"
INFO_7="${C1}Shell:${RST}     ${SHELL_NAME}"
INFO_8="${C1}DE:${RST}        ${DE_NAME}"
INFO_9="${C1}Theme:${RST}     SealArctic (macOS Dock + Widgets)"
INFO_10="${C1}Icons:${RST}     Papirus-Dark [Papirus]"
INFO_11="${C1}Terminal:${RST}  ${TERM_NAME}"
INFO_12="${C1}CPU:${RST}       ${CPU_NAME}"
INFO_13="${C1}Memory:${RST}    ${MEM_INFO}"
INFO_14="${C1}PE32+:${RST}     ${PELOADER_STAT}"
INFO_15=""
INFO_16="$(printf '\033[48;2;15;23;42m   \033[48;2;2;132;199m   \033[48;2;56;189;248m   \033[48;2;186;230;253m   \033[48;2;248;250;252m   \033[48;2;251;146;60m   \033[48;2;234;88;12m   \033[0m')"

# Render actual Seal Linux logo image in truecolor terminals
IMG_LINES=""
if [ -f "${LOGO_IMG}" ] && [ "${TERM_NAME}" != "dumb" ] && [ "${TERM_NAME}" != "linux" ]; then
    if command -v chafa >/dev/null 2>&1; then
        IMG_LINES="$(chafa --format=symbols --symbols=half --color-space=rgb --size=34x17 "${LOGO_IMG}" 2>/dev/null || true)"
    elif command -v python3 >/dev/null 2>&1; then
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
    w, h = 34, 34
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
            r1, g1, b1 = raw[o1], raw[o1+1], raw[o1+2]
            r2, g2, b2 = raw[o2], raw[o2+1], raw[o2+2]
            row.append(f"\033[38;2;{r1};{g1};{b1}m\033[48;2;{r2};{g2};{b2}m\u2580")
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
        eval "info_line=\"\${INFO_${idx}:-}\""
        printf '  %s%s   %s\n' "${img_row}" "${RST}" "${info_line}"
    done
    printf '\n'
    exit 0
fi

# Fallback: crisp Seal ASCII emblem on non-truecolor TTYs
idx=0
printf '\n'
while IFS= read -r raw_line; do
    idx=$((idx + 1))
    plain="$(printf '%s' "${raw_line}" | sed -e 's/\${c[123]}//g')"
    pad_len=$((44 - ${#plain}))
    [ "${pad_len}" -lt 2 ] && pad_len=2
    pad="$(printf "%${pad_len}s" "")"
    rendered="$(printf '%s' "${raw_line}" | sed \
        -e "s|\${c1}|${C1}|g" \
        -e "s|\${c2}|${C2}|g" \
        -e "s|\${c3}|${C3}|g")"
    eval "info_line=\"\${INFO_${idx}:-}\""
    printf ' %s%s%s%s\n' "${rendered}" "${RST}" "${pad}" "${info_line}"
done < "${ASCII_FILE}"
printf '\n'
