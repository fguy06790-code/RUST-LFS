#!/bin/sh
# Install universal Xorg fallback drivers (xf86-video-fbdev + xf86-video-vesa)
# and Seal Linux automatic KMS Wayland / X11 Framebuffer session selector
# (/usr/libexec/seal-display-init) so Seal Linux boots into graphical KDE Plasma 6
# even with `nomodeset`, legacy VESA BIOS, or non-KMS VM display adapters.
#
# Usage:
#   sh lfs-pkg/xorg-fallback-drivers.sh             # Run inside LFS chroot (compiles drivers + installs service)
#   DESTDIR=/mnt/lfs sh lfs-pkg/xorg-fallback-drivers.sh --scripts-only

set -eu

DESTDIR="${DESTDIR:-}"
PREFIX="${PREFIX:-/usr}"
FBDEV_VER="${FBDEV_VER:-0.5.1}"
VESA_VER="${VESA_VER:-2.6.0}"
XORG_DRV_URL="https://www.x.org/archive/individual/driver"
SCRIPTS_ONLY=0
DRY_RUN=0

for arg in "$@"; do
    case "${arg}" in
        --scripts-only) SCRIPTS_ONLY=1 ;;
        --dry-run)      DRY_RUN=1 ;;
        -h|--help)
            echo "Usage: $0 [--scripts-only] [--dry-run]"
            exit 0
            ;;
    esac
done

log() { printf '==> [display-fallback] %s\n' "$*"; }

if [ "${DRY_RUN}" = "1" ]; then
    log "DRY-RUN: would build xf86-video-fbdev-${FBDEV_VER} + xf86-video-vesa-${VESA_VER} and install /usr/libexec/seal-display-init"
    exit 0
fi

# 1. Build xf86-video-fbdev and xf86-video-vesa when running inside target environment
if [ "${SCRIPTS_ONLY}" = "0" ] && [ -z "${DESTDIR}" ] && pkg-config --exists xorg-server 2>/dev/null; then
    TMP_XDRV="$(mktemp -d /tmp/seal-xdrv.XXXXXX)"
    trap 'rm -rf "${TMP_XDRV}"' EXIT INT TERM

    for _pkg in "xf86-video-fbdev-${FBDEV_VER}" "xf86-video-vesa-${VESA_VER}"; do
        log "Building ${_pkg}..."
        curl -fL --retry 3 -o "${TMP_XDRV}/${_pkg}.tar.xz" "${XORG_DRV_URL}/${_pkg}.tar.xz"
        tar -xf "${TMP_XDRV}/${_pkg}.tar.xz" -C "${TMP_XDRV}"
        (
            cd "${TMP_XDRV}/${_pkg}"
            ./configure --prefix="${PREFIX}" --sysconfdir=/etc --localstatedir=/var --disable-static
            make -j"$(nproc 2>/dev/null || echo 2)"
            make install
        )
    done
    rm -f "${PREFIX}/lib/xorg/modules/drivers"/*.la 2>/dev/null || true
fi

# 2. Install /usr/libexec/seal-display-init + systemd sddm drop-in + X11 fallback profile hook
install -vdm755 \
    "${DESTDIR}${PREFIX}/libexec" \
    "${DESTDIR}/etc/systemd/system/sddm.service.d" \
    "${DESTDIR}/etc/profile.d" \
    "${DESTDIR}/etc/X11/xorg.conf.d" \
    "${DESTDIR}/etc/environment.d"

cat > "${DESTDIR}${PREFIX}/libexec/seal-display-init" << 'EOF'
#!/bin/sh
# Seal Linux Universal Display Session Initializer (runs before sddm.service)
# - Uses native KDE Plasma 6 Wayland (`Session=plasma`) whenever a KMS/DRM GPU (/dev/dri/card*) is active.
# - Automatically switches to KDE Plasma 6 X11 (`Session=plasmax11`) over fbdev/vesa + LLVMpipe software GL
#   when `nomodeset` / `seal.x11=1` is passed or no KMS driver bound (e.g. legacy VESA, non-KMS hypervisor VGA).

set -u

SDDM_CFG="/etc/sddm.conf.d/10-plasma-wayland.conf"
XORG_FB_CFG="/etc/X11/xorg.conf.d/90-seal-fallback.conf"
ENV_FALLBACK="/etc/environment.d/90-seal-x11-fallback.conf"
ENV_VMCURSOR="/etc/environment.d/20-seal-vm-cursor.conf"
FLAG_FALLBACK="/run/seal-x11-fallback"

CMDLINE="$(cat /proc/cmdline 2>/dev/null || true)"
FORCE_X11=0
case " ${CMDLINE} " in
    *" seal.x11=1 "*)
        FORCE_X11=1
        ;;
esac

if [ "${FORCE_X11}" = "0" ]; then
    command -v udevadm >/dev/null 2>&1 && udevadm settle --timeout=5 >/dev/null 2>&1 || true
    _w=0
    while [ "${_w}" -lt 8 ]; do
        if [ -e /dev/dri/card0 ] || [ -e /dev/dri/card1 ]; then
            break
        fi
        sleep 0.5 2>/dev/null || sleep 1
        _w=$((_w + 1))
    done
fi

HAS_DRI=0
if [ -e /dev/dri/card0 ] || [ -e /dev/dri/card1 ]; then
    HAS_DRI=1
fi

mkdir -p /etc/sddm.conf.d /etc/X11/xorg.conf.d /etc/environment.d /run

if [ "${HAS_DRI}" = "1" ] && [ "${FORCE_X11}" = "0" ]; then
    # Native KMS/DRM path -> Plasma 6 Wayland
    rm -f "${XORG_FB_CFG}" "${ENV_FALLBACK}" "${FLAG_FALLBACK}"
    if [ -f "${SDDM_CFG}" ]; then
        sed -i 's/^Session=.*/Session=plasma/' "${SDDM_CFG}"
    fi
    # Ensure hardware cursor planes never vanish on VirtualBox / VMware KMS drivers
    _drv="$(readlink /sys/class/drm/card0/device/driver 2>/dev/null || true)"
    case "${_drv}" in
        *vboxvideo*|*vmwgfx*)
            printf 'KWIN_FORCE_SW_CURSOR=1\n' > "${ENV_VMCURSOR}"
            ;;
        *)
            rm -f "${ENV_VMCURSOR}"
            ;;
    esac
    echo "seal-display-init: KMS GPU detected (${_drv:-drm}) -> Plasma Wayland"
