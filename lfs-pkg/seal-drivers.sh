#!/bin/sh
# seal-drivers — find every driver this computer needs and download it (and nothing else).
#
#   seal-drivers           detect the hardware and install what's missing (root, internet)
#   seal-drivers --list    show the hardware found and the drivers it needs; changes nothing
#   seal-drivers --auto    quiet mode used after every start and when hardware is plugged in
#   seal-drivers --wifi    only step 1 (Wi-Fi and network), e.g. right after installing
#
# In this order:
#   1. Wi-Fi and network first: Intel Wi-Fi gets Intel's own Linux driver firmware
#      (firmware-iwlwifi; the iwlwifi driver itself is part of Linux). Realtek, Qualcomm
#      Atheros, MediaTek and Broadcom get theirs.
#   2. Graphics: NVIDIA gets NVIDIA's own Linux driver, AMD gets AMD's Linux graphics stack
#      (amdgpu firmware + Mesa Vulkan and video), Intel gets Intel's media driver.
#   3. Everything else that is present: CPU microcode, laptop sound, Bluetooth, fingerprint
#      reader, a plugged-in printer, virtual machine tools. Firmware the kernel still reports
#      missing is looked up last.
# Ultra lightweight: nothing is installed for hardware this computer doesn't have.
#
# Windows driver installers (.exe) can't be used: they install Windows kernel drivers, which
# no Linux tool (Wine, peloader) can run. The vendors' Linux drivers above are the same
# hardware support.
#
# Settings (/etc/seal/drivers.conf):
#   SEAL_DRIVERS_AUTO=1          run after each start and on hardware hotplug (0 = only by hand)
#   SEAL_NVIDIA_PROPRIETARY=1    NVIDIA's own driver (0 = keep the open nouveau driver)
#   SEAL_PRINTING=0              1 = printer support even without a USB printer (network printers)
# Testing: SEAL_SYSFS, SEAL_CPUINFO, SEAL_VIRT and SEAL_KLOG point at fake hardware.

set -u

MODE=install
ONLY_NET=0
case "${1:-}" in
    --list|-l) MODE=list ;;
    --auto) MODE=auto ;;
    --wifi) ONLY_NET=1 ;;
    ""|--install) MODE=install ;;
    -h|--help) sed -n '2,31p' "$0" | sed 's/^# \{0,1\}//'; exit 0 ;;
    *) echo "seal-drivers: unknown option '$1' (try --help)" >&2; exit 2 ;;
esac

SEAL_DRIVERS_AUTO=1
SEAL_NVIDIA_PROPRIETARY=1
SEAL_PRINTING=0
# shellcheck disable=SC1091
[ -r /etc/seal/drivers.conf ] && . /etc/seal/drivers.conf

SYS="${SEAL_SYSFS:-/sys}"
CPUINFO="${SEAL_CPUINFO:-/proc/cpuinfo}"
LOG=/var/log/seal-drivers.log
export DEBIAN_FRONTEND=noninteractive
APT="apt-get -y -o DPkg::Lock::Timeout=600 -o Acquire::Retries=3 -o Dpkg::Options::=--force-confdef -o Dpkg::Options::=--force-confold"

say() { [ "$MODE" = auto ] || printf '%s\n' "$*"; }
log() { [ "$MODE" = list ] || printf '%s %s\n' "$(date '+%F %T')" "$*" >> "$LOG" 2>/dev/null; say "$*"; }

