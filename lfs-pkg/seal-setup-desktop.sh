#!/bin/sh
# seal-setup-desktop — turn a Seal Linux base system into the full Seal desktop.
#
# sealinstall runs this inside the freshly installed system (chroot). It downloads and sets up:
#   0. Drivers for this computer first (seal-drivers): Wi-Fi, then graphics, then the rest
#   1. KDE Plasma 6 (lightweight profile), SDDM login screen, PipeWire sound, Wi-Fi, Bluetooth
#   2. Seal Store: Flatpak + Flathub, KDE Discover (apt + Flathub app window), seal-store
#   3. Google Chrome (official .deb, keeps itself updated through Google's apt repository)
#   4. Windows support: peloader + GUI backend, .exe double-click, LiberNT DLLs
#   5. Seal look: logo, wallpaper, Arctic theme, dock, lightweight defaults
#
# Safe to run again on an installed system to repair or finish a setup:
#   sudo seal-setup-desktop
#
# Options:
#   --profile <plasma-lite|plasma-full|minimal-console>   (default: plasma-lite)
#   --user <name>        account that gets per-user setup (default: first normal user)
#   --no-chrome          skip Google Chrome
#   --no-windows         skip Windows support (peloader stays installed, no DLL download)
#   --grub-disk <path>   disk GRUB lives on (BIOS installs; recorded so GRUB updates reinstall it)

set -u

PROFILE="plasma-lite"
USER_NAME=""
WITH_CHROME=1
WITH_WINDOWS=1
GRUB_DISK=""
LOG=/var/log/seal-setup-desktop.log

while [ $# -gt 0 ]; do
    case "$1" in
        --profile) PROFILE="${2:?}"; shift 2 ;;
        --user) USER_NAME="${2:?}"; shift 2 ;;
        --no-chrome) WITH_CHROME=0; shift ;;
        --no-windows) WITH_WINDOWS=0; shift ;;
        --grub-disk) GRUB_DISK="${2:?}"; shift 2 ;;
        -h|--help) sed -n '2,22p' "$0" | sed 's/^# \{0,1\}//'; exit 0 ;;
        *) echo "seal-setup-desktop: unknown option '$1'" >&2; exit 2 ;;
    esac
done

case "$PROFILE" in plasma-lite|plasma-full|minimal-console) ;; *)
    echo "seal-setup-desktop: unknown profile '$PROFILE'" >&2; exit 2 ;;
esac
[ "$(id -u)" = "0" ] || { echo "seal-setup-desktop: run as root (sudo seal-setup-desktop)" >&2; exit 1; }
command -v apt-get >/dev/null 2>&1 || { echo "seal-setup-desktop: needs a Debian-based Seal system (apt-get)" >&2; exit 1; }

# Log everything to $LOG as well as the screen (POSIX sh: re-run ourselves through tee).
if [ -z "${SEAL_SETUP_LOGGED:-}" ]; then
    mkdir -p /var/log
    rcfile="$(mktemp)"
    { SEAL_SETUP_LOGGED=1 sh "$0" "$@"; echo $? > "$rcfile"; } 2>&1 | tee -a "$LOG"
    rc="$(cat "$rcfile" 2>/dev/null || echo 1)"
    rm -f "$rcfile"
    exit "$rc"
fi

