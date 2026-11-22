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

fn render_menu(cfg: &InstallConfig) {
    println!();
    println!(
        "{}{}================================================================{}",
        BOLD, CYAN, RESET
    );
    println!(
        "{}{}  SEAL LINUX — Guided Installer & Config Manager (sealinstall){}",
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
    } else if cfg.target_mode == "image" {
        format!("{} (loop image, {})", cfg.target_path, cfg.image_size)
    } else {
        format!("{} (disk)", cfg.target_path)
    };
    let stack_disp = format!(
        "seal + rust-userspace={} + peloader/gui={}",
        if cfg.enable_rust_userspace { "yes" } else { "no" },
        if cfg.enable_peloader { "yes" } else { "no" }
    );

    println!("  [1]  Target Disk / Image  : {}", target_disp);
    println!("  [2]  Filesystem           : {}", cfg.filesystem);
    println!("  [3]  Hostname             : {}", cfg.hostname);
    println!("  [4]  Timezone & Locale    : {} / {}", cfg.timezone, cfg.locale);
    println!(
        "  [5]  User Account & Sudo  : {} (sudo: {})",
        cfg.username,
        if cfg.user_sudo { "yes" } else { "no" }
    );
    println!(
        "  [6]  Desktop Profile      : {} — {}",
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
    println!(
        "  [s] Save config   [l] Load config   [p] Dry-run preview"
    );
    println!(
        "  {}[i] Install Seal Linux{}   [q] Quit",
        GREEN, RESET
    );
    println!();
}

fn edit_target(cfg: &mut InstallConfig) {
    println!("\nChoose target type:");
    println!("  1) Physical disk / partitionless block device (GPT EFI + root)");
    println!("  2) Sparse loopback disk image (.img — safe, no real disk touched)");
    match prompt("Select [1-2]: ").as_str() {
        "2" => {
            cfg.target_mode = "image".to_string();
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
        _ => {
            cfg.target_mode = "disk".to_string();
            let disks = list_block_devices();
            if !disks.is_empty() {
                println!("Detected block devices:");
                for (i, d) in disks.iter().enumerate() {
                    println!("  {}) {}", i + 1, d);
                }
            }
            let choice = prompt("Enter disk number or device path (e.g. /dev/vda): ");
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
    println!("\nCommon timezones: UTC, America/Los_Angeles, America/New_York, Europe/London, Asia/Tokyo");
    let tz = prompt(&format!("Timezone [{}]: ", cfg.timezone));
    if !tz.is_empty() {
        cfg.timezone = tz;
    }
    let loc = prompt(&format!("Locale [{}]: ", cfg.locale));
    if !loc.is_empty() {
        cfg.locale = loc;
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
}

fn edit_profile(cfg: &mut InstallConfig) {
    println!("\nSelect desktop profile:");
    println!("  1) plasma-lite     — Lightweight KDE Plasma + Konsole + Dolphin + SDDM (Recommended)");
    println!("  2) minimal-console — Ultra-lightweight CLI only (~350 MB)");
    println!("  3) plasma-full     — KDE Plasma + Kate + Gwenview + Ark");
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
}

fn edit_boot_init(cfg: &mut InstallConfig) {
    println!("\nBootloader:");
    println!("  1) grub-efi     (UEFI GRUB, universal)");
    println!("  2) systemd-boot (minimal UEFI boot manager)");
    match prompt("Select [1-2]: ").as_str() {
        "1" => cfg.bootloader = "grub-efi".to_string(),
        "2" => cfg.bootloader = "systemd-boot".to_string(),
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
    println!("  1) zram     (lightweight compressed RAM swap, zero disk wear — Recommended)");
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
    println!("  1) live-clone      — Fast (~2 min) install from running Seal Linux Live ISO");
    println!("  2) lfs-from-source — Full from-scratch LFS + KDE Plasma compile (hours)");
    match prompt("Select [1-2]: ").as_str() {
        "1" => cfg.install_source = "live-clone".to_string(),
        "2" => cfg.install_source = "lfs-from-source".to_string(),
        _ => {}
    }
}

pub fn run_interactive(mut cfg: InstallConfig, default_dry_run: bool) -> Result<(), String> {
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
                println!(
                    "\n{}WARNING:{} This will ERASE and format {} ({})!",
                    ORANGE, RESET, cfg.target_path, cfg.target_mode
                );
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
