//! `seal-store` — Unified Linux & Windows Software Center for Seal Linux.
//!
//! Bridges:
//!   - Linux GUI Software Manager (KDE Discover + Flatpak / Flathub)
//!   - Native `seal` LFS/BLFS package recipes (/usr/share/seal/recipes)
//!   - Windows Win32 app catalog via Microsoft's public `microsoft/winget-pkgs` repository
//!   - LiberNT x86-64 DLLs (/usr/lib/peloader/sys32) for `peloader`

use std::env;
use std::io::{self, Write};
use std::path::Path;
use std::process::{self, Command};

const VERSION: &str = "0.1.0";
const CYAN: &str = "\x1b[38;2;56;189;248m";
const ORANGE: &str = "\x1b[38;2;249;115;22m";
const DIM: &str = "\x1b[2m";
const BOLD: &str = "\x1b[1m";
const RESET: &str = "\x1b[0m";

fn print_usage() {
    println!(
        "seal-store {} — Unified Software Center (Linux Discover/Flathub + seal + Windows winget-pkgs)",
        VERSION
    );
    println!();
    println!("USAGE:");
    println!("    seal-store                        Launch interactive Software Center menu");
    println!("    seal-store gui                    Launch Linux Software Manager (KDE Discover)");
    println!("    seal-store search <query>         Search Flathub + seal recipes + winget-pkgs");
    println!("    seal-store install-linux <id>     Install a Linux app from Flathub (Flatpak)");
    println!("    seal-store install-seal <pkg>     Build & install a native Seal recipe");
    println!("    seal-store search-win <query>     Search Microsoft's public winget-pkgs catalog");
    println!("    seal-store install-libernt        Fetch & install LiberNT x86-64 DLLs for peloader");
    println!("    seal-store list                   List installed seal & Flatpak apps");
    println!("    seal-store -V | --version         Show version");
}

fn prompt(msg: &str) -> String {
    print!("{}", msg);
    let _ = io::stdout().flush();
    let mut s = String::new();
    let _ = io::stdin().read_line(&mut s);
    s.trim().to_string()
}

fn cmd_exists(name: &str) -> bool {
    if name.contains('/') {
        return Path::new(name).is_file();
    }
    if let Some(paths) = env::var_os("PATH") {
        for dir in env::split_paths(&paths) {
            if dir.join(name).is_file() {
                return true;
            }
        }
    }
    false
}

fn ensure_flathub() {
    if cmd_exists("flatpak") {
        let _ = Command::new("flatpak")
            .args([
                "remote-add",
                "--if-not-exists",
                "flathub",
                "https://dl.flathub.org/repo/flathub.flatpakrepo",
            ])
            .status();
    }
}

fn launch_gui_store() -> Result<(), String> {
    if cmd_exists("plasma-discover") {
        println!("==> Launching KDE Discover (Linux Software Manager)...");
        Command::new("plasma-discover")
            .spawn()
            .map_err(|e| format!("failed launching plasma-discover: {}", e))?;
        Ok(())
    } else if cmd_exists("gnome-software") {
        Command::new("gnome-software")
            .spawn()
            .map_err(|e| format!("failed launching gnome-software: {}", e))?;
        Ok(())
    } else {
        Err("KDE Discover (plasma-discover) is not installed on this system.".into())
    }
}

fn search_linux(query: &str) {
    println!("\n{}{}=== Linux Apps (Flathub / Flatpak) ==={}", BOLD, CYAN, RESET);
    if cmd_exists("flatpak") {
        ensure_flathub();
        let _ = Command::new("flatpak").args(["search", query]).status();
    } else {
        println!("  (flatpak not installed — install flatpak + plasma-discover for Flathub)");
    }

    println!("\n{}{}=== Native Seal Recipes (/usr/share/seal/recipes) ==={}", BOLD, CYAN, RESET);
    let mut found = 0;
    for dir in ["/usr/share/seal/recipes", "seal/recipes"] {
        if let Ok(rd) = std::fs::read_dir(dir) {
            for e in rd.flatten() {
                let name = e.file_name().to_string_lossy().into_owned();
                if query.is_empty()
                    || name.to_ascii_lowercase().contains(&query.to_ascii_lowercase())
                {
                    println!("  seal recipe: {}", name);
                    found += 1;
                }
            }
            if found > 0 {
                break;
            }
        }
    }
    if found == 0 {
        println!("  (no matching local seal recipes)");
    }
}