export DEBIAN_FRONTEND=noninteractive
export PATH="/usr/local/sbin:/usr/local/bin:/usr/sbin:/usr/bin:/sbin:/bin"
# --force-unsafe-io: dpkg skips its per-file fsync (everything is synced once at the end);
# Acquire::Languages=none: no translation lists to download.
APT="apt-get -y -o Acquire::Retries=5 -o Acquire::Languages=none -o Dpkg::Options::=--force-confdef -o Dpkg::Options::=--force-confold -o Dpkg::Options::=--force-unsafe-io"
STEP=0
TOTAL=9
WARNINGS=""
step() { STEP=$((STEP + 1)); printf '\n\033[1;36m==> [%d/%d] %s\033[0m\n' "$STEP" "$TOTAL" "$*"; }
info() { printf '    %s\n' "$*"; }
warn() { printf '\033[1;33mwarning:\033[0m %s\n' "$*"; WARNINGS="${WARNINGS}  - $*
"; }
die() { printf '\033[1;31merror:\033[0m %s\n' "$*" >&2; cleanup; exit 1; }

# Inside the installer's chroot nothing is running: keep package scripts from starting services.
IN_CHROOT=0
if [ ! -d /run/systemd/system ]; then
    IN_CHROOT=1
    printf '#!/bin/sh\nexit 101\n' > /usr/sbin/policy-rc.d
    chmod 755 /usr/sbin/policy-rc.d
fi
# Faster installs: build the initramfs once at the end instead of after every package group,
# and skip rebuilding the manual-page index while installing.
INITRAMFS_CONF=/etc/initramfs-tools/update-initramfs.conf
if [ -f "$INITRAMFS_CONF" ]; then
    sed -i 's/^update_initramfs=.*/update_initramfs=no/' "$INITRAMFS_CONF"
fi
echo "man-db man-db/auto-update boolean false" | debconf-set-selections 2>/dev/null || true
restore_speedups() {
    [ -f "$INITRAMFS_CONF" ] && sed -i 's/^update_initramfs=.*/update_initramfs=yes/' "$INITRAMFS_CONF"
    echo "man-db man-db/auto-update boolean true" | debconf-set-selections 2>/dev/null || true
    return 0
}
cleanup() {
    [ "$IN_CHROOT" = "1" ] && rm -f /usr/sbin/policy-rc.d
    restore_speedups
    [ -n "${CHROME_PID:-}" ] && kill "$CHROME_PID" 2>/dev/null
    return 0
}

# Keep only packages this Debian release actually has (names change between releases).
available() {
    _out=""
    for _p in "$@"; do
        if apt-cache show "$_p" >/dev/null 2>&1; then
            _out="$_out $_p"
        else
            printf '    (package %s is not in this release; skipped)\n' "$_p" >&2
        fi
    done
    echo "$_out"
}

if [ -z "$USER_NAME" ]; then
    USER_NAME="$(awk -F: '$3 >= 1000 && $3 < 60000 && $7 !~ /nologin|false/ {print $1; exit}' /etc/passwd)"
fi

UEFI=0
[ -d /sys/firmware/efi ] && UEFI=1

# ---------------------------------------------------------------------------------------------
step "Preparing package sources"
CODENAME="$(. /etc/os-release 2>/dev/null; echo "${VERSION_CODENAME:-}")"
[ -n "$CODENAME" ] || CODENAME="$(sed -n 's/^deb [^ ]* \([a-z]*\) .*/\1/p' /etc/apt/sources.list 2>/dev/null | head -n1)"
[ -n "$CODENAME" ] || CODENAME=trixie
if ! grep -qs '^deb ' /etc/apt/sources.list && [ -z "$(ls /etc/apt/sources.list.d/*.sources /etc/apt/sources.list.d/*.list 2>/dev/null)" ]; then
    cat > /etc/apt/sources.list << EOF
deb http://deb.debian.org/debian ${CODENAME} main contrib non-free non-free-firmware
deb http://deb.debian.org/debian ${CODENAME}-updates main contrib non-free non-free-firmware
deb http://security.debian.org/debian-security ${CODENAME}-security main contrib non-free non-free-firmware
EOF
fi
$APT update || die "could not download package lists. Check the internet connection (nmtui) and run: sudo seal-setup-desktop"

# The live system's boot scripts are not needed once installed.
if dpkg -s live-boot >/dev/null 2>&1; then
    info "removing live-ISO boot scripts (live-boot)"
    $APT purge live-boot live-boot-initramfs-tools >/dev/null 2>&1 || warn "could not remove live-boot"
fi

# ---------------------------------------------------------------------------------------------
step "Installing the base system tools"
BASE="linux-image-amd64 systemd-sysv dbus dbus-user-session network-manager wpasupplicant sudo \
ca-certificates curl python3 xz-utils zstd p7zip-full cabextract ntfs-3g os-prober \
systemd-zram-generator bash-completion nano less man-db locales kbd iproute2 iputils-ping"
if [ "$UEFI" = "1" ]; then
    BASE="$BASE grub-efi-amd64 grub-pc-bin efibootmgr"
else
    BASE="$BASE grub-pc grub-efi-amd64-bin efibootmgr"
fi
if [ -n "$GRUB_DISK" ]; then
    echo "grub-pc grub-pc/install_devices multiselect $GRUB_DISK" | debconf-set-selections
fi
echo "grub-efi-amd64 grub2/force_efi_extra_removable boolean true" | debconf-set-selections
echo "grub-efi-amd64 grub2/update_nvram boolean false" | debconf-set-selections
# Package lists are split into words on purpose.
# shellcheck disable=SC2046,SC2086
$APT install --no-install-recommends $(available $BASE) || die "base packages failed to install"

# ---------------------------------------------------------------------------------------------
step "Drivers for this computer (Wi-Fi first, then graphics)"
# seal-drivers installs only what this hardware needs: Intel / Realtek / Qualcomm / MediaTek /
# Broadcom Wi-Fi first, then NVIDIA's or AMD's or Intel's graphics drivers, then the rest.
# It runs again a few minutes after every start and whenever hardware is plugged in.
if command -v seal-drivers >/dev/null 2>&1; then
    seal-drivers || warn "some drivers did not install now; seal-drivers retries after the next start"
else
    warn "seal-drivers is missing from this system"
fi

# ---------------------------------------------------------------------------------------------
DESKTOP_LITE="plasma-workspace plasma-desktop kwin-wayland kwin-x11 xwayland sddm sddm-theme-breeze \
kde-config-sddm systemsettings kscreen powerdevil power-profiles-daemon bluedevil bluez plasma-nm \
plasma-pa kinfocenter polkit-kde-agent-1 xdg-desktop-portal-kde kde-config-screenlocker breeze \
breeze-gtk-theme kde-spectacle konsole dolphin kio-extras kde-cli-tools ksystemstats qdbus-qt6 \
xserver-xorg-core xserver-xorg-input-libinput xserver-xorg-video-fbdev xserver-xorg-video-vesa \
x11-xserver-utils xdg-utils brightnessctl pipewire pipewire-pulse pipewire-alsa wireplumber \
fonts-dejavu-core fonts-noto-color-emoji papirus-icon-theme libx11-6 udisks2 upower kdialog"
DESKTOP_FULL="kate gwenview okular ark kcalc plasma-systemmonitor partitionmanager"
# Wine for the Windows programs peloader cannot run; wine32 (i386 multiarch) for 32-bit programs.
WINE_PKGS="wine wine64 wine32:i386 fonts-wine"
WINE32=1
STORE="flatpak plasma-discover plasma-discover-backend-flatpak packagekit"
# Google Chrome (~150 MB) downloads in the background while Plasma installs.
CHROME_DEB=""
CHROME_PID=""
if [ "$WITH_CHROME" = "1" ] && [ "$PROFILE" != "minimal-console" ] \
    && ! dpkg -s google-chrome-stable >/dev/null 2>&1; then
    CHROME_DIR="$(mktemp -d)"
    chmod 755 "$CHROME_DIR"
    CHROME_DEB="$CHROME_DIR/google-chrome-stable_current_amd64.deb"
    curl -fsSL --retry 3 -o "$CHROME_DEB" \
        https://dl.google.com/linux/direct/google-chrome-stable_current_amd64.deb &
    CHROME_PID=$!
fi

if [ "$PROFILE" = "minimal-console" ]; then
    step "Desktop: skipped (console profile)"
    # shellcheck disable=SC2046
    $APT install --no-install-recommends $(available flatpak) || warn "Flatpak failed to install"
else
    step "Downloading and installing KDE Plasma 6 and the Seal Store (the big download)"
    PKGS="$DESKTOP_LITE $STORE"
    [ "$PROFILE" = "plasma-full" ] && PKGS="$PKGS $DESKTOP_FULL"
    # One apt run for the desktop and the store: one download, one unpack, one configure pass.
    # shellcheck disable=SC2046,SC2086
    $APT install --no-install-recommends $(available $PKGS) || die "KDE Plasma failed to install. Run: sudo seal-setup-desktop"
fi

# ---------------------------------------------------------------------------------------------
step "Setting up the Seal Store (Flatpak + Flathub + Discover)"
if command -v flatpak >/dev/null 2>&1; then
    if flatpak remote-add --if-not-exists flathub https://dl.flathub.org/repo/flathub.flatpakrepo; then
        info "Flathub added (seal-store install <app> or the Seal Store window)"
    else
        warn "could not add Flathub now; run later: sudo flatpak remote-add --if-not-exists flathub https://dl.flathub.org/repo/flathub.flatpakrepo"
    fi
    # The store window needs the Flathub catalog; users cannot download the system copy themselves.
    if flatpak update --appstream -y --noninteractive >/dev/null 2>&1; then
        info "Flathub app catalog downloaded"
    else
        warn "Flathub catalog not downloaded yet (the Seal Store fetches it on first start)"
    fi
fi
# Debian's app catalog (DEP-11) is only downloaded once the appstream package is installed,
# so refresh the package lists again; without it the store window shows no apps.
if command -v appstreamcli >/dev/null 2>&1; then
    $APT update >/dev/null 2>&1 || warn "could not refresh the package lists for the app catalog"
    appstreamcli refresh-cache --force >/dev/null 2>&1 && info "Debian app catalog ready"
fi
install -dm755 /usr/share/applications
cat > /usr/share/applications/seal-store.desktop << 'EOF'
[Desktop Entry]
Type=Application
Name=Seal Store
GenericName=App Store
Comment=Install apps from Debian and Flathub, and Windows support
Exec=seal-store gui
Icon=plasmadiscover
Terminal=false
Categories=System;PackageManager;
Keywords=store;apps;install;software;flatpak;flathub;
EOF
cat > /usr/share/applications/seal-store-terminal.desktop << 'EOF'
[Desktop Entry]
Type=Application
Name=Seal Store (Terminal)
Comment=Search, install, remove and update apps from a terminal menu
Exec=seal-store menu
Icon=utilities-terminal
Terminal=true
Categories=System;PackageManager;
EOF
# Discover is opened through "Seal Store"; hide its own duplicate menu entry and update nagger.
if [ -f /usr/share/applications/org.kde.discover.desktop ]; then
    install -dm755 /usr/local/share/applications
    sed '/^\[Desktop Entry\]/a NoDisplay=true' /usr/share/applications/org.kde.discover.desktop \
        > /usr/local/share/applications/org.kde.discover.desktop
fi

# ---------------------------------------------------------------------------------------------
step "Google Chrome"
if [ "$WITH_CHROME" = "1" ] && [ "$PROFILE" != "minimal-console" ]; then
    if dpkg -s google-chrome-stable >/dev/null 2>&1; then
        info "already installed"
    elif [ -n "$CHROME_PID" ]; then
        info "waiting for the Chrome download to finish"
        if wait "$CHROME_PID" && [ -s "$CHROME_DEB" ]; then
            CHROME_PID=""
            chmod 644 "$CHROME_DEB"
            $APT install "$CHROME_DEB" || warn "Google Chrome failed to install"
        else
            CHROME_PID=""
            warn "could not download Google Chrome; install it later with: install google-chrome"
        fi
        rm -rf "$(dirname "$CHROME_DEB")"
    fi
else
    info "skipped"
fi

# ---------------------------------------------------------------------------------------------
step "Windows program support (peloader + DLLs)"
if [ -x /usr/bin/peloader ]; then
    info "peloader: $(/usr/bin/peloader --version 2>/dev/null | head -n1)"
else
    warn "peloader is missing from this system"
fi
[ -f /usr/lib/peloader/libpeloader_gui.so ] && info "GUI backend: /usr/lib/peloader/libpeloader_gui.so"
install -dm755 /usr/lib/binfmt.d /usr/lib/peloader/sys32
WIN_MIMES="application/x-ms-dos-executable;application/x-msdownload;application/vnd.microsoft.portable-executable;application/x-msi;application/x-ms-installer;application/x-bat;text/x-msdos-batch;application/x-ms-shortcut;application/x-mswinurl;"
if [ -x /usr/bin/seal-run-exe ]; then
    # Double-click, Open and ./program.exe all go through seal-run-exe: peloader (Seal's Windows
    # API + LiberNT DLLs) first, Wine for what peloader cannot run.
    printf '# Windows programs ("MZ"): seal-run-exe picks peloader or Wine\n:PE64:M::MZ::/usr/bin/seal-run-exe:\n' \
        > /usr/lib/binfmt.d/peloader.conf
    cat > /usr/share/applications/seal-run-exe.desktop << EOF
[Desktop Entry]
Type=Application
Name=Windows Program
Comment=Open Windows programs with peloader (Seal's Windows API and LiberNT DLLs) or Wine
Exec=/usr/bin/seal-run-exe %f
Icon=application-x-ms-dos-executable
Terminal=false
Categories=System;Emulator;
MimeType=${WIN_MIMES}
NoDisplay=true
EOF
else
    printf '# Run x86-64 Windows .exe files with peloader (double-click or ./program.exe)\n:PE64:M::MZ::/usr/bin/peloader:\n' \
        > /usr/lib/binfmt.d/peloader.conf
fi
cat > /usr/share/applications/peloader.desktop << 'EOF'
[Desktop Entry]
Type=Application
Name=Run with peloader (Seal)
Comment=Run a 64-bit Windows program with Seal's own Windows API and the LiberNT DLLs
Exec=/usr/bin/peloader %f
Icon=application-x-ms-dos-executable
Terminal=false
Categories=System;Emulator;
MimeType=application/x-ms-dos-executable;application/vnd.microsoft.portable-executable;application/x-msdownload;
NoDisplay=true
EOF
if [ "$WITH_WINDOWS" = "1" ]; then
    # Wine runs what peloader cannot: 32-bit programs, programs needing Windows functions
    # peloader does not have yet, .msi installers, .bat scripts.
    if [ -n "${WINE32:-}" ] && ! dpkg --print-foreign-architectures | grep -qx i386; then
        dpkg --add-architecture i386 && $APT update >/dev/null 2>&1
    fi
    # shellcheck disable=SC2046,SC2086
    if $APT install --no-install-recommends $(available $WINE_PKGS); then
        info "Wine installed ($(wine --version 2>/dev/null))"
    else
        warn "Wine failed to install; 32-bit and some Windows programs will not open (retry: seal-store install wine)"
    fi
fi
if [ "$WITH_WINDOWS" = "1" ] && [ "$PROFILE" != "minimal-console" ] && command -v seal-winboat >/dev/null 2>&1; then
    # WinBoat (real Windows in a VM) becomes the default for .exe files once its Windows is set
    # up. Only on PCs that can run it (virtualization, 8 GB RAM, 40 GB free); others keep
    # peloader + Wine.
    seal-winboat install
    case $? in
        0) info "WinBoat installed: open it once from the menu to set up Windows" ;;
        2) info "WinBoat skipped on this PC (see above); .exe files open with peloader and Wine" ;;
        *) warn "WinBoat failed to install now (retry: sudo seal-winboat install)" ;;
    esac
