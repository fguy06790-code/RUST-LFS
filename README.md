<p align="center">
  <img src="branding/seal-logo.jpg" alt="Seal Linux Logo" width="220" />
</p>

# Seal Linux — LFS + KDE Plasma 6 + `seal` + Rust PE Loader

An LFS/BLFS custom Linux stack featuring the **`seal`** Rust package manager, an educational **x86-64 Windows PE32+ loader** (`peloader` + `peloader-gui`), Rust userspace replacements (`rust-lfs`), and a single-file automated **LFS + KDE Plasma 6** build script (`build-lfs-plasma-all-in-one.sh`):

1. **`peloader-0.1.0`** *(Base LFS package — no X11 dependency)*
   - Parses PE32+ (`.exe`) headers, sections, base relocations, and Import Address Tables (IAT).
   - Maps sections into Linux virtual memory (`mmap` / `mprotect`), applies `IMAGE_REL_BASED_DIR64` & `IMAGE_REL_BASED_HIGHLOW` relocations, patches the IAT with `extern "win64"` stubs (`kernel32.dll`, `msvcrt.dll`), and jumps directly to `AddressOfEntryPoint`.
   - Includes Linux `binfmt_misc` configuration (both `systemd-binfmt` and classic LFS SysVinit bootscript) so `.exe` files can be executed directly as `./program.exe`.
   - Dynamically loads `/usr/lib/peloader/libpeloader_gui.so` at runtime (`dlopen`) if a Windows binary targets the GUI subsystem or imports `user32.dll` / `gdi32.dll`.

2. **`peloader-gui-0.1.0`** *(Graphical BLFS add-on package — depends on Xorg `libX11`)*
   - Builds `/usr/lib/peloader/libpeloader_gui.so`, providing native X11-backed Win32 `user32.dll` and `gdi32.dll` implementations (`MessageBoxA`, `RegisterClassExA`, `CreateWindowExA`, `ShowWindow`, `GetMessageA`, `DispatchMessageA`, `BeginPaint`, `EndPaint`, `FillRect`, `CreateSolidBrush`, `SetTextColor`, `TextOutA`, `Rectangle`, `MoveToEx`, `LineTo`, etc.).
   - Installs a FreeDesktop `.desktop` MIME handler (`/usr/share/applications/peloader.desktop`) for graphical `.exe` files on BLFS desktop environments.

3. **`rust-lfs` (`rust-lfs-0.1.0`)** *(Rust-heavy LFS/BLFS package build suite)*
   - See [rust-lfs/README.md](rust-lfs/README.md) and `rust-lfs/build-all.sh` for building Rust userspace replacements (`uutils/coreutils`, `uutils/findutils`, `uutils/diffutils`, `sudo-rs`, `ntpd-rs`, `ripgrep`/`fd`/`bat`/`eza`) plus a `CONFIG_RUST=y` + `CONFIG_BINFMT_MISC=y` kernel config helper (`rust-lfs/kernel/rust-kernel-lfs.sh`).

4. **`lfs-plasma` (`lfs-plasma-0.1.0`)** *(Full LFS + Dependencies-First KDE Plasma 6 builder)*
   - See [lfs-plasma/README.md](lfs-plasma/README.md) and `lfs-plasma/install-lfs-plasma.sh` for installing host prerequisites, fetching official LFS/BLFS sources, building LFS via `jhalfs`, installing all BLFS dependencies first (PAM/D-Bus/Wayland/Mesa/Xorg/PipeWire/Qt6), and compiling KDE Frameworks 6 + KDE Plasma 6 + SDDM.

5. **`seal` (`seal-0.1.0`)** *(Custom Rust package manager for LFS/BLFS)*
   - See [seal/README.md](seal/README.md) — zero-dependency Rust package manager (`pack`, `build`, `build-tree`, `install`, `remove`, `list`, `info`, `files`, `owns`, `verify`, `resolve`) with pure-Rust SHA-256 verification, LFS merged-`/usr` safe extraction, `Sealfile` recipes, and topological dependency resolution.

6. **`sealinstall` (`sealinstall-0.1.0`)** *(Archinstall-style guided installer & config manager)*
   - Zero-dependency Rust TUI installer ([sealinstall/](sealinstall/)) with interactive menus for target disk/loopback `.img`, filesystem (`ext4`/`btrfs`/`xfs`), hostname, timezone/locale, user+sudo, lightweight desktop profiles (`plasma-lite` / `minimal-console` / `plasma-full`), Rust/PE32+ toggles, bootloader (`grub-efi`/`systemd-boot`), `zram` swap, and `--config` save/load + `--silent` / `--dry-run`.

7. **`sealflash` (`sealflash-0.1.0`)** *(Cross-platform Rust bootable USB creator — Linux & Windows `sealflash.exe`)*
   - Zero-dependency ISO/IMG USB flasher ([sealflash/](sealflash/)) with removable-USB safety lock, 4 MiB chunked writing + live MB/s progress bar, and SHA-256 readback verification (`sealflash`, `sealflash list`, `sealflash write`, `sealflash verify`). Prebuilt `sealflash.exe` for Windows is uploaded automatically by GitHub Actions CI!