# Three groups, installed in this order: NET, then GPU (+ GPU_RECS), then REST.
NET=""; GPU=""; GPU_RECS=""; REST=""
add() { # add <group-variable> <package...>
    _g="$1"; shift
    eval "_cur=\" \${$_g} \""
    for _p in "$@"; do
        case "$_cur" in *" $_p "*) ;; *) _cur="$_cur$_p " ;; esac
    done
    eval "$_g=\"\$_cur\""
}
FOUND=""
found() { FOUND="${FOUND}  - $*
"; }
lc() { tr '[:upper:]' '[:lower:]'; }
readf() { [ -r "$1" ] && tr -d '\n' < "$1"; }

# --- What kind of machine -------------------------------------------------------------------
VIRT="${SEAL_VIRT:-}"
if [ -z "$VIRT" ]; then
    VIRT="$(systemd-detect-virt --vm 2>/dev/null || true)"
    [ -n "$VIRT" ] || VIRT=none
fi
LAPTOP=0
for b in "$SYS"/class/power_supply/BAT*; do [ -e "$b" ] && LAPTOP=1; done

secure_boot_on() {
    # The SecureBoot EFI variable: 4 attribute bytes, then 1 = on.
    for _f in "$SYS"/firmware/efi/efivars/SecureBoot-8be4df61-*; do
        [ -r "$_f" ] && [ "$(od -An -t u1 -j4 -N1 "$_f" 2>/dev/null | tr -d ' ')" = "1" ] && return 0
    done
    return 1
}

# --- PCI devices: Wi-Fi, Ethernet, graphics, sound -----------------------------------------------
NVIDIA_FOUND=0
# Broadcom Wi-Fi chips that only Broadcom's own "wl" driver (broadcom-sta) runs.
BRCM_WL_IDS=" 4311 4312 4315 4328 4329 432a 432b 432c 432d 4331 4353 4357 4358 4359 4365 43a0 43b1 4727 "
for d in "$SYS"/bus/pci/devices/*; do
    [ -r "$d/vendor" ] || continue
    ven="$(readf "$d/vendor" | lc)"; ven="${ven#0x}"
    dev="$(readf "$d/device" | lc)"; dev="${dev#0x}"
    cls="$(readf "$d/class" | lc)"; cls="${cls#0x}"
    case "$cls" in
        0280*)  # Wi-Fi
            case "$ven" in
                8086) found "Wi-Fi: Intel ($dev) - Intel's Linux Wi-Fi driver"; add NET firmware-iwlwifi ;;
                10ec) found "Wi-Fi: Realtek ($dev)"; add NET firmware-realtek ;;
                168c|17cb) found "Wi-Fi: Qualcomm Atheros ($dev)"; add NET firmware-atheros ;;
                14c3) found "Wi-Fi: MediaTek ($dev)"; add NET firmware-mediatek ;;
                14e4)
                    case "$BRCM_WL_IDS" in
                        *" $dev "*) found "Wi-Fi: Broadcom ($dev) - Broadcom's wl driver"; add NET broadcom-sta-dkms linux-headers-amd64 ;;
                        *) found "Wi-Fi: Broadcom ($dev)"; add NET firmware-brcm80211 ;;
                    esac ;;
                *) found "Wi-Fi: other ($ven:$dev)"; add NET firmware-misc-nonfree ;;
            esac ;;
        0200*)  # Ethernet
            case "$ven" in
                10ec) found "Ethernet: Realtek ($dev)"; add NET firmware-realtek ;;
                14e4) found "Ethernet: Broadcom ($dev)"; add NET firmware-bnx2 firmware-bnx2x ;;
            esac ;;
        03*)    # graphics
            case "$ven" in
                10de) found "Graphics: NVIDIA ($dev)"; NVIDIA_FOUND=1; add GPU firmware-nvidia-graphics ;;
                1002) found "Graphics: AMD ($dev) - AMD's Linux graphics (amdgpu + Mesa)"; add GPU firmware-amd-graphics mesa-vulkan-drivers mesa-va-drivers ;;
                8086) found "Graphics: Intel ($dev) - Intel's Linux graphics + media driver"; add GPU firmware-intel-graphics intel-media-va-driver-non-free mesa-vulkan-drivers ;;
                1234|1af4|15ad|80ee|1414) found "Graphics: virtual machine display ($ven:$dev)" ;;
                *) found "Graphics: other ($ven:$dev)" ;;
            esac ;;
        0401*|0403*)  # sound: Intel and AMD laptops use the SOF firmware
            case "$ven" in
                8086|1022) add REST firmware-sof-signed firmware-intel-sound alsa-ucm-conf ;;
            esac ;;
    esac
done

# --- USB devices: Wi-Fi / Bluetooth dongles, fingerprint readers, printers ---------------------
PRINTER=0; HP=0
for d in "$SYS"/bus/usb/devices/*; do
    [ -r "$d/idVendor" ] || continue
    ven="$(readf "$d/idVendor" | lc)"
    prod="$(readf "$d/product")"
    case "$ven" in
        8087) add NET firmware-iwlwifi ;;                       # Intel Bluetooth
        0bda) add NET firmware-realtek ;;                       # Realtek Wi-Fi / Bluetooth
        0e8d) add NET firmware-mediatek ;;                      # MediaTek Wi-Fi / Bluetooth
        148f) add NET firmware-misc-nonfree ;;                  # Ralink Wi-Fi
        0cf3) add NET firmware-atheros ;;                       # Atheros / Qualcomm Bluetooth
        0a5c) add NET bluez-firmware ;;                         # Broadcom Bluetooth
        27c6|06cb|138a) found "Fingerprint reader (${prod:-$ven})"; add REST fprintd libpam-fprintd ;;
        03f0) HP=1 ;;
    esac
    for i in "$d":*; do
        [ "$(readf "$i/bInterfaceClass" 2>/dev/null)" = "07" ] && { PRINTER=1; found "Printer: ${prod:-USB printer}"; }
    done
done

# --- NVIDIA: NVIDIA's own Linux driver when the card is supported ----------------------------------
NVIDIA_NOTE=""
nvidia_pick() { nvidia-detect 2>/dev/null | grep -Eo '^ *nvidia-[a-z0-9-]*driver' | tr -d ' ' | head -n1; }
if [ "$NVIDIA_FOUND" = 1 ]; then
    if [ "$SEAL_NVIDIA_PROPRIETARY" != 1 ]; then
        NVIDIA_NOTE="NVIDIA: open nouveau driver (SEAL_NVIDIA_PROPRIETARY=0)"
    elif secure_boot_on; then
        NVIDIA_NOTE="NVIDIA: Secure Boot is on, so the open nouveau driver stays (NVIDIA's driver would need a signing key enrolled in the firmware)"
    else
        pkg=""
        if command -v nvidia-detect >/dev/null 2>&1; then
            pkg="$(nvidia_pick)"
        elif [ "$MODE" != list ] && [ -z "${SEAL_SYSFS:-}" ]; then
            $APT install --no-install-recommends nvidia-detect >/dev/null 2>&1 && pkg="$(nvidia_pick)"
        else
            pkg="nvidia-driver"   # --list without nvidia-detect: the usual answer
        fi
        if [ -n "$pkg" ]; then
            NVIDIA_NOTE="NVIDIA: $pkg - NVIDIA's own Linux driver (active after a restart)"
            add GPU_RECS "$pkg"; add GPU linux-headers-amd64
        else
            NVIDIA_NOTE="NVIDIA: this card is too old for NVIDIA's current drivers; the open nouveau driver stays"
        fi
    fi
fi

# --- Only on real hardware: CPU microcode, laptop thermal control ----------------------------------
CPU_VENDOR="$(awk -F': ' '/^vendor_id/ {print $2; exit}' "$CPUINFO" 2>/dev/null)"
CPU_NAME="$(awk -F': ' '/^model name/ {print $2; exit}' "$CPUINFO" 2>/dev/null)"
[ -n "$CPU_NAME" ] && found "CPU: $CPU_NAME"
if [ "$VIRT" = none ]; then
    case "$CPU_VENDOR" in
        GenuineIntel) add REST intel-microcode; [ "$LAPTOP" = 1 ] && add REST thermald ;;
        AuthenticAMD) add REST amd64-microcode ;;
    esac
fi

# --- Printing: only with a printer (or SEAL_PRINTING=1 for network printers) ------------------------
if [ "$PRINTER" = 1 ] || [ "$SEAL_PRINTING" = 1 ]; then
    add REST cups ipp-usb print-manager sane-airscan
    [ "$PRINTER" = 1 ] && add REST cups-filters printer-driver-gutenprint
    [ "$HP" = 1 ] && add REST hplip
fi

# --- Virtual machines ----------------------------------------------------------------------------------
case "$VIRT" in
    none) ;;
    kvm|qemu) found "Virtual machine: QEMU/KVM"; add REST qemu-guest-agent spice-vdagent ;;
    vmware) found "Virtual machine: VMware"; add REST open-vm-tools open-vm-tools-desktop ;;
    microsoft) found "Virtual machine: Hyper-V"; add REST hyperv-daemons ;;
    oracle) found "Virtual machine: VirtualBox (guest additions: VirtualBox menu Devices > Insert Guest Additions)" ;;
    *) found "Virtual machine: $VIRT" ;;
esac

if [ "$ONLY_NET" = 1 ]; then GPU=""; GPU_RECS=""; REST=""; fi

# --- Which of those are missing -----------------------------------------------------------------------
installed() { dpkg-query -W -f='${Status}' "$1" 2>/dev/null | grep -q 'install ok installed'; }
in_release() { apt-cache show "$1" >/dev/null 2>&1; }
missing_of() { _m=""; for _p in $1; do installed "$_p" || _m="$_m $_p"; done; printf '%s' "$_m"; }
M_NET="$(missing_of "$NET")"; M_GPU="$(missing_of "$GPU")"
M_RECS="$(missing_of "$GPU_RECS")"; M_REST="$(missing_of "$REST")"
ALL_MISSING="$M_NET$M_GPU$M_RECS$M_REST"

if [ "$MODE" = list ]; then
    printf 'Hardware found:\n%s' "${FOUND:-  (nothing that needs extra drivers)
}"
    [ -n "$NVIDIA_NOTE" ] && printf '  - %s\n' "$NVIDIA_NOTE"
    [ "$LAPTOP" = 1 ] && printf '  - Laptop (battery)\n'
    show() { # show <title> <packages>
        [ -n "$(printf '%s' "$2" | tr -d ' ')" ] || return 0
        printf '\n%s:\n' "$1"
        for p in $2; do
            if installed "$p"; then s="installed"; elif in_release "$p"; then s="missing"; else s="not available here"; fi
            printf '  %-34s %s\n' "$p" "$s"
        done
    }
    show "1. Wi-Fi and network (installed first)" "$NET"
    show "2. Graphics" "$GPU $GPU_RECS"
    show "3. Other hardware" "$REST"
    if [ -n "$ALL_MISSING" ]; then
        printf '\nRun  sudo seal-drivers  to install the missing ones.\n'
    else
        printf '\nEverything this computer needs is installed.\n'
    fi
    exit 0
fi

# --- Install ------------------------------------------------------------------------------------------
[ "$(id -u)" = 0 ] || { echo "seal-drivers: run as root: sudo seal-drivers" >&2; exit 1; }
if [ "$MODE" = auto ] && [ "$SEAL_DRIVERS_AUTO" != 1 ]; then exit 0; fi
mkdir -p /var/lib/seal

# Auto mode stays out of the way: during the first two minutes after boot it does nothing
# (hotplug events from boot itself; seal-drivers.timer runs it at 3 minutes), so startup is
# never held up. After that, at most one minute of waiting for the network.
online() { getent hosts deb.debian.org >/dev/null 2>&1; }
if [ "$MODE" = auto ]; then
    up="$(cut -d. -f1 /proc/uptime 2>/dev/null || echo 999)"
    [ "$up" -lt 120 ] && exit 0
    if [ -n "$ALL_MISSING" ]; then
        tries=0
        while ! online && [ "$tries" -lt 12 ]; do sleep 5; tries=$((tries + 1)); done
    fi
fi

# Debian keeps firmware in non-free-firmware and the NVIDIA / Broadcom drivers in non-free.
ensure_components() {
    _changed=1
    if [ -f /etc/apt/sources.list ]; then
        for c in contrib non-free non-free-firmware; do
            if grep -Eq '^deb .*debian' /etc/apt/sources.list && ! grep -Eq "^deb .*debian.* main.*( $c( |$))" /etc/apt/sources.list; then
                sed -i -E "/^deb .*debian/ s/( main)( |$)/\1 $c\2/" /etc/apt/sources.list; _changed=0
            fi
        done
    fi
    for f in /etc/apt/sources.list.d/*.sources; do
        [ -f "$f" ] || continue
        for c in contrib non-free non-free-firmware; do
            if grep -q '^Components:.*main' "$f" && ! grep -Eq "^Components:.*( $c( |$))" "$f"; then
                sed -i -E "s/^(Components:.*)$/\1 $c/" "$f"; _changed=0
            fi
        done
    done
    return $_changed
}

# install_group <title> <recommends: yes|no> <packages>
install_group() {
    _list=""; for _p in $3; do in_release "$_p" && _list="$_list $_p"; done
    [ -n "$_list" ] || return 0
    log "seal-drivers: $1:$_list"
    _opts="--no-install-recommends"; [ "$2" = yes ] && _opts=""
    # shellcheck disable=SC2086
    if [ "$MODE" = auto ]; then $APT install $_opts $_list >> "$LOG" 2>&1; else $APT install $_opts $_list; fi
}

if [ -n "$ALL_MISSING" ]; then
    if ! online; then
        log "seal-drivers: no internet; will try again at the next start (missing:$ALL_MISSING)"
        exit 0
    fi
    ensure_components && log "seal-drivers: added Debian's contrib / non-free sections for drivers and firmware"
    $APT update >/dev/null 2>&1 || log "seal-drivers: could not refresh the package lists"
    install_group "1. Wi-Fi and network" no "$M_NET" || log "seal-drivers: Wi-Fi / network firmware failed (see $LOG)"
    install_group "2. Graphics" no "$M_GPU" || log "seal-drivers: graphics firmware failed (see $LOG)"
    if [ -n "$M_RECS" ]; then
        if install_group "2. NVIDIA driver" yes "$M_RECS"; then
            : > /run/reboot-required 2>/dev/null
            log "seal-drivers: restart to switch to NVIDIA's driver"
        else
            log "seal-drivers: NVIDIA's driver failed to install (see $LOG)"
        fi
    fi
    install_group "3. Other hardware" no "$M_REST" || log "seal-drivers: some packages failed (see $LOG)"
    # Wi-Fi firmware loads when the driver starts; reload the Wi-Fi drivers so it works now.
    if [ -n "$M_NET" ] && [ -z "${SEAL_SYSFS:-}" ] && [ -d /run/systemd/system ]; then
        for m in iwlwifi rtw88_pci rtw89_pci ath11k_pci ath10k_pci mt7921e brcmfmac; do
            if lsmod 2>/dev/null | grep -q "^$m "; then modprobe -r "$m" 2>/dev/null; modprobe "$m" 2>/dev/null; fi
        done
    fi
else
    log "seal-drivers: everything this computer needs is installed"
fi

# Safety net: firmware the kernel asked for and did not find (a device the lists above miss).
KLOG="${SEAL_KLOG:-}"
klog() { if [ -n "$KLOG" ]; then cat "$KLOG"; else journalctl -k -b --no-pager -q 2>/dev/null || dmesg 2>/dev/null; fi; }
if [ "$ONLY_NET" = 0 ] && [ "$VIRT" = none ] && online && klog | grep -Eq 'Direct firmware load for .* failed|firmware: failed to load'; then
    installed isenkram-cli || $APT install --no-install-recommends isenkram-cli >> "$LOG" 2>&1
    if command -v isenkram-autoinstall-firmware >/dev/null 2>&1; then
        log "seal-drivers: looking up firmware the kernel reported missing"
        isenkram-autoinstall-firmware >> "$LOG" 2>&1 || true
    fi
fi

[ -n "$NVIDIA_NOTE" ] && log "seal-drivers: $NVIDIA_NOTE"
printf '%s\n' "$(date '+%F %T')" > /var/lib/seal/drivers.last-run
exit 0
