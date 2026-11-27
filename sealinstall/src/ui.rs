//! Interactive archinstall-style terminal configuration UI (zero external crates).

use std::io::{self, Write};
use std::path::Path;
use std::process::Command;

use crate::config::InstallConfig;
use crate::installer;

const CYAN: &str = "\x1b[38;2;56;189;248m";
const ORANGE: &str = "\x1b[38;2;249;115;22m";
const GREEN: &str = "\x1b[32m";
const DIM: &str = "\x1b[2m";
const BOLD: &str = "\x1b[1m";
const RESET: &str = "\x1b[0m";

fn prompt(msg: &str) -> String {
    print!("{}", msg);
    let _ = io::stdout().flush();
    let mut line = String::new();
    let _ = io::stdin().read_line(&mut line);
    line.trim().to_string()
}

/// Reads a line without echoing it to the terminal (for passwords).
fn read_secret(msg: &str) -> String {
    print!("{}", msg);
    let _ = io::stdout().flush();
    let echo_off = Command::new("stty")
        .arg("-echo")
        .status()
        .map(|s| s.success())
        .unwrap_or(false);
    let mut line = String::new();
    let _ = io::stdin().read_line(&mut line);
    if echo_off {
        let _ = Command::new("stty").arg("echo").status();
        println!();
    }
    line.trim_end_matches(['\r', '\n']).to_string()
}

fn edit_password(cfg: &mut InstallConfig) {
    loop {
        let first = read_secret(&format!(
            "Password for '{}' (input hidden, Enter to keep current): ",
            cfg.username
        ));
        if first.is_empty() {
            return;
        }
        let second = read_secret("Repeat password: ");
        if first != second {
            println!("{}Passwords do not match, try again.{}", ORANGE, RESET);
            continue;
        }
        cfg.password = Some(first);
        cfg.password_hash.clear();
        println!("{}Password set.{}", GREEN, RESET);
        return;
    }
}

fn bootloader_label(name: &str) -> &'static str {
    if installer::bootloader_available(Path::new("/"), name) {
        ""
    } else {
        "  [not installable from this system]"
    }
}

fn list_block_devices() -> Vec<String> {
    let out = Command::new("lsblk")
        .args(["-d", "-n", "-p", "-o", "NAME,SIZE,MODEL,TRAN"])
        .output();
    match out {
        Ok(o) if o.status.success() => String::from_utf8_lossy(&o.stdout)
            .lines()
            .map(|l| l.trim().to_string())
            .filter(|l| !l.is_empty() && !l.starts_with("/dev/loop") && !l.starts_with("/dev/sr"))
            .collect(),
        _ => Vec::new(),
    }
}

fn list_partitions() -> Vec<String> {
    let out = Command::new("lsblk")
        .args([
            "-p",
            "-n",
            "-r",
            "-o",
            "NAME,TYPE,SIZE,FSTYPE,LABEL,MOUNTPOINT",
        ])
        .output();
    match out {
        Ok(o) if o.status.success() => String::from_utf8_lossy(&o.stdout)
            .lines()
            .filter_map(|line| {
                let parts: Vec<&str> = line.split_whitespace().collect();
                if parts.len() >= 3 && parts[1] == "part" {
                    let dev = parts[0];
                    let size = parts[2];
                    let fstype = parts.get(3).copied().unwrap_or("-");
                    let label = parts.get(4).copied().unwrap_or("-");
                    let mnt = parts.get(5).copied().unwrap_or("-");
                    Some(format!(
                        "{:<18} {:>8}  fs={:<8} label={:<12} mount={}",
                        dev, size, fstype, label, mnt
                    ))
                } else {
                    None
                }
            })
            .collect(),
        _ => Vec::new(),
    }
}

fn detect_default_efi_partition(parts: &[String]) -> Option<String> {
    for line in parts {
        if line.contains("fs=vfat") {
            if let Some(dev) = line.split_whitespace().next() {
                return Some(dev.to_string());
            }
        }
    }
    None
}

