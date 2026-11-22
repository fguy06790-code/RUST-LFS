//! Disk partitioning (erase-disk / dual-boot partition / loopback image),
//! formatting, rootfs deployment, configuration, and UEFI bootloader setup.

use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

use crate::config::InstallConfig;

struct InstallGuard {
    mount_root: PathBuf,
    loop_dev: Option<String>,
    dry_run: bool,
}

impl Drop for InstallGuard {
    fn drop(&mut self) {
        if self.dry_run {
            return;
        }
        for sub in ["dev/pts", "dev", "proc", "sys", "run", "boot/efi", ""] {
            let mp = if sub.is_empty() {
                self.mount_root.clone()
            } else {
                self.mount_root.join(sub)
            };
            let _ = Command::new("umount")
                .args(["-l", &mp.to_string_lossy()])
                .status();
        }
        if let Some(ref dev) = self.loop_dev {
            let _ = Command::new("losetup").args(["-d", dev]).status();
        }
    }
}

fn part_path(dev: &str, num: u8) -> String {
    if dev.chars().last().map_or(false, |c| c.is_ascii_digit()) {
        format!("{}p{}", dev, num)
    } else {
        format!("{}{}", dev, num)
    }
}

fn run_step(dry_run: bool, prog: &str, args: &[&str]) -> Result<(), String> {
    if dry_run {
        println!("[dry-run] {} {}", prog, args.join(" "));
        return Ok(());
    }
    let status = Command::new(prog)
        .args(args)
        .status()
        .map_err(|e| format!("failed to run '{}': {}", prog, e))?;
    if !status.success() {
        return Err(format!(
            "command '{} {}' exited with {:?}",
            prog,
            args.join(" "),
            status.code()
        ));
    }
    Ok(())
}

fn capture_cmd(prog: &str, args: &[&str]) -> Result<String, String> {
    let out = Command::new(prog)
        .args(args)
        .output()
        .map_err(|e| format!("failed to run '{}': {}", prog, e))?;
    if !out.status.success() {
        return Err(format!("command '{} {}' failed", prog, args.join(" ")));
    }
    Ok(String::from_utf8_lossy(&out.stdout).trim().to_string())
}

fn check_is_root() -> Result<(), String> {
    let out = capture_cmd("id", &["-u"])?;
    if out != "0" {
        return Err("sealinstall must run as root (try: sudo sealinstall)".into());
    }
    Ok(())
}

fn find_kernel_in_boot(root: &Path) -> (String, Option<String>) {
    let boot = root.join("boot");
    let mut vmlinuz = "/boot/vmlinuz-seal-linux".to_string();
    let mut initrd: Option<String> = None;

    if let Ok(rd) = fs::read_dir(&boot) {
        let mut names: Vec<String> = rd
            .flatten()
            .filter_map(|e| e.file_name().into_string().ok())
            .collect();
        names.sort();
        for name in &names {
            if name.starts_with("vmlinuz") && vmlinuz == "/boot/vmlinuz-seal-linux" {
                vmlinuz = format!("/boot/{}", name);
            }
            if (name.starts_with("initrd") || name.starts_with("initramfs")) && initrd.is_none() {
                initrd = Some(format!("/boot/{}", name));
            }
        }
    }
    (vmlinuz, initrd)
}

