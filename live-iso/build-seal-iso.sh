#!/bin/sh
# Build a hybrid BIOS+UEFI bootable Seal Linux ISO.
#
# Profiles:
#   installer   (default) Boots from GRUB straight into a black terminal, already logged in.
#               Type `sealinstall`: it installs Seal Linux to a disk and downloads KDE Plasma,
#               the Seal Store (Flatpak + Flathub + Discover), Google Chrome and Windows support.
#               Small (~450 MB) because the desktop is downloaded during installation.
#   plasma-lite Live KDE Plasma desktop on the ISO itself (try before installing, ~1.1 GB).
#
# Every profile ships the Seal tools: seal, sealinstall, seal-store, seal-settings, sealflash,
# peloader (+ GUI backend), seal-setup-desktop, seal-help (/help), Seal branding.
#
# Usage:
#   sudo ./live-iso/build-seal-iso.sh                               # installer ISO
#   sudo ./live-iso/build-seal-iso.sh --profile plasma-lite --out seal-live.iso

set -eu

SCRIPT_DIR="$(cd "$(dirname "$0")" && pwd)"
ROOT_DIR="$(cd "${SCRIPT_DIR}/.." && pwd)"

PROFILE="${PROFILE:-installer}"       # installer | plasma-lite
# Debian 13 "trixie" ships KDE Plasma 6.
DEBIAN_SUITE="${DEBIAN_SUITE:-trixie}"
DEBIAN_MIRROR="${DEBIAN_MIRROR:-http://deb.debian.org/debian}"
ISO_OUT=""
WORK_DIR="${WORK_DIR:-/var/tmp/seal-live-iso}"
DRY_RUN="${DRY_RUN:-0}"
INSTALL_DEPS="${INSTALL_DEPS:-0}"
SEAL_VERSION="1.0"

usage() {
    cat << 'EOF'
build-seal-iso.sh — Build a bootable Seal Linux ISO

OPTIONS:
    --profile <name>    installer (default: console installer, downloads the desktop while
                        installing) or plasma-lite (live KDE Plasma desktop on the ISO)
    --out <path>        Output ISO path (default: seal-linux-<version>-<profile>-x86_64.iso)
    --work-dir <path>   Temporary build workspace (default: /var/tmp/seal-live-iso)
    --install-deps      Auto-install required host packages (apt-get) + Rust toolchain first
    --dry-run           Print build steps without modifying the system
    -h, --help          Show this help
EOF
}

while [ $# -gt 0 ]; do
    case "$1" in
        --profile)      PROFILE="${2:?--profile requires a value}"; shift 2 ;;
        --out)          ISO_OUT="${2:?--out requires a path}"; shift 2 ;;
        --work-dir)     WORK_DIR="${2:?--work-dir requires a path}"; shift 2 ;;
        --install-deps) INSTALL_DEPS=1; shift ;;
        --dry-run)      DRY_RUN=1; shift ;;
        -h|--help)      usage; exit 0 ;;
        *)              echo "error: unknown option '$1'" >&2; exit 2 ;;
    esac
done

case "${PROFILE}" in
    installer|plasma-lite) ;;
    minimal-console|console) PROFILE=installer ;;
    *) echo "error: invalid --profile '${PROFILE}' (expected installer or plasma-lite)" >&2; exit 2 ;;
esac

[ -n "${ISO_OUT}" ] || ISO_OUT="${ROOT_DIR}/seal-linux-${SEAL_VERSION}-${PROFILE}-x86_64.iso"

log() { printf '==> [seal-iso] %s\n' "$*"; }
die() { printf 'error: [seal-iso] %s\n' "$*" >&2; exit 1; }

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
    printf '[dry-run] build seal, sealinstall, seal-store, seal-settings, sealflash, peloader, peloader-gui\n'
    printf '[dry-run] debootstrap --arch=amd64 --variant=minbase %s %s %s\n' "${DEBIAN_SUITE}" "${CHROOT_DIR}" "${DEBIAN_MIRROR}"
    printf '[dry-run] chroot apt-get install --no-install-recommends (kernel + live-boot + installer tools%s)\n' \
        "$([ "${PROFILE}" = "plasma-lite" ] && echo ' + KDE Plasma')"
    printf '[dry-run] install Seal tools, branding, seal-setup-desktop, /help; %s\n' \
        "$([ "${PROFILE}" = "installer" ] && echo 'root auto-login on tty1 with the sealinstall banner' || echo 'SDDM auto-login')"
    printf '[dry-run] mksquashfs %s %s/live/filesystem.squashfs -comp zstd -Xcompression-level 19\n' "${CHROOT_DIR}" "${ISO_DIR}"
    printf '[dry-run] grub-mkrescue -o %s %s\n' "${ISO_OUT}" "${ISO_DIR}"
    exit 0
