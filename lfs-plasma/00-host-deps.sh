#!/bin/sh
# Stage 00: Install ALL host OS prerequisites first and verify LFS Chapter 2
# tool version requirements before touching $LFS.

set -eu

SCRIPT_DIR="$(cd "$(dirname "$0")" && pwd)"
# shellcheck source=lib/env.sh
. "${SCRIPT_DIR}/lib/env.sh"

install_host_packages() {
    [ "${SKIP_HOST_DEPS}" = "1" ] && {
        log "Skipping host package installation (SKIP_HOST_DEPS=1)."
        return 0
    }

    if command -v apt-get >/dev/null 2>&1; then
        log "Detected Debian/Ubuntu (apt-get); installing LFS/BLFS host dependencies..."
        run_cmd apt-get update
        run_cmd apt-get install -y \
            bash binutils bison build-essential gawk gcc g++ grep gzip m4 make \
            patch perl python3 sed tar texinfo xz-utils zstd bzip2 coreutils \
            diffutils findutils wget curl git ca-certificates \
            libxml2-utils xsltproc docbook-xsl cmake meson ninja-build pkg-config \
            libncurses-dev libssl-dev bc rsync parted dosfstools e2fsprogs
    elif command -v dnf >/dev/null 2>&1; then
        log "Detected Fedora/RHEL (dnf); installing LFS/BLFS host dependencies..."
        run_cmd dnf install -y \
            bash binutils bison gcc gcc-c++ gawk grep gzip m4 make patch perl \
            python3 sed tar texinfo xz zstd bzip2 coreutils diffutils findutils \
            wget curl git ca-certificates libxml2 libxslt docbook-style-xsl \
            cmake meson ninja-build pkgconf-pkg-config ncurses-devel openssl-devel \
            bc rsync parted dosfstools e2fsprogs
    elif command -v pacman >/dev/null 2>&1; then
        log "Detected Arch Linux (pacman); installing LFS/BLFS host dependencies..."
        run_cmd pacman -Sy --needed --noconfirm \
            base-devel bash binutils bison gawk gcc grep gzip m4 make patch perl \
            python sed tar texinfo xz zstd bzip2 coreutils diffutils findutils \
            wget curl git ca-certificates libxml2 libxslt docbook-xsl \
            cmake meson ninja pkgconf ncurses openssl bc rsync parted dosfstools e2fsprogs
    elif command -v zypper >/dev/null 2>&1; then
        log "Detected openSUSE (zypper); installing LFS/BLFS host dependencies..."
        run_cmd zypper install -y \
            bash binutils bison gcc gcc-c++ gawk grep gzip m4 make patch perl \
            python3 sed tar texinfo xz zstd bzip2 coreutils diffutils findutils \
            wget curl git ca-certificates libxml2-tools libxslt-tools docbook-xsl-stylesheets \
            cmake meson ninja pkg-config ncurses-devel libopenssl-devel bc rsync \
            parted dosfstools e2fsprogs
    else
        warn "Unknown host package manager; skipping auto-install and running version-check only."
    fi

    # Optional: ensure /bin/sh points to bash on Debian/Ubuntu (LFS Chapter 2 requirement)
    if [ -L /bin/sh ] && [ "$(readlink -f /bin/sh)" != "/bin/bash" ] && [ "$(readlink -f /bin/sh)" != "/usr/bin/bash" ]; then
        if [ -x /bin/bash ]; then
            warn "/bin/sh points to $(readlink -f /bin/sh); LFS requires bash."
            if [ "${DRY_RUN}" = "1" ] || [ "${AUTO_BUILD}" = "1" ]; then
                run_cmd ln -sf /bin/bash /bin/sh
            else
                warn "Run: ln -sf /bin/bash /bin/sh (or re-run with AUTO_BUILD=1)"
            fi
        fi
    fi

    # Install Rust on host if --with-rust-lfs is enabled and cargo is missing
    if [ "${WITH_RUST_LFS}" = "1" ] && ! command -v cargo >/dev/null 2>&1; then
        log "Installing Rust toolchain via rustup (for rust-lfs + peloader)..."
        if [ "${DRY_RUN}" = "1" ]; then
            printf '[dry-run] curl --proto "=https" --tlsv1.2 -sSf https://sh.rustup.rs | sh -s -- -y\n'
        else
            curl --proto '=https' --tlsv1.2 -sSf https://sh.rustup.rs | sh -s -- -y
            # shellcheck disable=SC1091
            [ -f "${HOME}/.cargo/env" ] && . "${HOME}/.cargo/env"
        fi
    fi
}

run_lfs_version_check() {
    log "Running LFS Chapter 2 host tool version check..."
    if [ "${DRY_RUN}" = "1" ]; then
        printf '[dry-run] verify bash, binutils, bison, coreutils, diffutils, findutils, gawk, gcc, g++, grep, gzip, m4, make, patch, perl, python3, sed, tar, texinfo, xz, git, cmake, meson, ninja\n'
        return 0
    fi

    export LC_ALL=C
    _fail=0

    check_tool() {
        _ct_name="$1"
        _ct_cmd="$2"
        if ! command -v "${_ct_cmd%% *}" >/dev/null 2>&1; then
            printf '  MISSING: %s\n' "${_ct_name}" >&2
            _fail=1
            return 0
        fi
        _ct_ver="$(eval "${_ct_cmd}" 2>/dev/null | head -n1 || true)"
        printf '  OK  %-14s %s\n' "${_ct_name}" "${_ct_ver}"
    }

    check_tool "bash"       "bash --version"
    check_tool "binutils"   "ld --version"
    check_tool "bison"      "bison --version"
    check_tool "coreutils"  "chown --version"
    check_tool "diffutils"  "diff --version"
    check_tool "findutils"  "find --version"
    check_tool "gawk"       "gawk --version"
    check_tool "gcc"        "gcc --version"
    check_tool "g++"        "g++ --version"
    check_tool "grep"       "grep --version"
    check_tool "gzip"       "gzip --version"
    check_tool "m4"         "m4 --version"
    check_tool "make"       "make --version"
    check_tool "patch"      "patch --version"
    check_tool "perl"       "perl -V:version"
    check_tool "python3"    "python3 --version"
    check_tool "sed"        "sed --version"
    check_tool "tar"        "tar --version"
    check_tool "makeinfo"   "makeinfo --version"
    check_tool "xz"         "xz --version"
    check_tool "xsltproc"   "xsltproc --version"
    check_tool "cmake"      "cmake --version"
    check_tool "meson"      "meson --version"
    check_tool "ninja"      "ninja --version"
    check_tool "git"        "git --version"

    if [ ! -e /usr/bin/yacc ] && [ ! -e /usr/bin/bison ]; then
        printf '  MISSING: yacc/bison\n' >&2
        _fail=1
    fi
    if [ ! -e /bin/sh ] || ! /bin/sh --version 2>/dev/null | grep -qi bash; then
        printf '  WARN: /bin/sh is not bash (symlink /bin/sh -> /bin/bash required by LFS)\n' >&2
    fi

    [ "${_fail}" = "0" ] || die "Host prerequisites check failed; install missing tools above."
    log "All host prerequisites verified."
}

require_root
install_host_packages
run_lfs_version_check
