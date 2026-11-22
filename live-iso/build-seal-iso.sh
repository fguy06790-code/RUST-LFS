#!/bin/sh
# Build a lightweight, hybrid BIOS+UEFI bootable Seal Linux Live ISO featuring:
#   - `seal`        (custom Rust package manager)
#   - `sealinstall` (archinstall-style guided installer & config manager)
#   - `peloader` + `peloader-gui` (Rust PE32+ loader + X11 Win32 backend)
#   - Seal Linux custom logo, /etc/os-release, and KDE About-This-System branding
#   - Choice of ultra-lightweight `plasma-lite` (no KDE bloat) or `minimal-console`
#
# Usage:
#   sudo ./live-iso/build-seal-iso.sh --profile plasma-lite --out seal-linux-plasma-lite.iso
#   sudo ./live-iso/build-seal-iso.sh --profile minimal-console --out seal-linux-minimal.iso

set -eu

SCRIPT_DIR="$(cd "$(dirname "$0")" && pwd)"
ROOT_DIR="$(cd "${SCRIPT_DIR}/.." && pwd)"

PROFILE="${PROFILE:-plasma-lite}"     # plasma-lite | minimal-console
DEBIAN_SUITE="${DEBIAN_SUITE:-bookworm}"
DEBIAN_MIRROR="${DEBIAN_MIRROR:-http://deb.debian.org/debian}"
ISO_OUT=""
WORK_DIR="${WORK_DIR:-/var/tmp/seal-live-iso}"
DRY_RUN="${DRY_RUN:-0}"

usage() {
    cat << 'EOF'
build-seal-iso.sh — Build a lightweight bootable Seal Linux Live ISO

OPTIONS:
    --profile <name>    plasma-lite (default, lightweight KDE Plasma) or minimal-console (~350MB)
    --out <path>        Output ISO path (default: seal-linux-0.1.0-<profile>-x86_64.iso)
    --work-dir <path>   Temporary build workspace (default: /var/tmp/seal-live-iso)
    --dry-run           Print build steps without modifying system or running debootstrap
    -h, --help          Show this help
EOF
}

while [ $# -gt 0 ]; do
    case "$1" in
        --profile)  PROFILE="${2:?--profile requires a value}"; shift 2 ;;
        --out)      ISO_OUT="${2:?--out requires a path}"; shift 2 ;;
        --work-dir) WORK_DIR="${2:?--work-dir requires a path}"; shift 2 ;;
        --dry-run)  DRY_RUN=1; shift ;;
        -h|--help)  usage; exit 0 ;;
        *)          echo "error: unknown option '$1'" >&2; exit 2 ;;
    esac
done

case "${PROFILE}" in
    plasma-lite|minimal-console) ;;
    *) echo "error: invalid --profile '${PROFILE}' (expected plasma-lite or minimal-console)" >&2; exit 2 ;;
esac

[ -n "${ISO_OUT}" ] || ISO_OUT="${ROOT_DIR}/seal-linux-0.1.0-${PROFILE}-x86_64.iso"

log() { printf '==> [seal-iso] %s\n' "$*"; }

CHROOT_DIR="${WORK_DIR}/chroot"
ISO_DIR="${WORK_DIR}/iso"

cleanup() {
    [ "${DRY_RUN}" = "1" ] && return 0
    for mp in dev/pts dev proc sys run; do
        mountpoint -q "${CHROOT_DIR}/${mp}" 2>/dev/null && umount -l "${CHROOT_DIR}/${mp}" || true
    done
}
trap cleanup EXIT INT TERM

