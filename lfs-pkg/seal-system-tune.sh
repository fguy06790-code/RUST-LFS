#!/bin/sh
# Install Seal Linux OS-Level Performance & Clean Boot Tuning:
#   - Automatic zstd-compressed ZRAM swap (50% of RAM, priority 100) via seal-zram.service
#   - Modern desktop sysctl tuning (ZRAM swappiness, high inotify watches, fq qdisc)
#   - Clean VM/desktop systemd boot (skip power-profiles-daemon when cpufreq is absent)
#
# Usage:
#   sh lfs-pkg/seal-system-tune.sh
#   sudo DESTDIR=/mnt/lfs sh lfs-pkg/seal-system-tune.sh

set -eu

DESTDIR="${DESTDIR:-}"
PREFIX="${PREFIX:-/usr}"
DRY_RUN="${DRY_RUN:-0}"

for arg in "$@"; do
    case "${arg}" in
        --dry-run) DRY_RUN=1 ;;
        -h|--help)
            echo "Usage: [DESTDIR=/mnt/lfs] sh $0 [--dry-run]"
            exit 0
            ;;
    esac
done

log() { printf '==> [system-tune] %s\n' "$*"; }

if [ "${DRY_RUN}" = "1" ]; then
    log "DRY-RUN: would install seal-zram.service, /etc/sysctl.d/99-seal-modern.conf, and power-profiles-daemon cpufreq guard -> ${DESTDIR}"
    exit 0
fi

install -vdm755 \
    "${DESTDIR}${PREFIX}/libexec" \
    "${DESTDIR}/etc/systemd/system" \
    "${DESTDIR}/etc/systemd/system/multi-user.target.wants" \
    "${DESTDIR}/etc/systemd/system/power-profiles-daemon.service.d" \
    "${DESTDIR}/etc/sysctl.d"

# 1. ZRAM zstd compressed swap initializer (50% of physical RAM, capped at 8 GiB)
cat > "${DESTDIR}${PREFIX}/libexec/seal-zram-init" << 'EOF'
#!/bin/sh
set -eu

[ -e /dev/zram0 ] || modprobe zram num_devices=1 2>/dev/null || exit 0
[ -e /dev/zram0 ] || exit 0

# Skip if zram0 is already active as swap
if grep -q '^/dev/zram0 ' /proc/swaps 2>/dev/null; then
    exit 0
fi

MEM_KB="$(awk '/^MemTotal:/ {print $2; exit}' /proc/meminfo 2>/dev/null || echo 0)"
[ "${MEM_KB}" -gt 524288 ] || exit 0

# 50% of RAM in bytes, capped at 8 GiB
ZRAM_BYTES="$((MEM_KB * 512))"
MAX_BYTES="$((8 * 1024 * 1024 * 1024))"
[ "${ZRAM_BYTES}" -gt "${MAX_BYTES}" ] && ZRAM_BYTES="${MAX_BYTES}"

echo 1 > /sys/block/zram0/reset 2>/dev/null || true
if grep -q 'zstd' /sys/block/zram0/comp_algorithm 2>/dev/null; then
    echo zstd > /sys/block/zram0/comp_algorithm 2>/dev/null || true
fi
echo "${ZRAM_BYTES}" > /sys/block/zram0/disksize
mkswap -L SEAL_ZRAM /dev/zram0 >/dev/null
swapon -p 100 /dev/zram0
echo "seal-zram-init: enabled $((ZRAM_BYTES / 1048576)) MiB zstd ZRAM swap"
EOF
chmod 755 "${DESTDIR}${PREFIX}/libexec/seal-zram-init"

cat > "${DESTDIR}/etc/systemd/system/seal-zram.service" << 'EOF'
[Unit]
Description=Seal Linux Compressed ZRAM Swap (zstd)
After=local-fs.target

[Service]
Type=oneshot
RemainAfterExit=yes
ExecStart=/usr/libexec/seal-zram-init

[Install]
WantedBy=multi-user.target
EOF
ln -sfn /etc/systemd/system/seal-zram.service "${DESTDIR}/etc/systemd/system/multi-user.target.wants/seal-zram.service"

# 2. Modern Desktop Sysctl Tuning (ZRAM-optimized memory + high inotify watches + fq pacing)
cat > "${DESTDIR}/etc/sysctl.d/99-seal-modern.conf" << 'EOF'
# Seal Linux 1.0 modern desktop performance tuning
vm.swappiness = 180
vm.vfs_cache_pressure = 50
vm.page-cluster = 0
fs.inotify.max_user_watches = 524288
fs.inotify.max_user_instances = 1024
net.core.default_qdisc = fq
kernel.sysrq = 1
EOF

# 3. Clean systemd boot: only launch power-profiles-daemon when CPU frequency scaling exists
cat > "${DESTDIR}/etc/systemd/system/power-profiles-daemon.service.d/10-seal-condition.conf" << 'EOF'
[Unit]
ConditionPathExistsGlob=/sys/devices/system/cpu/cpufreq/policy*
EOF

log "Installed ZRAM swap service, modern sysctl tuning, and clean systemd boot guards."
