<p align="center">
  <img src="branding/seal-logo.png" alt="Seal Linux logo: a seal" width="220" />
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

6. **`sealinstall` (`sealinstall-0.2.0`)** *(Guided installer & config manager)*
   - Zero-dependency Rust installer ([sealinstall/](sealinstall/)). `sudo sealinstall` asks six questions (internet, disk, computer name + account, time zone + keyboard, desktop + extras, confirm), copies the base system, then downloads KDE Plasma 6, the Seal Store (Flatpak + Flathub + Discover), Google Chrome and Windows support (`seal-setup-desktop`). Whole-disk installs boot on both BIOS and UEFI; `--advanced` opens the full menu (dual boot into a partition, filesystem `ext4`/`btrfs`/`xfs`, bootloader, swap, `--config` save/load, `--silent`, `--dry-run`).

7. **`sealflash` (`sealflash-0.1.0`)** *(Cross-platform Rust bootable USB creator — Linux & Windows `sealflash.exe`)*
   - Zero-dependency ISO/IMG USB flasher ([sealflash/](sealflash/)) with removable-USB safety lock, 4 MiB chunked writing + live MB/s progress bar, and SHA-256 readback verification (`sealflash`, `sealflash list`, `sealflash write`, `sealflash verify`). Prebuilt `sealflash.exe` for Windows is uploaded automatically by GitHub Actions CI!

8. **`sealboot` (`sealboot-0.1.0`)** *(Custom `#![no_std]` Rust x86-64 UEFI Bootloader — `BOOTX64.EFI`)*
   - Zero-dependency UEFI 2.10 bootloader ([sealboot/](sealboot/)) targeting `x86_64-unknown-uefi` with a GOP graphical Seal Linux hexagonal crest, interactive menu + countdown timer, `\EFI\SealBoot\sealboot.conf` parser, native Linux EFI Stub kernel booting (`LoadImage` + UTF-16 `load_options`), and automatic Windows Boot Manager chainloading! Prebuilt `sealboot.efi` is uploaded automatically by GitHub Actions CI!

9. **Bootable Seal Linux ISO (`live-iso/build-seal-iso.sh` & GitHub Actions)**
   - Hybrid BIOS+UEFI ISO from Debian 13 "trixie". The default `installer` profile boots from GRUB straight into a black terminal (already logged in) where you type `sealinstall`; the desktop is downloaded during installation, so the ISO stays small. The `plasma-lite` profile is a live Plasma 6 desktop instead. Both ship `seal`, `sealinstall`, `seal-store`, `seal-settings`, `sealflash`, `peloader` + `peloader-gui`, `/help` and the Seal branding. Trigger it from **Actions -> Build Seal Linux ISO -> Run workflow**.

10. **`seal-store` (`0.2.0`) and `seal-settings` (`0.2.0`)**
   - `seal-store`: search, install, remove and update Debian packages and Flathub apps in one place (`install firefox`, `update`), the Discover app window, and Windows support (`seal-store windows setup|import|search|get`). `seal-settings`: display, sound, Wi-Fi, Bluetooth, power, look and feel, boot menu, system.

8. **Single All-in-One Script — `build-lfs-plasma-all-in-one.sh`**
   - Combines everything above (host dependencies -> LFS -> BLFS dependencies -> KDE Frameworks 6 -> KDE Plasma 6 + SDDM + branding -> `seal` + `sealinstall` -> Rust-heavy LFS -> embedded Rust PE32+ loader + X11 GUI plugin -> `--loop-build` / `--make-image` bootable disk/ISO creator) into one self-contained plaintext shell script with zero external file dependencies (regenerated via `make bundle` / `tools/bundle_all_in_one.py`).

---

## Screenshots

Real screenshots from one fresh install, from writing the USB stick to running Windows programs:
open [showcase/index.html](showcase/index.html) in a browser (images in [showcase/screens](showcase/screens)).