fi

[ "$(id -u)" = "0" ] || { echo "error: build-seal-iso.sh must run as root (use sudo)" >&2; exit 1; }

if [ "${INSTALL_DEPS}" = "1" ]; then
    log "Installing host ISO + Rust build dependencies..."
    if command -v apt-get >/dev/null 2>&1; then
        apt-get update
        apt-get install -y --no-install-recommends \
            debootstrap squashfs-tools xorriso grub-pc-bin grub-efi-amd64-bin \
            mtools dosfstools libx11-dev build-essential curl ca-certificates \
            xz-utils zstd python3
    fi
    if ! command -v cargo >/dev/null 2>&1; then
        curl --proto '=https' --tlsv1.2 -sSf https://sh.rustup.rs | sh -s -- -y --default-toolchain stable
        # shellcheck disable=SC1091
        [ -f "${HOME}/.cargo/env" ] && . "${HOME}/.cargo/env"
    fi
    if command -v rustup >/dev/null 2>&1; then
        rustup target add x86_64-unknown-uefi || true
    fi
fi

for tool in debootstrap mksquashfs grub-mkrescue xorriso; do
    command -v "${tool}" >/dev/null 2>&1 || {
        echo "error: missing required tool '${tool}' (re-run with --install-deps)" >&2
        exit 1
    }
done

# 1. Rust binaries (offline builds)
log "Ensuring the Seal Linux Rust binaries are compiled..."
# Always let cargo bring the binaries up to date (it only recompiles what changed): a
# binary that merely exists can be days older than its source. Without cargo (e.g. building
# as root), existing binaries are used only if they are newer than their source.
build_rust_bin() {
    _crate="$1"
    _bin="$2"
    _out="${ROOT_DIR}/${_crate}/target/release/${_bin}"
    if command -v cargo >/dev/null 2>&1; then
        (cd "${ROOT_DIR}/${_crate}" && cargo build --release --offline) \
            || die "building ${_crate} failed"
    elif [ ! -f "${_out}" ]; then
        die "cargo not found and ${_crate} is not built: run 'cargo build --release' in ${_crate}/ first"
    elif [ -n "$(find "${ROOT_DIR}/${_crate}/src" "${ROOT_DIR}/${_crate}/Cargo.toml" -newer "${_out}" -print -quit)" ]; then
        die "${_out} is older than its source and cargo is not available here: rebuild it first (cargo build --release in ${_crate}/)"
    fi
}
build_rust_bin seal seal
build_rust_bin sealinstall sealinstall
build_rust_bin sealstore seal-store
build_rust_bin sealsettings seal-settings
build_rust_bin sealflash sealflash
build_rust_bin peloader peloader
build_rust_bin peloader-gui libpeloader_gui.so
if command -v cargo >/dev/null 2>&1; then
    (cd "${ROOT_DIR}/sealboot" && cargo build --release --target x86_64-unknown-uefi --offline) \
        || log "sealboot not built (needs: rustup target add x86_64-unknown-uefi); skipped"
fi

# 2. Base filesystem
log "Bootstrapping the base rootfs (${DEBIAN_SUITE} minbase) -> ${CHROOT_DIR}"
rm -rf "${WORK_DIR}"
mkdir -p "${CHROOT_DIR}" "${ISO_DIR}/live" "${ISO_DIR}/boot/grub"
debootstrap --arch=amd64 --variant=minbase "${DEBIAN_SUITE}" "${CHROOT_DIR}" "${DEBIAN_MIRROR}"

mount --bind /dev "${CHROOT_DIR}/dev"
mount --bind /dev/pts "${CHROOT_DIR}/dev/pts"
mount -t proc proc "${CHROOT_DIR}/proc"
mount -t sysfs sysfs "${CHROOT_DIR}/sys"
mount -t tmpfs tmpfs "${CHROOT_DIR}/run"

