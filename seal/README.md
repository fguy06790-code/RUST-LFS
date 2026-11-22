# `seal` — Rust Package Manager for Linux From Scratch (LFS)

`seal` is a lightweight, zero-external-crate Rust package manager built specifically for LFS/BLFS systems (offline-buildable with `cargo` or `rustc`, using standard LFS `tar` + `xz` and a pure-Rust FIPS 180-4 SHA-256 implementation).

## Features
- **Archive Format (`.seal.tar.xz`):** `DESTDIR`-staged `.tar.xz` archives containing `.SEALINFO` (metadata, dependencies, conflicts, installed size) and `.SEALFILES` (per-file type + SHA-256 digest).
- **LFS Merged-`/usr` Safe:** Uses `tar --keep-directory-symlink` on install so `/bin -> usr/bin`, `/lib -> usr/lib`, and `/sbin -> usr/sbin` symlinks on LFS are never overwritten.
- **Database (`/var/lib/seal/db/<pkg>/`):** Tracks owned files, dependencies, reverse dependencies, conflicts, atomic lockfile (`/var/lib/seal/lock`), and `--root <path>` support (e.g. `seal --root /mnt/lfs install ...`).
- **Clean Upgrades & Removals:** Upgrades prune obsolete files from the old version; `remove` blocks breaking reverse dependencies (unless `--force`) and prunes empty directories deepest-first.
- **Post-Install Hooks:** Automatically invokes `/sbin/ldconfig` when shared libraries (`.so*`) are installed/removed and `update-desktop-database` when `.desktop` files change.
- **Recipes (`Sealfile`) + Dependency Solver:** `seal build` compiles recipes in isolated `$BUILDDIR`/`$DESTDIR` sandboxes; `seal resolve` and `seal build-tree` topologically sort dependencies (with cycle detection) so dependencies always build first.

## Common Commands

```sh
# Build & install seal offline on LFS
sh lfs-pkg/seal.lfs.sh

# Pack any DESTDIR staging directory into a .seal.tar.xz package
seal pack /tmp/stage --name hello --version 1.0.0 --desc "Example package"

# Build a single Sealfile recipe and install it immediately
seal build seal/recipes/peloader/Sealfile --out-dir /var/cache/seal --install

# Resolve and build a package + all of its dependencies in strict order
seal resolve seal/recipes peloader-gui
seal build-tree seal/recipes peloader-gui --out-dir /var/cache/seal --install

# Install into a mounted LFS root from the host
seal --root /mnt/lfs install peloader-0.1.0-1-x86_64.seal.tar.xz

# Query, verify SHA-256 integrity, and remove packages
seal list
seal info peloader
seal files peloader
seal owns /usr/bin/peloader
seal verify
seal remove peloader-gui
```
