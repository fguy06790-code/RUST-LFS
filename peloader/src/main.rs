mod advapi32;
mod crt;
mod fmt;
mod handles;
mod kernel32;
mod kernel32_io;
mod kernel32_nls;
mod loader;
mod nt;
mod ntdll;
mod pe;
mod resources;
mod seh;
mod shlwapi;
mod stubs;
mod sys;
mod win32;
mod winpath;
mod ws2_32;

use std::env;
use std::fs;
use std::path::PathBuf;
use std::process;

const VERSION: &str = "0.2.0";

fn print_usage() {
    println!(
        "peloader {} — run x86-64 Windows programs (PE32+) on Linux",
        VERSION
    );
    println!();
    println!("USAGE:");
    println!("    peloader [OPTIONS] <file.exe> [args...]");
    println!();
    println!("OPTIONS:");
    println!("    --info                   Show headers and where each imported DLL comes from");
    println!("    --check                  Can peloader run it? Lists imported functions nobody provides");
    println!(
        "                             (exit 0: all covered, 3: functions missing, 4: not x86-64)"
    );
    println!(
        "    --trace                  Log mapping, relocations, DLL loading, imports and API calls"
    );
    println!("    --headless               Do not load the X11 GUI plugin (MessageBox prints to the terminal)");
    println!("    --dll-dir <dir>          Search <dir> for DLLs before C:\\windows\\system32 and LiberNT");
    println!("    --builtin <dll>          Use peloader's built-in <dll> (e.g. msvcrt) even if a real one exists");
    println!("    --prefer-native <dll>    Try a real <dll> from disk even for kernel-facing DLLs (experimental)");
    println!("    -V, --version            Show version and GUI plugin status");
    println!("    -h, --help               Show this help message");
    println!();
    println!(
        "DLLs: kernel-facing DLLs (ntdll, kernel32, user32, gdi32, advapi32...) are built in."
    );
    println!("Other DLLs are loaded from the program's folder, --dll-dir, $PELOADER_DLL_PATH,");
    println!(
        "C:\\windows\\system32 (= {}, filled by",
        winpath::system32_dir().display()
    );
    println!("peloader-import-windows-dlls) and LiberNT's /usr/lib/peloader/sys32.");
}

fn main() {
    let args: Vec<String> = env::args().collect();

    let mut info_only = false;
    let mut check_only = false;
    let mut trace = false;
    let mut headless = false;
    let mut exe_index: Option<usize> = None;

    let mut i = 1;
    while i < args.len() {
        match args[i].as_str() {
            "--info" => info_only = true,
            "--check" => check_only = true,
            "--trace" => trace = true,
            "--headless" => headless = true,
            "--dll-dir" | "--builtin" | "--prefer-native" => {
                let flag = args[i].clone();
                i += 1;
                if i >= args.len() {
                    eprintln!("peloader: {} requires a value", flag);
                    process::exit(2);
                }
                match flag.as_str() {
                    "--dll-dir" => loader::add_dll_search_dir(PathBuf::from(&args[i])),
                    "--builtin" => loader::add_force_builtin(&args[i]),
                    _ => loader::add_prefer_native(&args[i]),
                }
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

    let Some(exe_idx) = exe_index else {
        print_usage();
        process::exit(2);
    };

    let exe_arg = &args[exe_idx];
    let exe_path = {
        let p = PathBuf::from(exe_arg);
        if p.exists() {
            p
        } else {
            winpath::win_to_unix(exe_arg)
        }
    };
    let exe_path = fs::canonicalize(&exe_path).unwrap_or(exe_path);
    if let Some(parent) = exe_path.parent() {
        loader::add_dll_search_dir(parent.to_path_buf());
    }

    win32::set_trace(trace);
    win32::set_headless(headless);

    let raw = match fs::read(&exe_path) {
        Ok(bytes) => bytes,
        Err(e) => {
            eprintln!("peloader: failed to read '{}': {}", exe_arg, e);
            process::exit(1);
        }
    };
    let pe_file = match pe::PeFile::parse(&raw) {
        Ok(p) => p,
        Err(e) => {
            if check_only {
                // 32-bit programs, DOS programs, .NET-only images...: not for peloader.
                println!("unsupported: {}", e);
                process::exit(4);
            }
            eprintln!("peloader: invalid PE32+ executable '{}': {}", exe_arg, e);
            process::exit(1);
        }
    };

    if check_only {
        let kind = if pe_file.is_gui() { "gui" } else { "console" };
        let missing = loader::missing_imports(&pe_file, &raw);
        if missing.is_empty() {
            println!(
                "ok {}: peloader provides every function this program imports",
                kind
            );
            process::exit(0);
        }
        println!(
            "missing {}: {} imported function(s) not provided:",
            kind,
            missing.len()
        );
        for m in missing.iter().take(40) {
            println!("  {}", m);
        }
        if missing.len() > 40 {
            println!("  ... and {} more", missing.len() - 40);
        }
        process::exit(3);
    }

    if info_only {
        println!("File: {}", exe_path.display());
        pe_file.dump_info();
        println!("  Imports:");
        for (dll, source, count) in loader::describe_imports(&pe_file, &raw) {
            println!("    {:32} {:4} functions  <- {}", dll, count, source);
        }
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
            "peloader: warning: '{}' is a Windows GUI program, but `peloader-gui` (libpeloader_gui.so) \
             is not installed; window functions will not work.",
            exe_arg
        );
    }

    let exe_win = winpath::unix_to_win(&exe_path);
    kernel32::set_command_line(&kernel32_io::build_command_line(
        &exe_win,
        &args[exe_idx + 1..],
    ));
    seh::install_signal_handlers();

    let image = match loader::LoadedImage::load_main(&pe_file, &raw, &exe_path, trace) {
        Ok(img) => img,
        Err(e) => {
            eprintln!("peloader: load failed: {}", e);
            process::exit(1);
        }
    };

    match image.execute(trace) {
        Ok(code) => kernel32::exit_process(code),
        Err(e) => {
            eprintln!("peloader: execution error: {}", e);
            process::exit(1);
        }
    }
}
