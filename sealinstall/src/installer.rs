//! Disk partitioning (erase-disk / dual-boot partition / loopback image),
//! formatting, rootfs deployment, configuration, account hardening, and
//! UEFI bootloader setup.

use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::thread;
use std::time::Duration;

use crate::config::InstallConfig;

/// GRUB's UEFI modules; `grub-install --target=x86_64-efi` cannot work without them.
const GRUB_EFI_DIR: &str = "usr/lib/grub/x86_64-efi";
/// systemd-boot binary that `bootctl install` copies onto the EFI System Partition.
const SYSTEMD_BOOT_EFI: &str = "usr/lib/systemd/boot/efi/systemd-bootx64.efi";
/// Seal Linux's own Rust UEFI bootloader.
const SEALBOOT_EFI: &str = "usr/share/seal/sealboot.efi";
/// Account the live ISO logs in with (password "seal", auto-login, passwordless sudo).
const LIVE_USER: &str = "seal";

/// Bootloaders in order of preference when the configured one is not installable.
pub const BOOTLOADERS: [&str; 3] = ["grub-efi", "sealboot", "systemd-boot"];

/// Filesystems that mean Windows, an EFI System Partition, or encrypted / pooled data.
/// Partition mode refuses to format them.
const PROTECTED_FSTYPES: [&str; 10] = [
    "ntfs",
    "BitLocker",
    "refs",
    "vfat",
    "exfat",
    "crypto_LUKS",
    "LVM2_member",
    "zfs_member",
    "linux_raid_member",
    "swap",
];