8. **`sealboot` (`sealboot-0.1.0`)** *(Custom `#![no_std]` Rust x86-64 UEFI Bootloader — `BOOTX64.EFI`)*
   - Zero-dependency UEFI 2.10 bootloader ([sealboot/](sealboot/)) targeting `x86_64-unknown-uefi` with a GOP graphical Seal Linux hexagonal crest, interactive menu + countdown timer, `\EFI\SealBoot\sealboot.conf` parser, native Linux EFI Stub kernel booting (`LoadImage` + UTF-16 `load_options`), and automatic Windows Boot Manager chainloading! Prebuilt `sealboot.efi` is uploaded automatically by GitHub Actions CI!

9. **Lightweight Bootable Seal Linux Live ISO (`live-iso/build-seal-iso.sh` & GitHub Actions)**
   - Builds a lean hybrid BIOS+UEFI Live ISO (`plasma-lite` with `--no-install-recommends` and zstd squashfs, or `minimal-console` ~350 MB) preloaded with `seal`, `sealinstall`, `peloader`, `peloader-gui`, and Seal Linux branding. Trigger directly from the GitHub **Actions -> Build Lightweight Seal Linux Live ISO -> Run workflow** button!

8. **Single All-in-One Script — `build-lfs-plasma-all-in-one.sh`**
   - Combines everything above (host dependencies -> LFS -> BLFS dependencies -> KDE Frameworks 6 -> KDE Plasma 6 + SDDM + branding -> `seal` + `sealinstall` -> Rust-heavy LFS -> embedded Rust PE32+ loader + X11 GUI plugin -> `--loop-build` / `--make-image` bootable disk/ISO creator) into one self-contained plaintext shell script with zero external file dependencies (regenerated via `make bundle` / `tools/bundle_all_in_one.py`).

---

## Building & Installing on LFS / BLFS

Both packages require **zero crates.io downloads** and build completely offline with either `cargo` or `rustc` (Rust 1.70+).

### 1. Install Base Package (`peloader-0.1.0`)

From the repository root (or extracted `peloader-0.1.0.tar.xz`):

```sh
sh lfs-pkg/peloader.lfs.sh
```

Or with `DESTDIR` staging for package managers (`porg`, `stow`, `pkgutils`):

```sh
DESTDIR=/tmp/peloader-pkg sh lfs-pkg/peloader.lfs.sh
```

Optional: enable `binfmt_misc` so `./hello_console.exe` runs directly without typing `peloader`:

```sh
# SysVinit (classic LFS)
/etc/rc.d/init.d/peloader-binfmt start

# systemd (LFS systemd)
systemctl restart systemd-binfmt
```

### 2. Install Graphical Package (`peloader-gui-0.1.0`, BLFS with Xorg)

Once BLFS Xorg Libraries (`libX11`) are installed:

```sh
sh lfs-pkg/peloader-gui.blfs.sh
```

Verify the GUI plugin is detected:

```sh
peloader --version
# -> peloader 0.1.0 (gui plugin: installed)
```

---

## Testing with Bundled PE32+ Executables

Three real x86-64 Windows PE32+ `.exe` binaries (plus their C source files in `tests/src/` and generator in `tools/gen_test_pe.py`) are included:

```sh
# Inspect PE32+ headers without executing
peloader --info tests/hello_console.exe
peloader --info tests/hello_gui.exe

# Run console PE32+ binary (exercises mmap, .reloc DIR64, IAT, WriteFile, ExitProcess)
peloader --trace tests/hello_console.exe

# Run GUI MessageBoxA PE32+ binary (opens an X11 dialog via peloader-gui)
peloader tests/hello_msgbox.exe

# Or run MessageBoxA in terminal fallback without X11:
peloader --headless tests/hello_msgbox.exe

# Run full Win32 GUI window PE32+ binary (WndProc, WM_PAINT, FillRect, TextOutA)
peloader --trace tests/hello_gui.exe
```

You can also cross-compile your own test binaries with MinGW:

```sh
x86_64-w64-mingw32-gcc -mwindows -nostdlib -e WinMainCRTStartup \
    tests/src/hello_gui.c -luser32 -lgdi32 -lkernel32 -o my_gui.exe
peloader ./my_gui.exe
```

---

## Scope & Educational Limitations

This is an **educational PE32+ loader** demonstrating how an OS maps Windows binaries and bridges the Win64 ABI to Linux/X11:
- Supports x86-64 PE32+ executables using the subset of `kernel32.dll`, `msvcrt.dll`, `user32.dll`, and `gdi32.dll` implemented here.
- Does **not** implement the full Windows NT kernel ABI, TEB/PEB, SEH exception tables, DirectX, .NET, or arbitrary third-party commercial Windows software (for general Windows compatibility on LFS, build Wine WoW64 + Linux `CONFIG_NTSYNC`).
