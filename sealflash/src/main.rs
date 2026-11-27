//! `sealflash` - Cross-platform Rust bootable USB creator for Seal Linux ISOs & raw images.

mod devices;
mod flash;
mod sha256;

use std::env;
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::process;

const VERSION: &str = "0.1.0";

fn print_usage() {
    println!(
        "sealflash {} - Bootable USB creator for Seal Linux (Linux & Windows)",
        VERSION
    );
    println!();
    println!("USAGE:");
    println!(
        "    sealflash [image.iso]                                (Step-by-step wizard; also: drop an ISO on sealflash.exe)"
    );
    println!(
        "    sealflash list                                       (List removable USB drives)"
    );
    println!("    sealflash write <image.iso|.img> <device> [OPTIONS]  (Flash image to USB)");
    println!("    sealflash verify <image.iso|.img> <device>           (Verify USB SHA-256)");
    println!();
    println!("OPTIONS:");
    println!("    --no-verify             Skip SHA-256 readback verification after flashing");
    println!("    --allow-non-removable   Allow writing to a file or non-USB device");
    println!("    --yes                   Skip interactive YES confirmation prompt");
    println!("    --dry-run               Print steps without touching target device");
    println!("    -V, --version           Show version");
    println!("    -h, --help              Show help");
}

fn prompt(msg: &str) -> String {
    print!("{}", msg);
    let _ = io::stdout().flush();
    let mut s = String::new();
    let _ = io::stdin().read_line(&mut s);
    s.trim().to_string()
}

fn cmd_list() {
    let devs = devices::list_usb_devices();
    if devs.is_empty() {
        println!("No removable USB drives detected.");
        println!("(Plug in a USB drive, or pass a path explicitly with `sealflash write`.)");
        return;
    }
    println!("Detected removable USB drives:");
    for (i, d) in devs.iter().enumerate() {
        println!(
            "  {}) {:<20} {:>10}  {}",
            i + 1,
            d.path,
            d.size_human(),
            d.model
        );
    }
}

/// A path as typed or pasted: Windows "Copy as path" adds quotes, drag-and-drop may too.
fn clean_path(s: &str) -> String {
    s.trim_start_matches('\u{feff}') // byte-order mark from some Windows pipes
        .trim()
        .trim_matches('"')
        .trim_matches('\'')
        .to_string()
}

/// .iso / .img files next to sealflash itself, in the current folder and in Downloads.
fn find_images() -> Vec<PathBuf> {
    let mut dirs: Vec<PathBuf> = Vec::new();
    if let Some(dir) = env::current_exe()
        .ok()
        .and_then(|p| p.parent().map(Path::to_path_buf))
    {
        dirs.push(dir);
    }
    if let Ok(dir) = env::current_dir() {
        dirs.push(dir);
    }
    if let Some(home) = env::var_os("USERPROFILE").or_else(|| env::var_os("HOME")) {
        dirs.push(PathBuf::from(home).join("Downloads"));
    }
    let mut found: Vec<PathBuf> = Vec::new();
    for dir in dirs {
        let Ok(entries) = std::fs::read_dir(&dir) else {
            continue;
        };
        for e in entries.flatten() {
            let p = e.path();
            let ext = p
                .extension()
                .map(|x| x.to_string_lossy().to_ascii_lowercase())
                .unwrap_or_default();
            if (ext == "iso" || ext == "img") && p.is_file() && !found.contains(&p) {
                found.push(p);
            }
        }
    }
    // Seal Linux images first, newest first (an old download should not be the default).
    found.sort_by_key(|p| {
        let name = p
            .file_name()
            .unwrap_or_default()
            .to_string_lossy()
            .to_ascii_lowercase();
        let modified = std::fs::metadata(p).and_then(|m| m.modified()).ok();
        (!name.contains("seal"), std::cmp::Reverse(modified))
    });
    found
}

fn choose_image() -> Result<String, String> {
    let images = find_images();
    if images.is_empty() {
        let p = clean_path(&prompt(
            "Path to the .iso file (you can drag it into this window): ",
        ));
        return if p.is_empty() {
            Err("no image path provided".into())
        } else {
            Ok(p)
        };
    }
    println!("\nImages found:");
    for (i, p) in images.iter().enumerate() {
        let size = std::fs::metadata(p).map(|m| m.len()).unwrap_or(0);
        println!(
            "  {}) {}  ({:.0} MiB)",
            i + 1,
            p.display(),
            size as f64 / (1024.0 * 1024.0)
        );
    }
    let sel = clean_path(&prompt(
        "Pick a number (Enter = 1, the newest), or type/drag another file's path: ",
    ));
    if sel.is_empty() {
        return Ok(images[0].display().to_string());
    }
    match sel.parse::<usize>() {
        Ok(n) if (1..=images.len()).contains(&n) => Ok(images[n - 1].display().to_string()),
        _ => Ok(sel),
    }
}