if [ "${DRY_RUN}" = "1" ]; then
    log "DRY-RUN: profile=${PROFILE} suite=${DEBIAN_SUITE} out=${ISO_OUT}"
    printf '[dry-run] build seal, sealinstall, peloader, peloader-gui (offline Rust)\n'
    printf '[dry-run] debootstrap --arch=amd64 --variant=minbase %s %s %s\n' "${DEBIAN_SUITE}" "${CHROOT_DIR}" "${DEBIAN_MIRROR}"
    printf '[dry-run] chroot apt-get install --no-install-recommends (minimal kernel + live-boot + %s)\n' "${PROFILE}"
    printf '[dry-run] install seal, sealinstall, peloader (+ peloader-gui), branding, build-lfs-plasma-all-in-one.sh\n'
    printf '[dry-run] mksquashfs %s %s/live/filesystem.squashfs -comp zstd -Xcompression-level 19 -e boot\n' "${CHROOT_DIR}" "${ISO_DIR}"
    printf '[dry-run] grub-mkrescue -o %s %s\n' "${ISO_OUT}" "${ISO_DIR}"
    exit 0
fi

[ "$(id -u)" = "0" ] || { echo "error: build-seal-iso.sh must run as root (use sudo)" >&2; exit 1; }

for tool in debootstrap mksquashfs grub-mkrescue xorriso; do
    command -v "${tool}" >/dev/null 2>&1 || {
        echo "error: missing required tool '${tool}' (install debootstrap squashfs-tools grub-pc-bin grub-efi-amd64-bin xorriso mtools)" >&2
        exit 1
    }
done

# 1. Ensure Rust binaries are built (works offline!)
log "Ensuring Seal Linux Rust binaries (seal, sealinstall, peloader, peloader-gui) are compiled..."
build_rust_bin() {
    _crate="$1"
    _bin="$2"
    if [ ! -x "${ROOT_DIR}/${_crate}/target/release/${_bin}" ]; then
        (cd "${ROOT_DIR}/${_crate}" && cargo build --release --offline)
    fi
}
build_rust_bin seal seal
build_rust_bin sealinstall sealinstall
build_rust_bin peloader peloader
if [ "${PROFILE}" = "plasma-lite" ]; then
    build_rust_bin peloader-gui libpeloader_gui.so
fi

# 2. Bootstrap minimal base filesystem
log "Bootstrapping minimal base rootfs (${DEBIAN_SUITE} minbase) -> ${CHROOT_DIR}"
rm -rf "${WORK_DIR}"
mkdir -p "${CHROOT_DIR}" "${ISO_DIR}/live" "${ISO_DIR}/boot/grub"
debootstrap --arch=amd64 --variant=minbase "${DEBIAN_SUITE}" "${CHROOT_DIR}" "${DEBIAN_MIRROR}"

# Mount virtual filesystems for chroot package install
mount --bind /dev "${CHROOT_DIR}/dev"
mount --bind /dev/pts "${CHROOT_DIR}/dev/pts"
mount -t proc proc "${CHROOT_DIR}/proc"
mount -t sysfs sysfs "${CHROOT_DIR}/sys"
mount -t tmpfs tmpfs "${CHROOT_DIR}/run"

# 3. Install strictly minimal packages (no bloatware!)
log "Installing lightweight ${PROFILE} packages inside chroot (--no-install-recommends)..."
cat > "${CHROOT_DIR}/etc/apt/sources.list" << EOF
deb ${DEBIAN_MIRROR} ${DEBIAN_SUITE} main contrib non-free-firmware
deb ${DEBIAN_MIRROR} ${DEBIAN_SUITE}-updates main contrib non-free-firmware
EOF

BASE_PKGS="linux-image-amd64 live-boot systemd-sysv dbus network-manager sudo \
ca-certificates parted dosfstools e2fsprogs btrfs-progs rsync grub-common \
grub-efi-amd64-bin systemd-zram-generator xz-utils zstd tar nano less procps kmod"

PLASMA_LITE_PKGS="plasma-workspace plasma-desktop kwin-x11 kwin-wayland sddm \
konsole dolphin xserver-xorg-core xserver-xorg-input-libinput xserver-xorg-video-vesa \
xserver-xorg-video-fbdev xinit libx11-6 pipewire wireplumber fonts-dejavu-core \
breeze-icon-theme dbus-x11 qdbus-qt5 ksystemstats plasma-pa"