fn render_menu(cfg: &InstallConfig) {
    println!();
    println!(
        "{}{}================================================================{}",
        BOLD, CYAN, RESET
    );
    println!(
        "{}{}  SEAL LINUX - Guided Installer & Config Manager (sealinstall){}",
        BOLD, CYAN, RESET
    );
    println!(
        "{}  LFS + Lightweight KDE Plasma + {}seal{} + Rust PE32+ Loader{}",
        DIM, ORANGE, DIM, RESET
    );
    println!(
        "{}{}================================================================{}",
        BOLD, CYAN, RESET
    );
    let target_disp = if cfg.target_path.is_empty() {
        format!("{}<not selected>{}", ORANGE, RESET)
    } else {
        match cfg.target_mode.as_str() {
            "erase-disk" => format!("{} {}[ERASE ENTIRE DISK]{}", cfg.target_path, ORANGE, RESET),
            "partition" => format!(
                "root={} | efi={} (format_efi={}) {}[PARTITION / DUAL-BOOT]{}",
                cfg.target_path,
                if cfg.efi_partition.is_empty() {
                    "<unset>"
                } else {
                    &cfg.efi_partition
                },
                if cfg.format_efi { "yes" } else { "no" },
                GREEN,
                RESET
            ),
            "image" => format!("{} (loop image, {})", cfg.target_path, cfg.image_size),
            _ => cfg.target_path.clone(),
        }
    };
    let stack_disp = format!(
        "chrome={} windows={}{} | lfs: rust-userspace={} peloader={}",
        if cfg.install_chrome { "yes" } else { "no" },
        if cfg.install_windows { "yes" } else { "no" },
        if cfg.windows_dlls_from.is_empty() {
            String::new()
        } else {
            format!(" (dlls from {})", cfg.windows_dlls_from)
        },
        if cfg.enable_rust_userspace {
            "yes"
        } else {
            "no"
        },
        if cfg.enable_peloader { "yes" } else { "no" }
    );

    println!("  [1]  Install Target Mode  : {}", target_disp);
    println!("  [2]  Filesystem           : {}", cfg.filesystem);
    println!("  [3]  Hostname             : {}", cfg.hostname);
    println!(
        "  [4]  Timezone, Locale, Kbd: {} / {} / {}",
        cfg.timezone, cfg.locale, cfg.keyboard
    );
    println!(
        "  [5]  User Account & Sudo  : {} (sudo: {}, password: {})",
        cfg.username,
        if cfg.user_sudo { "yes" } else { "no" },
        if cfg.has_password() {
            format!("{}set{}", GREEN, RESET)
        } else {
            format!("{}NOT SET{}", ORANGE, RESET)
        }
    );
    println!(
        "  [6]  Desktop Profile      : {} - {}",
        cfg.profile,
        cfg.profile_description()
    );
    println!("  [7]  Rust & PE32+ Stack   : {}", stack_disp);
    println!(
        "  [8]  Bootloader & Init    : {} / {}",
        cfg.bootloader, cfg.init_system
    );
    println!("  [9]  Swap                 : {}", cfg.swap_mode);
    println!("  [10] Install Source       : {}", cfg.install_source);
    println!("----------------------------------------------------------------");
    println!("  [s] Save config   [l] Load config   [p] Dry-run preview");
    println!("  {}[i] Install Seal Linux{}   [q] Quit", GREEN, RESET);
    println!();
}