else
    # Universal Framebuffer / VESA Fallback path -> Plasma 6 X11 + software OpenGL
    rm -f "${ENV_VMCURSOR}"
    touch "${FLAG_FALLBACK}"
    if [ -f "${SDDM_CFG}" ]; then
        sed -i 's/^Session=.*/Session=plasmax11/' "${SDDM_CFG}"
    fi
    cat > "${ENV_FALLBACK}" << 'ENVEOF'
LIBGL_ALWAYS_SOFTWARE=1
QT_XCB_FORCE_SOFTWARE_OPENGL=1
KWIN_COMPOSE=Q
ENVEOF
    if [ -e /dev/fb0 ]; then
        cat > "${XORG_FB_CFG}" << 'XEOF'
Section "Device"
    Identifier "SealLinuxFBDev"
    Driver     "fbdev"
    Option     "fbdev" "/dev/fb0"
    Option     "ShadowFB" "true"
EndSection
XEOF
        echo "seal-display-init: No KMS GPU (force_x11=${FORCE_X11}); using /dev/fb0 fbdev -> Plasma X11"
    else
        cat > "${XORG_FB_CFG}" << 'XEOF'
Section "Device"
    Identifier "SealLinuxVESA"
    Driver     "vesa"
    Option     "ShadowFB" "true"
EndSection
XEOF
        echo "seal-display-init: No KMS GPU or /dev/fb0; using VESA -> Plasma X11"
    fi
fi
exit 0
EOF
chmod 755 "${DESTDIR}${PREFIX}/libexec/seal-display-init"

cat > "${DESTDIR}/etc/profile.d/90-seal-display-env.sh" << 'EOF'
# Export software OpenGL automatically when booted in Safe Graphics / Framebuffer X11 fallback mode
if [ -f /run/seal-x11-fallback ]; then
    export LIBGL_ALWAYS_SOFTWARE=1
    export QT_XCB_FORCE_SOFTWARE_OPENGL=1
    export KWIN_COMPOSE=Q
fi
EOF
chmod 644 "${DESTDIR}/etc/profile.d/90-seal-display-env.sh"

cat > "${DESTDIR}/etc/systemd/system/sddm.service.d/10-seal-display-init.conf" << 'EOF'
[Service]
ExecStartPre=+/usr/libexec/seal-display-init
EOF
chmod 644 "${DESTDIR}/etc/systemd/system/sddm.service.d/10-seal-display-init.conf"

# Guard vmwgfx module so it loads on real VMware Workstation/Fusion/ESXi, while leaving
# simpledrm (/dev/dri/card0) intact when QEMU/KVM emulates legacy SVGA2 (`-vga vmware`)
install -vdm755 "${DESTDIR}/etc/modprobe.d"
cat > "${DESTDIR}/etc/modprobe.d/seal-vmwgfx.conf" << 'EOF'
install vmwgfx /bin/sh -c 'grep -qi vmware /sys/class/dmi/id/sys_vendor /sys/class/dmi/id/product_name 2>/dev/null && exec /sbin/modprobe --ignore-install vmwgfx $CMDLINE_OPTS || exit 0'
EOF
chmod 644 "${DESTDIR}/etc/modprobe.d/seal-vmwgfx.conf"

log "Installed universal display fallback (/usr/libexec/seal-display-init + vmwgfx DMI guard + sddm drop-in)."
