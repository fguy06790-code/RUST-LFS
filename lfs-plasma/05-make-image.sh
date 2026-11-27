#!/bin/sh
# Stage 05: Turn a built $LFS + KDE Plasma 6 rootfs into a bootable UEFI disk image
# (.img / .qcow2 / .vdi / .vmdk) or Live UEFI ISO (.iso) for QEMU, VirtualBox,
# VMware, or flashing to a USB drive.
#
# Usage:
#   sudo LFS=/mnt/lfs ./05-make-image.sh --format raw --out seal-linux.img --size 20G
#   sudo LFS=/mnt/lfs ./05-make-image.sh --format qcow2 --out seal-linux.qcow2 --size 20G
#   sudo LFS=/mnt/lfs ./05-make-image.sh --format vdi --out seal-linux.vdi --size 20G
#   sudo LFS=/mnt/lfs ./05-make-image.sh --format iso --out seal-linux.iso

set -eu

SCRIPT_DIR="$(cd "$(dirname "$0")" && pwd)"
# shellcheck source=lib/env.sh
. "${SCRIPT_DIR}/lib/env.sh"

IMG_FORMAT="${IMG_FORMAT:-raw}"       # raw | qcow2 | vdi | vmdk | iso
IMG_SIZE="${IMG_SIZE:-20G}"
IMG_OUT="${IMG_OUT:-seal-linux-0.1.0-x86_64.img}"
IMG_HOSTNAME="${IMG_HOSTNAME:-seal-linux}"

usage() {
    cat << 'EOF'
05-make-image.sh — Package $LFS into a bootable Seal Linux image

OPTIONS:
    --lfs <path>         Built LFS rootfs directory (default: /mnt/lfs)
    --format <fmt>       Output format: raw (default), qcow2, vdi, vmdk, or iso
    --size <size>        Disk image size for raw/qcow2/vdi/vmdk (default: 20G)
    --out <path>         Output image path (default: seal-linux-0.1.0-x86_64.<ext>)
    --hostname <name>    System hostname written to /etc/hostname (default: seal-linux)
    --dry-run            Print all steps without creating disk/loop devices
    -h, --help           Show this help
EOF
}

OUT_SET=0
while [ $# -gt 0 ]; do
    case "$1" in
        --lfs)      LFS="${2:?--lfs requires a path}"; shift 2 ;;
        --format)   IMG_FORMAT="${2:?--format requires a format}"; shift 2 ;;
        --size)     IMG_SIZE="${2:?--size requires a size}"; shift 2 ;;
        --out)      IMG_OUT="${2:?--out requires a path}"; OUT_SET=1; shift 2 ;;
        --hostname) IMG_HOSTNAME="${2:?--hostname requires a name}"; shift 2 ;;
        --dry-run)  DRY_RUN=1; shift ;;
        -h|--help)  usage; exit 0 ;;
        *)          die "unknown option: $1 (try --help)" ;;
    esac
done

case "${IMG_FORMAT}" in
    raw|qcow2|vdi|vmdk|iso) ;;
    *) die "invalid --format '${IMG_FORMAT}' (expected raw, qcow2, vdi, vmdk, or iso)" ;;
esac

if [ "${OUT_SET}" = "0" ]; then
    case "${IMG_FORMAT}" in
        raw)   IMG_OUT="seal-linux-0.1.0-x86_64.img" ;;
        qcow2) IMG_OUT="seal-linux-0.1.0-x86_64.qcow2" ;;
        vdi)   IMG_OUT="seal-linux-0.1.0-x86_64.vdi" ;;
        vmdk)  IMG_OUT="seal-linux-0.1.0-x86_64.vmdk" ;;
        iso)   IMG_OUT="seal-linux-0.1.0-x86_64.iso" ;;
    esac
fi

require_root

if [ "${DRY_RUN}" != "1" ] && [ ! -d "${LFS}/usr" ]; then
    die "LFS rootfs not found at ${LFS}/usr; complete the LFS build before creating an image."
fi

LOOP_DEV=""
IMG_MNT=""
RAW_TMP=""

