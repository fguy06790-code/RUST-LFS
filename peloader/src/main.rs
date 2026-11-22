mod loader;
mod pe;
mod sys;
mod win32;

use std::env;
use std::fs;
use std::process;

const VERSION: &str = "0.1.0";

fn print_usage() {
    println!("peloader {} — Educational x86-64 Windows PE32+ loader for LFS", VERSION);
    println!();
    println!("USAGE:");
    println!("    peloader [OPTIONS] <file.exe> [args...]");
    println!();
    println!("OPTIONS:");
    println!("    --info                   Print PE32+ header & section summary without executing");
    println!("    --trace                  Log memory mapping, relocations, DLLs, IAT, and Win32 calls");
    println!("    --headless               Disable X11 GUI plugin (text fallback for MessageBoxA)");
    println!("    --dll-dir <dir>          Prepend directory to external DLL search path (e.g. LiberNT sys32)");
    println!("    --prefer-native <dll>    Prefer loading <dll> from disk over built-in Rust stub");
    println!("    -V, --version            Show version and GUI plugin status");
    println!("    -h, --help               Show this help message");
}

fn main() {
    let args: Vec<String> = env::args().collect();

    let mut info_only = false;
    let mut trace = false;
    let mut headless = false;
    let mut exe_index: Option<usize> = None;

    let mut i = 1;
    while i < args.len() {
        match args[i].as_str() {
            "--info" => info_only = true,
            "--trace" => trace = true,
            "--headless" => headless = true,
            "--dll-dir" => {
                i += 1;
                if i >= args.len() {
                    eprintln!("peloader: --dll-dir requires a directory path");
                    process::exit(2);
                }
                loader::add_dll_search_dir(std::path::PathBuf::from(&args[i]));
            }
            "--prefer-native" => {
                i += 1;
                if i >= args.len() {
                    eprintln!("peloader: --prefer-native requires a DLL name");
                    process::exit(2);
                }
                loader::add_prefer_native(&args[i]);
            }
            "-h" | "--help" => {
                print_usage();
                return;
            }
            "-V" | "--version" => {
                println!(
                    "peloader {} (gui plugin: {})",
                    VERSION,
                    if win32::has_gui_plugin() {
                        "installed"
                    } else {
                        "not installed"
                    }
                );
                return;
            }
            "--" => {
                if i + 1 < args.len() {
                    exe_index = Some(i + 1);
                }
                break;
            }
            s if s.starts_with('-') => {
                eprintln!("peloader: unknown option '{}'", s);
                eprintln!("Try 'peloader --help' for more information.");
                process::exit(2);
            }
            _ => {
                exe_index = Some(i);
                break;
            }
        }
        i += 1;
    }

    let exe_idx = match exe_index {
        Some(idx) => idx,
        None => {
            print_usage();
            process::exit(2);
        }
    };

    let exe_path = &args[exe_idx];
    let pe_args = &args[exe_idx..];

    if let Some(parent) = std::path::Path::new(exe_path).parent() {
        if !parent.as_os_str().is_empty() {
            loader::add_dll_search_dir(parent.to_path_buf());
        }
    }

    win32::set_trace(trace);
    win32::set_headless(headless);
    win32::set_command_line(pe_args.join(" "));

    let raw = match fs::read(exe_path) {
        Ok(bytes) => bytes,
        Err(e) => {
            eprintln!("peloader: failed to read '{}': {}", exe_path, e);
            process::exit(1);
        }
    };

    let pe_file = match pe::PeFile::parse(&raw) {
        Ok(p) => p,
        Err(e) => {
            eprintln!("peloader: invalid PE32+ executable '{}': {}", exe_path, e);
            process::exit(1);
        }
    };

    if info_only {
        println!("File: {}", exe_path);
        pe_file.dump_info();
        println!(
            "  Graphical Plugin:   {}",
            if win32::has_gui_plugin() {
                "detected (libpeloader_gui.so)"
            } else {
                "not installed (install peloader-gui for GUI PE executables)"
            }
        );
        return;
    }

    if pe_file.is_gui() && !headless && !win32::has_gui_plugin() {
        eprintln!(
            "peloader: warning: '{}' targets WINDOWS_GUI subsystem, but `peloader-gui` \
             (libpeloader_gui.so) is not installed.",
            exe_path
        );
    }

    let image = match loader::LoadedImage::load(&pe_file, &raw, trace) {
        Ok(img) => img,
        Err(e) => {
            eprintln!("peloader: load failed: {}", e);
            process::exit(1);
        }
    };

    match image.execute(trace) {
        Ok(code) => process::exit(code as i32),
        Err(e) => {
            eprintln!("peloader: execution error: {}", e);
            process::exit(1);
        }
    }
}