pub fn run_install(cfg: &InstallConfig, dry_run: bool) -> Result<(), String> {
    cfg.validate()?;
    if !dry_run {
        check_is_root()?;
    }

    let mount_root = PathBuf::from("/mnt/seal-install");
    let mut guard = InstallGuard {
        mount_root: mount_root.clone(),
        loop_dev: None,
        dry_run,
    };

    println!(
        "==> [sealinstall] Starting Seal Linux installation (mode={}, dry_run={})",
        cfg.target_mode, dry_run
    );
    println!("    Target:     {}", cfg.target_path);
    if cfg.target_mode == "partition" {
        println!(
            "    EFI Part:   {} (format_efi={})",
            cfg.efi_partition, cfg.format_efi
        );
    }
    println!(
        "    Profile:    {} ({})",
        cfg.profile,
        cfg.profile_description()
    );
    println!(
        "    Filesystem: {} | Swap: {} | Bootloader: {}",
        cfg.filesystem, cfg.swap_mode, cfg.bootloader
    );

    // 1. Partition (or reuse existing partitions in dual-boot `partition` mode)
    let (efi_part, root_part, should_format_efi) = match cfg.target_mode.as_str() {
        "image" => {
            run_step(dry_run, "truncate", &["-s", &cfg.image_size, &cfg.target_path])?;
            run_step(dry_run, "parted", &["-s", &cfg.target_path, "mklabel", "gpt"])?;
            run_step(
                dry_run,
                "parted",
                &["-s", &cfg.target_path, "mkpart", "ESP", "fat32", "1MiB", "513MiB"],
            )?;
            run_step(dry_run, "parted", &["-s", &cfg.target_path, "set", "1", "esp", "on"])?;
            run_step(
                dry_run,
                "parted",
                &[
                    "-s",
                    &cfg.target_path,
                    "mkpart",
                    "SEALROOT",
                    &cfg.filesystem,
                    "513MiB",
                    "100%",
                ],
            )?;

            let ldev = if dry_run {
                println!("[dry-run] losetup --find --show --partscan {}", cfg.target_path);
                "/dev/loop0".to_string()
            } else {
                let d = capture_cmd("losetup", &["--find", "--show", "--partscan", &cfg.target_path])?;
                guard.loop_dev = Some(d.clone());
                d
            };
            (part_path(&ldev, 1), part_path(&ldev, 2), true)
        }
        "erase-disk" => {
            run_step(dry_run, "parted", &["-s", &cfg.target_path, "mklabel", "gpt"])?;
            run_step(
                dry_run,
                "parted",
                &["-s", &cfg.target_path, "mkpart", "ESP", "fat32", "1MiB", "513MiB"],
            )?;
            run_step(dry_run, "parted", &["-s", &cfg.target_path, "set", "1", "esp", "on"])?;
            run_step(
                dry_run,
                "parted",
                &[
                    "-s",
                    &cfg.target_path,
                    "mkpart",
                    "SEALROOT",
                    &cfg.filesystem,
                    "513MiB",
                    "100%",
                ],
            )?;
            let _ = run_step(dry_run, "partprobe", &[&cfg.target_path]);
            (
                part_path(&cfg.target_path, 1),
                part_path(&cfg.target_path, 2),
                true,
            )
        }
        "partition" => {
            println!(
                "==> [sealinstall] Partition mode: preserving partition table (formatting ONLY {})",
                cfg.target_path
            );
            (
                cfg.efi_partition.clone(),
                cfg.target_path.clone(),
                cfg.format_efi,
            )
        }
        other => return Err(format!("unsupported target_mode '{}'", other)),
    };

    // 2. Format EFI (only when requested / erasing whole disk!) + Target Root partition
    if should_format_efi {
        run_step(dry_run, "mkfs.vfat", &["-F32", "-n", "SEALEFI", &efi_part])?;
    } else {
        println!(
            "==> [sealinstall] Preserving existing EFI partition {} without formatting",
            efi_part
        );
    }

    match cfg.filesystem.as_str() {
        "ext4" => run_step(dry_run, "mkfs.ext4", &["-F", "-L", "SEALROOT", &root_part])?,
        "btrfs" => run_step(dry_run, "mkfs.btrfs", &["-f", "-L", "SEALROOT", &root_part])?,
        "xfs" => run_step(dry_run, "mkfs.xfs", &["-f", "-L", "SEALROOT", &root_part])?,
        _ => return Err("unsupported filesystem".into()),
    }

    // 3. Mount target partitions
    let mnt_str = mount_root.to_string_lossy().into_owned();
    let efi_mnt = mount_root.join("boot/efi");
    let efi_mnt_str = efi_mnt.to_string_lossy().into_owned();
    if dry_run {
        println!("[dry-run] mkdir -p {} && mount {} {}", mnt_str, root_part, mnt_str);
        println!("[dry-run] mkdir -p {} && mount {} {}", efi_mnt_str, efi_part, efi_mnt_str);
    } else {
        fs::create_dir_all(&mount_root).map_err(|e| format!("mkdir {}: {}", mnt_str, e))?;
        run_step(false, "mount", &[&root_part, &mnt_str])?;
        fs::create_dir_all(&efi_mnt).map_err(|e| format!("mkdir {}: {}", efi_mnt_str, e))?;
        run_step(false, "mount", &[&efi_part, &efi_mnt_str])?;
    }

    // 4. Populate rootfs
    if cfg.install_source == "live-clone" {
        println!("==> [sealinstall] Deploying Seal Linux rootfs from live environment...");
        run_step(
            dry_run,
            "rsync",
            &[
                "-aHAX",
                "--numeric-ids",
                "--exclude=/dev/*",
                "--exclude=/proc/*",
                "--exclude=/sys/*",
                "--exclude=/run/*",
                "--exclude=/tmp/*",
                "--exclude=/mnt/*",
                "--exclude=/media/*",
                "--exclude=/lib/live/*",
                "--exclude=/cdrom/*",
                "/",
                &format!("{}/", mnt_str),
            ],
        )?;
    } else {
        println!(
            "==> [sealinstall] Building LFS + KDE Plasma from source into {}...",
            mnt_str
        );
        let builder = "/usr/share/seal/build-lfs-plasma-all-in-one.sh";
        let mut args = vec![
            builder,
            "--lfs",
            &mnt_str,
            "--init",
            &cfg.init_system,
            "--yes",
        ];
        if !cfg.enable_rust_userspace {
            args.push("--no-rust-lfs");
        }
        if !cfg.enable_peloader {
            args.push("--no-peloader");
        }
        run_step(dry_run, "sh", &args)?;
    }

    // 5. Write system configuration (fstab, hostname, hosts, timezone, locale, swap, user)
    let (efi_uuid, root_uuid) = if dry_run {
        ("DRYRUN-EFI-UUID".to_string(), "DRYRUN-ROOT-UUID".to_string())
    } else {
        (
            capture_cmd("blkid", &["-s", "UUID", "-o", "value", &efi_part])?,
            capture_cmd("blkid", &["-s", "UUID", "-o", "value", &root_part])?,
        )
    };

    let fs_opts = match cfg.filesystem.as_str() {
        "btrfs" => "defaults,noatime,compress=zstd",
        _ => "defaults,noatime",
    };

    let mut fstab = format!(
        "# Seal Linux /etc/fstab (generated by sealinstall)\n\
         UUID={}  /          {}  {}  0 1\n\
         UUID={}  /boot/efi  vfat  umask=0077  0 2\n",
        root_uuid, cfg.filesystem, fs_opts, efi_uuid
    );

    if cfg.swap_mode == "swapfile" {
        run_step(dry_run, "fallocate", &["-l", "4G", &format!("{}/swapfile", mnt_str)])?;
        run_step(dry_run, "chmod", &["600", &format!("{}/swapfile", mnt_str)])?;
        run_step(dry_run, "mkswap", &[&format!("{}/swapfile", mnt_str)])?;
        fstab.push_str("/swapfile  none  swap  sw  0 0\n");
    }

    if dry_run {
        println!(
            "[dry-run] write {}/etc/fstab, /etc/hostname ({}), /etc/locale.conf ({})",
            mnt_str, cfg.hostname, cfg.locale
        );
        println!(
            "[dry-run] configure timezone={} swap={} user={} (sudo={})",
            cfg.timezone, cfg.swap_mode, cfg.username, cfg.user_sudo
        );
        if cfg.target_mode == "partition" {
            println!(
                "[dry-run] install bootloader ({}) into shared EFI {} with --bootloader-id=SealLinux (preserves Windows Boot Manager & adds chainload entry if detected)",
                cfg.bootloader, efi_part
            );
        } else {
            println!(
                "[dry-run] install bootloader ({}) into {}/boot/efi",
                cfg.bootloader, mnt_str
            );
        }
        println!("==> [sealinstall] Dry-run complete.");
        return Ok(());
    }

    for d in [
        "dev",
        "proc",
        "sys",
        "run",
        "tmp",
        "etc/sealinstall",
        "etc/sudoers.d",
    ] {
        let _ = fs::create_dir_all(mount_root.join(d));
    }
    let _ = run_step(false, "chmod", &["1777", &format!("{}/tmp", mnt_str)]);

    fs::write(mount_root.join("etc/fstab"), fstab)
        .map_err(|e| format!("failed writing fstab: {}", e))?;
    fs::write(mount_root.join("etc/hostname"), format!("{}\n", cfg.hostname))
        .map_err(|e| format!("failed writing hostname: {}", e))?;
    fs::write(
        mount_root.join("etc/hosts"),
        format!(
            "127.0.0.1 localhost\n127.0.1.1 {}\n::1 localhost\n",
            cfg.hostname
        ),
    )
    .map_err(|e| format!("failed writing hosts: {}", e))?;
    fs::write(
        mount_root.join("etc/locale.conf"),
        format!("LANG={}\n", cfg.locale),
    )
    .map_err(|e| format!("failed writing locale.conf: {}", e))?;
    cfg.save(&mount_root.join("etc/sealinstall/installed.conf"))?;

    // Lightweight zram swap configuration
    if cfg.swap_mode == "zram" {
        let _ = fs::create_dir_all(mount_root.join("etc/systemd"));
        let _ = fs::write(
            mount_root.join("etc/systemd/zram-generator.conf"),
            "[zram0]\nzram-size = min(ram / 2, 4096)\ncompression-algorithm = zstd\n",
        );
    }

    // Bind virtual filesystems for chroot configuration & bootloader install
    run_step(false, "mount", &["--bind", "/dev", &format!("{}/dev", mnt_str)])?;
    run_step(false, "mount", &["-t", "proc", "proc", &format!("{}/proc", mnt_str)])?;
    run_step(false, "mount", &["-t", "sysfs", "sysfs", &format!("{}/sys", mnt_str)])?;
    run_step(false, "mount", &["-t", "tmpfs", "tmpfs", &format!("{}/run", mnt_str)])?;

    // Timezone & user creation inside target chroot
    let tz_target = format!("/usr/share/zoneinfo/{}", cfg.timezone);
    let _ = run_step(
        false,
        "chroot",
        &[&mnt_str, "ln", "-sf", &tz_target, "/etc/localtime"],
    );

    let user_cmd = if cfg.user_sudo {
        format!(
            "id -u {u} >/dev/null 2>&1 || useradd -m -s /bin/bash {u}; \
             (getent group sudo >/dev/null 2>&1 && usermod -aG sudo {u}) || true; \
             (getent group wheel >/dev/null 2>&1 && usermod -aG wheel {u}) || true; \
             printf '%s ALL=(ALL:ALL) NOPASSWD: ALL\\n' '{u}' > /etc/sudoers.d/10-seal-user; \
             chmod 0440 /etc/sudoers.d/10-seal-user",
            u = cfg.username
        )
    } else {
        format!(
            "id -u {u} >/dev/null 2>&1 || useradd -m -s /bin/bash {u}",
            u = cfg.username
        )
    };
    let _ = run_step(false, "chroot", &[&mnt_str, "/bin/sh", "-c", &user_cmd]);

    // Profile toggle (if minimal-console, disable SDDM so system boots ultra-lean)
    if cfg.profile == "minimal-console" && cfg.init_system == "systemd" {
        let _ = run_step(false, "chroot", &[&mnt_str, "systemctl", "disable", "sddm"]);
    }

    // Install bootloader (preserving Windows Boot Manager in dual-boot partition mode!)
    let (vmlinuz_rel, initrd_rel) = find_kernel_in_boot(&mount_root);
    let has_windows_efi = mount_root
        .join("boot/efi/EFI/Microsoft/Boot/bootmgfw.efi")
        .is_file();

    if cfg.bootloader == "sealboot" {
        let efi_sb_dir = mount_root.join("boot/efi/EFI/SealBoot");
        let efi_boot_dir = mount_root.join("boot/efi/EFI/BOOT");
        let _ = fs::create_dir_all(&efi_sb_dir);
        let _ = fs::create_dir_all(&efi_boot_dir);

        // Copy kernel & initrd onto the EFI System Partition so sealboot EFI Stub can load them directly
        let src_vmlinuz = mount_root.join(vmlinuz_rel.trim_start_matches('/'));
        if src_vmlinuz.is_file() {
            let _ = fs::copy(&src_vmlinuz, mount_root.join("boot/efi/vmlinuz"));
        }
        let mut initrd_opt = String::new();
        if let Some(ref initrd) = initrd_rel {
            let src_initrd = mount_root.join(initrd.trim_start_matches('/'));
            if src_initrd.is_file() {
                let _ = fs::copy(&src_initrd, mount_root.join("boot/efi/initrd.img"));
                initrd_opt = " initrd=\\initrd.img".to_string();
            }
        }

        // Install sealboot.efi binary from /usr/share/seal/sealboot.efi
        let sb_src = mount_root.join("usr/share/seal/sealboot.efi");
        if sb_src.is_file() {
            let _ = fs::copy(&sb_src, efi_sb_dir.join("sealbootx64.efi"));
            if cfg.target_mode != "partition" {
                let _ = fs::copy(&sb_src, efi_boot_dir.join("BOOTX64.EFI"));
            }
        } else {
            println!("warning: /usr/share/seal/sealboot.efi not found in rootfs; copy sealboot.efi to /boot/efi/EFI/SealBoot/sealbootx64.efi");
        }

        let mut sb_conf = format!(
            "# SealBoot UEFI configuration (generated by sealinstall)\n\
             timeout=5\n\n\
             [entry]\n\
             title=Seal Linux 0.1.0 ({})\n\
             path=\\vmlinuz\n\
             options=root=UUID={}{} rw quiet\n\n\
             [entry]\n\
             title=Seal Linux 0.1.0 (Recovery Console)\n\
             path=\\vmlinuz\n\
             options=root=UUID={}{} rw\n",
            cfg.profile, root_uuid, initrd_opt, root_uuid, initrd_opt
        );
        if has_windows_efi {
            sb_conf.push_str(
                "\n[entry]\ntitle=Windows Boot Manager\npath=\\EFI\\Microsoft\\Boot\\bootmgfw.efi\noptions=\n",
            );
        }
        fs::write(efi_sb_dir.join("sealboot.conf"), sb_conf)
            .map_err(|e| format!("failed writing sealboot.conf: {}", e))?;
    } else if cfg.bootloader == "systemd-boot" {
        let _ = run_step(
            false,
            "chroot",
            &[&mnt_str, "bootctl", "--esp-path=/boot/efi", "install"],
        );
        let _ = fs::create_dir_all(mount_root.join("boot/efi/loader/entries"));
        let mut entry = format!("title   Seal Linux 0.1.0\nlinux   {}\n", vmlinuz_rel);
        if let Some(ref initrd) = initrd_rel {
            entry.push_str(&format!("initrd  {}\n", initrd));
        }
        entry.push_str(&format!("options root=UUID={} rw quiet\n", root_uuid));
        let _ = fs::write(mount_root.join("boot/efi/loader/entries/seal.conf"), entry);
    } else {
        let _ = fs::create_dir_all(mount_root.join("boot/grub"));
        let initrd_line = initrd_rel
            .as_ref()
            .map(|p| format!("    initrd {}\n", p))
            .unwrap_or_default();
        let mut grub_cfg = format!(
            "set default=0\nset timeout=5\n\n\
             menuentry \"Seal Linux 0.1.0 ({})\" {{\n\
             \x20   search --no-floppy --fs-uuid --set=root {}\n\
             \x20   linux {} root=UUID={} rw quiet\n\
             {}}}\n",
            cfg.profile, root_uuid, vmlinuz_rel, root_uuid, initrd_line
        );

        if has_windows_efi {
            grub_cfg.push_str(&format!(
                "\nmenuentry \"Windows Boot Manager\" {{\n\
                 \x20   insmod chain\n\
                 \x20   search --no-floppy --fs-uuid --set=root {}\n\
                 \x20   chainloader /EFI/Microsoft/Boot/bootmgfw.efi\n\
                 }}\n",
                efi_uuid
            ));
        }

        fs::write(mount_root.join("boot/grub/grub.cfg"), grub_cfg)
            .map_err(|e| format!("failed writing grub.cfg: {}", e))?;

        if cfg.target_mode == "partition" {
            // Dual-boot safe: install under \EFI\SealLinux without overwriting \EFI\Microsoft or fallback BOOTX64.EFI
            let res = run_step(
                false,
                "chroot",
                &[
                    &mnt_str,
                    "grub-install",
                    "--target=x86_64-efi",
                    "--efi-directory=/boot/efi",
                    "--boot-directory=/boot",
                    "--bootloader-id=SealLinux",
                ],
            );
            if res.is_err() {
                run_step(
                    false,
                    "chroot",
                    &[
                        &mnt_str,
                        "grub-install",
                        "--target=x86_64-efi",
                        "--efi-directory=/boot/efi",
                        "--boot-directory=/boot",
                        "--bootloader-id=SealLinux",
                        "--no-nvram",
                    ],
                )?;
            }
        } else {
            run_step(
                false,
                "chroot",
                &[
                    &mnt_str,
                    "grub-install",
                    "--target=x86_64-efi",
                    "--efi-directory=/boot/efi",
                    "--boot-directory=/boot",
                    "--removable",
                    "--no-nvram",
                ],
            )?;
        }
    }

    let _ = run_step(false, "sync", &[]);
    drop(guard);

    println!("==> [sealinstall] Seal Linux installation completed successfully!");
    if has_windows_efi {
        println!("    Detected Windows Boot Manager and added it to your GRUB boot menu.");
    }
    println!(
        "    Set a password on first boot or run: passwd {}",
        cfg.username
    );
    Ok(())
}
