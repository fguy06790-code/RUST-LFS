#!/bin/sh
# seal-run-exe — open any Windows program or file on Seal Linux.
#
# Double-clicking an .exe/.msi/.bat, "./program.exe" in a terminal (binfmt_misc) and
# `seal-run-exe file` all come here.
#
#   0. WinBoat — real Windows in a virtual machine, once its Windows is set up (seal-winboat).
#      Every program and file opens there as a normal window. Until it is set up (or on PCs
#      that can't run a Windows VM), Seal's own Windows layer below is used:
#   1. peloader — Seal's Windows API, the LiberNT DLLs (/usr/lib/peloader/sys32) and the DLLs you
#      copied from your own Windows (~/.local/share/peloader/drive_c/windows/system32).
#        * terminal programs: run with peloader; if they stop because they called a Windows
#          function peloader does not have yet (or crash), they are run again with Wine.
#        * window programs: run with peloader when `peloader --check` finds every function they
#          import; otherwise with Wine (peloader's window support is still basic).
#   2. Wine — for everything peloader cannot run: 32-bit programs, programs needing functions
#      peloader lacks, .msi installers, .bat/.cmd scripts, shortcuts.
#
#   seal-run-exe program.exe [args...]
#   SEAL_EXE_ENGINE=peloader seal-run-exe program.exe     force one engine (winboat | peloader | wine)
#   /etc/seal/exe.conf: SEAL_EXE_ENGINE=auto (default) | winboat | peloader | wine
#
# Terminal programs opened from the desktop get a terminal window so you can see them.

set -u