fn edit_target(cfg: &mut InstallConfig) {
    println!("\nChoose installation target mode:");
    println!("  1) Erase entire disk         (wipes whole disk & creates GPT EFI + root)");
    println!(
        "  2) Install into a partition  (dual-boot safe - preserves Windows & other partitions)"
    );
    println!("  3) Sparse loopback .img file (safe virtual disk image, touches no real disks)");
    match prompt("Select [1-3]: ").as_str() {
        "1" => {
            cfg.target_mode = "erase-disk".to_string();
            cfg.efi_partition.clear();
            cfg.format_efi = true;
            let disks = list_block_devices();
            if !disks.is_empty() {
                println!("Detected whole disks:");
                for (i, d) in disks.iter().enumerate() {
                    println!("  {}) {}", i + 1, d);
                }
            }
            let choice =
                prompt("Enter disk number or device path (e.g. /dev/sda or /dev/nvme0n1): ");
            if let Ok(idx) = choice.parse::<usize>() {
                if idx >= 1 && idx <= disks.len() {
                    if let Some(dev) = disks[idx - 1].split_whitespace().next() {
                        cfg.target_path = dev.to_string();
                        return;
                    }
                }
            }
            if !choice.is_empty() {
                cfg.target_path = choice;
            }
        }
        "2" => {
            cfg.target_mode = "partition".to_string();
            let parts = list_partitions();
            if !parts.is_empty() {
                println!("Detected partitions:");
                for (i, p) in parts.iter().enumerate() {
                    println!("  {}) {}", i + 1, p);
                }
            } else {
                println!("(No partitions auto-detected; enter device paths manually, e.g. /dev/nvme0n1p5)");
            }

            let root_choice =
                prompt("Target ROOT partition (ONLY this partition will be formatted): ");
            if let Ok(idx) = root_choice.parse::<usize>() {
                if idx >= 1 && idx <= parts.len() {
                    if let Some(dev) = parts[idx - 1].split_whitespace().next() {
                        cfg.target_path = dev.to_string();
                    }
                }
            } else if !root_choice.is_empty() {
                cfg.target_path = root_choice;
            }

            let suggested_efi = detect_default_efi_partition(&parts).unwrap_or_default();
            let efi_prompt = if suggested_efi.is_empty() {
                "Existing EFI System Partition (FAT32, e.g. /dev/nvme0n1p1): ".to_string()
            } else {
                format!("Existing EFI System Partition [{}]: ", suggested_efi)
            };
            let efi_choice = prompt(&efi_prompt);
            if efi_choice.is_empty() && !suggested_efi.is_empty() {
                cfg.efi_partition = suggested_efi;
            } else if let Ok(idx) = efi_choice.parse::<usize>() {
                if idx >= 1 && idx <= parts.len() {
                    if let Some(dev) = parts[idx - 1].split_whitespace().next() {
                        cfg.efi_partition = dev.to_string();
                    }
                }
            } else if !efi_choice.is_empty() {
                cfg.efi_partition = efi_choice;
            }

            let fmt_efi = prompt(
                "Format EFI partition? [y/N - choose 'n' to keep Windows Boot Manager intact!]: ",
            );
            cfg.format_efi =
                fmt_efi.eq_ignore_ascii_case("y") || fmt_efi.eq_ignore_ascii_case("yes");
        }
        "3" => {
            cfg.target_mode = "image".to_string();
            cfg.efi_partition.clear();
            cfg.format_efi = true;
            let p = prompt("Output image path [seal-linux.img]: ");
            cfg.target_path = if p.is_empty() {
                "seal-linux.img".to_string()
            } else {
                p
            };
            let sz = prompt(&format!("Image size [{}]: ", cfg.image_size));
            if !sz.is_empty() {
                cfg.image_size = sz;
            }
        }
        _ => {}
    }
}

fn edit_filesystem(cfg: &mut InstallConfig) {
    println!("\nFilesystem:");
    println!("  1) ext4  (default, fast & reliable)");
    println!("  2) btrfs (snapshots & transparent zstd compression)");
    println!("  3) xfs");
    match prompt("Select [1-3]: ").as_str() {
        "1" => cfg.filesystem = "ext4".to_string(),
        "2" => cfg.filesystem = "btrfs".to_string(),
        "3" => cfg.filesystem = "xfs".to_string(),
        _ => {}
    }
}

fn edit_timezone_locale(cfg: &mut InstallConfig) {
    println!(
        "\nCommon timezones: UTC, America/Los_Angeles, America/New_York, Europe/London, Asia/Tokyo"
    );
    let tz = prompt(&format!("Timezone [{}]: ", cfg.timezone));
    if !tz.is_empty() {
        cfg.timezone = tz;
    }
    let loc = prompt(&format!(
        "Locale (C.UTF-8 always works, e.g. en_US.UTF-8) [{}]: ",
        cfg.locale
    ));
    if !loc.is_empty() {
        cfg.locale = loc;
    }
    let kb = prompt(&format!(
        "Keyboard layout (us, gb, de, fr, ...) [{}]: ",
        cfg.keyboard
    ));
    if !kb.is_empty() {
        cfg.keyboard = kb;
    }
}

fn edit_user(cfg: &mut InstallConfig) {
    let u = prompt(&format!("Username [{}]: ", cfg.username));
    if !u.is_empty() {
        cfg.username = u;
    }
    let s = prompt(&format!(
        "Grant sudo/wheel access? [y/n, current={}]: ",
        if cfg.user_sudo { "y" } else { "n" }
    ));
    if !s.is_empty() {
        cfg.user_sudo = s.eq_ignore_ascii_case("y") || s.eq_ignore_ascii_case("yes");
    }
    edit_password(cfg);
}

fn edit_profile(cfg: &mut InstallConfig) {
    println!("\nSelect desktop profile:");
    println!(
        "  1) plasma-lite     - Lightweight KDE Plasma + Konsole + Dolphin + SDDM (Recommended)"
    );
    println!("  2) minimal-console - Ultra-lightweight CLI only (~350 MB)");
    println!("  3) plasma-full     - KDE Plasma + Kate + Gwenview + Ark");
    match prompt("Select [1-3]: ").as_str() {
        "1" => cfg.profile = "plasma-lite".to_string(),
        "2" => cfg.profile = "minimal-console".to_string(),
        "3" => cfg.profile = "plasma-full".to_string(),
        _ => {}
    }
}

