//! `sealinstall` — Archinstall-style guided installer & configuration manager for Seal Linux.

mod config;
mod installer;
mod ui;

use std::env;
use std::path::PathBuf;
use std::process;

use config::InstallConfig;

const VERSION: &str = "0.2.0";

fn print_usage() {
    println!(
        "sealinstall {} — Guided installer & config manager for Seal Linux",
        VERSION
    );
    println!();
    println!("USAGE:");
    println!(
        "    sudo sealinstall               Guided install: disk, name, password, desktop, then it"
    );
    println!("                                   downloads KDE Plasma, Seal Store, Chrome and Windows support");
    println!("    sudo sealinstall --advanced    Menu with every option (dual boot, filesystem, bootloader, ...)");
    println!();
    println!("OPTIONS:");
    println!(
        "    --advanced             Open the full configuration menu instead of the guided install"
    );
    println!("    --config <file>        Load configuration file (like archinstall --config)");
    println!("    --save-default <file>  Write default Seal Linux config file and exit");
    println!("    --silent               Run installation non-interactively using --config");
    println!("    --dry-run              Preview partitioning & install commands safely");
    println!("    -V, --version          Show sealinstall version");
    println!("    -h, --help             Show this help message");
}

fn main() {
    let args: Vec<String> = env::args().collect();
    let mut cfg_path: Option<PathBuf> = None;
    let mut save_default: Option<PathBuf> = None;
    let mut silent = false;
    let mut dry_run = false;
    let mut advanced = false;

    let mut i = 1;
    while i < args.len() {
        match args[i].as_str() {
            "--config" => {
                i += 1;
                if i >= args.len() {
                    eprintln!("sealinstall: --config requires a file path");
                    process::exit(2);
                }
                cfg_path = Some(PathBuf::from(&args[i]));
            }
            "--save-default" => {
                i += 1;
                if i >= args.len() {
                    eprintln!("sealinstall: --save-default requires a file path");
                    process::exit(2);
                }
                save_default = Some(PathBuf::from(&args[i]));
            }
            "--silent" => silent = true,
            "--advanced" | "--menu" => advanced = true,
            "--dry-run" => dry_run = true,
            "-V" | "--version" => {
                println!("sealinstall {}", VERSION);
                return;
            }
            "-h" | "--help" => {
                print_usage();
                return;
            }
            other => {
                eprintln!("sealinstall: unknown option '{}' (try --help)", other);
                process::exit(2);
            }
        }
        i += 1;
    }

    if let Some(out) = save_default {
        let cfg = InstallConfig::default();
        match cfg.save(&out) {
            Ok(()) => {
                println!(
                    "Wrote default sealinstall configuration to {}",
                    out.display()
                );
                return;
            }
            Err(e) => {
                eprintln!("sealinstall: {}", e);
                process::exit(1);
            }
        }
    }

    // A loaded config is edited in the menu; a fresh install starts the guided questions.
    let guided = !advanced && cfg_path.is_none();
    let cfg = match cfg_path {
        Some(p) => match InstallConfig::load(&p) {
            Ok(c) => c,
            Err(e) => {
                eprintln!("sealinstall: {}", e);
                process::exit(1);
            }
        },
        None => InstallConfig::default(),
    };

    let res = if silent {
        installer::run_install(&cfg, dry_run)
    } else if guided {
        ui::run_guided(cfg, dry_run)
    } else {
        ui::run_interactive(cfg, dry_run)
    };

    if let Err(e) = res {
        eprintln!("sealinstall: {}", e);
        process::exit(1);
    }
}
