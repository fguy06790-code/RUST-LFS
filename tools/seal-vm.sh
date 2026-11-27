#!/bin/sh
# seal-vm.sh — run Seal Linux in a fast QEMU/KVM virtual machine, in a normal desktop window.
#
# On Windows this runs inside WSL 2 (the window appears on the Windows desktop through WSLg)
# and is several times faster than VirtualBox while Hyper-V is on. On Linux it just works.
#
#   sudo sh tools/seal-vm.sh install seal-linux-installer.iso   boot the ISO, install to the VM disk,
#                                                               then restart from the disk by itself
#   sudo sh tools/seal-vm.sh                                    start the installed VM
#   sudo sh tools/seal-vm.sh reset                              delete the VM disk (start over)
#
# Options (environment): SEAL_VM_DIR (default ~/seal-vm), SEAL_VM_RAM (MiB, default 4096),
# SEAL_VM_CPUS (default 4), SEAL_VM_DISK (GiB, default 60), SEAL_VM_FIRMWARE (uefi|bios).

set -eu

MODE="${1:-run}"
ISO="${2:-}"
USER_HOME="$(getent passwd "${SUDO_USER:-$(id -un)}" | cut -d: -f6)"
disk_installed() {
    # A disk holding an installed system is at least a few GiB; a fresh one is a few KiB.
    [ -f "$1" ] && qemu-img info -U "$1" 2>/dev/null | sed -n 's/^disk size: //p' | grep -q 'GiB'
}
DIR="${SEAL_VM_DIR:-}"
if [ -z "$DIR" ]; then
    DIR="${USER_HOME:-$HOME}/seal-vm"
    # Started as root without sudo (e.g. `wsl -u root ...`): use the VM that already exists in a
    # user's home instead of an empty one in /root.
    if [ "$MODE" != "install" ] && ! disk_installed "$DIR/seal-linux.qcow2" && [ "$(id -u)" = "0" ]; then
        for d in /home/*/seal-vm; do
            disk_installed "$d/seal-linux.qcow2" && { DIR="$d"; break; }
        done
    fi
fi
RAM="${SEAL_VM_RAM:-4096}"
CPUS="${SEAL_VM_CPUS:-4}"
DISK_GB="${SEAL_VM_DISK:-60}"
FIRMWARE="${SEAL_VM_FIRMWARE:-uefi}"
DISK="$DIR/seal-linux.qcow2"
VARS="$DIR/OVMF_VARS.fd"

die() { echo "seal-vm: $*" >&2; exit 1; }

command -v qemu-system-x86_64 >/dev/null 2>&1 || die "QEMU is missing (sudo apt install qemu-system-x86 ovmf)"
[ -w /dev/kvm ] || die "no access to /dev/kvm: run with sudo (KVM makes the VM fast)"
mkdir -p "$DIR"

case "$MODE" in
    reset)
        rm -f "$DISK" "$VARS"
        echo "seal-vm: VM disk deleted ($DISK)"
        exit 0
        ;;
    install)
        [ -f "$ISO" ] || die "usage: seal-vm.sh install <seal-linux-installer.iso>"
        ;;
    run)
        # Booting an empty disk only shows a firmware error: say what to do instead.
        if ! disk_installed "$DISK"; then
            die "no installed Seal Linux VM in $DIR yet; install it first: seal-vm.sh install <seal-linux-installer.iso>"
        fi
        ;;
    *) die "unknown mode '$MODE' (install, run, reset)" ;;
esac
echo "seal-vm: VM folder $DIR"

[ -f "$DISK" ] || qemu-img create -f qcow2 "$DISK" "${DISK_GB}G" >/dev/null

FW_ARGS=""
if [ "$FIRMWARE" = "uefi" ]; then
    CODE=""
    for c in /usr/share/OVMF/OVMF_CODE_4M.fd /usr/share/OVMF/OVMF_CODE.fd /usr/share/edk2/ovmf/OVMF_CODE.fd; do
        [ -f "$c" ] && { CODE="$c"; break; }
    done
    [ -n "$CODE" ] || die "UEFI firmware missing (sudo apt install ovmf) or use SEAL_VM_FIRMWARE=bios"
    if [ ! -f "$VARS" ]; then
        cp "$(dirname "$CODE")/$(basename "$CODE" | sed 's/CODE/VARS/')" "$VARS" 2>/dev/null \
            || die "cannot find the OVMF_VARS file next to $CODE"
    fi
    FW_ARGS="-drive if=pflash,format=raw,readonly=on,file=$CODE -drive if=pflash,format=raw,file=$VARS"
fi

# A desktop window: WSLg on Windows, the normal X11/Wayland session on Linux.
if [ -z "${DISPLAY:-}" ] && [ -S /tmp/.X11-unix/X0 ]; then
    export DISPLAY=:0
fi
DISPLAY_ARGS="-display gtk,zoom-to-fit=on,show-menubar=off"
[ -n "${DISPLAY:-}${WAYLAND_DISPLAY:-}" ] || DISPLAY_ARGS="-display none -vnc 127.0.0.1:0"

# Sound through WSLg's PulseAudio server (or the desktop's), when there is one.
AUDIO_ARGS=""
for pulse in /mnt/wslg/PulseServer "${XDG_RUNTIME_DIR:-/nonexistent}/pulse/native"; do
    if [ -S "$pulse" ]; then
        AUDIO_ARGS="-audiodev pa,id=snd0,server=unix:$pulse -device intel-hda -device hda-duplex,audiodev=snd0"
        break
    fi
done

MONITOR="$DIR/monitor.sock"

run_qemu() {
    # $1 = audio arguments, $2 = extra arguments (ISO + -no-reboot while installing)
    rm -f "$MONITOR"
    # shellcheck disable=SC2086
    qemu-system-x86_64 -name "Seal Linux" -enable-kvm -cpu host -smp "$CPUS" -m "$RAM" \
        -machine q35 $FW_ARGS \
        -device virtio-vga -usb -device usb-tablet -device usb-kbd \
        -netdev user,id=n0 -device virtio-net-pci,netdev=n0 \
        -drive "file=$DISK,if=virtio,format=qcow2,cache=$CACHE,discard=unmap" \
        -monitor "unix:$MONITOR,server=on,wait=off" \
        $1 $DISPLAY_ARGS $2
}

start_vm() {
    # QEMU refuses to start when the sound server does not answer (WSLg's sometimes times
    # out), so a quick failure with sound is retried without it.
    _t0="$(date +%s)"
    run_qemu "$AUDIO_ARGS" "$1" && return 0
    _rc=$?
    if [ -n "$AUDIO_ARGS" ] && [ $(( $(date +%s) - _t0 )) -lt 15 ]; then
        echo "seal-vm: the sound server did not answer; starting without sound"
        run_qemu "" "$1"
        return $?
    fi
    return "$_rc"
}

# Installing writes thousands of small files with fsync: cache=unsafe makes that much faster
# (a host crash mid-install only means installing again). Normal runs use the safe cache.
CACHE=writeback

if [ "$MODE" = "install" ]; then
    echo "seal-vm: booting $(basename "$ISO") — type sealinstall in the window."
    echo "seal-vm: after the install finishes and restarts, the VM starts from its own disk."
    # -no-reboot: the installer's "restart" ends this run, then the disk boots without the ISO.
    CACHE=unsafe
    start_vm "-drive file=$ISO,media=cdrom,readonly=on,if=none,id=cd0 -device ide-cd,drive=cd0,bootindex=0 -no-reboot" \
        || true
    sync
    if ! disk_installed "$DISK"; then
        echo "seal-vm: the disk looks empty (install not finished); start again with: seal-vm.sh install <iso>"
        exit 0
    fi
    echo "seal-vm: starting the installed system from its disk..."
    CACHE=writeback
fi
start_vm ""
