# `rust-lfs` — Rust-Heavy LFS / BLFS Package Build Script Set

A modular LFS/BLFS package script collection that swaps major GNU/C userspace utilities for Rust equivalents, enables Rust-for-Linux kernel support (`CONFIG_RUST=y`), and installs `peloader` + `peloader-gui`.

## Included Packages

| Key | Script | Upstream | Replaces / Provides | Stage |
| :--- | :--- | :--- | :--- | :--- |
| `uutils-coreutils` | `packages/01-uutils-coreutils.lfs.sh` | `uutils/coreutils` | GNU Coreutils (`ls`, `cat`, `cp`, `mv`, `rm`, … as a `MULTICALL=y` binary; skips `hostname`, `kill`, `uptime`, `groups`, `more`) | LFS |
| `uutils-findutils` | `packages/02-uutils-findutils.lfs.sh` | `uutils/findutils` | GNU Findutils (`find`, `xargs`) | LFS |
| `uutils-diffutils` | `packages/03-uutils-diffutils.lfs.sh` | `uutils/diffutils` | GNU Diffutils (`diff`, `cmp`) | LFS |
| `sudo-rs` | `packages/04-sudo-rs.blfs.sh` | `trifectatechfoundation/sudo-rs` | `sudo`, `su`, `visudo` (requires BLFS Linux-PAM; applies `04755` `root:root` + baseline `/etc/pam.d/sudo`) | BLFS |
| `ntpd-rs` | `packages/05-ntpd-rs.blfs.sh` | `pendulum-project/ntpd-rs` | `ntp-daemon`, `ntp-ctl`, `ntp-metrics-exporter` + `/etc/ntpd-rs/ntp.toml` + SysVinit & systemd units | BLFS |
| `modern-cli` | `packages/06-modern-cli.blfs.sh` | `ripgrep`, `fd`, `bat`, `eza` | Modern Rust CLI tools (`rg`, `fd`, `bat`, `eza`) | BLFS |
| `peloader` | `packages/07-peloader.lfs.sh` | Local crate | Rust x86-64 Windows PE32+ console loader + `binfmt_misc` | LFS |
| `peloader-gui` | `packages/08-peloader-gui.blfs.sh` | Local crate | Rust X11 Win32 (`user32`/`gdi32`) plugin (`libpeloader_gui.so`) | BLFS |

Plus kernel tooling in `kernel/`:
- `kernel/rust-lfs.config` — Kconfig fragment enabling `CONFIG_RUST=y`, `CONFIG_SAMPLES_RUST=y`, `CONFIG_BINFMT_MISC=y`, and `CONFIG_NTSYNC=y`.
- `kernel/rust-kernel-lfs.sh` — Runs `make LLVM=1 rustavailable` and merges the fragment into `/usr/src/linux/.config`.

---

## Usage Examples

### 1. Safe Staged Build (Recommended First Run)
Stage into `/tmp/rust-lfs-stage` without modifying your live `/usr` yet, or use `--prog-prefix uu-` to install side-by-side:

```sh
# Dry-run plan check
./build-all.sh --profile desktop --dry-run

# Stage base LFS Rust replacements + peloader into /tmp/rust-lfs-stage
./build-all.sh --profile base --destdir /tmp/rust-lfs-stage

# Or install side-by-side in /usr with uu- prefix (e.g., uu-ls, uu-find)
./build-all.sh --profile base --prog-prefix uu-
```

### 2. Offline LFS Chroot Workflow (Vendor First, Build Offline Later)
On an internet-connected host:
```sh
SRC_DIR=/mnt/lfs/sources/rust-lfs ./build-all.sh --profile full --vendor
```
Then inside the offline LFS chroot:
```sh
SRC_DIR=/sources/rust-lfs ./build-all.sh --profile base --offline
```

### 3. Live GNU Replacement (With Automatic Backup)
When `DESTDIR` and `PROG_PREFIX` are empty (`BACKUP_GNU=1` default), existing GNU binaries in `/usr/bin` are backed up once to `/usr/libexec/gnu-backup/` before replacement:
```sh
./build-all.sh --profile desktop
```

### 4. Kernel Configuration (`CONFIG_RUST=y` + `CONFIG_BINFMT_MISC=y`)
```sh
KERNEL_SRC=/usr/src/linux ./kernel/rust-kernel-lfs.sh
```
