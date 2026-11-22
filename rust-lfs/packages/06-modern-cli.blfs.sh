#!/bin/sh
# BLFS optional package script: Modern Rust CLI suite
#   - ripgrep (rg)  — fast Rust search tool (BurntSushi/ripgrep)
#   - fd            — fast Rust file finder (sharkdp/fd)
#   - bat           — syntax-highlighted Rust cat/pager (sharkdp/bat)
#   - eza           — modern Rust ls replacement (eza-community/eza)
#
# Set MODERN_CLI_LIST to choose a subset, e.g. MODERN_CLI_LIST="ripgrep fd".

set -eu

SCRIPT_DIR="$(cd "$(dirname "$0")" && pwd)"
# shellcheck source=../lib/common.sh
. "${SCRIPT_DIR}/../lib/common.sh"

MODERN_CLI_LIST="${MODERN_CLI_LIST:-ripgrep fd bat eza}"
VENDOR_ONLY="${VENDOR_ONLY:-0}"

build_crate_repo() {
    _bcr_name="$1"
    _bcr_url="$2"
    _bcr_bin="$3"

    _bcr_dir="$(fetch_git "${_bcr_name}" "${_bcr_url}")"
    if [ "${VENDOR_ONLY}" = "1" ]; then
        cargo_vendor_repo "${_bcr_dir}"
        return 0
    fi

    log "Building ${_bcr_name} (${_bcr_bin})"
    cargo_build_release "${_bcr_dir}"
    if [ "${DRY_RUN}" = "1" ]; then
        printf '[dry-run] install %s -> %s%s/bin/\n' "${_bcr_bin}" "${DESTDIR}" "${PREFIX}"
        return 0
    fi
    install_bin "${_bcr_dir}/target/release/${_bcr_bin}" "${_bcr_bin}"
}

for pkg in ${MODERN_CLI_LIST}; do
    case "${pkg}" in
        ripgrep)
            build_crate_repo ripgrep "https://github.com/BurntSushi/ripgrep.git" rg
            ;;
        fd)
            build_crate_repo fd "https://github.com/sharkdp/fd.git" fd
            ;;
        bat)
            build_crate_repo bat "https://github.com/sharkdp/bat.git" bat
            ;;
        eza)
            build_crate_repo eza "https://github.com/eza-community/eza.git" eza
            ;;
        *)
            warn "Unknown modern-cli item '${pkg}', skipping"
            ;;
    esac
done

log "Modern Rust CLI suite finished."