/// GPT partition types that must never be formatted as a Linux root.
const PROTECTED_PART_TYPES: [(&str, &str); 3] = [
    ("c12a7328-f81f-11d2-ba4b-00a0c93ec93b", "EFI System"),
    ("e3c9e316-0b5c-4db8-817d-f92df00215ae", "Microsoft Reserved"),
    ("de94bba4-06d1-4d40-a16a-bfd50179d6ac", "Windows Recovery"),
];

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
        // `umount -l` detaches each mount together with everything mounted below it.
        for sub in ["dev", "proc", "sys", "run", "boot/efi", ""] {
            let mp = if sub.is_empty() {
                self.mount_root.clone()
            } else {
                self.mount_root.join(sub)
            };
            let _ = Command::new("umount")
                .args(["-l", &mp.to_string_lossy()])
                .stderr(Stdio::null())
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

/// Runs `prog`, feeding `input` on stdin. Used for chpasswd, so `input` is never printed.
fn run_with_stdin(prog: &str, args: &[&str], input: &str) -> Result<(), String> {
    let mut child = Command::new(prog)
        .args(args)
        .stdin(Stdio::piped())
        .spawn()
        .map_err(|e| format!("failed to run '{}': {}", prog, e))?;
    if let Some(mut stdin) = child.stdin.take() {
        stdin
            .write_all(input.as_bytes())
            .map_err(|e| format!("failed writing to '{}': {}", prog, e))?;
    }
    let status = child
        .wait()
        .map_err(|e| format!("failed waiting for '{}': {}", prog, e))?;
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

fn copy_file(src: &Path, dst: &Path) -> Result<(), String> {
    fs::copy(src, dst).map(|_| ()).map_err(|e| {
        format!(
            "failed copying {} -> {}: {}",
            src.display(),
            dst.display(),
            e
        )
    })
}

fn mkdirs(dir: &Path) -> Result<(), String> {
    fs::create_dir_all(dir).map_err(|e| format!("failed creating {}: {}", dir.display(), e))
}

fn write_file(path: &Path, text: &str) -> Result<(), String> {
    fs::write(path, text).map_err(|e| format!("failed writing {}: {}", path.display(), e))
}

fn root_has_prog(root: &Path, prog: &str) -> bool {
    ["usr/sbin", "usr/bin", "sbin", "bin"]
        .iter()
        .any(|d| root.join(d).join(prog).is_file())
}

/// Whether the system mounted at `root` can install bootloader `name`.
pub fn bootloader_available(root: &Path, name: &str) -> bool {
    match name {
        "grub-efi" => root.join(GRUB_EFI_DIR).is_dir() && root_has_prog(root, "grub-install"),
        "systemd-boot" => {
            root.join(SYSTEMD_BOOT_EFI).is_file() && root_has_prog(root, "bootctl")
        }
        "sealboot" => root.join(SEALBOOT_EFI).is_file(),
        _ => false,
    }
}

/// Bootloaders the running (live) system can install onto a target disk.
pub fn available_bootloaders() -> Vec<&'static str> {
    BOOTLOADERS
        .iter()
        .copied()
        .filter(|b| bootloader_available(Path::new("/"), b))
        .collect()
}

fn lsblk_value(dev: &str, column: &str) -> Result<String, String> {
    capture_cmd("lsblk", &["-dno", column, dev])
        .map_err(|_| format!("cannot inspect {} with lsblk (is it a block device?)", dev))
}

/// Filesystem signature on `dev`, read from the device itself (empty when there is none).
fn probe_fstype(dev: &str) -> String {
    capture_cmd("blkid", &["-p", "-s", "TYPE", "-o", "value", dev])
        .or_else(|_| lsblk_value(dev, "FSTYPE"))
        .unwrap_or_default()
}

/// Refuses devices that are mounted, used as swap, or hold the Seal Linux boot media.
fn check_not_in_use(dev: &str) -> Result<(), String> {
    let mounts = capture_cmd("lsblk", &["-nr", "-o", "NAME,MOUNTPOINT", dev])?;
    for line in mounts.lines() {
        let mut cols = line.splitn(2, ' ');
        let name = cols.next().unwrap_or("");
        let mnt = cols.next().unwrap_or("").trim();
        if !mnt.is_empty() {
            return Err(format!(
                "{} is in use: /dev/{} is mounted at {} (unmount it first)",
                dev,
                name,
                mnt.replace("\\x20", " ")
            ));
        }
    }
    let labels = capture_cmd("lsblk", &["-nr", "-o", "NAME,LABEL", dev])?;
    for line in labels.lines() {
        let mut cols = line.splitn(2, ' ');
        let name = cols.next().unwrap_or("");
        if cols.next().unwrap_or("").trim() == "SEAL_LINUX" {
            return Err(format!(
                "{} holds the Seal Linux boot media (/dev/{} is labelled SEAL_LINUX); choose another disk",
                dev, name
            ));
        }
    }
    Ok(())
}

fn check_disk_target(dev: &str) -> Result<(), String> {
    let kind = lsblk_value(dev, "TYPE")?;
    if kind != "disk" {
        return Err(format!(
            "{} is not a whole disk (lsblk TYPE='{}'); use partition mode to install into one partition",
            dev, kind
        ));
    }
    check_not_in_use(dev)?;
    let rows = capture_cmd("lsblk", &["-nr", "-o", "NAME,SIZE,FSTYPE,LABEL", dev])?;
    let parts: Vec<&str> = rows.lines().skip(1).collect();
    if !parts.is_empty() {
        println!(
            "==> [sealinstall] Every partition on {} will be DESTROYED:",
            dev
        );
        for p in parts {
            println!("      /dev/{}", p.replace("\\x20", " "));
        }
    }
    Ok(())
}

fn check_partition_target(dev: &str) -> Result<(), String> {
    let kind = lsblk_value(dev, "TYPE")?;
    if kind != "part" {
        return Err(format!(
            "{} is not a partition (lsblk TYPE='{}')",
            dev, kind
        ));
    }
    check_not_in_use(dev)?;
    let fstype = probe_fstype(dev);
    if PROTECTED_FSTYPES
        .iter()
        .any(|p| p.eq_ignore_ascii_case(&fstype))
    {
        return Err(format!(
            "refusing to format {}: it holds a '{}' filesystem, which usually means Windows, an EFI \
             System Partition, or encrypted/pooled data. If you are sure it can be erased, wipe it \
             first with: wipefs -a {}",
            dev, fstype, dev
        ));
    }
    let ptype = lsblk_value(dev, "PARTTYPE")
        .unwrap_or_default()
        .to_ascii_lowercase();
    if let Some((_, what)) = PROTECTED_PART_TYPES.iter().find(|(guid, _)| *guid == ptype) {
        return Err(format!(
            "refusing to format {}: it is a {} partition",
            dev, what
        ));
    }
    if !fstype.is_empty() {
        println!(
            "==> [sealinstall] {} currently holds a {} filesystem; it will be erased.",
            dev, fstype
        );
    }
    Ok(())
}

fn check_efi_partition(dev: &str, format_efi: bool) -> Result<(), String> {
    let kind = lsblk_value(dev, "TYPE")?;
    if kind != "part" {
        return Err(format!(
            "EFI partition {} is not a partition (lsblk TYPE='{}')",
            dev, kind
        ));
    }
    if format_efi {
        check_not_in_use(dev)?;
    } else {
        let fstype = probe_fstype(dev);
        if fstype != "vfat" {
            return Err(format!(
                "{} is not a FAT32 EFI System Partition (found {}); choose the existing ESP or set format_efi=true",
                dev,
                if fstype.is_empty() {
                    "no filesystem"
                } else {
                    fstype.as_str()
                }
            ));
        }
    }
    Ok(())
}

/// Checks everything that can be checked before a single byte is written to a disk.
fn preflight(cfg: &InstallConfig, dry_run: bool) -> Result<(), String> {
    if dry_run {
        let what = match cfg.target_mode.as_str() {
            "erase-disk" => "whole disk",
            "partition" => "partition",
            _ => "regular file",
        };
        println!(
            "[dry-run] safety checks: target is a {}, not mounted, not the Seal Linux boot media{}",
            what,
            if cfg.target_mode == "partition" {
                ", not a Windows/EFI/encrypted partition"
            } else {
                ""
            }
        );
        println!(
            "[dry-run] check that bootloader '{}' can be installed from this system",
            cfg.bootloader
        );
        return Ok(());
    }

    check_is_root()?;
    if !cfg.has_password() {
        return Err(format!(
            "no password set for user '{}': choose [5] in the menu, or for --silent installs add \
             password_hash=<hash> to the config (generate one with: openssl passwd -6)",
            cfg.username
        ));
    }
    if !bootloader_available(Path::new("/"), &cfg.bootloader) {
        let avail = available_bootloaders();
        return Err(format!(
            "bootloader '{}' cannot be installed from this system (available: {}); choose another with [8]",
            cfg.bootloader,
            if avail.is_empty() {
                "none".to_string()
            } else {
                avail.join(", ")
            }
        ));
    }
    match cfg.target_mode.as_str() {
        "image" => {
            if cfg.target_path.starts_with("/dev/") {
                return Err(format!(
                    "image mode writes a disk image file, but {} is a device; use erase-disk or partition mode",
                    cfg.target_path
                ));
            }
        }
        "erase-disk" => check_disk_target(&cfg.target_path)?,
        "partition" => {
            check_partition_target(&cfg.target_path)?;
            check_efi_partition(&cfg.efi_partition, cfg.format_efi)?;
        }
        _ => {}
    }
    Ok(())
}

fn wait_for_dev(path: &str) -> Result<(), String> {
    for _ in 0..50 {
        if Path::new(path).exists() {
            return Ok(());
        }
        thread::sleep(Duration::from_millis(200));
    }
    Err(format!("device {} did not appear after partitioning", path))
}

/// Newest kernel in `<root>/boot` and the initramfs that belongs to it, as `/boot/...` paths.
fn find_kernel_in_boot(root: &Path) -> Option<(String, Option<String>)> {
    let mut names: Vec<String> = fs::read_dir(root.join("boot"))
        .ok()?
        .flatten()
        .filter(|e| e.path().is_file())
        .filter_map(|e| e.file_name().into_string().ok())
        .collect();
    names.sort();
    let kernel = names.iter().rev().find(|n| n.starts_with("vmlinuz"))?.clone();
    let version = kernel
        .trim_start_matches("vmlinuz")
        .trim_start_matches('-')
        .to_string();
    let matching = [
        format!("initrd.img-{}", version),
        format!("initramfs-{}.img", version),
        format!("initrd-{}.img", version),
    ];
    let initrd = names
        .iter()
        .find(|n| !version.is_empty() && matching.contains(n))
        .or_else(|| {
            names
                .iter()
                .find(|n| n.starts_with("initrd") || n.starts_with("initramfs"))
        })
        .map(|n| format!("/boot/{}", n));
    Some((format!("/boot/{}", kernel), initrd))
}

/// Removes every `[section]` block (case-insensitive) from INI-style text.
fn strip_ini_section(text: &str, section: &str) -> String {
    let mut out = String::new();
    let mut skipping = false;
    for line in text.lines() {
        let t = line.trim();
        if t.starts_with('[') && t.ends_with(']') {
            skipping = t[1..t.len() - 1].trim().eq_ignore_ascii_case(section);
        }
        if !skipping {
            out.push_str(line);
            out.push('\n');
        }
    }
    out
}

fn has_settings(text: &str) -> bool {
    text.lines().any(|l| {
        let t = l.trim();
        !t.is_empty() && !t.starts_with('#') && !t.starts_with(';')
    })
}

/// The live ISO logs straight into the desktop; an installed system must ask for a password.
fn disable_autologin(mount_root: &Path) {
    let mut files = vec![mount_root.join("etc/sddm.conf")];
    if let Ok(rd) = fs::read_dir(mount_root.join("etc/sddm.conf.d")) {
        files.extend(rd.flatten().map(|e| e.path()));
    }
    for f in files {
        let Ok(text) = fs::read_to_string(&f) else {
            continue;
        };
        if !text
            .lines()
            .any(|l| l.trim().eq_ignore_ascii_case("[autologin]"))
        {
            continue;
        }
        let stripped = strip_ini_section(&text, "Autologin");
        let res = if has_settings(&stripped) {
            fs::write(&f, stripped)
        } else {
            fs::remove_file(&f)
        };
        match res {
            Ok(()) => println!(
                "==> [sealinstall] Disabled live-session auto-login ({})",
                f.display()
            ),
            Err(e) => println!(
                "warning: could not disable auto-login in {}: {}",
                f.display(),
                e
            ),
        }
    }
}

fn user_exists(root: &Path, user: &str) -> bool {
    fs::read_to_string(root.join("etc/passwd"))
        .map(|t| t.lines().any(|l| l.split(':').next() == Some(user)))
        .unwrap_or(false)
}

fn set_password(mnt: &str, user: &str, cfg: &InstallConfig) -> Result<(), String> {
    match cfg.password.as_deref() {
        Some(pw) if !pw.is_empty() => {
            run_with_stdin("chroot", &[mnt, "chpasswd"], &format!("{}:{}\n", user, pw))
        }
        _ => run_with_stdin(
            "chroot",
            &[mnt, "chpasswd", "-e"],
            &format!("{}:{}\n", user, cfg.password_hash),
        ),
    }
}

fn write_sudoers(path: &Path, rule: &str) -> Result<(), String> {
    write_file(path, rule)?;
    run_step(false, "chmod", &["0440", &path.to_string_lossy()])
}

/// sudo on the installed system asks for the user's password (the live ISO did not).
fn configure_sudo(mount_root: &Path, cfg: &InstallConfig) -> Result<(), String> {
    let dir = mount_root.join("etc/sudoers.d");
    let _ = fs::remove_file(dir.join("10-seal-live"));
    let wheel = dir.join("10-seal-wheel");
    if wheel.is_file() {
        write_sudoers(&wheel, "%wheel ALL=(ALL:ALL) ALL\n")?;
    }
    let user_rule = dir.join("10-seal-user");
    if cfg.user_sudo {
        mkdirs(&dir)?;
        write_sudoers(&user_rule, &format!("{} ALL=(ALL:ALL) ALL\n", cfg.username))?;
    } else {
        let _ = fs::remove_file(&user_rule);
    }
    Ok(())
}

/// Turns a copy of the live system into a private install: the user's own account and
/// password, root locked (or sharing that password when the user has no sudo), and none
/// of the live session's auto-login or passwordless sudo.
fn secure_accounts(mount_root: &Path, mnt: &str, cfg: &InstallConfig) -> Result<(), String> {
    let u = cfg.username.as_str();

    if u != LIVE_USER && user_exists(mount_root, LIVE_USER) {
        if run_step(false, "chroot", &[mnt, "userdel", "-r", LIVE_USER]).is_err() {
            println!("warning: could not fully remove the live user '{}'", LIVE_USER);
        }
    }

    let groups = if cfg.user_sudo {
        "wheel sudo audio video input netdev lpadmin"
    } else {
        "audio video input netdev lpadmin"
    };
    let mut user_cmd = format!(
        "id -u {u} >/dev/null 2>&1 || useradd -m -s /bin/bash {u}; \
         for g in {groups}; do getent group $g >/dev/null 2>&1 && usermod -aG $g {u}; done; true",
        u = u,
        groups = groups
    );
    if !cfg.user_sudo {
        user_cmd.push_str(&format!(
            "; for g in wheel sudo; do gpasswd -d {u} $g >/dev/null 2>&1; done; true",
            u = u
        ));
    }
    run_step(false, "chroot", &[mnt, "/bin/sh", "-c", &user_cmd])?;

    set_password(mnt, u, cfg)?;
    if cfg.user_sudo {
        run_step(false, "chroot", &[mnt, "passwd", "-l", "root"])
            .or_else(|_| run_step(false, "chroot", &[mnt, "usermod", "-L", "root"]))?;
    } else {
        set_password(mnt, "root", cfg)?;
    }

    configure_sudo(mount_root, cfg)?;
    disable_autologin(mount_root);

    let _ = fs::remove_file(
        mount_root
            .join("home")
            .join(LIVE_USER)
            .join("Desktop/sealinstall.desktop"),
    );
    if cfg.init_system == "systemd" {
        // An empty machine-id makes systemd generate a unique one on first boot instead of
        // every install sharing the live image's ID.
        let mid = mount_root.join("etc/machine-id");
        if mid.is_file() {
            let _ = fs::write(&mid, "");
        }
    }
    Ok(())
}

/// Adds a UEFI boot entry for `loader` (an ESP path such as `\EFI\SealBoot\x.efi`).
fn register_uefi_entry(efi_part: &str, loader: &str, label: &str) -> bool {
    let Some(name) = Path::new(efi_part).file_name().and_then(|n| n.to_str()) else {
        return false;
    };
    let Ok(partn) = fs::read_to_string(format!("/sys/class/block/{}/partition", name)) else {
        return false;
    };
    let Ok(disk) = capture_cmd("lsblk", &["-dno", "PKNAME", efi_part]) else {
        return false;
    };
    if disk.is_empty() {
        return false;
    }
    Command::new("efibootmgr")
        .args([
            "--create",
            "--disk",
            &format!("/dev/{}", disk),
            "--part",
            partn.trim(),
            "--label",
            label,
            "--loader",
            loader,
        ])
        .stdout(Stdio::null())
        .status()
        .map(|s| s.success())
        .unwrap_or(false)
}

/// What the bootloader installers need to know about the freshly installed system.
struct BootTarget<'a> {
    cfg: &'a InstallConfig,
    mount_root: &'a Path,
    mnt: &'a str,
    efi_part: &'a str,
    efi_uuid: &'a str,
    root_uuid: &'a str,
    kernel: &'a str,
    initrd: Option<&'a str>,
    kernel_opts: String,
    has_windows: bool,
}