# 3. Packages
log "Installing ${PROFILE} packages inside the chroot (--no-install-recommends)..."
cat > "${CHROOT_DIR}/etc/apt/sources.list" << EOF
deb ${DEBIAN_MIRROR} ${DEBIAN_SUITE} main contrib non-free non-free-firmware
deb ${DEBIAN_MIRROR} ${DEBIAN_SUITE}-updates main contrib non-free non-free-firmware
deb http://security.debian.org/debian-security ${DEBIAN_SUITE}-security main contrib non-free non-free-firmware
EOF
# Ultra lightweight: no docs, help files or translations, now or in later installs.
install -dm755 "${CHROOT_DIR}/etc/dpkg/dpkg.cfg.d"
printf '%s\n' '# Seal Linux ultra lightweight: skip documentation, help files and translations.' \
    '# For other languages: delete this file, then run: sudo apt install --reinstall <packages>' \
    'path-exclude=/usr/share/doc/*' 'path-include=/usr/share/doc/*/copyright' 'path-exclude=/usr/share/info/*' \
    'path-exclude=/usr/share/help/*' 'path-exclude=/usr/share/gnome/help/*' 'path-exclude=/usr/share/lintian/*' \
    'path-exclude=/usr/share/locale/*' 'path-include=/usr/share/locale/en*' 'path-include=/usr/share/locale/locale.alias' \
    > "${CHROOT_DIR}/etc/dpkg/dpkg.cfg.d/seal-slim"

# Everything the installer needs: disks, filesystems, both GRUB platforms, network + Wi-Fi.
# Wi-Fi firmware for Intel, Realtek, Qualcomm Atheros, MediaTek and Broadcom is on the USB,
# so the installer can get online on most laptops; seal-drivers adds the rest after install.
# The installed system starts as a copy of this, so these are also its base packages.
BASE_PKGS="linux-image-amd64 live-boot systemd-sysv dbus dbus-user-session network-manager \
wpasupplicant iw rfkill wireless-regdb firmware-linux-free firmware-iwlwifi firmware-realtek \
firmware-atheros firmware-mediatek firmware-brcm80211 bluez-firmware firmware-misc-nonfree firmware-intel-sound sudo ca-certificates curl python3 \
parted gdisk dosfstools e2fsprogs btrfs-progs xfsprogs ntfs-3g rsync grub-common grub2-common \
grub-efi-amd64-bin grub-pc-bin efibootmgr os-prober systemd-zram-generator xz-utils zstd tar \
nano less procps kmod kbd iproute2 iputils-ping pciutils usbutils bash-completion tzdata \
p7zip-full cabextract"

PLASMA_LITE_PKGS="plasma-workspace plasma-desktop kwin-x11 kwin-wayland xwayland sddm \
systemsettings kscreen powerdevil power-profiles-daemon bluedevil bluez plasma-nm plasma-pa \
kinfocenter polkit-kde-agent-1 xdg-desktop-portal-kde kde-config-sddm kde-config-screenlocker \
breeze sddm-theme-breeze kde-spectacle x11-xserver-utils brightnessctl konsole dolphin \
xserver-xorg-core xserver-xorg-input-libinput xserver-xorg-video-vesa xserver-xorg-video-fbdev \
xinit libx11-6 pipewire pipewire-pulse wireplumber fonts-dejavu-core papirus-icon-theme \
qdbus-qt6 ksystemstats xdg-utils flatpak plasma-discover plasma-discover-backend-flatpak \
packagekit cabextract p7zip-full"

INSTALL_PKGS="${BASE_PKGS}"
if [ "${PROFILE}" = "plasma-lite" ]; then
    INSTALL_PKGS="${INSTALL_PKGS} ${PLASMA_LITE_PKGS}"
fi