fn search_windows_winget(query: &str) {
    println!(
        "\n{}{}=== Windows Win32 Catalog (microsoft/winget-pkgs) ==={}",
        BOLD, ORANGE, RESET
    );
    println!(
        "{}Note: Official Microsoft Store UWP/MSIX DRM apps require Windows; searching open Win32 winget-pkgs manifests.{}",
        DIM, RESET
    );
    if !cmd_exists("python3") {
        println!("  (python3 required to query winget-pkgs GitHub catalog)");
        return;
    }

    let py = r#"
import json, sys, urllib.parse, urllib.request
q = urllib.parse.quote(sys.argv[1])
url = f"https://api.github.com/search/code?q={q}+repo:microsoft/winget-pkgs+path:manifests+extension:yaml&per_page=10"
req = urllib.request.Request(url, headers={"User-Agent": "seal-store/0.1"})
try:
    with urllib.request.urlopen(req, timeout=12) as r:
        data = json.loads(r.read())
    seen = set()
    for item in data.get("items", []):
        parts = item.get("path", "").split("/")
        if len(parts) >= 4:
            pkg_id = f"{parts[2]}.{parts[3]}"
            if pkg_id not in seen:
                seen.add(pkg_id)
                print(f"  {pkg_id:38s}  https://github.com/microsoft/winget-pkgs/tree/master/{'/'.join(parts[:4])}")
    if not seen:
        print("  (no winget-pkgs matches — GitHub search API may require auth or try a broader term)")
except Exception as e:
    print(f"  Browse Windows catalog online: https://winget.run/search?query={q}")
    print(f"  (GitHub API note: {e})")
"#;
    let _ = Command::new("python3").args(["-c", py, query]).status();
}

fn install_linux_flatpak(app_id: &str) -> Result<(), String> {
    if !cmd_exists("flatpak") {
        return Err("flatpak is not installed".into());
    }
    ensure_flathub();
    let status = Command::new("flatpak")
        .args(["install", "-y", "flathub", app_id])
        .status()
        .map_err(|e| format!("flatpak failed: {}", e))?;
    if !status.success() {
        return Err(format!("flatpak install failed for '{}'", app_id));
    }
    Ok(())
}

fn install_seal_pkg(pkg: &str) -> Result<(), String> {
    if !cmd_exists("seal") {
        return Err("seal package manager is not installed".into());
    }
    let recipes_dir = if Path::new("/usr/share/seal/recipes").is_dir() {
        "/usr/share/seal/recipes"
    } else {
        "seal/recipes"
    };
    let status = Command::new("seal")
        .args([
            "build-tree",
            recipes_dir,
            pkg,
            "--out-dir",
            "/var/cache/seal",
            "--install",
        ])
        .status()
        .map_err(|e| format!("seal failed: {}", e))?;
    if !status.success() {
        return Err(format!("seal build-tree failed for '{}'", pkg));
    }
    Ok(())
}

fn install_libernt_dlls() -> Result<(), String> {
    let script = if Path::new("/usr/share/seal/libernt-dlls.sh").is_file() {
        "/usr/share/seal/libernt-dlls.sh"
    } else if Path::new("lfs-pkg/libernt-dlls.sh").is_file() {
        "lfs-pkg/libernt-dlls.sh"
    } else {
        return Err("libernt-dlls.sh helper not found".into());
    };
    let status = Command::new("sh")
        .arg(script)
        .status()
        .map_err(|e| format!("failed launching libernt-dlls.sh: {}", e))?;
    if !status.success() {
        return Err("libernt-dlls.sh failed".into());
    }
    Ok(())
}

fn list_installed() {
    println!("{}{}=== Installed Seal Packages ==={}", BOLD, CYAN, RESET);
    if cmd_exists("seal") {
        let _ = Command::new("seal").arg("list").status();
    } else {
        println!("  (seal not in PATH)");
    }

    println!("\n{}{}=== Installed Flatpak / Flathub Apps ==={}", BOLD, CYAN, RESET);
    if cmd_exists("flatpak") {
        let _ = Command::new("flatpak").args(["list", "--app"]).status();
    } else {
        println!("  (flatpak not installed)");
    }

    let sys32 = Path::new("/usr/lib/peloader/sys32");
    let dll_count = std::fs::read_dir(sys32)
        .map(|rd| {
            rd.flatten()
                .filter(|e| {
                    e.file_name()
                        .to_string_lossy()
                        .to_ascii_lowercase()
                        .ends_with(".dll")
                })
                .count()
        })
        .unwrap_or(0);
    println!(
        "\n{}{}=== LiberNT / Windows DLLs (/usr/lib/peloader/sys32) ==={}\n  {} PE32+ DLL(s) installed",
        BOLD, ORANGE, RESET, dll_count
    );
}