fn run_interactive(image: Option<String>) -> Result<(), String> {
    println!("==============================================================");
    println!("  SEALFLASH {} - Seal Linux Bootable USB Creator", VERSION);
    println!("==============================================================");

    let img_path = match image {
        Some(p) => {
            println!("Image: {}", p);
            p
        }
        None => choose_image()?,
    };
    if !Path::new(&img_path).is_file() {
        return Err(format!("'{}' is not a file", img_path));
    }

    let devs = devices::list_usb_devices();
    let target = if devs.is_empty() {
        println!("No removable USB drives auto-detected.");
        prompt("Target USB device path (e.g. /dev/sdb or \\\\.\\PhysicalDrive1): ")
    } else {
        println!("\nRemovable USB drives:");
        for (i, d) in devs.iter().enumerate() {
            println!(
                "  {}) {:<20} {:>10}  {}",
                i + 1,
                d.path,
                d.size_human(),
                d.model
            );
        }
        let sel = clean_path(&prompt("Select drive number (or enter path): "));
        if let Ok(idx) = sel.parse::<usize>() {
            if idx >= 1 && idx <= devs.len() {
                devs[idx - 1].path.clone()
            } else {
                sel
            }
        } else {
            sel
        }
    };

    if target.is_empty() {
        return Err("no target USB device selected".into());
    }

    let label = devs
        .iter()
        .find(|d| d.path.eq_ignore_ascii_case(&target))
        .map(|d| format!("{} ({}, {})", target, d.model, d.size_human()))
        .unwrap_or_else(|| target.clone());
    println!(
        "\nWARNING: ALL DATA ON {} WILL BE PERMANENTLY ERASED!",
        label
    );
    if prompt("Type YES to flash: ") != "YES" {
        println!("Cancelled.");
        return Ok(());
    }

    flash::write_image(Path::new(&img_path), &target, true, false, false)
}

fn cmd_write(args: &[String]) -> Result<(), String> {
    if args.len() < 2 {
        return Err("usage: sealflash write <image.iso|.img> <device> [options]".into());
    }
    let img_path = Path::new(&args[0]);
    let dev_path = &args[1];
    let mut verify = true;
    let mut allow_non_removable = false;
    let mut yes = false;
    let mut dry_run = false;

    for flag in &args[2..] {
        match flag.as_str() {
            "--verify" => verify = true,
            "--no-verify" => verify = false,
            "--allow-non-removable" => allow_non_removable = true,
            "--yes" | "-y" => yes = true,
            "--dry-run" => dry_run = true,
            other => return Err(format!("unknown option '{}'", other)),
        }
    }

    if !yes && !dry_run {
        println!("WARNING: ALL DATA ON '{}' WILL BE ERASED!", dev_path);
        if prompt("Type YES to proceed: ") != "YES" {
            println!("Cancelled.");
            return Ok(());
        }
    }

    flash::write_image(img_path, dev_path, verify, allow_non_removable, dry_run)
}

/// True when sealflash has a console window of its own, i.e. it was double-clicked (or an
/// ISO was dropped on it) rather than run from a terminal. That window closes as soon as
/// sealflash exits, so the wizard waits for Enter first.
#[cfg(windows)]
fn own_console_window() -> bool {
    #[link(name = "kernel32")]
    extern "system" {
        fn GetConsoleProcessList(list: *mut u32, count: u32) -> u32;
    }
    let mut ids = [0u32; 2];
    unsafe { GetConsoleProcessList(ids.as_mut_ptr(), ids.len() as u32) == 1 }
}

#[cfg(not(windows))]
fn own_console_window() -> bool {
    false
}

fn main() {
    let args: Vec<String> = env::args().collect();
    // No arguments, or one image file (an ISO dropped onto sealflash.exe): the wizard.
    let dropped = (args.len() == 2 && Path::new(&args[1]).is_file()).then(|| args[1].clone());
    if args.len() == 1 || dropped.is_some() {
        let res = run_interactive(dropped);
        if let Err(e) = &res {
            eprintln!("sealflash: {}", e);
        }
        if own_console_window() {
            prompt("\nPress Enter to close this window...");
        }
        process::exit(if res.is_ok() { 0 } else { 1 });
    }

    let res = match args[1].as_str() {
        "-h" | "--help" | "help" => {
            print_usage();
            Ok(())
        }
        "-V" | "--version" | "version" => {
            println!("sealflash {}", VERSION);
            Ok(())
        }
        "list" | "ls" => {
            cmd_list();
            Ok(())
        }
        "write" | "flash" => cmd_write(&args[2..]),
        "verify" => {
            if args.len() != 4 {
                Err("usage: sealflash verify <image.iso|.img> <device>".into())
            } else {
                flash::verify_image(Path::new(&args[2]), &args[3])
            }
        }
        other => Err(format!(
            "unknown command '{}' (try 'sealflash --help')",
            other
        )),
    };

    if let Err(e) = res {
        eprintln!("sealflash: {}", e);
        process::exit(1);
    }
}
