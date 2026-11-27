//! `sealflash` — Cross-platform Rust bootable USB creator for Seal Linux ISOs & raw images.

mod devices;
mod flash;
mod sha256;

use std::env;
use std::io::{self, Write};
use std::path::Path;
use std::process;

const VERSION: &str = "0.1.0";

fn print_usage() {
    println!(
        "sealflash {} — Bootable USB creator for Seal Linux (Linux & Windows)",
        VERSION
    );
    println!();
    println!("USAGE:");
    println!(
        "    sealflash                                            (Interactive USB flash wizard)"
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

fn run_interactive() -> Result<(), String> {
    println!("==============================================================");
    println!("  SEALFLASH {} — Seal Linux Bootable USB Creator", VERSION);
    println!("==============================================================");

    let img_path = prompt("Path to .iso or .img file: ");
    if img_path.is_empty() {
        return Err("no image path provided".into());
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
        let sel = prompt("Select drive number (or enter path): ");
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

    println!(
        "\nWARNING: ALL DATA ON '{}' WILL BE PERMANENTLY ERASED!",
        target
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

fn main() {
    let args: Vec<String> = env::args().collect();
    if args.len() == 1 {
        if let Err(e) = run_interactive() {
            eprintln!("sealflash: {}", e);
            process::exit(1);
        }
        return;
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
