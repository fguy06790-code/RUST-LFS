#!/bin/sh
# sealfetch — Zero-dependency Seal Linux fetch utility (works as a standalone `neofetch` drop-in!)

set -eu

C1="$(printf '\033[1;38;2;56;189;248m')"   # Icy Cyan
C2="$(printf '\033[1;38;2;248;250;252m')"  # Crisp White
C3="$(printf '\033[1;38;2;249;115;22m')"   # Rust Copper/Orange
DIM="$(printf '\033[2m')"
RST="$(printf '\033[0m')"

ASCII_FILE="/usr/share/seal/neofetch-seal.ascii"
if [ ! -f "${ASCII_FILE}" ]; then
    SCRIPT_DIR="$(cd "$(dirname "$0")" && pwd)"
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
INFO_10="${C1}Terminal:${RST}  ${TERM_NAME}"
INFO_11="${C1}CPU:${RST}       ${CPU_NAME}"
INFO_12="${C1}Memory:${RST}    ${MEM_INFO}"
INFO_13="${C1}PE32+:${RST}     ${PELOADER_STAT}"
INFO_14=""
INFO_15="$(printf '\033[48;2;15;23;42m   \033[48;2;2;132;199m   \033[48;2;56;189;248m   \033[48;2;186;230;253m   \033[48;2;248;250;252m   \033[48;2;251;146;60m   \033[48;2;234;88;12m   \033[0m')"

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