impl BootTarget<'_> {
    fn in_root(&self, abs: &str) -> PathBuf {
        self.mount_root.join(abs.trim_start_matches('/'))
    }
}

fn install_sealboot(t: &BootTarget) -> Result<(), String> {
    let esp = t.mount_root.join("boot/efi");
    let sb_dir = esp.join("EFI/SealBoot");
    mkdirs(&sb_dir)?;

    // sealboot starts the kernel through the Linux EFI stub, so both files live on the ESP.
    copy_file(&t.in_root(t.kernel), &esp.join("vmlinuz"))?;
    let mut initrd_opt = String::new();
    if let Some(initrd) = t.initrd {
        copy_file(&t.in_root(initrd), &esp.join("initrd.img"))?;
        initrd_opt = " initrd=\\initrd.img".to_string();
    }

    let in_target = t.mount_root.join(SEALBOOT_EFI);
    let src = if in_target.is_file() {
        in_target
    } else {
        Path::new("/").join(SEALBOOT_EFI)
    };
    copy_file(&src, &sb_dir.join("sealbootx64.efi"))?;
    if t.cfg.target_mode != "partition" {
        let fallback = esp.join("EFI/BOOT");
        mkdirs(&fallback)?;
        copy_file(&src, &fallback.join("BOOTX64.EFI"))?;
    }

    let mut conf = format!(
        "# SealBoot UEFI configuration (generated by sealinstall)\n\
         timeout=5\n\n\
         [entry]\n\
         title=Seal Linux 0.1.0 ({profile})\n\
         path=\\vmlinuz\n\
         options={opts}{initrd} quiet\n\n\
         [entry]\n\
         title=Seal Linux 0.1.0 (Recovery Console)\n\
         path=\\vmlinuz\n\
         options={opts}{initrd}\n",
        profile = t.cfg.profile,
        opts = t.kernel_opts,
        initrd = initrd_opt
    );
    if t.has_windows {
        conf.push_str(
            "\n[entry]\ntitle=Windows Boot Manager\npath=\\EFI\\Microsoft\\Boot\\bootmgfw.efi\noptions=\n",
        );
    }
    write_file(&sb_dir.join("sealboot.conf"), &conf)?;

    if t.cfg.target_mode == "partition"
        && !register_uefi_entry(t.efi_part, "\\EFI\\SealBoot\\sealbootx64.efi", "Seal Linux")
    {
        println!("warning: no 'Seal Linux' UEFI boot entry was created (efibootmgr missing or EFI variables unavailable).");
        println!("         Add \\EFI\\SealBoot\\sealbootx64.efi as a boot option in your firmware setup.");
    }
    Ok(())
}