DEBIAN_FRONTEND=noninteractive chroot "${CHROOT_DIR}" /bin/bash -eu -c "
    apt-get update
    apt-get install -y --no-install-recommends ${INSTALL_PKGS}
    apt-get clean
    rm -rf /var/lib/apt/lists/* /var/cache/apt/*.bin /usr/share/doc/* /usr/share/man/* /usr/share/info/* /tmp/* /var/tmp/*
    if [ -d /usr/share/locale ]; then
        find /usr/share/locale -mindepth 1 -maxdepth 1 ! -name 'en' ! -name 'en_US*' -exec rm -rf {} +
    fi
"

# 4. Seal tools, branding, Windows support
log "Installing the Seal tools, branding and Windows support..."
install -vdm755 \
    "${CHROOT_DIR}/usr/bin" \
    "${CHROOT_DIR}/usr/lib/peloader/sys32" \
    "${CHROOT_DIR}/usr/lib/binfmt.d" \
    "${CHROOT_DIR}/usr/share/seal/recipes" \
    "${CHROOT_DIR}/usr/share/seal/branding" \
    "${CHROOT_DIR}/usr/share/peloader/examples" \
    "${CHROOT_DIR}/usr/share/applications" \
    "${CHROOT_DIR}/var/lib/seal/db" \
    "${CHROOT_DIR}/etc/seal" \
    "${CHROOT_DIR}/etc/sddm.conf.d" \
    "${CHROOT_DIR}/etc/systemd"

install -vm755 "${ROOT_DIR}/seal/target/release/seal" "${CHROOT_DIR}/usr/bin/seal"
install -vm755 "${ROOT_DIR}/sealinstall/target/release/sealinstall" "${CHROOT_DIR}/usr/bin/sealinstall"
install -vm755 "${ROOT_DIR}/sealstore/target/release/seal-store" "${CHROOT_DIR}/usr/bin/seal-store"
install -vm755 "${ROOT_DIR}/sealsettings/target/release/seal-settings" "${CHROOT_DIR}/usr/bin/seal-settings"
install -vm755 "${ROOT_DIR}/sealflash/target/release/sealflash" "${CHROOT_DIR}/usr/bin/sealflash"
install -vm755 "${ROOT_DIR}/peloader/target/release/peloader" "${CHROOT_DIR}/usr/bin/peloader"
install -vm755 "${ROOT_DIR}/peloader-gui/target/release/libpeloader_gui.so" \
    "${CHROOT_DIR}/usr/lib/peloader/libpeloader_gui.so"
[ -f "${ROOT_DIR}/sealboot/target/x86_64-unknown-uefi/release/sealboot.efi" ] && \
    install -vm644 "${ROOT_DIR}/sealboot/target/x86_64-unknown-uefi/release/sealboot.efi" \
        "${CHROOT_DIR}/usr/share/seal/sealboot.efi"

install -vm755 "${ROOT_DIR}/lfs-pkg/seal-setup-desktop.sh" "${CHROOT_DIR}/usr/bin/seal-setup-desktop"
install -vm755 "${ROOT_DIR}/lfs-pkg/seal-help.sh" "${CHROOT_DIR}/usr/bin/seal-help"
ln -sfn /usr/bin/seal-help "${CHROOT_DIR}/help"
install -vm644 "${ROOT_DIR}/lfs-pkg/seal-shell.sh" "${CHROOT_DIR}/etc/seal/shell.sh"
grep -q '/etc/seal/shell.sh' "${CHROOT_DIR}/etc/bash.bashrc" 2>/dev/null || \
    printf '\n# Seal Linux shortcuts: help, install, remove, search, update\n[ -r /etc/seal/shell.sh ] && . /etc/seal/shell.sh\n' \
        >> "${CHROOT_DIR}/etc/bash.bashrc"
install -vm755 "${ROOT_DIR}/lfs-pkg/seal-lightweight.sh" "${CHROOT_DIR}/usr/share/seal/seal-lightweight.sh"
install -vm755 "${ROOT_DIR}/lfs-pkg/libernt-dlls.sh" "${CHROOT_DIR}/usr/share/seal/libernt-dlls.sh"
install -vm755 "${ROOT_DIR}/lfs-pkg/seal-libernt-ensure.sh" "${CHROOT_DIR}/usr/bin/seal-libernt-ensure"
install -vdm755 "${CHROOT_DIR}/usr/lib/systemd/system"
install -vm644 "${ROOT_DIR}/lfs-pkg/seal-libernt-dlls.service" "${CHROOT_DIR}/usr/lib/systemd/system/seal-libernt-dlls.service"
# LiberNT DLLs (open-source, GPL/LGPL; license copied alongside) go onto the ISO itself, so
# every install has them even without internet. If the download fails here, sealinstall and
# the seal-libernt-dlls boot service fetch them later.
log "Bundling the LiberNT DLLs for Windows programs..."
if DESTDIR="${CHROOT_DIR}" PREFIX=/usr sh "${ROOT_DIR}/lfs-pkg/libernt-dlls.sh"; then
    log "LiberNT DLLs bundled: $(find "${CHROOT_DIR}/usr/lib/peloader/sys32" -maxdepth 1 -iname '*.dll' | wc -l)"
else
    log "warning: LiberNT DLLs could not be downloaded now; installs will fetch them"
fi
install -vm755 "${ROOT_DIR}/lfs-pkg/papirus-icons.sh" "${CHROOT_DIR}/usr/share/seal/papirus-icons.sh"
install -vm755 "${ROOT_DIR}/lfs-pkg/google-chrome.sh" "${CHROOT_DIR}/usr/share/seal/google-chrome.sh"
install -vm644 "${ROOT_DIR}/lfs-pkg/seal-settings.desktop" "${CHROOT_DIR}/usr/share/applications/seal-settings.desktop"
install -vm755 "${ROOT_DIR}/lfs-pkg/seal-run-exe.sh" "${CHROOT_DIR}/usr/bin/seal-run-exe"
# Drivers: seal-drivers (+ Drivers app), after every start (timer) and on hotplug (udev).
# WinBoat: seal-winboat installs it during setup (on PCs that can run a Windows VM).
install -vm755 "${ROOT_DIR}/lfs-pkg/seal-winboat.sh" "${CHROOT_DIR}/usr/bin/seal-winboat"
install -vm644 "${ROOT_DIR}/lfs-pkg/seal-winboat.desktop" "${CHROOT_DIR}/usr/share/applications/seal-winboat.desktop"
install -vm755 "${ROOT_DIR}/lfs-pkg/seal-drivers.sh" "${CHROOT_DIR}/usr/bin/seal-drivers"
install -vm755 "${ROOT_DIR}/lfs-pkg/seal-drivers-app.sh" "${CHROOT_DIR}/usr/bin/seal-drivers-app"
install -vm644 "${ROOT_DIR}/lfs-pkg/seal-drivers.desktop" "${CHROOT_DIR}/usr/share/applications/seal-drivers.desktop"
install -vm644 "${ROOT_DIR}/lfs-pkg/seal-drivers.service" "${CHROOT_DIR}/usr/lib/systemd/system/seal-drivers.service"
install -vm644 "${ROOT_DIR}/lfs-pkg/seal-drivers.timer" "${CHROOT_DIR}/usr/lib/systemd/system/seal-drivers.timer"
install -vdm755 "${CHROOT_DIR}/usr/lib/udev/rules.d"
install -vm644 "${ROOT_DIR}/lfs-pkg/90-seal-drivers.rules" "${CHROOT_DIR}/usr/lib/udev/rules.d/90-seal-drivers.rules"
# ./program.exe goes through seal-run-exe: peloader (Seal's Windows API + LiberNT) first, Wine
# for what peloader cannot run.
printf '# Windows programs ("MZ"): seal-run-exe picks peloader or Wine\n:PE64:M::MZ::/usr/bin/seal-run-exe:\n' \
    > "${CHROOT_DIR}/usr/lib/binfmt.d/peloader.conf"
install -vm755 "${ROOT_DIR}/tools/peloader-import-windows-dlls.sh" "${CHROOT_DIR}/usr/bin/peloader-import-windows-dlls"
cp -a "${ROOT_DIR}/seal/recipes/." "${CHROOT_DIR}/usr/share/seal/recipes/"
cp -a "${ROOT_DIR}/branding/." "${CHROOT_DIR}/usr/share/seal/branding/"
install -vm755 "${ROOT_DIR}/build-lfs-plasma-all-in-one.sh" "${CHROOT_DIR}/usr/share/seal/build-lfs-plasma-all-in-one.sh"
cp -a "${ROOT_DIR}/tests"/*.exe "${CHROOT_DIR}/usr/share/peloader/examples/" 2>/dev/null || true

# Seal logo, /etc/os-release, motd, KDE "About This System" branding
DESTDIR="${CHROOT_DIR}" PREFIX="/usr" sh "${ROOT_DIR}/branding/install-branding.sh"

if [ "${PROFILE}" = "plasma-lite" ]; then
    DESTDIR="${CHROOT_DIR}" PREFIX="/usr" sh "${ROOT_DIR}/lfs-pkg/seal-lightweight.sh"
    DESTDIR="${CHROOT_DIR}" sh "${ROOT_DIR}/lfs-pkg/google-chrome.sh" || true
fi

# zram swap + low-RAM tuning (copied onto the installed system too)
install -vdm755 "${CHROOT_DIR}/etc/sysctl.d"
cat > "${CHROOT_DIR}/etc/systemd/zram-generator.conf" << 'EOF'
[zram0]
zram-size = min(ram / 2, 4096)
compression-algorithm = zstd
EOF
cat > "${CHROOT_DIR}/etc/sysctl.d/99-seal-lightweight.conf" << 'EOF'
vm.swappiness=10
vm.vfs_cache_pressure=50
EOF

printf 'seal-linux\n' > "${CHROOT_DIR}/etc/hostname"
printf '127.0.0.1 localhost\n127.0.1.1 seal-linux\n::1 localhost\n' > "${CHROOT_DIR}/etc/hosts"
# UTF-8 locale without the locales package (C.UTF-8 is built into glibc).
printf 'LANG=C.UTF-8\n' > "${CHROOT_DIR}/etc/default/locale"
printf 'LANG=C.UTF-8\n' > "${CHROOT_DIR}/etc/locale.conf"

chroot "${CHROOT_DIR}" /bin/bash -eu -c '
    echo "root:seal" | chpasswd
    systemctl enable NetworkManager || true
    systemctl enable seal-libernt-dlls.service || true
    systemctl enable seal-drivers.timer || true
'

# Live-session pieces. sealinstall removes every one of them from the installed system.
LIVE_MARK="# seal-live: removed by sealinstall"
if [ "${PROFILE}" = "installer" ]; then
    # Boot straight into a root shell on the screen (tty1) and on a serial console.
    for unit in getty@tty1 serial-getty@ttyS0; do
        install -vdm755 "${CHROOT_DIR}/etc/systemd/system/${unit}.service.d"
        cat > "${CHROOT_DIR}/etc/systemd/system/${unit}.service.d/seal-live-autologin.conf" << EOF
${LIVE_MARK}
[Service]
ExecStart=
ExecStart=-/sbin/agetty --autologin root --noclear --keep-baud %I 115200,38400,9600 \$TERM
EOF
    done
    cat > "${CHROOT_DIR}/etc/profile.d/seal-live.sh" << 'EOF'
# seal-live: removed by sealinstall
# Welcome screen of the Seal Linux installer ISO (only on the live system, only once per login).
if grep -q 'boot=live' /proc/cmdline 2>/dev/null && [ -z "${SEAL_LIVE_GREETED:-}" ]; then
    export SEAL_LIVE_GREETED=1
    # (the Seal logo itself is /etc/motd, printed by login just before this)
    printf '\n\033[1;36m  Welcome to the Seal Linux installer.\033[0m\n\n'
    printf '  \033[1;33msealinstall\033[0m   install Seal Linux (downloads KDE Plasma, Seal Store, Chrome, Windows support)\n'
    printf '  \033[1;33mnmtui\033[0m         connect to Wi-Fi first (wired internet works by itself)\n'
    printf '  \033[1;33m/help\033[0m         every command and what it does\n\n'
    # NetworkManager may still be connecting right after boot: give a cable a few seconds.
    _seal_i=0
    _seal_online() { awk '$2 == "00000000" { found = 1 } END { exit !found }' /proc/net/route 2>/dev/null; }
    while [ "$_seal_i" -lt 10 ] && ! _seal_online; do
        sleep 1; _seal_i=$((_seal_i + 1))
    done
    if _seal_online; then
        printf '  \033[32mInternet: connected.\033[0m Type \033[1;33msealinstall\033[0m to begin.\n\n'
    else
        printf '  \033[33mNo internet yet.\033[0m Plug in a cable or run nmtui; the installer needs internet.\n\n'
    fi
    unset _seal_i
    unset -f _seal_online
fi
EOF
else
    chroot "${CHROOT_DIR}" /bin/bash -eu -c '
        id -u seal >/dev/null 2>&1 || useradd -m -s /bin/bash -G sudo seal
        echo "seal:seal" | chpasswd
        printf "seal ALL=(ALL:ALL) NOPASSWD: ALL\n" > /etc/sudoers.d/10-seal-live
        chmod 0440 /etc/sudoers.d/10-seal-live
        flatpak remote-add --if-not-exists flathub https://dl.flathub.org/repo/flathub.flatpakrepo || true
        systemctl enable sddm || true
    '
    cat > "${CHROOT_DIR}/etc/sddm.conf.d/10-seal-autologin.conf" << 'EOF'
[Autologin]
User=seal
Session=plasma
EOF
    cat > "${CHROOT_DIR}/usr/share/applications/seal-store.desktop" << 'EOF'
[Desktop Entry]
Type=Application
Name=Seal Store
Comment=Install apps from Debian and Flathub, and Windows support
Exec=seal-store gui
Icon=plasmadiscover
Terminal=false
Categories=System;PackageManager;
EOF
    cat > "${CHROOT_DIR}/usr/share/applications/sealinstall.desktop" << 'EOF'
[Desktop Entry]
Type=Application
Name=Install Seal Linux
Comment=Install Seal Linux to a disk
Exec=sudo sealinstall
Icon=system-os-installer
Terminal=true
Categories=System;
EOF
    install -vdm755 "${CHROOT_DIR}/home/seal/Desktop"
    install -vm755 "${CHROOT_DIR}/usr/share/applications/sealinstall.desktop" \
        "${CHROOT_DIR}/home/seal/Desktop/sealinstall.desktop"
    chroot "${CHROOT_DIR}" chown -R seal:seal /home/seal
fi

cleanup

# 5. Kernel + initrd, compressed rootfs (/boot stays inside: the installed system needs it)
log "Extracting kernel & initramfs -> ${ISO_DIR}/boot/"
# Newest kernel by version (6.12.10 sorts after 6.12.9), and the initramfs built for it.
VMLINUZ="$(find "${CHROOT_DIR}/boot" -maxdepth 1 -name 'vmlinuz-*' | sort -V | tail -n1)"
[ -n "${VMLINUZ}" ] || die "no kernel (/boot/vmlinuz-*) in ${CHROOT_DIR}"
INITRD="${CHROOT_DIR}/boot/initrd.img-${VMLINUZ##*/vmlinuz-}"
[ -f "${INITRD}" ] || die "no initramfs for $(basename "${VMLINUZ}") (expected ${INITRD})"
cp -v "${VMLINUZ}" "${ISO_DIR}/boot/vmlinuz"
cp -v "${INITRD}" "${ISO_DIR}/boot/initrd.img"