fi
if [ "$WITH_WINDOWS" = "1" ]; then
    # LiberNT DLLs: usually already on the ISO; otherwise downloaded here (3 tries), and the
    # seal-libernt-dlls boot service keeps trying at every boot until they are installed.
    n="$(find /usr/lib/peloader/sys32 -maxdepth 1 -iname '*.dll' 2>/dev/null | wc -l)"
    if [ "$n" -gt 0 ]; then
        info "LiberNT DLLs installed ($n)"
    elif [ -f /usr/share/seal/libernt-dlls.sh ]; then
        info "downloading the LiberNT DLLs (open-source Windows libraries)"
        try=1
        while [ "$try" -le 3 ]; do
            sh /usr/share/seal/libernt-dlls.sh && break
            info "download attempt $try failed; retrying"
            sleep $((try * 10))
            try=$((try + 1))
        done
        n="$(find /usr/lib/peloader/sys32 -maxdepth 1 -iname '*.dll' 2>/dev/null | wc -l)"
        if [ "$n" -gt 0 ]; then
            info "LiberNT DLLs installed ($n)"
        else
            warn "LiberNT DLLs not downloaded yet; they install automatically at the next boot with internet"
        fi
    fi
    if [ ! -x /usr/bin/seal-libernt-ensure ] && [ -f /usr/share/seal/seal-libernt-ensure.sh ]; then
        install -m755 /usr/share/seal/seal-libernt-ensure.sh /usr/bin/seal-libernt-ensure
    fi
    if [ -f /usr/lib/systemd/system/seal-libernt-dlls.service ]; then
        systemctl enable seal-libernt-dlls.service >/dev/null 2>&1 || true
    fi