cleanup_img() {
    [ "${DRY_RUN}" = "1" ] && return 0
    if [ -n "${IMG_MNT}" ] && [ -d "${IMG_MNT}" ]; then
        for sub in dev/pts dev proc sys run boot/efi ""; do
            _mp="${IMG_MNT}/${sub}"
            _mp="${_mp%/}"
            mountpoint -q "${_mp}" 2>/dev/null && umount -l "${_mp}" || true
        done
        rmdir "${IMG_MNT}" 2>/dev/null || true
    fi
    if [ -n "${LOOP_DEV}" ]; then
        losetup -d "${LOOP_DEV}" 2>/dev/null || true
    fi
    if [ -n "${RAW_TMP}" ] && [ -f "${RAW_TMP}" ]; then
        rm -f "${RAW_TMP}"
    fi
}

trap cleanup_img EXIT INT TERM

make_bootable_disk() {
    _raw_target="$1"
    log "Creating GPT UEFI disk image (${IMG_SIZE}) -> ${_raw_target}"
    run_cmd truncate -s "${IMG_SIZE}" "${_raw_target}"
    run_cmd parted -s "${_raw_target}" mklabel gpt
    run_cmd parted -s "${_raw_target}" mkpart ESP fat32 1MiB 513MiB
    run_cmd parted -s "${_raw_target}" set 1 esp on
    run_cmd parted -s "${_raw_target}" mkpart SEALROOT ext4 513MiB 100%

    if [ "${DRY_RUN}" = "1" ]; then
        printf '[dry-run] losetup --find --show --partscan %s\n' "${_raw_target}"
        printf '[dry-run] mkfs.vfat -F32 -n SEALEFI <loop>p1 && mkfs.ext4 -L SEALROOT <loop>p2\n'
        printf '[dry-run] rsync -aHAX --numeric-ids (excluding /sources, /blfs_root, virtual fs) %s/ -> <img_mnt>/\n' "${LFS}"
        printf '[dry-run] write /etc/fstab (UUIDs), /etc/hostname (%s), /boot/grub/grub.cfg (root=PARTUUID=<root> rootwait)\n' "${IMG_HOSTNAME}"
        printf '[dry-run] grub-install --target=x86_64-efi --efi-directory=/boot/efi --removable --no-nvram (inside image if it has x86_64-efi GRUB, else from host)\n'
        printf '[dry-run] unmount & detach loop device\n'
        return 0
    fi

    for _cmd in parted losetup mkfs.vfat mkfs.ext4 rsync blkid; do
        command -v "${_cmd}" >/dev/null 2>&1 || die "required image tool '${_cmd}' not found in PATH"
    done

    LOOP_DEV="$(losetup --find --show --partscan "${_raw_target}")"
    [ -b "${LOOP_DEV}p1" ] && [ -b "${LOOP_DEV}p2" ] || die "loop partitions ${LOOP_DEV}p{1,2} did not appear"

    mkfs.vfat -F32 -n SEALEFI "${LOOP_DEV}p1"
    mkfs.ext4 -F -L SEALROOT "${LOOP_DEV}p2"

    EFI_UUID="$(blkid -s UUID -o value "${LOOP_DEV}p1")"
    ROOT_UUID="$(blkid -s UUID -o value "${LOOP_DEV}p2")"
    # The kernel cannot resolve root=UUID= without an initramfs (LFS boots without one),
    # but it resolves the GPT partition UUID (root=PARTUUID=) natively.
    ROOT_PARTUUID="$(blkid -s PARTUUID -o value "${LOOP_DEV}p2")"
    [ -n "${ROOT_PARTUUID}" ] || die "could not read PARTUUID of ${LOOP_DEV}p2"

    IMG_MNT="$(mktemp -d /tmp/seal-img-mnt.XXXXXX)"
    mount "${LOOP_DEV}p2" "${IMG_MNT}"
    mkdir -p "${IMG_MNT}/boot/efi"
    mount "${LOOP_DEV}p1" "${IMG_MNT}/boot/efi"

    log "Copying Seal Linux rootfs from ${LFS} -> ${IMG_MNT} (excluding build caches & virtual filesystems)..."
    rsync -aHAX --numeric-ids \
        --exclude='/dev/*' --exclude='/proc/*' --exclude='/sys/*' \
        --exclude='/run/*' --exclude='/tmp/*' --exclude='/sources/*' \
        --exclude='/blfs_root/*' --exclude='/jhalfs/*' --exclude='/var/tmp/*' \
        "${LFS}/" "${IMG_MNT}/"

    mkdir -p "${IMG_MNT}/dev" "${IMG_MNT}/proc" "${IMG_MNT}/sys" "${IMG_MNT}/run" "${IMG_MNT}/tmp"
    chmod 1777 "${IMG_MNT}/tmp"

    printf '%s\n' "${IMG_HOSTNAME}" > "${IMG_MNT}/etc/hostname"
    cat > "${IMG_MNT}/etc/fstab" << EOF
# Seal Linux /etc/fstab (generated by 05-make-image.sh)
UUID=${ROOT_UUID}  /          ext4  defaults,noatime  0 1
UUID=${EFI_UUID}   /boot/efi  vfat  umask=0077        0 2
EOF

    # Locate installed kernel image inside /boot
    _vmlinuz="$(find "${IMG_MNT}/boot" -maxdepth 1 -name 'vmlinuz*' 2>/dev/null | sort -V | tail -n1)"
    if [ -z "${_vmlinuz}" ]; then
        warn "No /boot/vmlinuz* kernel found inside ${IMG_MNT}/boot."
        warn "Compile and install your Linux kernel in ${LFS}/usr/src/linux before booting this image."
        _vmlinuz_rel="/boot/vmlinuz-seal-linux"
    else
        _vmlinuz_rel="/boot/$(basename "${_vmlinuz}")"
    fi

    _initrd_line=""
    _initrd="$(find "${IMG_MNT}/boot" -maxdepth 1 -name 'initr*' 2>/dev/null | sort -V | tail -n1)"
    if [ -n "${_initrd}" ]; then
        _initrd_line="    initrd /boot/$(basename "${_initrd}")"
    fi

    mkdir -p "${IMG_MNT}/boot/grub"
    cat > "${IMG_MNT}/boot/grub/grub.cfg" << EOF
set default=0
set timeout=5

menuentry "Seal Linux 0.1.0 (KDE Plasma 6)" {
    search --no-floppy --fs-uuid --set=root ${ROOT_UUID}
    linux ${_vmlinuz_rel} root=PARTUUID=${ROOT_PARTUUID} rootwait rw quiet splash
${_initrd_line}
}

menuentry "Seal Linux 0.1.0 (Recovery / Verbose Console)" {
    search --no-floppy --fs-uuid --set=root ${ROOT_UUID}
    linux ${_vmlinuz_rel} root=PARTUUID=${ROOT_PARTUUID} rootwait rw
${_initrd_line}
}
EOF

    # Install removable UEFI GRUB bootloader (/boot/efi/EFI/BOOT/BOOTX64.EFI)
    mount --bind /dev "${IMG_MNT}/dev"
    mount -t proc proc "${IMG_MNT}/proc"
    mount -t sysfs sysfs "${IMG_MNT}/sys"
    mount -t tmpfs tmpfs "${IMG_MNT}/run"

    # LFS builds GRUB for BIOS (i386-pc) only, so the image usually has grub-install but
    # no x86_64-efi modules. Use the image's own GRUB when it can do UEFI, otherwise the host's.
    if [ -d "${IMG_MNT}/usr/lib/grub/x86_64-efi" ] && \
       chroot "${IMG_MNT}" /bin/sh -c 'command -v grub-install >/dev/null 2>&1'; then
        log "Installing UEFI GRUB (from the image) into /boot/efi/EFI/BOOT/BOOTX64.EFI..."
        chroot "${IMG_MNT}" grub-install \
            --target=x86_64-efi \
            --efi-directory=/boot/efi \
            --boot-directory=/boot \
            --removable \
            --no-nvram
    elif [ -d /usr/lib/grub/x86_64-efi ] && command -v grub-install >/dev/null 2>&1; then
        log "Image has no x86_64-efi GRUB; installing UEFI GRUB from the host into /boot/efi/EFI/BOOT/BOOTX64.EFI..."
        grub-install \
            --target=x86_64-efi \
            --efi-directory="${IMG_MNT}/boot/efi" \
            --boot-directory="${IMG_MNT}/boot" \
            --removable \
            --no-nvram
    else
        die "no UEFI GRUB available (neither ${IMG_MNT}/usr/lib/grub/x86_64-efi nor host /usr/lib/grub/x86_64-efi); install grub-efi-amd64-bin on the host"
    fi

    sync
    cleanup_img
    LOOP_DEV=""
    IMG_MNT=""
}