log "Compressing rootfs with SquashFS (zstd level 19)..."
mksquashfs "${CHROOT_DIR}" "${ISO_DIR}/live/filesystem.squashfs" \
    -comp zstd -Xcompression-level 19 -noappend

# 6. GRUB menu (no `quiet`: boot messages instead of a black screen) + hybrid ISO
if [ "${PROFILE}" = "installer" ]; then
    cat > "${ISO_DIR}/boot/grub/grub.cfg" << EOF
set default=0
set timeout=5

menuentry "Seal Linux ${SEAL_VERSION} Installer" {
    linux /boot/vmlinuz boot=live loglevel=3
    initrd /boot/initrd.img
}

menuentry "Seal Linux ${SEAL_VERSION} Installer (safe graphics)" {
    linux /boot/vmlinuz boot=live loglevel=3 nomodeset
    initrd /boot/initrd.img
}
EOF
else
    cat > "${ISO_DIR}/boot/grub/grub.cfg" << EOF
set default=0
set timeout=5

menuentry "Seal Linux ${SEAL_VERSION} Live Desktop" {
    linux /boot/vmlinuz boot=live loglevel=3
    initrd /boot/initrd.img
}

menuentry "Seal Linux ${SEAL_VERSION} Live Desktop (safe graphics)" {
    linux /boot/vmlinuz boot=live loglevel=3 nomodeset
    initrd /boot/initrd.img
}

menuentry "Seal Linux ${SEAL_VERSION} Console (run sealinstall)" {
    linux /boot/vmlinuz boot=live loglevel=3 systemd.unit=multi-user.target
    initrd /boot/initrd.img
}
EOF
fi

log "Creating hybrid BIOS + UEFI bootable ISO -> ${ISO_OUT}"
grub-mkrescue -o "${ISO_OUT}" "${ISO_DIR}" -- -volid SEAL_LINUX
sha256sum "${ISO_OUT}" > "${ISO_OUT}.sha256"

rm -rf "${WORK_DIR}"
ls -lh "${ISO_OUT}" "${ISO_OUT}.sha256"
log "Done! Boot it in QEMU/VirtualBox/VMware or flash it to USB (sealflash)."
