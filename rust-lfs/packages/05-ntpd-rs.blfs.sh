#!/bin/sh
# BLFS package script: ntpd-rs (Memory-safe Rust NTP daemon & control tool)
#
# Upstream: https://github.com/pendulum-project/ntpd-rs

set -eu

SCRIPT_DIR="$(cd "$(dirname "$0")" && pwd)"
# shellcheck source=../lib/common.sh
. "${SCRIPT_DIR}/../lib/common.sh"

NTPD_RS_URL="${NTPD_RS_URL:-https://github.com/pendulum-project/ntpd-rs.git}"
NTPD_RS_REF="${NTPD_RS_REF:-}"
VENDOR_ONLY="${VENDOR_ONLY:-0}"

REPO_DIR="$(fetch_git ntpd-rs "${NTPD_RS_URL}" "${NTPD_RS_REF}")"

if [ "${VENDOR_ONLY}" = "1" ]; then
    cargo_vendor_repo "${REPO_DIR}"
    exit 0
fi

log "Building ntpd-rs"
cargo_build_release "${REPO_DIR}"

if [ "${DRY_RUN}" = "1" ]; then
    printf '[dry-run] install ntp-daemon, ntp-ctl, ntp-metrics-exporter -> %s%s/bin/\n' "${DESTDIR}" "${PREFIX}"
    exit 0
fi

install_bin "${REPO_DIR}/target/release/ntp-daemon" "ntp-daemon"
install_bin "${REPO_DIR}/target/release/ntp-ctl" "ntp-ctl"
[ -x "${REPO_DIR}/target/release/ntp-metrics-exporter" ] && \
    install_bin "${REPO_DIR}/target/release/ntp-metrics-exporter" "ntp-metrics-exporter"

if [ ! -e "${DESTDIR}/etc/ntpd-rs/ntp.toml" ]; then
    install -vdm755 "${DESTDIR}/etc/ntpd-rs"
    cat > "${DESTDIR}/etc/ntpd-rs/ntp.toml" << 'EOF'
# Starter configuration for ntpd-rs on LFS/BLFS
[observability]
observation-path = "/run/ntpd-rs/observe"

[[source]]
mode = "pool"
address = "pool.ntp.org"

[synchronization]
minimum-agreeing-sources = 2
EOF
    chmod 644 "${DESTDIR}/etc/ntpd-rs/ntp.toml"
fi

# SysVinit bootscript for classic LFS
install -vdm755 "${DESTDIR}/etc/rc.d/init.d"
cat > "${DESTDIR}/etc/rc.d/init.d/ntpd-rs" << EOF
#!/bin/sh
### BEGIN INIT INFO
# Provides:            ntpd-rs
# Required-Start:      \$network
# Required-Stop:       \$network
# Default-Start:       3 4 5
# Default-Stop:        0 1 2 6
# Short-Description:   Rust NTP synchronization daemon (ntpd-rs)
### END INIT INFO

DAEMON="${PREFIX}/bin/${PROG_PREFIX}ntp-daemon"
PIDFILE="/run/ntpd-rs/ntp-daemon.pid"

case "\${1}" in
    start)
        mkdir -p /run/ntpd-rs
        echo "Starting ntpd-rs..."
        nohup "\${DAEMON}" -c /etc/ntpd-rs/ntp.toml >/var/log/ntpd-rs.log 2>&1 &
        echo \$! > "\${PIDFILE}"
        ;;
    stop)
        if [ -f "\${PIDFILE}" ]; then
            kill "\$(cat "\${PIDFILE}")" 2>/dev/null || true
            rm -f "\${PIDFILE}"
        fi
        ;;
    restart)
        "\${0}" stop
        sleep 1
        "\${0}" start
        ;;
    status)
        "${PREFIX}/bin/${PROG_PREFIX}ntp-ctl" status
        ;;
    *)
        echo "Usage: \${0} {start|stop|restart|status}"
        exit 1
        ;;
esac
EOF
chmod 755 "${DESTDIR}/etc/rc.d/init.d/ntpd-rs"

# systemd unit for LFS systemd builds
install -vdm755 "${DESTDIR}${PREFIX}/lib/systemd/system"
cat > "${DESTDIR}${PREFIX}/lib/systemd/system/ntpd-rs.service" << EOF
[Unit]
Description=ntpd-rs NTP Synchronization Daemon
After=network-online.target
Wants=network-online.target

[Service]
Type=simple
RuntimeDirectory=ntpd-rs
ExecStart=${PREFIX}/bin/${PROG_PREFIX}ntp-daemon -c /etc/ntpd-rs/ntp.toml
Restart=on-failure

[Install]
WantedBy=multi-user.target
EOF

log "ntpd-rs installation complete."
