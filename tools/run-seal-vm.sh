#!/bin/sh
# Launch Seal Linux 1.0 Live ISO in a real UEFI QEMU/KVM virtual machine.
# Usage:
#   sudo ./tools/run-seal-vm.sh [path-to-iso]

set -eu
SCRIPT_DIR="$(cd "$(dirname "$0")" && pwd)"
ROOT_DIR="$(cd "${SCRIPT_DIR}/.." && pwd)"
ISO="${1:-${ROOT_DIR}/seal-linux-1.0-lfs-x86_64.iso}"
MEM="${MEM:-4G}"
CPUS="${CPUS:-4}"
VGA="${VGA:-virtio}"
VARS_COPY="/tmp/seal-vm-ovmf-vars.fd"

[ -f "${ISO}" ] || { echo "error: ISO not found: ${ISO}" >&2; exit 1; }
command -v qemu-system-x86_64 >/dev/null 2>&1 || {
    echo "error: qemu-system-x86_64 not installed (run: sudo apt-get install -y qemu-system-x86 ovmf)" >&2
    exit 1
}

OVMF_CODE=""
OVMF_VARS=""
if [ -f /usr/share/OVMF/OVMF_CODE_4M.fd ] && [ -f /usr/share/OVMF/OVMF_VARS_4M.fd ]; then
    OVMF_CODE="/usr/share/OVMF/OVMF_CODE_4M.fd"
    OVMF_VARS="/usr/share/OVMF/OVMF_VARS_4M.fd"
elif [ -f /usr/share/OVMF/OVMF_CODE.fd ] && [ -f /usr/share/OVMF/OVMF_VARS.fd ]; then
    OVMF_CODE="/usr/share/OVMF/OVMF_CODE.fd"
    OVMF_VARS="/usr/share/OVMF/OVMF_VARS.fd"
else
    echo "error: OVMF UEFI firmware not found in /usr/share/OVMF" >&2
    exit 1
fi

cp -f "${OVMF_VARS}" "${VARS_COPY}"

KVM_ARGS=""
if [ -r /dev/kvm ] && [ -w /dev/kvm ]; then
    KVM_ARGS="-enable-kvm -cpu host"
fi

echo "==> Launching Seal Linux 1.0 UEFI VM (RAM=${MEM}, CPUs=${CPUS}, VGA=${VGA})"
echo "    ISO: ${ISO}"
# shellcheck disable=SC2086
exec qemu-system-x86_64 \
    ${KVM_ARGS} \
    -machine q35 \
    -m "${MEM}" \
    -smp "${CPUS}" \
    -vga "${VGA}" \
    -device qemu-xhci \
    -device usb-tablet \
    -nic user,model=virtio-net-pci \
    -drive "if=pflash,format=raw,readonly=on,file=${OVMF_CODE}" \
    -drive "if=pflash,format=raw,file=${VARS_COPY}" \
    -cdrom "${ISO}"