fn edit_stack(cfg: &mut InstallConfig) {
    let r = prompt(&format!(
        "Include Rust userspace (uutils/sudo-rs/ntpd-rs)? [y/n, current={}]: ",
        if cfg.enable_rust_userspace { "y" } else { "n" }
    ));
    if !r.is_empty() {
        cfg.enable_rust_userspace = r.eq_ignore_ascii_case("y") || r.eq_ignore_ascii_case("yes");
    }
    let p = prompt(&format!(
        "Include Rust PE32+ loader (peloader + peloader-gui + binfmt_misc)? [y/n, current={}]: ",
        if cfg.enable_peloader { "y" } else { "n" }
    ));
    if !p.is_empty() {
        cfg.enable_peloader = p.eq_ignore_ascii_case("y") || p.eq_ignore_ascii_case("yes");
    }
    cfg.install_chrome = ask_yes_no("netinstall: install Google Chrome?", cfg.install_chrome);
    cfg.install_windows = ask_yes_no(
        "netinstall: install Windows support (peloader + LiberNT DLLs)?",
        cfg.install_windows,
    );
    let w = prompt(&format!(
        "Copy DLLs from your Windows (partition like /dev/sda3, '-' for none) [{}]: ",
        if cfg.windows_dlls_from.is_empty() {
            "none"
        } else {
            &cfg.windows_dlls_from
        }
    ));
    if w == "-" {
        cfg.windows_dlls_from.clear();
    } else if !w.is_empty() {
        cfg.windows_dlls_from = w;
    }
}

fn edit_boot_init(cfg: &mut InstallConfig) {
    println!("\nBootloader:");
    println!(
        "  1) sealboot     (Custom Rust UEFI bootloader with Seal logo + Windows chainload){}",
        bootloader_label("sealboot")
    );
    println!(
        "  2) grub-efi     (UEFI GRUB, auto-adds Windows Boot Manager if present){}",
        bootloader_label("grub-efi")
    );
    println!(
        "  3) systemd-boot (minimal UEFI boot manager){}",
        bootloader_label("systemd-boot")
    );
    match prompt("Select [1-3]: ").as_str() {
        "1" => cfg.bootloader = "sealboot".to_string(),
        "2" => cfg.bootloader = "grub-efi".to_string(),
        "3" => cfg.bootloader = "systemd-boot".to_string(),
        _ => {}
    }
    println!("Init system:");
    println!("  1) systemd (recommended for KDE Plasma)");
    println!("  2) sysv    (classic LFS SysVinit + elogind)");
    match prompt("Select [1-2]: ").as_str() {
        "1" => cfg.init_system = "systemd".to_string(),
        "2" => cfg.init_system = "sysv".to_string(),
        _ => {}
    }
}

fn edit_swap(cfg: &mut InstallConfig) {
    println!("\nSwap configuration:");
    println!("  1) zram     (lightweight compressed RAM swap, zero disk wear - Recommended)");
    println!("  2) swapfile (4G /swapfile)");
    println!("  3) none");
    match prompt("Select [1-3]: ").as_str() {
        "1" => cfg.swap_mode = "zram".to_string(),
        "2" => cfg.swap_mode = "swapfile".to_string(),
        "3" => cfg.swap_mode = "none".to_string(),
        _ => {}
    }
}

fn edit_source(cfg: &mut InstallConfig) {
    println!("\nInstallation source:");
    println!("  1) netinstall      - Copy the base system, then download KDE Plasma, Seal Store, Chrome, Windows support (recommended)");
    println!("  2) live-clone      - Copy the running system exactly as it is (no downloads)");
    println!("  3) lfs-from-source - Full from-scratch LFS + KDE Plasma compile (hours)");
    match prompt("Select [1-3]: ").as_str() {
        "1" => cfg.install_source = "netinstall".to_string(),
        "2" => cfg.install_source = "live-clone".to_string(),
        "3" => cfg.install_source = "lfs-from-source".to_string(),
        _ => {}
    }
}

// ---------------------------------------------------------------------------------------------
// Guided installer (default): a few questions, then everything is downloaded and set up.
// ---------------------------------------------------------------------------------------------

fn header(step: u32, total: u32, title: &str) {
    println!();
    println!("{}{}[{}/{}] {}{}", BOLD, CYAN, step, total, title, RESET);
}