![The Seal Linux desktop](showcase/screens/10-desktop.jpg)

## Installing Seal Linux

1. Build the installer ISO (`sudo ./live-iso/build-seal-iso.sh`) or download it from the
   **Build Seal Linux ISO** workflow, then flash it to a USB stick (`sealflash`) or boot it in a VM.
2. Pick **Seal Linux Installer** in GRUB. It boots into a terminal that is already logged in.
3. Connect to the internet (cable works by itself; `nmtui` for Wi-Fi) and type:

   ```sh
   sealinstall
   ```

   Answer the questions (disk, computer name, user and password, time zone, keyboard,
   desktop). The installer then:
   - partitions the disk (BIOS boot + EFI + root, so it starts on old and new PCs) and copies
     the base system;
   - downloads **KDE Plasma 6** (lightweight profile), the **Seal Store** (Flatpak + Flathub +
     Discover) and **Google Chrome**, and always sets up **Windows support**: peloader,
     `.exe` double-click and the **LiberNT DLLs**. The DLLs ship on the ISO itself; if one is
     ever missing, setup downloads it and the `seal-libernt-dlls` boot service keeps trying at
     every boot (`sudo seal-libernt-ensure` checks by hand). DLLs from a Windows install on the
     same PC are offered too;
   - installs GRUB the Debian way, so kernel updates keep the boot menu current.
4. Restart, log in, and type `/help` in a terminal for every command.

If the download is interrupted, the system still boots to a console; log in and run
`sudo seal-setup-desktop` to finish. Live test login on the ISO: `root` / `seal`.

### Trying it in a virtual machine

`tools/seal-vm.sh` runs Seal Linux in QEMU/KVM in a normal desktop window. On Windows it runs
inside WSL 2 (the window appears through WSLg) and is several times faster than VirtualBox,
which falls back to a slow mode while Hyper-V/WSL is on:

```sh
sudo sh tools/seal-vm.sh install seal-linux-1.0-installer-x86_64.iso   # install, then boots from its disk
sudo sh tools/seal-vm.sh                                               # start the installed VM again
sudo sh tools/seal-vm.sh reset                                         # delete the VM disk
```

### Everyday commands

| Command | What it does |
| --- | --- |
| `/help` (or `help`) | Every Seal command with a one-line explanation (`help windows` filters) |
| `install <app>` / `remove <app>` | Install or uninstall apps (Debian or Flathub) through the Seal Store |
| `search <words>` | Search Debian packages and Flathub apps |
| `update` | Update the system, Chrome and Flathub apps |
| `seal-store` | Store window on the desktop, menu in a terminal |
| `seal-settings` | Settings menu (display, sound, Wi-Fi, Bluetooth, power, look, boot menu) |
| `peloader program.exe` | Run a Windows program (or double-click it) |
| `seal-store windows import` | Copy DLLs from your own Windows installation |

---

## Building & Installing on LFS / BLFS

Both packages require **zero crates.io downloads** and build completely offline with either `cargo` or `rustc` (Rust 1.70+).

### 1. Install Base Package (`peloader-0.2.0`)

From the repository root (or extracted `peloader-0.2.0.tar.xz`):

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

## Opening Windows Programs on Seal Linux

Double-click any `.exe`, `.msi`, `.bat` or Windows shortcut, or type `./program.exe` /
`seal-run-exe program.exe`. `seal-run-exe` decides how to run it:

1. **peloader first** — Seal's own Windows API with the LiberNT DLLs and any DLLs copied from
   your Windows. Terminal programs run with peloader; if they stop because they called a
   Windows function peloader does not have yet (or crash), they are re-run with Wine. Window
   programs use peloader when `peloader --check` finds every function they import.
2. **Wine** for the rest — 32-bit programs (peloader runs 64-bit code only), programs needing
   functions peloader lacks, `.msi` installers, `.bat` scripts and shortcuts.