if [ $# -lt 1 ] || [ "$1" = "-h" ] || [ "$1" = "--help" ]; then
    sed -n '2,24p' "$0" | sed 's/^# \{0,1\}//'
    exit 0
fi

FILE="$1"
shift
# Absolute path: a terminal window opened below starts in another folder.
case "$FILE" in /*) ;; *) FILE="$PWD/$FILE" ;; esac
# shellcheck disable=SC1091
[ -z "${SEAL_EXE_ENGINE:-}" ] && [ -r /etc/seal/exe.conf ] && . /etc/seal/exe.conf
ENGINE="${SEAL_EXE_ENGINE:-auto}"
NAME="$(basename "$FILE")"
LOG="${XDG_RUNTIME_DIR:-/tmp}/seal-run-exe.$$.log"
trap 'rm -f "$LOG" "$LOG.rc"' EXIT
# Ctrl+C / closing the window stops everything (the EXIT trap still cleans up).
trap 'exit 130' INT
trap 'exit 143' TERM

have() { command -v "$1" >/dev/null 2>&1; }
in_terminal() { [ -t 1 ] || [ -t 2 ]; }
graphical() { [ -n "${WAYLAND_DISPLAY:-}${DISPLAY:-}" ]; }

say() {
    # say <error|info> <message>: terminal text, or a desktop dialog when there is no terminal.
    if in_terminal || ! graphical; then
        printf 'seal-run-exe: %s\n' "$2" >&2
    elif have kdialog; then
        if [ "$1" = "error" ]; then kdialog --title "Windows program" --error "$2"; else kdialog --title "Windows program" --sorry "$2"; fi
    elif have notify-send; then
        notify-send -a "Windows program" "$NAME" "$2"
    else
        printf 'seal-run-exe: %s\n' "$2" >&2
    fi
}

[ -e "$FILE" ] || { say error "$FILE does not exist."; exit 2; }

# Re-open in a terminal window for terminal programs started from the desktop.
open_terminal() {
    if [ -z "${SEAL_IN_TERMINAL:-}" ] && ! in_terminal && graphical; then
        for term in konsole x-terminal-emulator xterm; do
            if have "$term"; then
                if [ "$term" = "konsole" ]; then
                    exec konsole --hold --workdir "$PWD" -e env SEAL_IN_TERMINAL=1 SEAL_EXE_ENGINE="$ENGINE" "$0" "$FILE" "$@"
                fi
                exec "$term" -e env SEAL_IN_TERMINAL=1 SEAL_EXE_ENGINE="$ENGINE" "$0" "$FILE" "$@"
            fi
        done
    fi
}

run_wine() {
    # run_wine <wine arguments...>
    if ! have wine; then
        say error "$NAME needs Wine, which is not installed. Install it with:  seal-store install wine"
        return 127
    fi
    export WINEDEBUG="${WINEDEBUG:--all}"
    prefix="${WINEPREFIX:-$HOME/.wine}"
    if [ ! -d "$prefix" ]; then
        printf 'seal-run-exe: setting up Wine for the first time (takes a moment)...\n' >&2
    elif [ ! -d "$prefix/drive_c/windows/syswow64" ] && dpkg -s wine32:i386 >/dev/null 2>&1; then
        # Made before 32-bit Wine was installed: add the 32-bit half so 32-bit programs start.
        printf 'seal-run-exe: adding 32-bit support to Wine (once)...\n' >&2
        wine wineboot -u >/dev/null 2>&1
    fi
    wine "$@"
}

# peloader for a terminal program: stderr is shown live and kept, to see why it stopped.
run_peloader_console() {
    { { peloader "$FILE" "$@"; echo $? > "$LOG.rc"; } 2>&1 1>&3 3>&- | tee "$LOG" >&2; } 3>&1
    rc="$(cat "$LOG.rc" 2>/dev/null || echo 1)"
    return "$rc"
}

peloader_gave_up() {
    # $1 = exit code. True when peloader lacked something (not when the program itself failed).
    case "$1" in 130|143) return 1 ;; esac   # stopped by you (Ctrl+C) or closed: not a failure
    [ "$1" -ge 128 ] && return 0              # crashed (killed by a signal)
    [ "$1" -ne 0 ] && grep -qE 'unimplemented function|load failed|unhandled exception|execution error' "$LOG" 2>/dev/null
}

# 0. WinBoat: real Windows, once it is set up. Returns 0 when the file was opened there.
winboat_try() {
    have seal-winboat || return 1
    if seal-winboat ready; then
        seal-winboat open "$FILE" "$@" && return 0
        say info "WinBoat could not open $NAME; using Seal's own Windows layer this time."
        return 1
    fi
    # WinBoat installed but its Windows not set up yet: offer the one-time setup (asked once).
    if [ -x /opt/winboat/winboat ] && [ ! -f "$HOME/.winboat/docker-compose.yml" ] \
        && [ ! -e "$HOME/.config/seal/winboat-asked" ] && graphical && have kdialog && ! in_terminal; then
        mkdir -p "$HOME/.config/seal" && : > "$HOME/.config/seal/winboat-asked"
        if kdialog --title "Windows programs" --yesno "Seal opens Windows programs in WinBoat: real Windows, shown as normal windows.

WinBoat's Windows isn't set up yet. WinBoat downloads Windows and installs it once (about 30 minutes; you pick a user name and password).

Set it up now? ($NAME opens with Seal's own Windows layer this time.)"; then
            seal-winboat setup
        fi
    fi
    return 1
}
case "$ENGINE" in
    auto|winboat)
        if winboat_try "$@"; then exit 0; fi
        if [ "$ENGINE" = winboat ]; then
            say error "WinBoat isn't ready for $NAME. Check:  seal-winboat status"
            exit 3
        fi ;;
esac

lower="$(printf '%s' "$NAME" | tr '[:upper:]' '[:lower:]')"
case "$lower" in
    *.msi)
        run_wine msiexec /i "$FILE" "$@"; exit $? ;;
    *.bat|*.cmd)
        open_terminal "$@"
        run_wine cmd /c "$FILE" "$@"; exit $? ;;
    *.lnk|*.url)
        run_wine start /unix "$FILE" "$@"; exit $? ;;
esac

# Windows programs (.exe, .com, .scr, or anything starting with "MZ").
CHECK="$(peloader --check "$FILE" 2>/dev/null)"
CHECK_RC=$?
KIND="console"
case "$CHECK" in
    *" gui:"*) KIND="gui" ;;
esac

choose="peloader"
case "$ENGINE" in
    wine) choose="wine" ;;
    peloader) choose="peloader" ;;
    *)
        if ! have peloader || [ "$CHECK_RC" -eq 4 ]; then
            choose="wine"                      # 32-bit or not a PE32+ program
        elif [ "$KIND" = "gui" ] && [ "$CHECK_RC" -ne 0 ] && have wine; then
            choose="wine"                      # window program using functions peloader lacks
        fi
        ;;
esac
[ "$KIND" = "console" ] && open_terminal "$@"

if [ "$choose" = "wine" ]; then
    if [ "$CHECK_RC" -eq 4 ] && ! have wine; then
        say error "$NAME is a 32-bit (or non-x86-64) Windows program. Seal's peloader runs 64-bit programs; install Wine for this one:  seal-store install wine"
        exit 127
    fi
    run_wine "$FILE" "$@"
    exit $?
fi

if [ "$KIND" = "console" ]; then
    run_peloader_console "$@"
    rc=$?
else
    peloader "$FILE" "$@" 2> "$LOG"
    rc=$?
    cat "$LOG" >&2 2>/dev/null
fi

if [ "$ENGINE" = "auto" ] && peloader_gave_up "$rc" && have wine; then
    missing="$(grep -o 'unimplemented function [^ ]*' "$LOG" | head -3 | sed 's/unimplemented function //' | tr '\n' ' ')"
    printf '\nseal-run-exe: peloader does not have everything %s needs yet%s; running it with Wine.\n\n' \
        "$NAME" "${missing:+ ($missing)}" >&2
    run_wine "$FILE" "$@"
    exit $?
fi
hint=""
if [ "$ENGINE" = "auto" ] && ! have wine && { peloader_gave_up "$rc" || [ "$CHECK_RC" -ne 0 ]; }; then
    hint=" peloader does not have everything this program needs yet; Wine can run it:  seal-store install wine"
fi
if [ "$rc" -ne 0 ] && [ "$KIND" = "gui" ] && ! in_terminal; then
    say error "$NAME stopped (exit code $rc). $(grep -m1 -E 'load failed|exception|error' "$LOG" 2>/dev/null)$hint"
elif [ "$rc" -ne 0 ] && [ -n "$hint" ]; then
    printf '\nseal-run-exe:%s\n' "$hint" >&2
fi
exit "$rc"