fn ask_yes_no(msg: &str, default_yes: bool) -> bool {
    let hint = if default_yes { "[Y/n]" } else { "[y/N]" };
    loop {
        let a = prompt(&format!("{} {}: ", msg, hint)).to_ascii_lowercase();
        match a.as_str() {
            "" => return default_yes,
            "y" | "yes" => return true,
            "n" | "no" => return false,
            _ => println!("Please answer y or n."),
        }
    }
}

fn internet_ok() -> bool {
    let curl = Command::new("curl")
        .args(["-sfI", "--max-time", "8", "http://deb.debian.org/debian/"])
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .status();
    match curl {
        Ok(s) => s.success(),
        Err(_) => Command::new("getent")
            .args(["hosts", "deb.debian.org"])
            .stdout(std::process::Stdio::null())
            .status()
            .map(|s| s.success())
            .unwrap_or(false),
    }
}

fn is_root() -> bool {
    Command::new("id")
        .arg("-u")
        .output()
        .map(|o| String::from_utf8_lossy(&o.stdout).trim() == "0")
        .unwrap_or(false)
}

/// Disks you can install to: (device, description). Skips the USB stick Seal booted from.
fn installable_disks() -> Vec<(String, String)> {
    let out = Command::new("lsblk")
        .args(["-dpnr", "-o", "NAME,SIZE,TYPE,TRAN,MODEL"])
        .output();
    let Ok(o) = out else { return Vec::new() };
    let mut disks = Vec::new();
    for line in String::from_utf8_lossy(&o.stdout).lines() {
        let cols: Vec<&str> = line.splitn(5, ' ').collect();
        if cols.len() < 3 || cols[2] != "disk" {
            continue;
        }
        let dev = cols[0];
        if dev.starts_with("/dev/zram")
            || dev.starts_with("/dev/loop")
            || dev.starts_with("/dev/sr")
        {
            continue;
        }
        let labels = Command::new("lsblk")
            .args(["-nr", "-o", "LABEL", dev])
            .output()
            .map(|o| String::from_utf8_lossy(&o.stdout).into_owned())
            .unwrap_or_default();
        if labels.lines().any(|l| l.trim() == "SEAL_LINUX") {
            continue;
        }
        let size = cols.get(1).copied().unwrap_or("?");
        let tran = cols.get(3).copied().unwrap_or("").to_uppercase();
        let model = cols
            .get(4)
            .map(|m| m.replace("\\x20", " "))
            .unwrap_or_default();
        let parts = Command::new("lsblk")
            .args(["-nr", "-o", "FSTYPE,LABEL", dev])
            .output()
            .map(|o| String::from_utf8_lossy(&o.stdout).into_owned())
            .unwrap_or_default();
        let mut contents: Vec<String> = parts
            .lines()
            .skip(1)
            .filter_map(|l| {
                let mut c = l.split(' ');
                let fs = c.next().unwrap_or("");
                let label = c.next().unwrap_or("").replace("\\x20", " ");
                if fs.is_empty() {
                    None
                } else if label.is_empty() {
                    Some(fs.to_string())
                } else {
                    Some(format!("{} '{}'", fs, label))
                }
            })
            .collect();
        contents.dedup();
        let has = if contents.is_empty() {
            "empty".to_string()
        } else {
            format!("has: {}", contents.join(", "))
        };
        disks.push((
            dev.to_string(),
            format!(
                "{:<14} {:>7}  {} {}  ({})",
                dev,
                size,
                tran,
                model.trim(),
                has
            ),
        ));
    }
    disks
}

fn ask_disk(cfg: &mut InstallConfig) -> bool {
    loop {
        let disks = installable_disks();
        if disks.is_empty() {
            println!(
                "{}No disk found to install to.{} Plug one in and press Enter, or type q to quit.",
                ORANGE, RESET
            );
            if prompt("> ").eq_ignore_ascii_case("q") {
                return false;
            }
            continue;
        }
        println!(
            "Seal Linux will use the whole disk you pick. {}Everything on it is erased.{}",
            ORANGE, RESET
        );
        for (i, (_, desc)) in disks.iter().enumerate() {
            println!("  {}) {}", i + 1, desc);
        }
        println!(
            "  {}a) Advanced: install next to Windows in a partition (dual boot){}",
            DIM, RESET
        );
        let a = prompt(&format!("Disk [1-{}]: ", disks.len()));
        if a.eq_ignore_ascii_case("a") {
            edit_target(cfg);
            if cfg.target_mode == "partition" && !cfg.target_path.is_empty() {
                return true;
            }
            continue;
        }
        let pick = if a.is_empty() && disks.len() == 1 {
            Some(0)
        } else {
            a.parse::<usize>()
                .ok()
                .filter(|n| *n >= 1 && *n <= disks.len())
                .map(|n| n - 1)
        };
        match pick {
            Some(i) => {
                cfg.target_mode = "erase-disk".into();
                cfg.target_path = disks[i].0.clone();
                cfg.efi_partition.clear();
                cfg.format_efi = true;
                return true;
            }
            None => println!("Type a number from the list."),
        }
    }
}