build_live_initrd() {
    _out_initrd="$1"
    log "Generating minimal Live ISO initramfs (SquashFS + OverlayFS) -> ${_out_initrd}"
    _ir="$(mktemp -d /tmp/seal-initrd.XXXXXX)"
    mkdir -p "${_ir}/bin" "${_ir}/sbin" "${_ir}/lib" "${_ir}/lib64" "${_ir}/proc" "${_ir}/sys" "${_ir}/dev" "${_ir}/run" "${_ir}/mnt/cdrom" "${_ir}/mnt/ro" "${_ir}/mnt/rw" "${_ir}/mnt/newroot"

    _copy_bin_and_libs() {
        _bpath="$1"
        [ -e "${LFS}${_bpath}" ] || return 0
        _real="$(readlink -f "${LFS}${_bpath}")"
        cp -a "${_real}" "${_ir}/bin/$(basename "${_bpath}")"
        (chroot "${LFS}" ldd "${_bpath}" 2>/dev/null || ldd "${_real}" 2>/dev/null || true) | \
            awk '{for(i=1;i<=NF;i++) if($i ~ /^\//) print $i}' | while read -r _lib; do
            if [ -e "${LFS}${_lib}" ]; then
                _dst="${_ir}${_lib}"
                mkdir -p "$(dirname "${_dst}")"
                [ -e "${_dst}" ] || cp -a "$(readlink -f "${LFS}${_lib}")" "${_dst}"
            fi
        done
    }

    for _bin in /usr/bin/bash /usr/bin/mount /usr/bin/umount /usr/bin/mkdir /usr/bin/sleep /usr/bin/cat /usr/bin/ls /usr/bin/grep /usr/bin/sed /usr/bin/cp /usr/bin/rm /usr/sbin/blkid /usr/sbin/losetup /usr/sbin/switch_root /usr/bin/blkid /usr/bin/losetup /usr/bin/switch_root; do
        _copy_bin_and_libs "${_bin}"
    done
    ln -sf bash "${_ir}/bin/sh"
    [ -e "${LFS}/lib64/ld-linux-x86-64.so.2" ] && cp -a "$(readlink -f "${LFS}/lib64/ld-linux-x86-64.so.2")" "${_ir}/lib64/ld-linux-x86-64.so.2"

    cat > "${_ir}/init" << 'INIT_EOF'
#!/bin/sh
export PATH=/bin:/sbin
mount -t proc proc /proc
mount -t sysfs sysfs /sys
mount -t devtmpfs devtmpfs /dev
mkdir -p /mnt/cdrom /mnt/iso /mnt/toram /mnt/ro /mnt/rw /mnt/newroot

CMDLINE="$(cat /proc/cmdline 2>/dev/null || true)"
TORAM=0
ISO_SCAN=""
for _tok in ${CMDLINE}; do
    case "${_tok}" in
        toram|seal.toram=1) TORAM=1 ;;
        iso-scan/filename=*|findiso=*) ISO_SCAN="${_tok#*=}" ;;
    esac