fn run_interactive() {
    loop {
        println!();
        println!(
            "{}{}================================================================{}",
            BOLD, CYAN, RESET
        );
        println!(
            "{}{}  SEAL STORE {} — Linux Software Manager & Windows App Catalog{}",
            BOLD, CYAN, VERSION, RESET
        );
        println!(
            "{}{}================================================================{}",
            BOLD, CYAN, RESET
        );
        println!("  [1] Open Linux Software Manager GUI (KDE Discover + Flathub)");
        println!("  [2] Search Linux apps (Flathub + Seal recipes)");
        println!("  [3] Install a Linux app from Flathub (Flatpak ID)");
        println!("  [4] Install a native Seal package (seal recipes)");
        println!("  [5] Search Windows apps (Microsoft winget-pkgs catalog)");
        println!("  [6] Install / Update LiberNT x86-64 DLLs (/usr/lib/peloader/sys32)");
        println!("  [7] List installed apps & DLL count");
        println!("  [q] Quit");
        println!();

        match prompt("seal-store> ").as_str() {
            "1" => {
                if let Err(e) = launch_gui_store() {
                    eprintln!("Error: {}", e);
                }
            }
            "2" => {
                let q = prompt("Search Linux apps: ");
                if !q.is_empty() {
                    search_linux(&q);
                }
            }
            "3" => {
                let id = prompt("Flathub Application ID (e.g. org.mozilla.firefox): ");
                if !id.is_empty() {
                    if let Err(e) = install_linux_flatpak(&id) {
                        eprintln!("Error: {}", e);
                    }
                }
            }
            "4" => {
                let pkg = prompt("Seal recipe name (e.g. peloader-gui, libernt-dlls): ");
                if !pkg.is_empty() {
                    if let Err(e) = install_seal_pkg(&pkg) {
                        eprintln!("Error: {}", e);
                    }
                }
            }
            "5" => {
                let q = prompt("Search Windows winget-pkgs (e.g. 7zip, notepad++): ");
                if !q.is_empty() {
                    search_windows_winget(&q);
                }
            }
            "6" => {
                if let Err(e) = install_libernt_dlls() {
                    eprintln!("Error: {}", e);
                }
            }
            "7" => list_installed(),
            "q" | "Q" => break,
            _ => println!("Choose 1-7 or q."),
        }
    }
}

fn main() {
    let args: Vec<String> = env::args().collect();
    if args.len() == 1 {
        run_interactive();
        return;
    }

    let res = match args[1].as_str() {
        "-h" | "--help" | "help" => {
            print_usage();
            Ok(())
        }
        "-V" | "--version" | "version" => {
            println!("seal-store {}", VERSION);
            Ok(())
        }
        "gui" => launch_gui_store(),
        "list" | "ls" => {
            list_installed();
            Ok(())
        }
        "search" => {
            if args.len() < 3 {
                Err("usage: seal-store search <query>".into())
            } else {
                let q = args[2..].join(" ");
                search_linux(&q);
                search_windows_winget(&q);
                Ok(())
            }
        }
        "search-win" => {
            if args.len() < 3 {
                Err("usage: seal-store search-win <query>".into())
            } else {
                search_windows_winget(&args[2..].join(" "));
                Ok(())
            }
        }
        "install-linux" => {
            if args.len() != 3 {
                Err("usage: seal-store install-linux <flathub_app_id>".into())
            } else {
                install_linux_flatpak(&args[2])
            }
        }
        "install-seal" => {
            if args.len() != 3 {
                Err("usage: seal-store install-seal <recipe_name>".into())
            } else {
                install_seal_pkg(&args[2])
            }
        }
        "install-libernt" => install_libernt_dlls(),
        other => Err(format!("unknown command '{}' (try 'seal-store --help')", other)),
    };

    if let Err(e) = res {
        eprintln!("seal-store: {}", e);
        process::exit(1);
    }
}