fn valid_name(s: &str, allow_upper: bool) -> bool {
    !s.is_empty()
        && s.len() <= 32
        && s.chars().all(|c| {
            c.is_ascii_digit()
                || c == '-'
                || (allow_upper && c.is_ascii_alphabetic())
                || (!allow_upper && (c.is_ascii_lowercase() || c == '_'))
        })
        && !s.starts_with('-')
}

pub fn run_guided(mut cfg: InstallConfig, dry_run: bool) -> Result<(), String> {
    const TOTAL: u32 = 6;
    println!();
    println!(
        "{}{}================================================================{}",
        BOLD, CYAN, RESET
    );
    println!("{}{}  Seal Linux Installer{}", BOLD, CYAN, RESET);
    println!(
        "{}  Installs Seal Linux, then downloads KDE Plasma, the Seal Store,{}",
        DIM, RESET
    );
    println!(
        "{}  Google Chrome and Windows program support.{}",
        DIM, RESET
    );
    println!(
        "{}{}================================================================{}",
        BOLD, CYAN, RESET
    );
    println!(
        "{}Press Ctrl+C at any time to stop; nothing is changed until the last question.{}",
        DIM, RESET
    );
    if !is_root() && !dry_run {
        return Err("the installer needs administrator rights: run  sudo sealinstall".into());
    }

    // 1. Internet
    header(1, TOTAL, "Internet");
    loop {
        if internet_ok() {
            println!("{}Connected.{}", GREEN, RESET);
            break;
        }
        println!("{}No internet connection.{} The installer downloads the desktop, so it needs internet.", ORANGE, RESET);
        println!("  w) Set up Wi-Fi (nmtui)   r) Try again   c) Install the console system only   q) Quit");
        match prompt("> ").to_ascii_lowercase().as_str() {
            "w" => {
                let _ = Command::new("nmtui").status();
            }
            "c" => {
                cfg.install_source = "live-clone".into();
                cfg.profile = "minimal-console".into();
                println!("The console system will be installed; run  sudo seal-setup-desktop  later for the desktop.");
                break;
            }
            "q" => return Ok(()),
            _ => {}
        }
    }

    // 2. Disk
    header(2, TOTAL, "Where to install");
    if !ask_disk(&mut cfg) {
        return Ok(());
    }

    // 3. Computer and account
    header(3, TOTAL, "Your computer and account");
    loop {
        let h = prompt(&format!("Computer name [{}]: ", cfg.hostname));
        if h.is_empty() {
            break;
        }
        if valid_name(&h, true) {
            cfg.hostname = h;
            break;
        }
        println!("Use letters, numbers and dashes only.");
    }
    loop {
        let u = prompt(&format!("Your user name [{}]: ", cfg.username));
        if u.is_empty() {
            break;
        }
        if valid_name(&u, false) && u != "root" {
            cfg.username = u;
            break;
        }
        println!("Use lowercase letters, numbers, - or _ (for example: alex).");
    }
    cfg.user_sudo = true;
    loop {
        edit_password(&mut cfg);
        if cfg.has_password() {
            break;
        }
        println!("{}A password is required.{}", ORANGE, RESET);
    }

    // 4. Region
    header(4, TOTAL, "Time zone and keyboard");
    println!("{}Examples: America/New_York, America/Chicago, America/Los_Angeles, Europe/London, Europe/Berlin, Asia/Tokyo{}", DIM, RESET);
    loop {
        let tz = prompt(&format!("Time zone [{}]: ", cfg.timezone));
        if tz.is_empty() {
            break;
        }
        if Path::new("/usr/share/zoneinfo").join(&tz).is_file() {
            cfg.timezone = tz;
            break;
        }
        println!(
            "Unknown time zone '{}'. Use Region/City, e.g. America/New_York.",
            tz
        );
    }
    println!(
        "{}Examples: us, gb, de, fr, es, it, br, ca, jp{}",
        DIM, RESET
    );
    loop {
        let k = prompt(&format!("Keyboard layout [{}]: ", cfg.keyboard));
        if k.is_empty() {
            break;
        }
        if k.chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_')
        {
            let _ = Command::new("loadkeys")
                .arg(&k)
                .stdout(std::process::Stdio::null())
                .stderr(std::process::Stdio::null())
                .status();
            cfg.keyboard = k;
            break;
        }
        println!("Use a layout code such as us or de.");
    }

    // 5. Desktop and extras
    header(5, TOTAL, "Desktop and apps");
    if cfg.install_source == "netinstall" {
        println!("  1) Seal Desktop       - lightweight KDE Plasma 6, Konsole, Dolphin, Seal Store (recommended)");
        println!("  2) Seal Desktop Full  - also Kate, Gwenview, Okular, Ark, Calculator");
        println!("  3) Console only       - no desktop, terminal tools only");
        match prompt("Desktop [1]: ").as_str() {
            "2" => cfg.profile = "plasma-full".into(),
            "3" => cfg.profile = "minimal-console".into(),
            _ => cfg.profile = "plasma-lite".into(),
        }
        println!(
            "{}The Seal Store with Flatpak and Flathub is always installed.{}",
            DIM, RESET
        );
        cfg.install_chrome = if cfg.profile == "minimal-console" {
            false
        } else {
            ask_yes_no("Install Google Chrome?", true)
        };
        // Always on in the guided install (turn it off only in --advanced).
        cfg.install_windows = true;
        println!(
            "{}Windows program support is always installed: peloader, .exe double-click and the LiberNT DLLs.{}",
            DIM, RESET
        );
    }
    cfg.windows_dlls_from.clear();
    if cfg.install_windows {
        print!("{}Looking for Windows on this computer...{} ", DIM, RESET);
        let _ = io::stdout().flush();
        let wins = installer::detect_windows_partitions();
        if wins.is_empty() {
            println!("none found.");
        } else {
            println!();
            for (dev, label) in &wins {
                let label = if label.is_empty() {
                    String::new()
                } else {
                    format!(" '{}'", label)
                };
                if dev.starts_with(&cfg.target_path) && cfg.target_mode == "erase-disk" {
                    println!(
                        "  Windows on {}{} is on the disk being erased; its DLLs cannot be kept.",
                        dev, label
                    );
                    continue;
                }
                if ask_yes_no(
                    &format!(
                        "  Found Windows on {}{}. Copy its DLLs so Windows programs run better?",
                        dev, label
                    ),
                    true,
                ) {
                    cfg.windows_dlls_from = dev.clone();
                    break;
                }
            }
        }
    }

    // 6. Confirm
    header(6, TOTAL, "Ready to install");
    let what = match cfg.target_mode.as_str() {
        "partition" => format!(
            "partition {} (EFI {}, other partitions kept)",
            cfg.target_path, cfg.efi_partition
        ),
        _ => format!(
            "the WHOLE disk {} (everything on it is erased)",
            cfg.target_path
        ),
    };
    println!("  Install to : {}", what);
    println!(
        "  Computer   : {}    User: {} (administrator)",
        cfg.hostname, cfg.username
    );
    println!(
        "  Time zone  : {}    Keyboard: {}",
        cfg.timezone, cfg.keyboard
    );
    println!("  Desktop    : {}", cfg.profile_description());
    if cfg.install_source == "netinstall" {
        println!(
            "  Downloads  : drivers for this computer (Wi-Fi first), {}Seal Store (Flatpak + Flathub){}{}",
            if cfg.profile == "minimal-console" {
                ""
            } else {
                "KDE Plasma, "
            },
            if cfg.install_chrome {
                ", Google Chrome"
            } else {
                ""
            },
            if cfg.install_windows {
                ", Windows support + LiberNT DLLs"
            } else {
                ""
            }
        );
    }
    if !cfg.windows_dlls_from.is_empty() {
        println!("  Windows    : copy DLLs from {}", cfg.windows_dlls_from);
    }
    println!(
        "  Boots on   : {}",
        if cfg.target_mode == "partition" {
            "UEFI (next to Windows)"
        } else {
            "both UEFI and older BIOS computers"
        }
    );
    cfg.validate()?;
    if dry_run {
        return installer::run_install(&cfg, true);
    }
    println!();
    let confirm = prompt(&format!(
        "{}Type yes to start installing{}: ",
        ORANGE, RESET
    ));
    if !confirm.eq_ignore_ascii_case("yes") {
        println!("Install cancelled. Nothing was changed.");
        return Ok(());
    }
    installer::run_install(&cfg, false)?;
    println!();
    println!("{}{}Seal Linux is installed.{}", BOLD, GREEN, RESET);
    let again = prompt(
        "Remove the USB stick / ISO, then press Enter to restart (or type n to stay here): ",
    );
    if !again.eq_ignore_ascii_case("n") {
        let _ = Command::new("systemctl").arg("reboot").status();
    }
    Ok(())
}