fi

# ---------------------------------------------------------------------------------------------
step "Applying the Seal look and settings"
if [ -f /usr/share/seal/branding/install-branding.sh ]; then
    DESTDIR="" PREFIX=/usr sh /usr/share/seal/branding/install-branding.sh >/dev/null || warn "branding script reported an error"
fi
if [ "$PROFILE" != "minimal-console" ] && [ -f /usr/share/seal/seal-lightweight.sh ]; then
    DESTDIR="" PREFIX=/usr sh /usr/share/seal/seal-lightweight.sh >/dev/null || warn "lightweight profile reported an error"
fi
# A UTF-8 locale without generating anything (C.UTF-8 is built into glibc).
grep -qs '^LANG=' /etc/default/locale || printf 'LANG=C.UTF-8\n' > /etc/default/locale
grep -qs '^LANG=' /etc/locale.conf || printf 'LANG=C.UTF-8\n' > /etc/locale.conf
# Default apps for everyone: Chrome for web pages, seal-run-exe for Windows programs/files.
{
    echo "[Default Applications]"
    if [ -f /usr/share/applications/google-chrome.desktop ]; then
        for m in text/html application/xhtml+xml x-scheme-handler/http x-scheme-handler/https; do
            echo "$m=google-chrome.desktop"
        done
    fi
    if [ -f /usr/share/applications/seal-run-exe.desktop ]; then
        printf '%s' "$WIN_MIMES" | tr ';' '\n' | while read -r m; do
            [ -n "$m" ] && echo "$m=seal-run-exe.desktop;seal-winboat.desktop;peloader.desktop;wine.desktop;"
        done
    fi
} > /etc/xdg/mimeapps.list
cp -f /etc/xdg/mimeapps.list /usr/share/applications/mimeapps.list 2>/dev/null || true
command -v update-desktop-database >/dev/null 2>&1 && update-desktop-database -q /usr/share/applications 2>/dev/null || true
# GRUB: Seal name, short wait, boot messages instead of a black screen, other systems listed.
if [ -f /etc/default/grub ]; then
    sed -i \
        -e 's/^GRUB_DISTRIBUTOR=.*/GRUB_DISTRIBUTOR="Seal Linux"/' \
        -e 's/^GRUB_TIMEOUT=.*/GRUB_TIMEOUT=3/' \
        -e 's/^GRUB_CMDLINE_LINUX_DEFAULT=.*/GRUB_CMDLINE_LINUX_DEFAULT="loglevel=3"/' \
        /etc/default/grub
    grep -q '^GRUB_DISABLE_OS_PROBER' /etc/default/grub || echo 'GRUB_DISABLE_OS_PROBER=false' >> /etc/default/grub
