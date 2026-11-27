#!/bin/sh
# seal-help — every Seal Linux terminal command and what it does.
# Installed as /usr/bin/seal-help and /help, so typing `/help` (or `help`) shows it.
#   seal-help            all commands
#   seal-help <word>     only the lines that mention <word> (e.g. `seal-help windows`)

FILTER="${1:-}"

if [ -t 1 ]; then
    B="$(printf '\033[1m')"; C="$(printf '\033[38;2;56;189;248m')"; O="$(printf '\033[38;2;249;115;22m')"
    D="$(printf '\033[2m')"; R="$(printf '\033[0m')"
else
    B=""; C=""; O=""; D=""; R=""
fi

LIVE=0
grep -q 'boot=live' /proc/cmdline 2>/dev/null && LIVE=1

section() { [ -z "$FILTER" ] && printf '\n%s%s%s%s\n' "$B" "$C" "$1" "$R"; }
cmd() {
    # cmd <command> <description> [needs-command]
    if [ -n "${3:-}" ] && ! command -v "$3" >/dev/null 2>&1; then
        return 0
    fi
    if [ -n "$FILTER" ]; then
        printf '%s %s\n' "$1" "$2" | grep -qi -- "$FILTER" || return 0
    fi
    printf '  %s%-38s%s %s\n' "$O" "$1" "$R" "$2"
}

[ -z "$FILTER" ] && printf '%s%sSeal Linux commands%s   %s(type a command and press Enter; seal-help <word> searches)%s\n' "$B" "$C" "$R" "$D" "$R"

if [ "$LIVE" = "1" ]; then
    section "Install Seal Linux"
    cmd "sealinstall" "Install Seal Linux to a disk (guided: disk, name, password, desktop)" sealinstall
    cmd "sealinstall --advanced" "Installer menu with every option (dual-boot partition, filesystem, ...)" sealinstall
    cmd "nmtui" "Connect to Wi-Fi or set up the network before installing" nmtui
    cmd "lsblk" "List disks and partitions" lsblk
fi

section "Apps (Seal Store)"
cmd "seal-store" "Open the Seal Store (app window on the desktop, menu in a terminal)" seal-store
cmd "install <app>" "Install an app, e.g. install firefox  (same as seal-store install)" seal-store
cmd "remove <app>" "Uninstall an app (same as seal-store remove)" seal-store
cmd "search <words>" "Search Debian packages and Flathub apps (seal-store search)" seal-store
cmd "update" "Update the whole system and all apps (seal-store update)" seal-store
cmd "seal-store list" "Show installed apps" seal-store
cmd "seal-store info <app>" "Details about an app before installing it" seal-store
cmd "flatpak install flathub <id>" "Install a Flathub app directly (e.g. org.mozilla.firefox)" flatpak
cmd "sudo apt install <package>" "Install a Debian package directly" apt

section "Windows programs (.exe)"
cmd "WinBoat (in the menu)" "Real Windows in a window: set it up once, then every .exe opens in it" seal-winboat
cmd "seal-winboat status" "Is WinBoat installed and its Windows set up? Where do .exe files open?" seal-winboat
cmd "seal-winboat open program.exe" "Open a program or file in WinBoat's Windows" seal-winboat
cmd "sudo seal-winboat install" "Install WinBoat (PCs with virtualization, 8 GB RAM, 40 GB free)" seal-winboat
cmd "seal-run-exe program.exe" "Open any Windows program or file (same as double-clicking it)" seal-run-exe
cmd "peloader program.exe" "Run a 64-bit program with Seal's Windows API + LiberNT DLLs only" peloader
cmd "peloader --check program.exe" "Can peloader run it? Lists Windows functions it is missing" peloader
cmd "wine program.exe" "Run a program with Wine (32-bit programs, .msi installers, ...)" wine
cmd "seal-store windows" "Status of Windows support (peloader, DLLs, .exe double-click)" seal-store
cmd "seal-store windows setup" "Install or repair Windows support and the LiberNT DLLs" seal-store
cmd "sudo seal-libernt-ensure" "Check the LiberNT DLLs and download them if missing (--force: again)" seal-libernt-ensure
cmd "seal-store windows import" "Copy DLLs from your own Windows install (dual-boot or USB disk)" seal-store
cmd "seal-store windows search <words>" "Search the Windows app catalog (winget)" seal-store
cmd "seal-store windows get <id>" "Download a Windows app's installer to ~/Downloads/Windows" seal-store

section "Settings"
cmd "systemsettings" "System Settings, the settings app (also in the dock and the menu)" systemsettings
cmd "seal-settings" "Settings from the terminal: display, sound, Wi-Fi, Bluetooth, power, look" seal-settings
cmd "seal-settings display" "Screens: resolution, scale, rotation, brightness, night light" seal-settings
cmd "seal-settings audio volume 50" "Set the volume (mute toggles mute)" seal-settings
cmd "seal-settings network scan" "List Wi-Fi networks (network connect <name> asks for the password)" seal-settings
cmd "seal-settings bluetooth on" "Turn Bluetooth on or off, scan for devices" seal-settings
cmd "seal-settings power profile balanced" "Power mode: performance, balanced or power-saver" seal-settings
cmd "seal-settings customize" "Theme, icons, dock position, widgets, default browser, effects" seal-settings
cmd "seal-settings system" "Computer name, time zone, keyboard layout, disks" seal-settings
cmd "seal-settings bootloader timeout 5" "Boot menu wait time and default entry" seal-settings
cmd "seal-effects lite|full" "Desktop effects: lite (fast) or full (blur and glass)" seal-effects

section "Drivers"
cmd "seal-drivers --list" "Show this computer's hardware and the drivers it needs (changes nothing)" seal-drivers
cmd "sudo seal-drivers" "Install missing drivers: Wi-Fi first, then NVIDIA / AMD / Intel graphics, then the rest" seal-drivers
cmd "Drivers (in the menu)" "The same as a window: shows what it found, installs with one question" seal-drivers
cmd "/etc/seal/drivers.conf" "Settings: SEAL_NVIDIA_PROPRIETARY=0 keeps the open NVIDIA driver, SEAL_PRINTING=1 adds network printers" seal-drivers

section "System"
cmd "update" "Install all updates (Debian, Flathub apps, Chrome)" seal-store
cmd "seal-setup-desktop" "Re-run desktop setup: Plasma, store, Chrome, Windows support" seal-setup-desktop
cmd "sealfetch" "System info with the Seal logo" sealfetch
cmd "sealflash" "Write an ISO to a USB stick (sealflash list shows sticks)" sealflash
cmd "seal" "Seal source-package manager (build and install Seal recipes)" seal
cmd "sudo reboot" "Restart the computer" reboot
cmd "sudo poweroff" "Shut down the computer" poweroff

section "Terminal basics"
cmd "ls" "List files in this folder (ls -l for details)"
cmd "cd <folder>" "Go into a folder (cd .. goes back up, cd alone goes home)"
cmd "pwd" "Show which folder you are in"
cmd "cp <from> <to>" "Copy a file (cp -r for folders)"
cmd "mv <from> <to>" "Move or rename a file"
cmd "rm <file>" "Delete a file (there is no undo)"
cmd "mkdir <name>" "Make a new folder"
cmd "nano <file>" "Edit a text file (Ctrl+O saves, Ctrl+X quits)" nano
cmd "man <command>" "Manual for a command (q quits)" man
cmd "sudo <command>" "Run a command as administrator (asks your password)" sudo
cmd "clear" "Clear the screen"

[ -z "$FILTER" ] && printf '\n%sMore help for one command: <command> --help%s\n' "$D" "$R"
exit 0
