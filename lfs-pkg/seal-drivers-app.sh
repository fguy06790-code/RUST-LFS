#!/bin/sh
# seal-drivers-app — the "Drivers" app in the menu: shows which drivers this computer needs
# and installs the missing ones after one question (runs in a terminal window).
set -u
if [ -z "${SEAL_IN_TERMINAL:-}" ] && [ ! -t 1 ] && command -v konsole >/dev/null 2>&1; then
    exec konsole --hold -e env SEAL_IN_TERMINAL=1 "$0"
fi
printf '\033[1;36mSeal Drivers\033[0m - finds every driver this computer needs\n\n'
seal-drivers --list
if seal-drivers --list | grep -q 'sudo seal-drivers'; then
    printf '\nInstall the missing drivers now? [Y/n] '
    read -r answer
    case "$answer" in
        n|N|no|NO) echo "Nothing installed. Run  sudo seal-drivers  any time." ;;
        *) sudo seal-drivers && printf '\n\033[1;32mDone.\033[0m\n' ;;
    esac
fi