fi
if [ -n "$USER_NAME" ] && id "$USER_NAME" >/dev/null 2>&1; then
    for g in audio video input netdev bluetooth lpadmin render; do
        getent group "$g" >/dev/null 2>&1 && usermod -aG "$g" "$USER_NAME" 2>/dev/null
    done
fi
# Accounts made before this setup (the installer creates yours first) get the Seal defaults
# that new accounts receive from /etc/skel: hidden background apps, folders, avatar, ...
awk -F: '$3 >= 1000 && $3 < 60000 {print $1 ":" $6}' /etc/passwd | while IFS=: read -r u h; do
    [ -d "$h" ] || continue
    cp -rn /etc/skel/. "$h/" 2>/dev/null
    chown -R "$u:$(id -gn "$u")" "$h" 2>/dev/null
done

# ---------------------------------------------------------------------------------------------
step "Enabling services and finishing"
for svc in NetworkManager systemd-binfmt seal-drivers.timer; do systemctl enable "$svc" >/dev/null 2>&1 || true; done
# Nothing in Seal needs to wait for the network at boot.
systemctl disable NetworkManager-wait-online.service >/dev/null 2>&1 || true
if [ "$PROFILE" = "minimal-console" ]; then
    systemctl set-default multi-user.target >/dev/null 2>&1 || true
    systemctl disable sddm >/dev/null 2>&1 || true
else
    for svc in sddm bluetooth power-profiles-daemon; do systemctl enable "$svc" >/dev/null 2>&1 || true; done
    systemctl set-default graphical.target >/dev/null 2>&1 || true
fi
$APT autoremove --purge >/dev/null 2>&1 || true
$APT clean >/dev/null 2>&1 || true
rm -f /var/cache/apt/*.bin   # package-list caches (~100 MB); apt rebuilds them when needed
restore_speedups
update-initramfs -u -k all >/dev/null 2>&1 || warn "update-initramfs failed"
sync
command -v update-grub >/dev/null 2>&1 && [ -d /boot/grub ] && update-grub >/dev/null 2>&1 || true
cleanup

printf '\n\033[1;32m==> Seal desktop setup finished.\033[0m\n'
if [ -n "$WARNINGS" ]; then
    printf 'Some optional parts need another try (run: sudo seal-setup-desktop):\n%s' "$WARNINGS"
fi
exit 0