Terminal programs opened from the desktop get a terminal window; problems are shown in a dialog.
`peloader --check program.exe` lists the Windows functions a program needs that peloader does
not provide; `SEAL_EXE_ENGINE=peloader` or `=wine` forces one engine. Real-world results so far:
BusyBox and PuTTY's plink run on peloader; curl, PuTTY's window and installers go to Wine.

## Running Real Windows Programs (using your own Windows DLLs)

`peloader` 0.2 runs x86-64 Windows console programs the way Windows does: a real process
environment (TEB/PEB, TLS, DLL notifications), structured exception handling (SEH, C++
exceptions, `longjmp`), threads and synchronization, files, pipes, memory-mapped files,
processes, the registry, sockets, and delay-loaded imports.

DLLs are split in two:

| Kind | Examples | Provided by |
|------|----------|-------------|
| Kernel-facing (they make NT system calls or drive Windows kernel drivers) | `ntdll`, `kernel32`, `kernelbase`, `advapi32`, `user32`, `gdi32`, `ws2_32`, `mswsock`, `shlwapi`, `version`, `api-ms-win-core-*` | **peloader, built in** (`peloader/src/`) |
| User-mode libraries | `msvcrt`, `ucrtbase`, `vcruntime140`, `msvcp140`, ... | **Your own Windows installation**, or LiberNT, or peloader's built-in C runtime as a fallback |

Copy the user-mode DLLs from your own Windows installation (WSL `/mnt/c`, or a mounted
Windows partition) into peloader's `C:\windows\system32`:

```sh
peloader-import-windows-dlls             # auto-detects Windows; copies the C/C++ runtimes
peloader-import-windows-dlls --list      # show what would be copied
peloader --info program.exe              # shows where every imported DLL comes from
```

The DLLs belong to Microsoft: use them only with a Windows installation you are licensed to
use, and never redistribute them. This repository and the ISO contain **no** Microsoft files.

Tested: Windows' own `sort.exe`, `findstr.exe`, `where.exe` and `hostname.exe`, plus MinGW-built C/C++
programs (`tests/mingw/`: C runtime, files, strings, threads, SEH, C++ exceptions, Win32 API)
on three C runtimes: peloader's built-in one, Windows' `msvcrt.dll`, and LiberNT's `msvcrt.dll`.

```sh
sh tests/mingw/run-tests.sh ./peloader/target/release/peloader                    # Windows/your DLLs
sh tests/mingw/run-tests.sh ./peloader/target/release/peloader --builtin msvcrt.dll  # built-in CRT
```

Useful switches: `--trace` (log every DLL and import), `--dll-dir <dir>`, `--builtin <dll>`
(force the built-in version), `--prefer-native <dll>`, `PELOADER_STRICT=1` (stop at the first
unimplemented function instead of warning).

## Lightweight KDE Plasma

Seal Linux keeps the full Plasma 6 desktop but ships a lightweight profile
(`lfs-pkg/seal-lightweight.sh`, applied by both the LFS build and the live ISO):

- KWin "lite" effects: no blur, background contrast, translucency or magic lamp. Run `seal-effects full`
  (or `seal-settings customize effects full`) for the glass look, `seal-effects lite` to go back.
- No splash screen, no Baloo file indexer, no accessibility daemon, no Discover update notifier,
  no KDE Connect daemon; nag-only kded modules off.
- zstd zram swap, capped journal (64 MB), no core dumps written to disk.
- The live ISO is built from Debian 13 "trixie" (Plasma 6) with `--no-install-recommends`;
  Discover is opt-in (`--with-discover`), the Flatpak CLI is always included.

## Scope & Limitations

- x86-64 (PE32+) console programs work well; 32-bit programs are not supported.
- GUI support is the `peloader-gui` X11 subset (message boxes, basic windows and GDI) — not DirectX, .NET or
  full `user32`. For large commercial Windows software, use Wine.
