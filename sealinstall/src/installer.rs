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
    if dev.chars().last().is_some_and(|c| c.is_ascii_digit()) {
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
        "systemd-boot" => root.join(SYSTEMD_BOOT_EFI).is_file() && root_has_prog(root, "bootctl"),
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
            if !uefi_booted() {
                return Err(
                    "installing next to Windows (partition mode) needs the computer started in UEFI \
                     mode; restart, pick the UEFI entry of the USB stick in the boot menu, or use \
                     erase-disk"
                        .into(),
                );
            }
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
    // Version order, so vmlinuz-6.12.10 counts as newer than vmlinuz-6.12.9.
    names.sort_by(|a, b| version_cmp(a, b));
    let kernel = names
        .iter()
        .rev()
        .find(|n| n.starts_with("vmlinuz"))?
        .clone();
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

/// Compares file names the way `sort -V` does: runs of digits compare as numbers.
fn version_cmp(a: &str, b: &str) -> std::cmp::Ordering {
    use std::cmp::Ordering;
    let (mut x, mut y) = (a.as_bytes(), b.as_bytes());
    loop {
        match (x.first(), y.first()) {
            (None, None) => return Ordering::Equal,
            (None, Some(_)) => return Ordering::Less,
            (Some(_), None) => return Ordering::Greater,
            (Some(c), Some(d)) if c.is_ascii_digit() && d.is_ascii_digit() => {
                let nx = x.iter().take_while(|c| c.is_ascii_digit()).count();
                let ny = y.iter().take_while(|c| c.is_ascii_digit()).count();
                // Strip leading zeros, then the longer number is bigger, else compare digits.
                let dx = &x[..nx];
                let dy = &y[..ny];
                let tx = &dx[dx.iter().take_while(|c| **c == b'0').count()..];
                let ty = &dy[dy.iter().take_while(|c| **c == b'0').count()..];
                let ord = tx.len().cmp(&ty.len()).then_with(|| tx.cmp(ty));
                if ord != Ordering::Equal {
                    return ord;
                }
                x = &x[nx..];
                y = &y[ny..];
            }
            (Some(c), Some(d)) => {
                if c != d {
                    return c.cmp(d);
                }
                x = &x[1..];
                y = &y[1..];
            }
        }
    }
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

    if u != LIVE_USER
        && user_exists(mount_root, LIVE_USER)
        && run_step(false, "chroot", &[mnt, "userdel", "-r", LIVE_USER]).is_err()
    {
        println!(
            "warning: could not fully remove the live user '{}'",
            LIVE_USER
        );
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
    // The installer ISO's root auto-login and welcome banner, the live desktop's shortcuts.
    for live_file in [
        "etc/systemd/system/getty@tty1.service.d/seal-live-autologin.conf",
        "etc/systemd/system/serial-getty@ttyS0.service.d/seal-live-autologin.conf",
        "etc/profile.d/seal-live.sh",
        "usr/share/applications/sealinstall.desktop",
        "etc/polkit-1/rules.d/49-seal-live.rules",
    ] {
        let p = mount_root.join(live_file);
        if p.exists() && fs::remove_file(&p).is_ok() {
            println!("==> [sealinstall] Removed live-session file /{}", live_file);
        }
    }
    for dir in [
        "etc/systemd/system/getty@tty1.service.d",
        "etc/systemd/system/serial-getty@ttyS0.service.d",
    ] {
        let _ = fs::remove_dir(mount_root.join(dir));
    }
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
    write_file(
        &esp.join("loader/loader.conf"),
        "default seal.conf\ntimeout 5\n",
    )?;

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
    stage(1, "Preparing the disk");
    // Whole-disk installs get a BIOS boot partition too, so the disk boots on BIOS and UEFI.
    let mut bios_disk: Option<String> = None;
    let (efi_part, root_part, should_format_efi) = match cfg.target_mode.as_str() {
        "image" => {
            run_step(
                dry_run,
                "truncate",
                &["-s", &cfg.image_size, &cfg.target_path],
            )?;
            make_gpt_layout(dry_run, &cfg.target_path, &cfg.filesystem)?;

            let ldev = if dry_run {
                println!(
                    "[dry-run] losetup --find --show --partscan {}",
                    cfg.target_path
                );
                "/dev/loop0".to_string()
            } else {
                let d = capture_cmd(
                    "losetup",
                    &["--find", "--show", "--partscan", &cfg.target_path],
                )?;
                guard.loop_dev = Some(d.clone());
                d
            };
            bios_disk = Some(ldev.clone());
            (part_path(&ldev, 2), part_path(&ldev, 3), true)
        }
        "erase-disk" => {
            // Old RAID/LVM/filesystem signatures would confuse the kernel and the new system.
            let _ = run_step(dry_run, "wipefs", &["-a", &cfg.target_path]);
            make_gpt_layout(dry_run, &cfg.target_path, &cfg.filesystem)?;
            let _ = run_step(dry_run, "partprobe", &[&cfg.target_path]);
            let _ = run_step(dry_run, "udevadm", &["settle"]);
            bios_disk = Some(cfg.target_path.clone());
            (
                part_path(&cfg.target_path, 2),
                part_path(&cfg.target_path, 3),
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
        println!(
            "[dry-run] mkdir -p {} && mount {} {}",
            mnt_str, root_part, mnt_str
        );
        println!(
            "[dry-run] mkdir -p {} && mount {} {}",
            efi_mnt_str, efi_part, efi_mnt_str
        );
    } else {
        fs::create_dir_all(&mount_root).map_err(|e| format!("mkdir {}: {}", mnt_str, e))?;
        run_step(false, "mount", &[&root_part, &mnt_str])?;
        fs::create_dir_all(&efi_mnt).map_err(|e| format!("mkdir {}: {}", efi_mnt_str, e))?;
        run_step(false, "mount", &[&efi_part, &efi_mnt_str])?;
    }

    // 4. Populate rootfs
    stage(2, "Copying the Seal Linux base system to the disk");
    if cfg.install_source == "live-clone" || cfg.install_source == "netinstall" {
        println!("==> [sealinstall] Deploying Seal Linux rootfs from live environment...");
        run_step(
            dry_run,
            "rsync",
            &[
                "-aHAX",
                "--numeric-ids",
                "--info=progress2",
                "--exclude=/dev/*",
                "--exclude=/proc/*",
                "--exclude=/sys/*",
                "--exclude=/run/*",
                "--exclude=/tmp/*",
                "--exclude=/mnt/*",
                "--exclude=/media/*",
                "--exclude=/lib/live/*",
                "--exclude=/usr/lib/live/*",
                "--exclude=/cdrom/*",
                "--exclude=/swapfile",
                "--exclude=/var/log/journal/*",
                "--exclude=/var/cache/apt/archives/*.deb",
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
    stage(
        3,
        "Setting up your account, computer name, time zone and keyboard",
    );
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
        run_step(
            dry_run,
            "fallocate",
            &["-l", "4G", &format!("{}/swapfile", mnt_str)],
        )?;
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
        println!(
            "[dry-run] keyboard layout {} (console + desktop), locale {}",
            cfg.keyboard, cfg.locale
        );
        if cfg.install_source == "netinstall" {
            println!(
                "[dry-run] chroot seal-setup-desktop --profile {}{}{}: KDE Plasma, Seal Store (Flatpak + Flathub + Discover){}{}",
                cfg.profile,
                if cfg.install_chrome { "" } else { " --no-chrome" },
                if cfg.install_windows { "" } else { " --no-windows" },
                if cfg.install_chrome { ", Google Chrome" } else { "" },
                if cfg.install_windows { ", Windows support + LiberNT DLLs" } else { "" }
            );
        }
        if !cfg.windows_dlls_from.is_empty() {
            println!(
                "[dry-run] copy the Windows DLLs from {} into /home/{}/.local/share/peloader/drive_c",
                cfg.windows_dlls_from, cfg.username
            );
        }
        if let Some(d) = &bios_disk {
            println!("[dry-run] grub-install --target=i386-pc {} (BIOS) + --target=x86_64-efi --removable (UEFI), update-grub", d);
        }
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
    write_file(
        &mount_root.join("etc/hostname"),
        &format!("{}\n", cfg.hostname),
    )?;
    write_file(
        &mount_root.join("etc/hosts"),
        &format!(
            "127.0.0.1 localhost\n127.0.1.1 {}\n::1 localhost\n",
            cfg.hostname
        ),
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
    // --rbind so /dev/pts (terminals for apt and package scripts) is there too.
    run_step(
        false,
        "mount",
        &["--rbind", "/dev", &format!("{}/dev", mnt_str)],
    )?;
    run_step(
        false,
        "mount",
        &["-t", "proc", "proc", &format!("{}/proc", mnt_str)],
    )?;
    run_step(
        false,
        "mount",
        &["--rbind", "/sys", &format!("{}/sys", mnt_str)],
    )?;
    run_step(
        false,
        "mount",
        &["-t", "tmpfs", "tmpfs", &format!("{}/run", mnt_str)],
    )?;

    // Timezone
    let tz_target = format!("/usr/share/zoneinfo/{}", cfg.timezone);
    if !mount_root.join(tz_target.trim_start_matches('/')).exists() {
        println!(
            "warning: timezone '{}' not found in the new system",
            cfg.timezone
        );
    }
    let _ = run_step(
        false,
        "chroot",
        &[&mnt_str, "ln", "-sf", &tz_target, "/etc/localtime"],
    );

    // Accounts: the user's own password, no live auto-login, no passwordless sudo.
    secure_accounts(&mount_root, &mnt_str, cfg)?;
    configure_keyboard(&mount_root, cfg);

    let mut warnings: Vec<String> = Vec::new();
    let debian = is_debian_target(&mount_root);

    // Download the desktop: KDE Plasma, Seal Store (Flatpak + Flathub + Discover), Chrome,
    // Windows support. A failure here (no internet) still leaves a bootable console system.
    if cfg.install_source == "netinstall" {
        stage(
            4,
            "Downloading KDE Plasma, the Seal Store, Chrome and Windows support",
        );
        if debian {
            if let Err(e) = run_desktop_setup(&mount_root, &mnt_str, cfg, bios_disk.as_deref()) {
                warnings.push(format!(
                    "the desktop download did not finish ({}). After restarting, log in and run: sudo seal-setup-desktop",
                    e
                ));
            }
        } else {
            warnings.push(
                "netinstall needs a Debian-based Seal ISO; the desktop was not downloaded".into(),
            );
        }
    } else {
        stage(
            4,
            "Desktop download skipped (live-clone copies the running system as it is)",
        );
    }
    configure_locale(&mount_root, &mnt_str, cfg, &mut warnings);

    stage(5, "Windows program support");
    if !cfg.windows_dlls_from.is_empty() {
        if let Err(e) = import_windows_dlls(&mount_root, &mnt_str, cfg) {
            warnings.push(format!(
                "copying the Windows DLLs failed ({}); later run: seal-store windows import",
                e
            ));
        }
    } else {
        println!("    No Windows installation to copy DLLs from (seal-store windows import does it later).");
    }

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
    stage(6, "Installing the boot loader");
    match cfg.bootloader.as_str() {
        "sealboot" => install_sealboot(&target)?,
        "systemd-boot" => install_systemd_boot(&target)?,
        _ if debian => install_grub_debian(&target, bios_disk.as_deref(), &mut warnings)?,
        _ => install_grub(&target)?,
    }

    stage(7, "Finishing");
    let log_src = Path::new("/var/log/sealinstall.log");
    if log_src.is_file() {
        let _ = fs::copy(log_src, mount_root.join("var/log/sealinstall.log"));
    }
    let _ = run_step(false, "sync", &[]);
    drop(guard);

    println!();
    println!("==> [sealinstall] Seal Linux installation completed successfully!");
    println!(
        "    Log in as '{}' with the password you chose.",
        cfg.username
    );
    if has_windows {
        println!("    Detected Windows Boot Manager and added it to the boot menu.");
    }
    if !warnings.is_empty() {
        println!();
        println!("    Things to finish after restarting:");
        for w in &warnings {
            println!("      - {}", w);
        }
    }
    Ok(())
}

const STAGES: u32 = 7;

fn stage(n: u32, msg: &str) {
    println!();
    println!("\x1b[1;36m==> [{}/{}] {}\x1b[0m", n, STAGES, msg);
}

/// GPT layout for whole-disk installs:
///   1  1 MiB   BIOS boot (GRUB core image for BIOS/legacy computers)
///   2  512 MiB EFI System Partition (UEFI computers)
///   3  rest    Seal Linux root
fn make_gpt_layout(dry_run: bool, dev: &str, fs_type: &str) -> Result<(), String> {
    run_step(dry_run, "parted", &["-s", dev, "mklabel", "gpt"])?;
    run_step(
        dry_run,
        "parted",
        &["-s", dev, "mkpart", "BIOSBOOT", "1MiB", "2MiB"],
    )?;
    run_step(
        dry_run,
        "parted",
        &["-s", dev, "set", "1", "bios_grub", "on"],
    )?;
    run_step(
        dry_run,
        "parted",
        &["-s", dev, "mkpart", "ESP", "fat32", "2MiB", "514MiB"],
    )?;
    run_step(dry_run, "parted", &["-s", dev, "set", "2", "esp", "on"])?;
    run_step(
        dry_run,
        "parted",
        &["-s", dev, "mkpart", "SEALROOT", fs_type, "514MiB", "100%"],
    )?;
    Ok(())
}

/// Whether this live system was started through UEFI (as opposed to BIOS / CSM).
pub fn uefi_booted() -> bool {
    Path::new("/sys/firmware/efi").is_dir()
}

/// A Debian-based Seal system (live ISO copy) as opposed to an LFS build.
fn is_debian_target(root: &Path) -> bool {
    root.join("usr/bin/apt-get").is_file() && root.join("usr/bin/dpkg").is_file()
}

/// Stable /dev/disk/by-id name for `disk`, so GRUB updates find it even if /dev/sdX changes.
fn disk_by_id(disk: &str) -> String {
    let Ok(target) = fs::canonicalize(disk) else {
        return disk.to_string();
    };
    let mut best: Option<String> = None;
    if let Ok(rd) = fs::read_dir("/dev/disk/by-id") {
        let mut names: Vec<PathBuf> = rd.flatten().map(|e| e.path()).collect();
        names.sort();
        for p in names {
            let name = p
                .file_name()
                .and_then(|n| n.to_str())
                .unwrap_or("")
                .to_string();
            if name.contains("-part") {
                continue;
            }
            if fs::canonicalize(&p).ok().as_deref() == Some(target.as_path()) {
                let preferred = !name.starts_with("wwn-") && !name.starts_with("nvme-eui");
                if best.is_none() || preferred {
                    best = Some(p.to_string_lossy().into_owned());
                    if preferred {
                        break;
                    }
                }
            }
        }
    }
    best.unwrap_or_else(|| disk.to_string())
}

/// Name resolution inside the chroot: the live system's resolv.conf may point into /run.
fn copy_resolv_conf(mount_root: &Path) {
    let Ok(text) = fs::read_to_string("/etc/resolv.conf") else {
        return;
    };
    let dst = mount_root.join("etc/resolv.conf");
    if fs::symlink_metadata(&dst)
        .map(|m| m.file_type().is_symlink())
        .unwrap_or(false)
    {
        let _ = fs::remove_file(&dst);
    }
    let _ = fs::write(&dst, text);
}

/// Runs seal-setup-desktop inside the new system: KDE Plasma, Seal Store, Chrome, Windows.
fn run_desktop_setup(
    mount_root: &Path,
    mnt: &str,
    cfg: &InstallConfig,
    bios_disk: Option<&str>,
) -> Result<(), String> {
    let script = mount_root.join("usr/bin/seal-setup-desktop");
    if !script.is_file() {
        return Err("seal-setup-desktop is missing from this ISO".into());
    }
    copy_resolv_conf(mount_root);
    let grub_disk = bios_disk.map(disk_by_id);
    let mut args: Vec<&str> = vec![
        mnt,
        "/usr/bin/seal-setup-desktop",
        "--profile",
        &cfg.profile,
        "--user",
        &cfg.username,
    ];
    if !cfg.install_chrome {
        args.push("--no-chrome");
    }
    if !cfg.install_windows {
        args.push("--no-windows");
    }
    if let Some(ref d) = grub_disk {
        args.push("--grub-disk");
        args.push(d);
    }
    run_step(false, "chroot", &args)
}

/// Keyboard layout for the text console and the desktop (X11 and Wayland read the same file).
fn configure_keyboard(mount_root: &Path, cfg: &InstallConfig) {
    let k = cfg.keyboard.as_str();
    let _ = fs::create_dir_all(mount_root.join("etc/default"));
    let _ = fs::write(
        mount_root.join("etc/default/keyboard"),
        format!(
            "XKBMODEL=\"pc105\"\nXKBLAYOUT=\"{}\"\nXKBVARIANT=\"\"\nXKBOPTIONS=\"\"\nBACKSPACE=\"guess\"\n",
            k
        ),
    );
    let _ = fs::write(
        mount_root.join("etc/vconsole.conf"),
        format!("KEYMAP={}\n", k),
    );
    let xorg = mount_root.join("etc/X11/xorg.conf.d");
    if fs::create_dir_all(&xorg).is_ok() {
        let _ = fs::write(
            xorg.join("00-keyboard.conf"),
            format!(
                "Section \"InputClass\"\n    Identifier \"system-keyboard\"\n    MatchIsKeyboard \"on\"\n    Option \"XkbLayout\" \"{}\"\nEndSection\n",
                k
            ),
        );
    }
}

/// LANG for the new system. C.UTF-8 always exists; other locales are generated when the
/// `locales` package is there, otherwise the install falls back to C.UTF-8.
fn configure_locale(mount_root: &Path, mnt: &str, cfg: &InstallConfig, warnings: &mut Vec<String>) {
    let mut lang = cfg.locale.clone();
    let wants_generated = !matches!(lang.as_str(), "C.UTF-8" | "C.utf8" | "C" | "POSIX");
    if wants_generated {
        let gen = mount_root.join("etc/locale.gen");
        if mount_root.join("usr/sbin/locale-gen").is_file() {
            let charset = lang.split('.').nth(1).unwrap_or("UTF-8").to_string();
            let line = format!("{} {}", lang, charset);
            let text = fs::read_to_string(&gen).unwrap_or_default();
            let mut found = false;
            let mut out = String::new();
            for l in text.lines() {
                if l.trim_start_matches('#').trim() == line {
                    out.push_str(&line);
                    found = true;
                } else {
                    out.push_str(l);
                }
                out.push('\n');
            }
            if !found {
                out.push_str(&line);
                out.push('\n');
            }
            let _ = fs::write(&gen, out);
            if run_step(false, "chroot", &[mnt, "locale-gen"]).is_err() {
                warnings.push(format!("could not generate locale {}; using C.UTF-8", lang));
                lang = "C.UTF-8".into();
            }
        } else {
            warnings.push(format!(
                "locale {} needs the 'locales' package (sudo apt install locales); using C.UTF-8 for now",
                lang
            ));
            lang = "C.UTF-8".into();
        }
    }
    let _ = fs::write(
        mount_root.join("etc/locale.conf"),
        format!("LANG={}\n", lang),
    );
    let _ = fs::write(
        mount_root.join("etc/default/locale"),
        format!("LANG={}\n", lang),
    );
}

/// Windows installations on this computer: (partition, label) for every NTFS partition that
/// holds Windows\System32. The partitions are mounted read-only just long enough to look.
pub fn detect_windows_partitions() -> Vec<(String, String)> {
    let mut found = Vec::new();
    let Ok(rows) = capture_cmd(
        "lsblk",
        &["-pnr", "-o", "NAME,FSTYPE,TYPE,MOUNTPOINT,LABEL"],
    ) else {
        return found;
    };
    let probe = Path::new("/mnt/seal-winprobe");
    for line in rows.lines() {
        let cols: Vec<&str> = line.split(' ').collect();
        if cols.len() < 3 || cols[1] != "ntfs" || cols[2] != "part" {
            continue;
        }
        let dev = cols[0];
        let label = cols
            .get(4)
            .map(|s| s.replace("\\x20", " "))
            .unwrap_or_default();
        if let Some(mp) = cols.get(3).filter(|m| !m.is_empty()) {
            if find_system32(Path::new(&mp.replace("\\x20", " "))).is_some() {
                found.push((dev.to_string(), label));
            }
            continue;
        }
        let _ = fs::create_dir_all(probe);
        if mount_ntfs_ro(dev, probe) {
            if find_system32(probe).is_some() {
                found.push((dev.to_string(), label));
            }
            let _ = Command::new("umount").arg(probe).status();
        }
    }
    let _ = fs::remove_dir(probe);
    found
}

fn mount_ntfs_ro(dev: &str, at: &Path) -> bool {
    let at_s = at.to_string_lossy();
    for fstype in ["ntfs3", "ntfs-3g", "ntfs"] {
        let ok = Command::new("mount")
            .args(["-t", fstype, "-o", "ro", dev, &at_s])
            .stderr(Stdio::null())
            .status()
            .map(|s| s.success())
            .unwrap_or(false);
        if ok {
            return true;
        }
    }
    false
}

/// `<root>/Windows/System32`, matching the folder names case-insensitively.
fn find_system32(root: &Path) -> Option<PathBuf> {
    let find = |dir: &Path, name: &str| -> Option<PathBuf> {
        fs::read_dir(dir)
            .ok()?
            .flatten()
            .find(|e| e.file_name().to_string_lossy().eq_ignore_ascii_case(name))
            .map(|e| e.path())
    };
    let windows = find(root, "Windows")?;
    let sys32 = find(&windows, "System32")?;
    if find(&sys32, "msvcrt.dll").is_some() {
        Some(sys32)
    } else {
        None
    }
}

/// Copies the user-mode DLLs of the user's own Windows into their peloader drive_c.
fn import_windows_dlls(mount_root: &Path, mnt: &str, cfg: &InstallConfig) -> Result<(), String> {
    let tool = mount_root.join("usr/bin/peloader-import-windows-dlls");
    if !tool.is_file() {
        return Err("peloader-import-windows-dlls is missing".into());
    }
    let src = cfg.windows_dlls_from.as_str();
    let probe = Path::new("/mnt/seal-windows");
    let mut mounted = false;
    let sys32 = if src.starts_with("/dev/") {
        fs::create_dir_all(probe).map_err(|e| format!("mkdir {}: {}", probe.display(), e))?;
        if !mount_ntfs_ro(src, probe) {
            return Err(format!("could not mount {} read-only", src));
        }
        mounted = true;
        find_system32(probe)
    } else {
        let p = Path::new(src);
        if p.join("msvcrt.dll").is_file() {
            Some(p.to_path_buf())
        } else {
            find_system32(p)
        }
    };
    let res = match sys32 {
        None => Err(format!("no Windows\\System32 found on {}", src)),
        Some(dir) => {
            let home_rel = format!("home/{}", cfg.username);
            let drive_c = mount_root
                .join(&home_rel)
                .join(".local/share/peloader/drive_c");
            println!(
                "    Copying DLLs from {} (your own Windows; never redistributed)",
                dir.display()
            );
            let status = Command::new("sh")
                .arg(&tool)
                .arg(&dir)
                .env("PELOADER_DRIVE_C", &drive_c)
                .status()
                .map_err(|e| format!("failed to run the import tool: {}", e))?;
            if status.success() {
                let _ = run_step(
                    false,
                    "chroot",
                    &[
                        mnt,
                        "chown",
                        "-R",
                        &format!("{}:{}", cfg.username, cfg.username),
                        &format!("/{}/.local", home_rel),
                    ],
                );
                Ok(())
            } else {
                Err("the import tool reported an error".into())
            }
        }
    };
    if mounted {
        let _ = Command::new("umount").arg(probe).status();
        let _ = fs::remove_dir(probe);
    }
    res
}

/// GRUB the Debian way: the new system's own grub-install + update-grub, so kernel updates
/// regenerate the menu. Whole-disk installs get both the BIOS and the UEFI (removable path)
/// boot loader, so the disk starts on any PC.
fn install_grub_debian(
    t: &BootTarget,
    bios_disk: Option<&str>,
    warnings: &mut Vec<String>,
) -> Result<(), String> {
    let defaults = t.mount_root.join("etc/default/grub");
    if !defaults.is_file() {
        write_file(
            &defaults,
            "GRUB_DEFAULT=0\nGRUB_TIMEOUT=3\nGRUB_DISTRIBUTOR=\"Seal Linux\"\n\
             GRUB_CMDLINE_LINUX_DEFAULT=\"loglevel=3\"\nGRUB_CMDLINE_LINUX=\"\"\n\
             GRUB_DISABLE_OS_PROBER=false\n",
        )?;
    }
    let uefi = uefi_booted();

    if let Some(disk) = bios_disk {
        let res = run_step(
            false,
            "chroot",
            &[
                t.mnt,
                "grub-install",
                "--target=i386-pc",
                "--boot-directory=/boot",
                disk,
            ],
        );
        if let Err(e) = res {
            if uefi {
                warnings.push(format!(
                    "BIOS boot code was not installed ({}); the disk still boots on UEFI",
                    e
                ));
            } else {
                return Err(e);
            }
        }
    }

    let efi_res = if t.cfg.target_mode == "partition" {
        // Dual-boot: \EFI\SealLinux next to \EFI\Microsoft, with a firmware boot entry.
        run_step(
            false,
            "chroot",
            &[
                t.mnt,
                "grub-install",
                "--target=x86_64-efi",
                "--efi-directory=/boot/efi",
                "--boot-directory=/boot",
                "--bootloader-id=SealLinux",
            ],
        )
        .or_else(|_| {
            warnings.push("no UEFI boot entry was created; add \\EFI\\SealLinux\\grubx64.efi in your firmware setup".into());
            run_step(
                false,
                "chroot",
                &[
                    t.mnt,
                    "grub-install",
                    "--target=x86_64-efi",
                    "--efi-directory=/boot/efi",
                    "--boot-directory=/boot",
                    "--bootloader-id=SealLinux",
                    "--no-nvram",
                ],
            )
        })
    } else {
        run_step(
            false,
            "chroot",
            &[
                t.mnt,
                "grub-install",
                "--target=x86_64-efi",
                "--efi-directory=/boot/efi",
                "--boot-directory=/boot",
                "--removable",
                "--no-nvram",
            ],
        )
    };
    if let Err(e) = efi_res {
        if uefi {
            return Err(e);
        }
        warnings.push(format!(
            "UEFI boot loader was not installed ({}); the disk still boots on BIOS",
            e
        ));
    }

    run_step(false, "chroot", &[t.mnt, "update-grub"])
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
    fn find_kernel_picks_newest_by_version() {
        let dir = std::env::temp_dir().join(format!("sealinstall-ver-{}", std::process::id()));
        let boot = dir.join("boot");
        fs::create_dir_all(&boot).unwrap();
        for f in [
            "vmlinuz-6.12.9-amd64",
            "initrd.img-6.12.9-amd64",
            "vmlinuz-6.12.10-amd64",
            "initrd.img-6.12.10-amd64",
        ] {
            fs::write(boot.join(f), b"x").unwrap();
        }
        let (k, i) = find_kernel_in_boot(&dir).unwrap();
        assert_eq!(k, "/boot/vmlinuz-6.12.10-amd64");
        assert_eq!(i.as_deref(), Some("/boot/initrd.img-6.12.10-amd64"));
        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn version_cmp_orders_numbers_numerically() {
        use std::cmp::Ordering::*;
        assert_eq!(version_cmp("6.12.10", "6.12.9"), Greater);
        assert_eq!(version_cmp("6.1", "6.1.0"), Less);
        assert_eq!(version_cmp("a007", "a7"), Equal);
        assert_eq!(version_cmp("vmlinuz-6.2", "vmlinuz-6.10"), Less);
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