done

echo "==> Seal Linux Universal Live Initramfs: scanning boot media (DVD / USB / NVMe / VirtIO / Hyper-V / Ventoy / Rufus)..."
SQFS=""

probe_live_source() {
    # 1) Fast path: volume label SEAL_LINUX
    _lbl="$(blkid -L SEAL_LINUX 2>/dev/null || true)"
    if [ -n "${_lbl}" ] && mount -o ro "${_lbl}" /mnt/cdrom 2>/dev/null; then
        if [ -f /mnt/cdrom/live/filesystem.squashfs ]; then
            SQFS="/mnt/cdrom/live/filesystem.squashfs"
            return 0
        fi
        umount /mnt/cdrom 2>/dev/null || true
    fi

    # 2) Universal block-device & mapper scan (handles Rufus custom labels, Ventoy dm-*, USB-UAS, SD/eMMC, NVMe, SATA, VirtIO, Hyper-V)
    _devs=""
    for _d in /dev/mapper/* /dev/sr* /dev/sd* /dev/vd* /dev/nvme*n* /dev/mmcblk*; do
        [ -b "${_d}" ] || continue
        case "${_d}" in
            /dev/mapper/control) continue ;;
        esac
        _devs="${_devs} ${_d}"
    done

    for _cand in ${_devs}; do
        mount -o ro "${_cand}" /mnt/cdrom 2>/dev/null || continue
        if [ -f /mnt/cdrom/live/filesystem.squashfs ]; then
            echo "==> Found Seal Linux Live media on ${_cand}"
            SQFS="/mnt/cdrom/live/filesystem.squashfs"
            return 0
        fi
        # Check loopback ISO boot (Ventoy / SuperGRUB2 / ISO-on-USB)
        for _iso_rel in "${ISO_SCAN#/}" "seal-linux-1.0-lfs-x86_64.iso" "seal-linux.iso"; do
            [ -n "${_iso_rel}" ] || continue
            if [ -f "/mnt/cdrom/${_iso_rel}" ] && mount -o loop,ro "/mnt/cdrom/${_iso_rel}" /mnt/iso 2>/dev/null; then
                if [ -f /mnt/iso/live/filesystem.squashfs ]; then
                    echo "==> Found Seal Linux loopback ISO (${_iso_rel}) on ${_cand}"
                    SQFS="/mnt/iso/live/filesystem.squashfs"
                    return 0
                fi
                umount /mnt/iso 2>/dev/null || true
            fi
        done
        umount /mnt/cdrom 2>/dev/null || true
    done
    return 1
}

for _attempt in 1 2 3 4 5 6 7 8 9 10 11 12 13 14 15; do
    if probe_live_source; then
        break
    fi
    sleep 1
done

if [ -z "${SQFS}" ]; then
    echo "ERROR: Could not locate Seal Linux live filesystem.squashfs! Dropping to rescue shell."
    exec /bin/sh
fi

if [ "${TORAM}" = "1" ]; then
    echo "==> Copying Seal Linux SquashFS into RAM (toram)..."
    mount -t tmpfs -o size=80% tmpfs /mnt/toram
    cp -f "${SQFS}" /mnt/toram/filesystem.squashfs
    SQFS="/mnt/toram/filesystem.squashfs"
    umount /mnt/iso 2>/dev/null || true
    umount /mnt/cdrom 2>/dev/null || true
fi

mount -t squashfs -o loop,ro "${SQFS}" /mnt/ro
mount -t tmpfs -o size=75% tmpfs /mnt/rw
mkdir -p /mnt/rw/upper /mnt/rw/work
mount -t overlay overlay -o lowerdir=/mnt/ro,upperdir=/mnt/rw/upper,workdir=/mnt/rw/work /mnt/newroot

mkdir -p /mnt/newroot/dev /mnt/newroot/proc /mnt/newroot/sys /mnt/newroot/run /mnt/newroot/tmp
chmod 1777 /mnt/newroot/tmp
# Sanitize placeholder jhalfs EDITME fstab in live overlay so systemd never hangs waiting on nonexistent devices
if [ -f /mnt/newroot/etc/fstab ] && grep -q 'EDITME' /mnt/newroot/etc/fstab 2>/dev/null; then
    printf '# Seal Linux Live fstab\ntmpfs /tmp tmpfs defaults,nosuid,nodev 0 0\n' > /mnt/newroot/etc/fstab
fi
mount --move /dev /mnt/newroot/dev
mount --move /proc /mnt/newroot/proc
mount --move /sys /mnt/newroot/sys
exec switch_root /mnt/newroot /sbin/init
INIT_EOF
    chmod 755 "${_ir}/init"
    (cd "${_ir}" && find . -print0 | cpio --null -ov --format=newc 2>/dev/null | gzip -9 > "${_out_initrd}")
    rm -rf "${_ir}"
}

make_live_iso() {
    log "Building bootable UEFI Live ISO -> ${IMG_OUT}"
    if [ "${DRY_RUN}" = "1" ]; then
        printf '[dry-run] mksquashfs %s <iso_stage>/live/filesystem.squashfs -comp zstd -Xcompression-level 19 -e sources blfs_root jhalfs dev proc sys run tmp\n' "${LFS}"
        printf '[dry-run] copy /boot/vmlinuz* & generate live initrd.img -> <iso_stage>/boot/ and write grub.cfg\n'
        printf '[dry-run] grub-mkrescue -o %s <iso_stage>\n' "${IMG_OUT}"
        return 0
    fi

    for _cmd in mksquashfs grub-mkrescue xorriso cpio gzip; do
        command -v "${_cmd}" >/dev/null 2>&1 || die "required ISO tool '${_cmd}' not found (install squashfs-tools, grub-pc-bin/grub-efi-amd64-bin, xorriso, cpio)"
    done

    _iso_dir="$(mktemp -d /tmp/seal-iso.XXXXXX)"
    mkdir -p "${_iso_dir}/live" "${_iso_dir}/boot/grub"
    mksquashfs "${LFS}" "${_iso_dir}/live/filesystem.squashfs" \
        -comp zstd -Xcompression-level 19 -noappend \
        -e sources blfs_root jhalfs dev proc sys run tmp var/tmp

    _vmlinuz="$(find "${LFS}/boot" -maxdepth 1 -name 'vmlinuz*' 2>/dev/null | sort -V | tail -n1)"
    [ -n "${_vmlinuz}" ] || die "No kernel /boot/vmlinuz* found in ${LFS}/boot; build the kernel first."
    cp -v "${_vmlinuz}" "${_iso_dir}/boot/vmlinuz"
    _initrd="$(find "${LFS}/boot" -maxdepth 1 -name 'initr*' 2>/dev/null | sort -V | tail -n1)"
    if [ -n "${_initrd}" ]; then
        cp -v "${_initrd}" "${_iso_dir}/boot/initrd.img"
    else
        build_live_initrd "${_iso_dir}/boot/initrd.img"
    fi

    cat > "${_iso_dir}/boot/grub/grub.cfg" << 'EOF'
set default=0
set timeout=5
insmod all_video
insmod gfxterm
set gfxmode=1280x800x32,1920x1080x32,1024x768x32,auto
set gfxpayload=keep
terminal_output gfxterm
set menu_color_normal=cyan/black
set menu_color_highlight=black/cyan

menuentry "Seal Linux 1.0 Live (KDE Plasma 6 — Modern Desktop)" {
    linux /boot/vmlinuz root=live:CDLABEL=SEAL_LINUX rw
    initrd /boot/initrd.img
}

menuentry "Seal Linux 1.0 Live (Safe Graphics / Universal Fallback)" {
    linux /boot/vmlinuz root=live:CDLABEL=SEAL_LINUX rw nomodeset
    initrd /boot/initrd.img
}

menuentry "Seal Linux 1.0 Live (Copy OS to RAM — Unplug USB After Boot)" {
    linux /boot/vmlinuz root=live:CDLABEL=SEAL_LINUX rw toram
    initrd /boot/initrd.img
}
EOF

    grub-mkrescue -o "${IMG_OUT}" "${_iso_dir}" -- -volid SEAL_LINUX
    rm -rf "${_iso_dir}"
}

case "${IMG_FORMAT}" in
    raw)
        make_bootable_disk "${IMG_OUT}"
        ;;
    qcow2|vdi|vmdk)
        RAW_TMP="${IMG_OUT}.raw.tmp"
        make_bootable_disk "${RAW_TMP}"
        log "Converting raw disk image -> ${IMG_FORMAT} (${IMG_OUT}) via qemu-img..."
        if [ "${DRY_RUN}" = "1" ]; then
            printf '[dry-run] qemu-img convert -p -f raw -O %s %s %s && rm -f %s\n' \
                "${IMG_FORMAT}" "${RAW_TMP}" "${IMG_OUT}" "${RAW_TMP}"
        else
            command -v qemu-img >/dev/null 2>&1 || die "qemu-img not found (install qemu-utils)"
            qemu-img convert -p -f raw -O "${IMG_FORMAT}" "${RAW_TMP}" "${IMG_OUT}"
            rm -f "${RAW_TMP}"
            RAW_TMP=""
        fi
        ;;
    iso)
        make_live_iso
        ;;
esac

log "Image created: ${IMG_OUT} (format=${IMG_FORMAT})"
case "${IMG_FORMAT}" in
    raw)
        log "Boot in QEMU: qemu-system-x86_64 -enable-kvm -m 4G -smp 4 -bios /usr/share/OVMF/OVMF_CODE.fd -drive file=${IMG_OUT},format=raw"
        log "Or flash to USB: sudo dd if=${IMG_OUT} of=/dev/sdX bs=4M status=progress conv=fsync"
        ;;
    qcow2)
        log "Boot in QEMU: qemu-system-x86_64 -enable-kvm -m 4G -smp 4 -bios /usr/share/OVMF/OVMF_CODE.fd -drive file=${IMG_OUT},format=qcow2"
        ;;
    vdi)
        log "Attach ${IMG_OUT} in VirtualBox (Enable EFI in System -> Motherboard) and boot."
        ;;
    vmdk)
        log "Attach ${IMG_OUT} in VMware Workstation (UEFI firmware) and boot."
        ;;
    iso)
        log "Boot in QEMU: qemu-system-x86_64 -enable-kvm -m 4G -smp 4 -bios /usr/share/OVMF/OVMF_CODE.fd -cdrom ${IMG_OUT}"
        ;;
esac