fn grub_install(t: &BootTarget, in_target: bool, extra: &[&str]) -> Result<(), String> {
    let (esp, boot) = if in_target {
        ("/boot/efi".to_string(), "/boot".to_string())
    } else {
        (format!("{}/boot/efi", t.mnt), format!("{}/boot", t.mnt))
    };
    let esp_arg = format!("--efi-directory={}", esp);
    let boot_arg = format!("--boot-directory={}", boot);
    let mut args: Vec<&str> = vec!["--target=x86_64-efi", &esp_arg, &boot_arg];
    args.extend_from_slice(extra);
    if in_target {
        let mut full = vec![t.mnt, "grub-install"];
        full.extend(args);
        run_step(false, "chroot", &full)
    } else {
        run_step(false, "grub-install", &args)
    }
}

fn install_grub(t: &BootTarget) -> Result<(), String> {
    let initrd_line = t
        .initrd
        .map(|p| format!("    initrd {}\n", p))
        .unwrap_or_default();
    let mut grub_cfg = format!(
        "set default=0\nset timeout=5\n\n\
         menuentry \"Seal Linux 0.1.0 ({profile})\" {{\n\
         \x20   search --no-floppy --fs-uuid --set=root {ruuid}\n\
         \x20   linux {kernel} {opts} quiet\n\
         {initrd}}}\n\n\
         menuentry \"Seal Linux 0.1.0 (Recovery Console)\" {{\n\
         \x20   search --no-floppy --fs-uuid --set=root {ruuid}\n\
         \x20   linux {kernel} {opts}\n\
         {initrd}}}\n",
        profile = t.cfg.profile,
        ruuid = t.root_uuid,
        kernel = t.kernel,
        opts = t.kernel_opts,
        initrd = initrd_line
    );
    if t.has_windows {
        grub_cfg.push_str(&format!(
            "\nmenuentry \"Windows Boot Manager\" {{\n\
             \x20   insmod chain\n\
             \x20   search --no-floppy --fs-uuid --set=root {}\n\
             \x20   chainloader /EFI/Microsoft/Boot/bootmgfw.efi\n\
             }}\n",
            t.efi_uuid
        ));
    }
    mkdirs(&t.mount_root.join("boot/grub"))?;
    write_file(&t.mount_root.join("boot/grub/grub.cfg"), &grub_cfg)?;

    // LFS builds GRUB for BIOS only. When the new system has no UEFI GRUB modules, the
    // live system's own grub-install writes the bootloader instead.
    let in_target = bootloader_available(t.mount_root, "grub-efi");
    if t.cfg.target_mode == "partition" {
        // Dual-boot: install under \EFI\SealLinux and never touch \EFI\Microsoft or \EFI\BOOT.
        if grub_install(t, in_target, &["--bootloader-id=SealLinux"]).is_err() {
            grub_install(t, in_target, &["--bootloader-id=SealLinux", "--no-nvram"])?;
            println!("warning: GRUB is in \\EFI\\SealLinux\\grubx64.efi but no UEFI boot entry was created.");
            println!("         Add it as a boot option in your firmware setup.");
        }
    } else {
        grub_install(t, in_target, &["--removable", "--no-nvram"])?;
    }
    Ok(())
}

