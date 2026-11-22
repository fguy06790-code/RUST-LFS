#!/bin/sh
# BLFS package script: sudo-rs (Memory-safe Rust replacement for sudo, su, visudo)
#
# Upstream: https://github.com/trifectatechfoundation/sudo-rs
# BLFS Dependencies:
#   - Linux-PAM (/usr/include/security/pam_appl.h)
#   - Rust >= 1.85

set -eu

SCRIPT_DIR="$(cd "$(dirname "$0")" && pwd)"
# shellcheck source=../lib/common.sh
. "${SCRIPT_DIR}/../lib/common.sh"

SUDO_RS_URL="${SUDO_RS_URL:-https://github.com/trifectatechfoundation/sudo-rs.git}"
SUDO_RS_REF="${SUDO_RS_REF:-}"
SUDO_RS_FEATURES="${SUDO_RS_FEATURES:-pam-login}"
VENDOR_ONLY="${VENDOR_ONLY:-0}"

REPO_DIR="$(fetch_git sudo-rs "${SUDO_RS_URL}" "${SUDO_RS_REF}")"

if [ "${VENDOR_ONLY}" = "1" ]; then
    cargo_vendor_repo "${REPO_DIR}"
    exit 0
fi

if [ "${DRY_RUN}" != "1" ] && [ ! -f /usr/include/security/pam_appl.h ] && [ ! -f "${PREFIX}/include/security/pam_appl.h" ]; then
    die "Linux-PAM headers (security/pam_appl.h) not found; build BLFS Linux-PAM before sudo-rs"
fi

log "Building sudo-rs (features: ${SUDO_RS_FEATURES})"
cargo_build_release "${REPO_DIR}" --features "${SUDO_RS_FEATURES}"

if [ "${DRY_RUN}" = "1" ]; then
    printf '[dry-run] install sudo, su, visudo (setuid 4755) -> %s%s/bin/\n' "${DESTDIR}" "${PREFIX}"
    exit 0
fi

install_bin "${REPO_DIR}/target/release/sudo" "sudo"
[ -x "${REPO_DIR}/target/release/su" ] && install_bin "${REPO_DIR}/target/release/su" "su"
[ -x "${REPO_DIR}/target/release/visudo" ] && install_bin "${REPO_DIR}/target/release/visudo" "visudo"

SUDO_BIN="${DESTDIR}${PREFIX}/bin/${PROG_PREFIX}sudo"
SU_BIN="${DESTDIR}${PREFIX}/bin/${PROG_PREFIX}su"

if [ "$(id -u)" = "0" ]; then
    chown root:root "${SUDO_BIN}"
    chmod 4755 "${SUDO_BIN}"
    if [ -f "${SU_BIN}" ]; then
        chown root:root "${SU_BIN}"
        chmod 4755 "${SU_BIN}"
    fi
else
    warn "Not running as root: setuid bit not applied. Run as root:"
    warn "  chown root:root ${SUDO_BIN} && chmod 4755 ${SUDO_BIN}"
    [ -f "${SU_BIN}" ] && warn "  chown root:root ${SU_BIN} && chmod 4755 ${SU_BIN}"
fi

# Install baseline BLFS PAM & sudoers configs if absent
if [ ! -e "${DESTDIR}/etc/pam.d/sudo" ]; then
    install -vdm755 "${DESTDIR}/etc/pam.d"
    cat > "${DESTDIR}/etc/pam.d/sudo" << 'EOF'
#%PAM-1.0
auth      include     system-auth
account   include     system-account
session   required    pam_env.so
session   include     system-session
EOF
    chmod 644 "${DESTDIR}/etc/pam.d/sudo"
fi

if [ ! -e "${DESTDIR}/etc/pam.d/sudo-i" ]; then
    install -vdm755 "${DESTDIR}/etc/pam.d"
    cp -v "${DESTDIR}/etc/pam.d/sudo" "${DESTDIR}/etc/pam.d/sudo-i"
fi

if [ ! -e "${DESTDIR}/etc/sudoers" ]; then
    install -vdm755 "${DESTDIR}/etc" "${DESTDIR}/etc/sudoers.d"
    cat > "${DESTDIR}/etc/sudoers" << 'EOF'
# Managed baseline sudoers for sudo-rs on LFS/BLFS
Defaults env_reset
root ALL=(ALL:ALL) ALL
%wheel ALL=(ALL:ALL) ALL
@includedir /etc/sudoers.d
EOF
    chmod 0440 "${DESTDIR}/etc/sudoers"
fi

log "sudo-rs installation complete."
