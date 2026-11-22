# `lfs-plasma` — Automated LFS + Dependencies-First KDE Plasma 6 Builder

Builds a Linux From Scratch (LFS) system and installs **all host and BLFS dependencies first** before compiling **KDE Frameworks 6 (KF6)**, **KDE Plasma 6**, **SDDM**, and core KDE apps (`konsole`, `dolphin`, `kate`) — with optional integration of `rust-lfs` (`uutils`, `sudo-rs`, `ntpd-rs`) and `peloader` / `peloader-gui`.

## Build Order

1. **`00-host-deps.sh` (`host`)**
   - Installs all required host OS build tools (`apt-get`, `dnf`, `pacman`, or `zypper`), plus `rustup` when `--with-rust-lfs` is active.
   - Runs LFS Chapter 2 host tool version checks (`bash`, `gcc`, `g++`, `ld`, `bison`, `gawk`, `texinfo`, `cmake`, `meson`, `ninja`, `xsltproc`, etc.).
2. **`01-fetch-sources.sh` (`fetch`)**
   - Creates `$LFS/sources`, downloads the official LFS `wget-list` + `md5sums` (`stable-systemd` or `stable`), verifies MD5 checksums, and clones `jhalfs` (`git.linuxfromscratch.org/jhalfs.git`) and the BLFS XML book (`git.linuxfromscratch.org/blfs.git`).
3. **`02-build-lfs.sh` (`lfs`)**
   - Creates the Chapter 4 `$LFS` directory layout and unprivileged `lfs` builder user, configures `jhalfs` with `BLFS_TOOL=y`, builds base LFS (Chapters 5–8), and mounts virtual kernel filesystems (`/dev`, `/proc`, `/sys`, `/run`).
4. **`03-install-plasma-deps.sh` (`deps`) — Dependencies First**
   - Builds and verifies BLFS dependencies in strict topological layers (`manifests/plasma-deps.order`) inside `$LFS` chroot before touching KDE:
     - **Layer 1:** `linux-pam`, `shadow` (PAM), `dbus`, `elogind` (when `--init sysv`), `polkit`, `libseat`
     - **Layer 2:** `cmake`, `meson`, `ninja`, `llvm`, `libdrm`, `wayland`, `wayland-protocols`, `xorg-libs`, `libxkbcommon`, `libinput`, `libdisplay-info`, `libxcvt`, `mesa`, `xorg-server` (incl. Xwayland)
     - **Layer 3:** `boost`, `ffmpeg`, `pipewire`, `wireplumber`, `gstreamer`, `libpwquality`, `libqalculate`, `taglib`, `libnl`, `NetworkManager`, `upower`, `udisks2`, `gtk3`, `sassc`, `xdotool`
     - **Layer 4:** `qt6`, `extra-cmake-modules`, `phonon`, `polkit-qt-1`, `qca`, `qcoro`, `plasma-wayland-protocols`, `kirigami-addons`, `pulseaudio-qt`
   - Verifies `pkg-config` and `ECMConfig.cmake` before moving on.
5. **`04-build-kde-plasma.sh` (`plasma`)**
   - Builds KDE Frameworks 6 (`frameworks-*.md5`) and KDE Plasma 6 (`plasma-*.md5`) in strict BLFS `.md5` order using `cmake -G Ninja` + `ninja`.
   - Builds `sddm`, `konsole`, `dolphin`, and `kate`, configures SDDM Wayland session, enables services (`dbus`, `NetworkManager`, `sddm`), and optionally runs `rust-lfs/build-all.sh`.

---

## Usage

### 1. Preview the Full Plan (Safe Dry-Run)
```sh
./lfs-plasma/install-lfs-plasma.sh --lfs /mnt/lfs --init systemd --dry-run
```

### 2. Full End-to-End Build (as `root`, with `/mnt/lfs` formatted & mounted)
```sh
sudo ./lfs-plasma/install-lfs-plasma.sh --lfs /mnt/lfs --init systemd --yes
```

### 3. Run One Stage at a Time
```sh
sudo ./lfs-plasma/install-lfs-plasma.sh --only-stage host
sudo ./lfs-plasma/install-lfs-plasma.sh --only-stage fetch
sudo ./lfs-plasma/install-lfs-plasma.sh --only-stage lfs --yes
sudo ./lfs-plasma/install-lfs-plasma.sh --only-stage deps
sudo ./lfs-plasma/install-lfs-plasma.sh --only-stage plasma
```

### 4. Classic SysVinit Instead of systemd
```sh
sudo ./lfs-plasma/install-lfs-plasma.sh --lfs /mnt/lfs --init sysv --yes
```
*(Automatically includes `elogind` in Layer 1 of `deps`.)*

> **Important post-LFS reminder:** Before rebooting into your new LFS + KDE Plasma system, configure `/etc/fstab`, compile your Linux kernel in chroot (see `rust-lfs/kernel/rust-kernel-lfs.sh`), and install GRUB for your disk layout.