fn bootctl_install(t: &BootTarget, in_target: bool, no_variables: bool) -> Result<(), String> {
    let esp_arg = if in_target {
        "--esp-path=/boot/efi".to_string()
    } else {
        format!("--esp-path={}/boot/efi", t.mnt)
    };
    let mut args: Vec<&str> = vec![&esp_arg];
    if no_variables {
        args.push("--no-variables");
    }
    args.push("install");
    if in_target {
        let mut full = vec![t.mnt, "bootctl"];
        full.extend(args);
        run_step(false, "chroot", &full)
    } else {
        run_step(false, "bootctl", &args)
    }
}

fn install_systemd_boot(t: &BootTarget) -> Result<(), String> {
    let esp = t.mount_root.join("boot/efi");
    let seal_dir = esp.join("seal");
    mkdirs(&seal_dir)?;
    mkdirs(&esp.join("loader/entries"))?;

    // systemd-boot can only read files on the ESP, so the kernel and initramfs go there.
    copy_file(&t.in_root(t.kernel), &seal_dir.join("vmlinuz"))?;
    let mut entry = String::from("title   Seal Linux 0.1.0\nlinux   /seal/vmlinuz\n");
    if let Some(initrd) = t.initrd {
        copy_file(&t.in_root(initrd), &seal_dir.join("initrd.img"))?;
        entry.push_str("initrd  /seal/initrd.img\n");
    }
    entry.push_str(&format!("options {} quiet\n", t.kernel_opts));
    write_file(&esp.join("loader/entries/seal.conf"), &entry)?;
    write_file(&esp.join("loader/loader.conf"), "default seal.conf\ntimeout 5\n")?;

    let in_target = bootloader_available(t.mount_root, "systemd-boot");
    if bootctl_install(t, in_target, false).is_err() {
        bootctl_install(t, in_target, true)?;
        if t.cfg.target_mode == "partition" {
            println!("warning: systemd-boot is installed but no UEFI boot entry was created.");
            println!("         Add \\EFI\\systemd\\systemd-bootx64.efi as a boot option in your firmware setup.");
        }
    }
    Ok(())
}

