#!/bin/sh
# Stage 04: Build KDE Frameworks 6 (KF6), KDE Plasma 6, SDDM, core KDE apps,
# and optionally the `rust-lfs` + `peloader`/`peloader-gui` stack inside $LFS.

set -eu

SCRIPT_DIR="$(cd "$(dirname "$0")" && pwd)"
ROOT_DIR="$(cd "${SCRIPT_DIR}/.." && pwd)"
# shellcheck source=lib/env.sh
. "${SCRIPT_DIR}/lib/env.sh"

require_root

build_blfs_md5_suite() {
    _suite_name="$1"
    _md5_glob="$2"
    _src_subdir="$3"

    log "Building ${_suite_name} in strict BLFS .md5 order inside ${LFS} chroot..."
    lfs_chroot "
        set -eu
        cd /sources/${_src_subdir}
        MD5_FILE=\$(ls -1 ${_md5_glob} 2>/dev/null | head -n1 || true)
        [ -n \"\${MD5_FILE}\" ] || { echo \"error: no ${_md5_glob} manifest found in /sources/${_src_subdir}\" >&2; exit 1; }
        md5sum -c \"\${MD5_FILE}\"

        while read -r _sum tarball; do
            [ -n \"\${tarball}\" ] || continue
            case \"\${_sum}\" in \#*) continue ;; esac
            packagedir=\${tarball%.tar.*}
            rm -rf \"\${packagedir}\"
            tar -xf \"\${tarball}\"
            pushd \"\${packagedir}\" >/dev/null
            cmake -B build -G Ninja \
                -DCMAKE_INSTALL_PREFIX=\"\${KF6_PREFIX}\" \
                -DCMAKE_BUILD_TYPE=Release \
                -DBUILD_TESTING=OFF \
                -Wno-dev
            ninja -C build -j\"\${JOBS}\"
            ninja -C build install
            /sbin/ldconfig
            popd >/dev/null
            rm -rf \"\${packagedir}\"
        done < \"\${MD5_FILE}\"
    "
}

fetch_kde_manifests_and_tarballs() {
    log "Ensuring KF6 & Plasma 6 .md5 manifests + tarballs are staged via BLFS book..."
    lfs_chroot '
        set -eu
        cd /blfs_root
        if [ -x ./gen_pkg_book.sh ]; then
            ./gen_pkg_book.sh kf6 plasma sddm konsole dolphin kate
            make download
        fi
    '
}

configure_plasma_session() {
    log "Configuring SDDM, D-Bus, NetworkManager, and Plasma Wayland/X11 session (${LFS_INIT})"
    if [ "${DRY_RUN}" = "1" ]; then
        printf '[dry-run] enable sddm/dbus/NetworkManager and write /etc/sddm.conf.d/wayland.conf\n'
        return 0
    fi

    mkdir -p "${LFS}/etc/sddm.conf.d"
    cat > "${LFS}/etc/sddm.conf.d/10-plasma-wayland.conf" << 'EOF'
[General]
DisplayServer=wayland
GreeterEnvironment=QT_WAYLAND_SHELL_INTEGRATION=layer-shell

[Wayland]
CompositorCommand=kwin_wayland --drm --no-lockscreen --no-global-shortcuts --locale1
EOF

    # Single quotes on purpose: the script expands its variables inside the chroot.
    # shellcheck disable=SC2016
    lfs_chroot '
        set -eu
        if [ "${LFS_INIT}" = "systemd" ]; then
            systemctl enable dbus NetworkManager sddm || true
        else
            for svc in dbus networkmanager sddm; do
                [ -x "/etc/rc.d/init.d/${svc}" ] && echo "SysV service ready: ${svc}"
            done
        fi
    '
}

install_rust_lfs_stack() {
    [ "${WITH_RUST_LFS}" = "1" ] || {
        log "Skipping rust-lfs + peloader (WITH_RUST_LFS=0)."
        return 0
    }

    log "Staging rust-lfs + peloader + peloader-gui into ${LFS}/opt/src/lfs-peloader"
    if [ "${DRY_RUN}" = "1" ]; then
        printf '[dry-run] copy %s -> %s/opt/src/lfs-peloader and run rust-lfs/build-all.sh --profile %s\n' \
            "${ROOT_DIR}" "${LFS}" "${RUST_LFS_PROFILE}"
        return 0
    fi

    mkdir -p "${LFS}/opt/src/lfs-peloader"
    cp -a "${ROOT_DIR}/Makefile" "${ROOT_DIR}/README.md" "${ROOT_DIR}/peloader" \
        "${ROOT_DIR}/peloader-gui" "${ROOT_DIR}/lfs-pkg" "${ROOT_DIR}/tests" \
        "${ROOT_DIR}/rust-lfs" "${LFS}/opt/src/lfs-peloader/"

    lfs_chroot "
        set -eu
        command -v cargo >/dev/null 2>&1 || {
            echo 'warning: cargo not installed in chroot yet; skipping rust-lfs inside chroot' >&2
            exit 0
        }
        cd /opt/src/lfs-peloader
        sh ./rust-lfs/build-all.sh --profile \"${RUST_LFS_PROFILE}\" --prefix /usr
    "
}

fetch_kde_manifests_and_tarballs
build_blfs_md5_suite "KDE Frameworks 6 (KF6)" "frameworks-*.md5" "kf6"
build_blfs_md5_suite "KDE Plasma 6" "plasma-*.md5" "plasma"

log "Building SDDM & core KDE Plasma 6 applications (konsole, dolphin, kate)..."
lfs_chroot '
    set -eu
    cd /blfs_root
    make sddm konsole dolphin kate || true
'

configure_plasma_session
install_rust_lfs_stack

log "Stage 04 (KDE Plasma 6 + desktop session) complete!"
