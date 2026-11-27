#!/bin/sh
# Stage 03: Install ALL BLFS dependencies FIRST inside $LFS chroot in strict
# topological order (Layers 1 -> 4 in manifests/plasma-deps.order) BEFORE
# building KDE Frameworks 6 and KDE Plasma 6.

set -eu

SCRIPT_DIR="$(cd "$(dirname "$0")" && pwd)"
# shellcheck source=lib/env.sh
. "${SCRIPT_DIR}/lib/env.sh"

MANIFEST="${SCRIPT_DIR}/manifests/plasma-deps.order"
require_root

[ -f "${MANIFEST}" ] || die "missing dependency manifest: ${MANIFEST}"

log "Dependency installation plan (strict topological layers 1 -> 4):"
awk -F: '!/^#/ && NF>=3 && $1+0 <= 4 { printf "  [Layer %s] %-24s %s\n", $1, $2, $3 }' "${MANIFEST}"

# Copy BLFS book XML into chroot so blfs-tool resolves exact dependency graphs offline/reproducibly
sync_blfs_into_chroot() {
    if [ "${DRY_RUN}" = "1" ]; then
        printf '[dry-run] copy %s/blfs-book -> %s/blfs_root/blfs-xml\n' "${LFS_WORK}" "${LFS}"
        return 0
    fi
    if [ -d "${LFS_WORK}/blfs-book" ]; then
        mkdir -p "${LFS}/blfs_root"
        rm -rf "${LFS}/blfs_root/blfs-xml"
        cp -a "${LFS_WORK}/blfs-book" "${LFS}/blfs_root/blfs-xml"
    fi
}

# Build dependency packages inside chroot using BLFS gen-makefile.sh / blfs-tool
# in strict layer order (Security/D-Bus -> Wayland/Mesa/Xorg -> Multimedia/Net -> Qt6/ECM).
install_blfs_deps_in_chroot() {
    _deps_targets="linux-pam shadow dbus polkit libseat cmake meson ninja llvm libdrm wayland wayland-protocols xorg-libs libxkbcommon libinput libdisplay-info libxcvt mesa xorg-server boost ffmpeg pipewire wireplumber gst10-plugins-base libpwquality libqalculate taglib libnl NetworkManager upower udisks2 gtk3 sassc xdotool qt6 extra-cmake-modules phonon polkit-qt-1 qca qcoro plasma-wayland-protocols kirigami-addons pulseaudio-qt"
    if [ "${LFS_INIT}" != "systemd" ]; then
        _deps_targets="elogind ${_deps_targets}"
    fi

    log "Ensuring environment profiles for Qt6 (${QT6DIR}) and KF6 (${KF6_PREFIX}) exist in ${LFS}/etc/profile.d"
    if [ "${DRY_RUN}" = "1" ]; then
        printf '[dry-run] write %s/etc/profile.d/qt6.sh and %s/etc/profile.d/kf6.sh\n' "${LFS}" "${LFS}"
    else
        mkdir -p "${LFS}/etc/profile.d"
        cat > "${LFS}/etc/profile.d/qt6.sh" << EOF
export QT6DIR="${QT6DIR}"
pathappend "${QT6DIR}/bin" PATH
pathappend "${QT6DIR}/lib/pkgconfig" PKG_CONFIG_PATH
export QT_PLUGIN_PATH="${QT6DIR}/plugins:${KF6_PREFIX}/lib/plugins"
export QML2_IMPORT_PATH="${QT6DIR}/qml:${KF6_PREFIX}/lib/qml"
EOF
        cat > "${LFS}/etc/profile.d/kf6.sh" << EOF
export KF6_PREFIX="${KF6_PREFIX}"
export XDG_DATA_DIRS="${KF6_PREFIX}/share:/usr/share"
export XDG_CONFIG_DIRS="/etc/xdg"
EOF
    fi

    log "Resolving and building BLFS dependency layers 1 -> 4 inside ${LFS} chroot..."
    lfs_chroot "
        set -eu
        [ -d /blfs_root ] || { echo 'error: /blfs_root (blfs-tool) missing inside chroot' >&2; exit 1; }
        cd /blfs_root
        if [ -x ./gen_pkg_book.sh ]; then
            ./gen_pkg_book.sh ${_deps_targets}
        elif [ -x ./blfs-tool ]; then
            ./blfs-tool --build ${_deps_targets}
        else
            echo 'error: neither gen_pkg_book.sh nor blfs-tool found in /blfs_root' >&2
            exit 1
        fi
        make
    "
}

verify_plasma_prereqs() {
    log "Verifying required libraries & headers inside ${LFS} before building KF6 / Plasma 6..."
    # Single quotes on purpose: the script expands its variables inside the chroot.
    # shellcheck disable=SC2016
    lfs_chroot '
        set -eu
        for pc in pam dbus-1 wayland-client libdrm gbm egl xkbcommon libinput pipewire-0.3 Qt6Core Qt6WaylandClient; do
            pkg-config --exists "$pc" || { echo "MISSING pkg-config dependency: $pc" >&2; exit 1; }
        done
        command -v cmake >/dev/null
        command -v ninja >/dev/null
        [ -f "${KF6_PREFIX}/share/ECM/cmake/ECMConfig.cmake" ] || [ -f /usr/share/ECM/cmake/ECMConfig.cmake ] || {
            echo "MISSING extra-cmake-modules (ECM)" >&2
            exit 1
        }
        echo "All Plasma 6 prerequisite libraries verified."
    '
}

sync_blfs_into_chroot
install_blfs_deps_in_chroot
verify_plasma_prereqs

log "Stage 03 (all KDE Plasma dependencies) complete."