pub fn run_install(cfg: &InstallConfig, dry_run: bool) -> Result<(), String> {
    cfg.validate()?;

    let mount_root = PathBuf::from("/mnt/seal-install");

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

    // 0. Refuse unsafe targets and missing prerequisites before any disk is touched.
    preflight(cfg, dry_run)?;

    let mut guard = InstallGuard {
        mount_root: mount_root.clone(),
        loop_dev: None,
        dry_run,
    };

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
            let _ = run_step(dry_run, "udevadm", &["settle"]);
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
    if !dry_run {
        wait_for_dev(&efi_part)?;
        wait_for_dev(&root_part)?;
    }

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

    // 5. Identify the new partitions. The kernel line uses root=PARTUUID=, which the kernel
    //    resolves by itself; root=UUID= only works when an initramfs is present (LFS has none).
    let (efi_uuid, root_uuid, root_partuuid) = if dry_run {
        (
            "DRYRUN-EFI-UUID".to_string(),
            "DRYRUN-ROOT-UUID".to_string(),
            "DRYRUN-ROOT-PARTUUID".to_string(),
        )
    } else {
        (
            capture_cmd("blkid", &["-s", "UUID", "-o", "value", &efi_part])?,
            capture_cmd("blkid", &["-s", "UUID", "-o", "value", &root_part])?,
            capture_cmd("blkid", &["-s", "PARTUUID", "-o", "value", &root_part])?,
        )
    };
    if !dry_run && root_partuuid.is_empty() {
        return Err(format!("could not read the PARTUUID of {}", root_part));
    }
    let kernel_opts = format!("root=PARTUUID={} rootwait rw", root_partuuid);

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
        println!(
            "[dry-run] set the password for {}, {}, remove the live session's auto-login and passwordless sudo",
            cfg.username,
            if cfg.user_sudo {
                "lock root (admin via sudo)"
            } else {
                "give root the same password"
            }
        );
        println!("[dry-run] kernel command line: {}", kernel_opts);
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

    let (kernel, initrd) = find_kernel_in_boot(&mount_root).ok_or_else(|| {
        format!(
            "no kernel found in {}/boot (expected /boot/vmlinuz-*); the installed system could not boot",
            mnt_str
        )
    })?;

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

    write_file(&mount_root.join("etc/fstab"), &fstab)?;
    write_file(&mount_root.join("etc/hostname"), &format!("{}\n", cfg.hostname))?;
    write_file(
        &mount_root.join("etc/hosts"),
        &format!(
            "127.0.0.1 localhost\n127.0.1.1 {}\n::1 localhost\n",
            cfg.hostname
        ),
    )?;
    write_file(
        &mount_root.join("etc/locale.conf"),
        &format!("LANG={}\n", cfg.locale),
    )?;
    cfg.without_secrets()
        .save(&mount_root.join("etc/sealinstall/installed.conf"))?;

    // Lightweight zram swap configuration
    if cfg.swap_mode == "zram" {
        let _ = fs::create_dir_all(mount_root.join("etc/systemd"));
        let _ = fs::write(
            mount_root.join("etc/systemd/zram-generator.conf"),
            "[zram0]\nzram-size = min(ram / 2, 4096)\ncompression-algorithm = zstd\n",
        );
    }

    // Virtual filesystems for the chroot steps. /sys is bound recursively so efivarfs is
    // visible and grub-install / bootctl can create UEFI boot entries.
    run_step(false, "mount", &["--bind", "/dev", &format!("{}/dev", mnt_str)])?;
    run_step(false, "mount", &["-t", "proc", "proc", &format!("{}/proc", mnt_str)])?;
    run_step(false, "mount", &["--rbind", "/sys", &format!("{}/sys", mnt_str)])?;
    run_step(false, "mount", &["-t", "tmpfs", "tmpfs", &format!("{}/run", mnt_str)])?;

    // Timezone
    let tz_target = format!("/usr/share/zoneinfo/{}", cfg.timezone);
    if !mount_root.join(tz_target.trim_start_matches('/')).exists() {
        println!("warning: timezone '{}' not found in the new system", cfg.timezone);
    }
    let _ = run_step(
        false,
        "chroot",
        &[&mnt_str, "ln", "-sf", &tz_target, "/etc/localtime"],
    );

    // Accounts: the user's own password, no live auto-login, no passwordless sudo.
    secure_accounts(&mount_root, &mnt_str, cfg)?;

    // Profile toggle (if minimal-console, disable SDDM so system boots ultra-lean)
    if cfg.profile == "minimal-console" && cfg.init_system == "systemd" {
        let _ = run_step(false, "chroot", &[&mnt_str, "systemctl", "disable", "sddm"]);
    }

    // Bootloader (dual-boot partition mode never overwrites the Windows Boot Manager)
    let has_windows = mount_root
        .join("boot/efi/EFI/Microsoft/Boot/bootmgfw.efi")
        .is_file();
    let target = BootTarget {
        cfg,
        mount_root: &mount_root,
        mnt: &mnt_str,
        efi_part: &efi_part,
        efi_uuid: &efi_uuid,
        root_uuid: &root_uuid,
        kernel: &kernel,
        initrd: initrd.as_deref(),
        kernel_opts,
        has_windows,
    };
    match cfg.bootloader.as_str() {
        "sealboot" => install_sealboot(&target)?,
        "systemd-boot" => install_systemd_boot(&target)?,
        _ => install_grub(&target)?,
    }

    let _ = run_step(false, "sync", &[]);
    drop(guard);

    println!("==> [sealinstall] Seal Linux installation completed successfully!");
    println!(
        "    Log in as '{}' with the password you chose.",
        cfg.username
    );
    if has_windows {
        println!("    Detected Windows Boot Manager and added it to the boot menu.");
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn part_path_handles_nvme_and_sata() {
        assert_eq!(part_path("/dev/sda", 1), "/dev/sda1");
        assert_eq!(part_path("/dev/nvme0n1", 2), "/dev/nvme0n1p2");
        assert_eq!(part_path("/dev/loop3", 1), "/dev/loop3p1");
        assert_eq!(part_path("/dev/mmcblk0", 2), "/dev/mmcblk0p2");
    }

    #[test]
    fn strip_ini_section_removes_only_autologin() {
        let text = "[Autologin]\nUser=seal\nSession=plasma\n\n[Theme]\nCurrent=breeze\n";
        let out = strip_ini_section(text, "Autologin");
        assert!(!out.contains("User=seal"));
        assert!(out.contains("[Theme]"));
        assert!(out.contains("Current=breeze"));
        assert!(has_settings(&out));
    }

    #[test]
    fn strip_ini_section_leaves_empty_file_without_settings() {
        let out = strip_ini_section("[Autologin]\nUser=seal\nSession=plasma\n", "autologin");
        assert!(!has_settings(&out));
    }

    #[test]
    fn find_kernel_prefers_matching_initrd() {
        let dir = std::env::temp_dir().join(format!("sealinstall-test-{}", std::process::id()));
        let boot = dir.join("boot");
        fs::create_dir_all(&boot).unwrap();
        for f in [
            "vmlinuz-6.12.9-amd64",
            "initrd.img-6.12.9-amd64",
            "initrd.img-6.1.0-old",
            "config-6.12.9-amd64",
        ] {
            fs::write(boot.join(f), b"x").unwrap();
        }
        let (k, i) = find_kernel_in_boot(&dir).unwrap();
        assert_eq!(k, "/boot/vmlinuz-6.12.9-amd64");
        assert_eq!(i.as_deref(), Some("/boot/initrd.img-6.12.9-amd64"));
        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn find_kernel_without_initrd() {
        let dir = std::env::temp_dir().join(format!("sealinstall-test2-{}", std::process::id()));
        let boot = dir.join("boot");
        fs::create_dir_all(&boot).unwrap();
        fs::write(boot.join("vmlinuz-6.18.1-seal"), b"x").unwrap();
        let (k, i) = find_kernel_in_boot(&dir).unwrap();
        assert_eq!(k, "/boot/vmlinuz-6.18.1-seal");
        assert!(i.is_none());
        fs::remove_dir_all(&dir).unwrap();
        assert!(find_kernel_in_boot(&dir).is_none());
    }
}