INSTALL_PKGS="${BASE_PKGS}"
if [ "${PROFILE}" = "plasma-lite" ]; then
    INSTALL_PKGS="${INSTALL_PKGS} ${PLASMA_LITE_PKGS}"
fi

DEBIAN_FRONTEND=noninteractive chroot "${CHROOT_DIR}" /bin/bash -eu -c "
    apt-get update
    apt-get install -y --no-install-recommends ${INSTALL_PKGS}
    apt-get clean
    rm -rf /var/lib/apt/lists/* /usr/share/doc/* /usr/share/man/* /tmp/* /var/tmp/*
"

# 4. Install Seal Linux custom Rust tools, branding, and live user
log "Installing seal, sealinstall, peloader, branding, and live user 'seal'..."
install -vdm755 \
    "${CHROOT_DIR}/usr/bin" \
    "${CHROOT_DIR}/usr/lib/peloader" \
    "${CHROOT_DIR}/usr/lib/binfmt.d" \
    "${CHROOT_DIR}/usr/share/seal/recipes" \
    "${CHROOT_DIR}/usr/share/peloader/examples" \
    "${CHROOT_DIR}/usr/share/applications" \
    "${CHROOT_DIR}/var/lib/seal/db" \
    "${CHROOT_DIR}/etc/sddm.conf.d" \
    "${CHROOT_DIR}/etc/systemd"

install -vm755 "${ROOT_DIR}/seal/target/release/seal" "${CHROOT_DIR}/usr/bin/seal"
install -vm755 "${ROOT_DIR}/sealinstall/target/release/sealinstall" "${CHROOT_DIR}/usr/bin/sealinstall"
[ -x "${ROOT_DIR}/sealflash/target/release/sealflash" ] && \
    install -vm755 "${ROOT_DIR}/sealflash/target/release/sealflash" "${CHROOT_DIR}/usr/bin/sealflash"
[ -f "${ROOT_DIR}/sealboot/target/x86_64-unknown-uefi/release/sealboot.efi" ] && \
    install -vm644 "${ROOT_DIR}/sealboot/target/x86_64-unknown-uefi/release/sealboot.efi" \
        "${CHROOT_DIR}/usr/share/seal/sealboot.efi"
install -vm755 "${ROOT_DIR}/peloader/target/release/peloader" "${CHROOT_DIR}/usr/bin/peloader"
install -vm644 "${ROOT_DIR}/lfs-pkg/peloader-binfmt.conf" "${CHROOT_DIR}/usr/lib/binfmt.d/peloader.conf"
cp -a "${ROOT_DIR}/seal/recipes/." "${CHROOT_DIR}/usr/share/seal/recipes/"
install -vm755 "${ROOT_DIR}/build-lfs-plasma-all-in-one.sh" "${CHROOT_DIR}/usr/share/seal/build-lfs-plasma-all-in-one.sh"
cp -a "${ROOT_DIR}/tests"/*.exe "${CHROOT_DIR}/usr/share/peloader/examples/" 2>/dev/null || true

if [ "${PROFILE}" = "plasma-lite" ] && [ -f "${ROOT_DIR}/peloader-gui/target/release/libpeloader_gui.so" ]; then
    install -vm755 "${ROOT_DIR}/peloader-gui/target/release/libpeloader_gui.so" \
        "${CHROOT_DIR}/usr/lib/peloader/libpeloader_gui.so"
    install -vm644 "${ROOT_DIR}/lfs-pkg/peloader.desktop" \
        "${CHROOT_DIR}/usr/share/applications/peloader.desktop"
fi

# Install Seal Linux logo, /etc/os-release, KDE About-This-System branding, /etc/motd
DESTDIR="${CHROOT_DIR}" PREFIX="/usr" sh "${ROOT_DIR}/branding/install-branding.sh"

# Lightweight zram swap enabled by default
cat > "${CHROOT_DIR}/etc/systemd/zram-generator.conf" << 'EOF'
[zram0]
zram-size = min(ram / 2, 4096)
compression-algorithm = zstd
EOF

printf 'seal-linux\n' > "${CHROOT_DIR}/etc/hostname"

# Create live user `seal` (password: seal) with passwordless sudo for sealinstall
chroot "${CHROOT_DIR}" /bin/bash -eu -c '
    id -u seal >/dev/null 2>&1 || useradd -m -s /bin/bash -G sudo seal
    echo "seal:seal" | chpasswd
    echo "root:seal" | chpasswd
    printf "seal ALL=(ALL:ALL) NOPASSWD: ALL\n" > /etc/sudoers.d/10-seal-live
    chmod 0440 /etc/sudoers.d/10-seal-live
    mkdir -p /home/seal/.config/neofetch
    cp -f /etc/neofetch/config.conf /home/seal/.config/neofetch/config.conf || true
    chown -R seal:seal /home/seal/.config
    systemctl enable NetworkManager || true
'

# Desktop shortcut for `sealinstall` in KDE Plasma
cat > "${CHROOT_DIR}/usr/share/applications/sealinstall.desktop" << 'EOF'
[Desktop Entry]
Type=Application
Name=Install Seal Linux (sealinstall)
Comment=Archinstall-style guided installer and configuration manager for Seal Linux
Exec=sudo sealinstall
Icon=seal-logo
Terminal=true
Categories=System;Settings;
EOF

if [ "${PROFILE}" = "plasma-lite" ]; then
    cat > "${CHROOT_DIR}/etc/sddm.conf.d/10-seal-autologin.conf" << 'EOF'
[Autologin]
User=seal
Session=plasma
EOF
    install -vdm755 "${CHROOT_DIR}/home/seal/Desktop"
    install -vm755 "${CHROOT_DIR}/usr/share/applications/sealinstall.desktop" \
        "${CHROOT_DIR}/home/seal/Desktop/sealinstall.desktop"
    chroot "${CHROOT_DIR}" chown -R seal:seal /home/seal/Desktop
    chroot "${CHROOT_DIR}" systemctl enable sddm || true
fi

# Clean virtual mounts before squashfs
cleanup

# 5. Extract kernel + initrd and compress rootfs with zstd (fast + compact)
log "Extracting kernel & initramfs -> ${ISO_DIR}/boot/"
VMLINUZ="$(ls -1 "${CHROOT_DIR}"/boot/vmlinuz-* | head -n1)"
INITRD="$(ls -1 "${CHROOT_DIR}"/boot/initrd.img-* | head -n1)"
cp -v "${VMLINUZ}" "${ISO_DIR}/boot/vmlinuz"
cp -v "${INITRD}" "${ISO_DIR}/boot/initrd.img"

log "Compressing rootfs with SquashFS (zstd level 19)..."
mksquashfs "${CHROOT_DIR}" "${ISO_DIR}/live/filesystem.squashfs" \
    -comp zstd -Xcompression-level 19 -noappend -e boot

# 6. Write GRUB boot menu & pack hybrid BIOS + UEFI ISO
cat > "${ISO_DIR}/boot/grub/grub.cfg" << EOF
set default=0
set timeout=5

menuentry "Seal Linux 0.1.0 Live (${PROFILE})" {
    linux /boot/vmlinuz boot=live quiet
    initrd /boot/initrd.img
}

menuentry "Seal Linux 0.1.0 Live (Console / Run sealinstall)" {
    linux /boot/vmlinuz boot=live systemd.unit=multi-user.target
    initrd /boot/initrd.img
}
EOF

log "Creating hybrid BIOS + UEFI bootable ISO -> ${ISO_OUT}"
grub-mkrescue -o "${ISO_OUT}" "${ISO_DIR}" -- -volid SEAL_LINUX
sha256sum "${ISO_OUT}" > "${ISO_OUT}.sha256"

rm -rf "${WORK_DIR}"
ls -lh "${ISO_OUT}" "${ISO_OUT}.sha256"
log "Done! Boot in QEMU/VirtualBox/VMware or flash to USB."