pub fn run_interactive(mut cfg: InstallConfig, default_dry_run: bool) -> Result<(), String> {
    // Default to a bootloader this live system can actually install (the LFS live image has
    // no UEFI GRUB, but ships sealboot).
    if !installer::bootloader_available(Path::new("/"), &cfg.bootloader) {
        if let Some(first) = installer::available_bootloaders().first() {
            println!(
                "{}Note:{} bootloader '{}' is not available here; using '{}' instead.",
                CYAN, RESET, cfg.bootloader, first
            );
            cfg.bootloader = first.to_string();
        }
    }
    loop {
        render_menu(&cfg);
        match prompt("sealinstall> ").as_str() {
            "1" => edit_target(&mut cfg),
            "2" => edit_filesystem(&mut cfg),
            "3" => {
                let h = prompt(&format!("Hostname [{}]: ", cfg.hostname));
                if !h.is_empty() {
                    cfg.hostname = h;
                }
            }
            "4" => edit_timezone_locale(&mut cfg),
            "5" => edit_user(&mut cfg),
            "6" => edit_profile(&mut cfg),
            "7" => edit_stack(&mut cfg),
            "8" => edit_boot_init(&mut cfg),
            "9" => edit_swap(&mut cfg),
            "10" => edit_source(&mut cfg),
            "s" | "S" => {
                let path = prompt("Save config path [/etc/sealinstall/config.conf]: ");
                let p = if path.is_empty() {
                    "/etc/sealinstall/config.conf".to_string()
                } else {
                    path
                };
                match cfg.save(Path::new(&p)) {
                    Ok(()) => println!("Saved configuration to {}", p),
                    Err(e) => eprintln!("Error: {}", e),
                }
            }
            "l" | "L" => {
                let path = prompt("Load config path [/etc/sealinstall/config.conf]: ");
                let p = if path.is_empty() {
                    "/etc/sealinstall/config.conf".to_string()
                } else {
                    path
                };
                match InstallConfig::load(Path::new(&p)) {
                    Ok(loaded) => {
                        cfg = loaded;
                        println!("Loaded configuration from {}", p);
                    }
                    Err(e) => eprintln!("Error: {}", e),
                }
            }
            "p" | "P" => {
                if let Err(e) = cfg.validate() {
                    eprintln!("Configuration incomplete: {}", e);
                } else if let Err(e) = installer::run_install(&cfg, true) {
                    eprintln!("Preview error: {}", e);
                }
            }
            "i" | "I" => {
                if let Err(e) = cfg.validate() {
                    eprintln!("Cannot start install: {}", e);
                    continue;
                }
                if default_dry_run {
                    installer::run_install(&cfg, true)?;
                    return Ok(());
                }
                if !cfg.has_password() {
                    println!(
                        "Choose a password for '{}' before installing.",
                        cfg.username
                    );
                    edit_password(&mut cfg);
                    if !cfg.has_password() {
                        eprintln!("Cannot start install: the user account needs a password.");
                        continue;
                    }
                }
                match cfg.target_mode.as_str() {
                    "erase-disk" => println!(
                        "\n{}WARNING:{} This will ERASE THE ENTIRE DISK {} and ALL partitions on it!",
                        ORANGE, RESET, cfg.target_path
                    ),
                    "partition" => println!(
                        "\n{}WARNING:{} This will format ONLY partition {} ({}). EFI {} will {}. Other partitions will NOT be modified.",
                        ORANGE,
                        RESET,
                        cfg.target_path,
                        cfg.filesystem,
                        cfg.efi_partition,
                        if cfg.format_efi {
                            "BE FORMATTED"
                        } else {
                            "be preserved (Windows Boot Manager kept intact)"
                        }
                    ),
                    _ => println!(
                        "\n{}INFO:{} Creating/overwriting sparse disk image {} ({}).",
                        CYAN, RESET, cfg.target_path, cfg.image_size
                    ),
                }
                let confirm = prompt("Type YES to proceed: ");
                if confirm == "YES" {
                    installer::run_install(&cfg, false)?;
                    return Ok(());
                } else {
                    println!("Install cancelled.");
                }
            }
            "q" | "Q" => {
                println!("Exiting sealinstall.");
                return Ok(());
            }
            _ => println!("Unknown selection. Choose 1-10, s, l, p, i, or q."),
        }
    }
}
