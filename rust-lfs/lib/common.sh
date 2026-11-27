#!/bin/sh
# Shared helper functions and LFS/BLFS environment defaults for rust-lfs packages.

: "${PREFIX:=/usr}"
: "${DESTDIR:=}"
: "${SRC_DIR:=/sources/rust-lfs}"
: "${OFFLINE:=0}"
: "${DRY_RUN:=0}"
: "${PROG_PREFIX:=}"
: "${BACKUP_GNU:=1}"
: "${JOBS:=$(nproc 2>/dev/null || echo 1)}"

log() {
    printf '==> [rust-lfs] %s\n' "$*" >&2
}

warn() {
    printf 'warning: [rust-lfs] %s\n' "$*" >&2
}

die() {
    printf 'error: [rust-lfs] %s\n' "$*" >&2
    exit 1
}

require_cmd() {
    [ "${DRY_RUN}" = "1" ] && return 0
    for cmd in "$@"; do
        command -v "${cmd}" >/dev/null 2>&1 || die "required command '${cmd}' not found in PATH"
    done
}

run_cmd() {
    if [ "${DRY_RUN}" = "1" ]; then
        printf '[dry-run] %s\n' "$*" >&2
        return 0
    fi
    "$@"
}

# Fetch or reuse a git repository in SRC_DIR/<name>[@<ref>].
# Usage: fetch_git <name> <url> [git_ref]
fetch_git() {
    _fg_name="$1"
    _fg_url="$2"
    _fg_ref="${3:-}"
    _fg_dest="${SRC_DIR}/${_fg_name}"

    if [ -d "${_fg_dest}/.git" ] || [ -f "${_fg_dest}/Cargo.toml" ]; then
        log "Using existing source tree: ${_fg_dest}"
        if [ "${OFFLINE}" != "1" ] && [ -d "${_fg_dest}/.git" ] && [ "${DRY_RUN}" != "1" ]; then
            git -C "${_fg_dest}" fetch --tags --prune || warn "git fetch failed; using local checkout"
        fi
    else
        [ "${OFFLINE}" = "1" ] && die "OFFLINE=1 and source directory ${_fg_dest} does not exist"
        require_cmd git
        run_cmd mkdir -p "${SRC_DIR}"
        log "Cloning ${_fg_url} -> ${_fg_dest}"
        if [ -n "${_fg_ref}" ]; then
            run_cmd git clone --depth 1 --branch "${_fg_ref}" "${_fg_url}" "${_fg_dest}"
        else
            run_cmd git clone --depth 1 "${_fg_url}" "${_fg_dest}"
        fi
    fi

    if [ -n "${_fg_ref}" ] && [ -d "${_fg_dest}/.git" ] && [ "${DRY_RUN}" != "1" ]; then
        git -C "${_fg_dest}" checkout "${_fg_ref}" >/dev/null 2>&1 || true
    fi

    printf '%s\n' "${_fg_dest}"
}

# Build a Cargo workspace/crate in release mode, honoring OFFLINE=1 and vendoring.
# Usage: cargo_build_release <repo_dir> [extra cargo args...]
cargo_build_release() {
    _cbr_dir="$1"
    shift

    if [ "${DRY_RUN}" = "1" ]; then
        printf '[dry-run] (cd %s && cargo build --release -j %s %s)\n' "${_cbr_dir}" "${JOBS}" "$*"
        return 0
    fi
    require_cmd cargo rustc

    (
        cd "${_cbr_dir}" || exit 1
        if [ "${OFFLINE}" = "1" ]; then
            if [ -d vendor ] && [ ! -f .cargo/config.toml ]; then
                cargo build --release --offline --locked -j "${JOBS}" "$@"
            else
                cargo build --release --offline -j "${JOBS}" "$@"
            fi
        else
            cargo build --release -j "${JOBS}" "$@"
        fi
    )
}

# Vendor Cargo dependencies into <repo_dir>/vendor for offline LFS chroot builds.
cargo_vendor_repo() {
    _cvr_dir="$1"
    if [ "${DRY_RUN}" = "1" ]; then
        printf '[dry-run] (cd %s && mkdir -p .cargo && cargo vendor vendor > .cargo/config.toml)\n' "${_cvr_dir}"
        return 0
    fi
    require_cmd cargo
    (
        cd "${_cvr_dir}" || exit 1
        mkdir -p .cargo
        cargo vendor vendor > .cargo/config.toml
    )
    log "Vendored Cargo dependencies in ${_cvr_dir}/vendor"
}

# When replacing live GNU tools in PREFIX/bin without DESTDIR, preserve originals once
# under PREFIX/libexec/gnu-backup so recovery is always trivial.
backup_existing_bin() {
    _beb_target="$1"
    [ "${BACKUP_GNU}" = "1" ] || return 0
    [ -z "${DESTDIR}" ] || return 0
    [ -n "${PROG_PREFIX}" ] && return 0

    if [ -e "${_beb_target}" ] && [ ! -L "${_beb_target}" ]; then
        _beb_backup_dir="${PREFIX}/libexec/gnu-backup"
        _beb_base="$(basename "${_beb_target}")"
        if [ ! -e "${_beb_backup_dir}/${_beb_base}" ]; then
            run_cmd install -vdm755 "${_beb_backup_dir}"
            run_cmd cp -a "${_beb_target}" "${_beb_backup_dir}/${_beb_base}"
        fi
    fi
}

install_bin() {
    _ib_src="$1"
    _ib_name="$2"
    _ib_dest="${DESTDIR}${PREFIX}/bin/${PROG_PREFIX}${_ib_name}"
    backup_existing_bin "${DESTDIR}${PREFIX}/bin/${_ib_name}"
    run_cmd install -vdm755 "${DESTDIR}${PREFIX}/bin"
    run_cmd install -vm755 "${_ib_src}" "${_ib_dest}"
}
