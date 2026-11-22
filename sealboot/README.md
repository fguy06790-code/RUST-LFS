# `sealboot` — Custom `#![no_std]` Rust x86-64 UEFI Bootloader

`sealboot` is a zero-dependency, pure-Rust UEFI 2.10 bootloader (`BOOTX64.EFI`) designed for **Seal Linux**.

## Features
- **Zero External Crates (`#![no_std]`, `#![no_main]`):** Compiles cleanly to a standalone PE32+ UEFI Application (`x86_64-unknown-uefi`).
- **UEFI GOP Graphics:** Draws the Seal Linux Arctic hexagonal crystal emblem & Rust-copper diamonds directly in the UEFI framebuffer alongside an interactive boot menu.
- **Native Linux EFI Stub Booting:** Loads `\vmlinuz` from the EFI System Partition via UEFI `LoadImage`, passes UTF-16 kernel command-line options (`root=... initrd=\initrd.img rw quiet`), binds `device_handle`, and boots via `StartImage`.
- **Automatic Windows Dual-Boot Chainloading:** Auto-detects `\EFI\Microsoft\Boot\bootmgfw.efi` (and `\EFI\SealLinux\grubx64.efi`) and lets you boot Windows or Seal Linux cleanly from one menu.
- **Declarative Config:** Reads `\EFI\SealBoot\sealboot.conf` (see `sealboot.conf.example`), with 5-second auto-boot countdown + Reboot / Power Off controls.

## Building

```sh
rustup target add x86_64-unknown-uefi
cd sealboot
cargo build --release --target x86_64-unknown-uefi --offline
# Output: target/x86_64-unknown-uefi/release/sealboot.efi
```

## Installing to an EFI System Partition

```sh
sudo mkdir -p /boot/efi/EFI/SealBoot /boot/efi/EFI/BOOT
sudo cp target/x86_64-unknown-uefi/release/sealboot.efi /boot/efi/EFI/SealBoot/sealbootx64.efi
sudo cp target/x86_64-unknown-uefi/release/sealboot.efi /boot/efi/EFI/BOOT/BOOTX64.EFI
sudo cp sealboot.conf.example /boot/efi/EFI/SealBoot/sealboot.conf
```
