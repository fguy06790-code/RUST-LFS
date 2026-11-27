//! seal-settings — Lightweight zero-dependency System Settings CLI/TUI & KDE KCM bridge
//! for Seal Linux (Display, Audio, Network, Bluetooth, Power, Appearance, Bootloader, Win32).

use std::env;
use std::fs;
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::process::{self, Command};

const VERSION: &str = "0.2.0";

/// Exit quietly when the reader of our output goes away (`seal-settings info | head`).
fn default_sigpipe() {
    extern "C" {
        fn signal(signum: i32, handler: usize) -> usize;
    }
    // SIGPIPE = 13, SIG_DFL = 0 on Linux.
    unsafe {
        signal(13, 0);
    }
}

fn main() {
    default_sigpipe();
    let args: Vec<String> = env::args().collect();
    if args.len() == 1 {
        run_interactive_menu();
        return;
    }

    let code = match args[1].as_str() {
        "-h" | "--help" | "help" => {
            print_help();
            0
        }
        "-V" | "--version" | "version" => {
            println!("seal-settings {} (Seal Linux Settings Center)", VERSION);
            0
        }
        "gui" => cmd_gui(args.get(2).map(|s| s.as_str())),
        "display" | "monitor" | "screen" => cmd_display(&args[2..]),
        "audio" | "sound" | "volume" => cmd_audio(&args[2..]),
        "network" | "wifi" | "net" => cmd_network(&args[2..]),
        "bluetooth" | "bt" => cmd_bluetooth(&args[2..]),
        "power" | "battery" => cmd_power(&args[2..]),
        "customize" | "appearance" | "theme" | "icons" | "widgets" | "dock" | "browser" => {
            cmd_appearance(&args[2..])
        }
        "system" | "sys" | "time" | "keyboard" | "hostname" => cmd_system(&args[2..]),
        "bootloader" | "boot" => cmd_bootloader(&args[2..]),
        "win32" | "peloader" => cmd_win32(&args[2..]),
        "info" | "about" | "status" => {
            cmd_info();
            0
        }
        other => {
            eprintln!("seal-settings: unknown section '{}' (try --help)", other);
            2
        }
    };
    if code != 0 {
        process::exit(code);
    }
}

fn print_help() {
    println!(
        "seal-settings {} — Seal Linux System Settings Center",
        VERSION
    );
    println!();
    println!("USAGE:");
    println!("    seal-settings                                 Interactive settings menu");
    println!("    seal-settings gui [panel]                     Open KDE System Settings GUI");
    println!("        panels: display | audio | network | bluetooth | power | appearance | keyboard | datetime | users | sddm | about");
    println!("    seal-settings display [list|set|scale|rotate|primary|enable|disable|brightness|nightlight|gui]");
    println!("    seal-settings audio [status|volume <0-150%>|mute|gui]");
    println!("    seal-settings network [status|wifi <on|off>|scan|connect <ssid> [pass]|saved|forget <name>|gui]");
    println!("    seal-settings bluetooth [status|on|off|scan|gui]");
    println!("    seal-settings power [status|profile <performance|balanced|power-saver>|gui]");
    println!("    seal-settings customize [status|widgets <on|off|edit>|dock <bottom|left|right>|browser [app]|icons <theme>|rice-reset|baloo <on|off>|effects <lite|full>|gui]");
    println!("    seal-settings system [status|hostname [name]|timezone [tz]|keyboard [layout]|disk|services]");
    println!("    seal-settings bootloader [status|timeout <sec>|default <idx>]");
    println!("    seal-settings win32 [status|install-libernt]");
    println!("    seal-settings info                            Show hardware & Seal OS summary");
    println!("    seal-settings --version | --help");
}

fn has_cmd(name: &str) -> bool {
    if let Ok(path_var) = env::var("PATH") {
        for dir in env::split_paths(&path_var) {
            let full = dir.join(name);
            if full.is_file() {
                return true;
            }
        }
    }
    false
}

fn run_cmd(prog: &str, args: &[&str]) -> i32 {
    match Command::new(prog).args(args).status() {
        Ok(s) => s.code().unwrap_or(1),
        Err(e) => {
            eprintln!("seal-settings: failed running '{}': {}", prog, e);
            1
        }
    }
}

fn capture_cmd(prog: &str, args: &[&str]) -> Option<String> {
    let out = Command::new(prog).args(args).output().ok()?;
    if out.status.success() {
        Some(String::from_utf8_lossy(&out.stdout).into_owned())
    } else {
        None
    }
}

/// Connects to a Wi-Fi network without putting the password on any command line, where
/// every user on the machine could read it (`ps`, /proc/<pid>/cmdline).
///
/// No password given: nmcli asks for it itself, with hidden typing (open networks just
/// connect). Password given: it is written to nmcli's standard input (`--ask` mode).
fn wifi_connect(ssid: &str, password: Option<&str>) -> i32 {
    let args = ["--ask", "device", "wifi", "connect", ssid];
    let Some(pass) = password else {
        return run_cmd("nmcli", &args);
    };
    eprintln!(
        "note: a password typed on the command line stays in your shell history; \
         next time leave it out and type it when asked."
    );
    let child = Command::new("nmcli")
        .args(args)
        .stdin(process::Stdio::piped())
        .spawn();
    let mut child = match child {
        Ok(c) => c,
        Err(e) => {
            eprintln!("seal-settings: failed to run nmcli: {}", e);
            return 1;
        }
    };
    if let Some(mut stdin) = child.stdin.take() {
        // nmcli reads the secret as one line; a failed write shows up as nmcli's own error.
        let _ = writeln!(stdin, "{}", pass);
    }
    match child.wait() {
        Ok(status) => status.code().unwrap_or(1),
        Err(e) => {
            eprintln!("seal-settings: nmcli failed: {}", e);
            1
        }
    }
}

fn prompt(msg: &str) -> String {
    print!("{}", msg);
    let _ = io::stdout().flush();
    let mut line = String::new();
    let _ = io::stdin().read_line(&mut line);
    line.trim().to_string()
}

// ---------------------------------------------------------------------------
// KDE System Settings GUI launcher
// ---------------------------------------------------------------------------

fn cmd_gui(panel: Option<&str>) -> i32 {
    let bin = if has_cmd("systemsettings") {
        "systemsettings"
    } else if has_cmd("systemsettings5") {
        "systemsettings5"
    } else {
        eprintln!(
            "seal-settings: KDE System Settings GUI is not installed (running in console mode)."
        );
        eprintln!(
            "Use `seal-settings display`, `audio`, `network`, `power`, etc. in the terminal."
        );
        return 1;
    };

    let kcm = match panel {
        None => return run_cmd(bin, &[]),
        Some("display") | Some("monitor") | Some("screen") => "kcm_kscreen",
        Some("audio") | Some("sound") => "kcm_pulseaudio",
        Some("network") | Some("wifi") => "kcm_networkmanagement",
        Some("bluetooth") | Some("bt") => "kcm_bluetooth",
        Some("power") | Some("battery") => "kcm_powerdevilprofilesconfig",
        Some("appearance") | Some("theme") => "kcm_lookandfeel",
        Some("icons") => "kcm_icons",
        Some("keyboard") | Some("input") => "kcm_keyboard",
        Some("mouse") | Some("touchpad") => "kcm_mouse",
        Some("datetime") | Some("time") | Some("timezone") => "kcm_clock",
        Some("users") | Some("user") => "kcm_users",
        Some("sddm") | Some("login") => "kcm_sddm",
        Some("about") | Some("info") => "kcm_about-distro",
        Some(raw) => raw,
    };
    run_cmd(bin, &[kcm])
}

// ---------------------------------------------------------------------------
// Display & Monitor Settings (kscreen-doctor / xrandr / /sys/class/drm)
// ---------------------------------------------------------------------------

fn cmd_display(args: &[String]) -> i32 {
    let sub = args.first().map(|s| s.as_str()).unwrap_or("list");
    match sub {
        "list" | "status" => {
            println!("=== Display & Monitor Settings ===");
            if has_cmd("kscreen-doctor") {
                return run_cmd("kscreen-doctor", &["-o"]);
            }
            if has_cmd("xrandr") && env::var_os("DISPLAY").is_some() {
                return run_cmd("xrandr", &["--query"]);
            }
            // Fallback: read DRM connector status directly from sysfs
            let mut found = false;
            if let Ok(entries) = fs::read_dir("/sys/class/drm") {
                for entry in entries.flatten() {
                    let name = entry.file_name().to_string_lossy().into_owned();
                    if !name.contains('-') {
                        continue;
                    }
                    let status_path = entry.path().join("status");
                    if let Ok(status) = fs::read_to_string(&status_path) {
                        let st = status.trim();
                        let modes = fs::read_to_string(entry.path().join("modes"))
                            .unwrap_or_default()
                            .lines()
                            .take(4)
                            .collect::<Vec<_>>()
                            .join(", ");
                        println!("  {:<18} status={:<12} modes=[{}]", name, st, modes);
                        found = true;
                    }
                }
            }
            if !found {
                println!("  No active graphical display detected (headless / WSL / TTY).");
                println!(
                    "  On KDE Plasma, use `seal-settings gui display` or `kscreen-doctor -o`."
                );
            }
            0
        }
        "set" => {
            // Usage: seal-settings display set <output> <WxH[@Hz]>
            if args.len() < 3 {
                eprintln!("Usage: seal-settings display set <output> <WxH[@Hz]>");
                eprintln!("Example: seal-settings display set DP-1 1920x1080@144");
                return 2;
            }
            let out = &args[1];
            let mode = &args[2];
            if has_cmd("kscreen-doctor") {
                let spec = format!("output.{}.mode.{}", out, mode);
                return run_cmd("kscreen-doctor", &[&spec]);
            }
            if has_cmd("xrandr") {
                if let Some((res, hz)) = mode.split_once('@') {
                    return run_cmd("xrandr", &["--output", out, "--mode", res, "--rate", hz]);
                }
                return run_cmd("xrandr", &["--output", out, "--mode", mode]);
            }
            eprintln!("seal-settings: neither kscreen-doctor nor xrandr found.");
            1
        }
        "scale" => {
            // Usage: seal-settings display scale <output> <factor e.g. 1.25>
            if args.len() < 3 {
                eprintln!("Usage: seal-settings display scale <output> <factor>");
                eprintln!("Example: seal-settings display scale eDP-1 1.25");
                return 2;
            }
            if has_cmd("kscreen-doctor") {
                let spec = format!("output.{}.scale.{}", args[1], args[2]);
                return run_cmd("kscreen-doctor", &[&spec]);
            }
            eprintln!("seal-settings: HiDPI fractional scaling requires KDE `kscreen-doctor`.");
            1
        }
        "rotate" | "rotation" => {
            // Usage: seal-settings display rotate <output> <normal|left|right|inverted>
            if args.len() < 3 {
                eprintln!(
                    "Usage: seal-settings display rotate <output> <normal|left|right|inverted>"
                );
                return 2;
            }
            let out = &args[1];
            let dir = args[2].as_str();
            let kdir = match dir {
                "normal" | "none" | "0" => "none",
                "left" | "90" => "left",
                "inverted" | "180" => "inverted",
                "right" | "270" => "right",
                _ => {
                    eprintln!("seal-settings: rotation must be normal, left, right, or inverted");
                    return 2;
                }
            };
            if has_cmd("kscreen-doctor") {
                let spec = format!("output.{}.rotation.{}", out, kdir);
                return run_cmd("kscreen-doctor", &[&spec]);
            }
            if has_cmd("xrandr") {
                let xdir = if kdir == "none" { "normal" } else { kdir };
                return run_cmd("xrandr", &["--output", out, "--rotate", xdir]);
            }
            eprintln!("seal-settings: neither kscreen-doctor nor xrandr found.");
            1
        }
        "primary" => {
            let Some(out) = args.get(1) else {
                eprintln!("Usage: seal-settings display primary <output>");
                return 2;
            };
            if has_cmd("kscreen-doctor") {
                let spec = format!("output.{}.primary", out);
                return run_cmd("kscreen-doctor", &[&spec]);
            }
            if has_cmd("xrandr") {
                return run_cmd("xrandr", &["--output", out, "--primary"]);
            }
            eprintln!("seal-settings: neither kscreen-doctor nor xrandr found.");
            1
        }
        "enable" | "disable" => {
            let Some(out) = args.get(1) else {
                eprintln!("Usage: seal-settings display {} <output>", sub);
                return 2;
            };
            if has_cmd("kscreen-doctor") {
                let spec = format!("output.{}.{}", out, sub);
                return run_cmd("kscreen-doctor", &[&spec]);
            }
            if has_cmd("xrandr") {
                let flag = if sub == "enable" { "--auto" } else { "--off" };
                return run_cmd("xrandr", &["--output", out, flag]);
            }
            eprintln!("seal-settings: neither kscreen-doctor nor xrandr found.");
            1
        }
        "brightness" => {
            let backlights = backlight_devices();
            if args.len() < 2 {
                if backlights.is_empty() {
                    println!("  No laptop backlight sysfs device found.");
                }
                for dev in &backlights {
                    let cur = read_u64(&dev.join("brightness")).unwrap_or(0);
                    let max = read_u64(&dev.join("max_brightness")).unwrap_or(1).max(1);
                    println!(
                        "  Backlight {}: {}% ({}/{})",
                        dev.file_name().unwrap_or_default().to_string_lossy(),
                        cur * 100 / max,
                        cur,
                        max
                    );
                }
                return 0;
            }
            let pct: u64 = match args[1].trim_end_matches('%').parse() {
                Ok(v) if v <= 100 => v,
                _ => {
                    eprintln!("seal-settings: brightness must be 0..100");
                    return 2;
                }
            };
            if has_cmd("brightnessctl") {
                let arg = format!("{}%", pct);
                return run_cmd("brightnessctl", &["set", &arg]);
            }
            if backlights.is_empty() {
                eprintln!("seal-settings: no adjustable backlight found.");
                return 1;
            }
            // Some laptops list more than one device (e.g. acpi_video0 and intel_backlight)
            // and only one of them changes the screen, so set them all.
            let mut set_any = false;
            for dev in &backlights {
                let max = read_u64(&dev.join("max_brightness")).unwrap_or(100);
                let target = max * pct / 100;
                let p = dev.join("brightness");
                set_any |= write_root(&p.to_string_lossy(), &format!("{}\n", target));
            }
            if !set_any {
                eprintln!("seal-settings: failed setting brightness (try sudo)");
                return 1;
            }
            println!("Brightness set to {}%", pct);
            0
        }
        "nightlight" => {
            let state = args.get(1).map(|s| s.as_str()).unwrap_or("toggle");
            let kwrite = if has_cmd("kwriteconfig6") {
                "kwriteconfig6"
            } else if has_cmd("kwriteconfig5") {
                "kwriteconfig5"
            } else {
                eprintln!("seal-settings: KDE kwriteconfig not installed.");
                return 1;
            };
            let val = match state {
                "on" | "true" | "1" => "true",
                "off" | "false" | "0" => "false",
                _ => "true",
            };
            let rc = run_cmd(
                kwrite,
                &[
                    "--file",
                    "kwinrc",
                    "--group",
                    "NightColor",
                    "--key",
                    "Active",
                    val,
                ],
            );
            if rc == 0 {
                kwin_reconfigure();
                println!("Night Light {}.", if val == "true" { "on" } else { "off" });
            }
            rc
        }
        "gui" => cmd_gui(Some("display")),
        _ => {
            eprintln!("Usage: seal-settings display [list|set <out> <WxH@Hz>|scale <out> <f>|rotate <out> <dir>|primary <out>|enable|disable|brightness [0-100]|nightlight <on|off>|gui]");
            2
        }
    }
}

// ---------------------------------------------------------------------------
// Audio Settings (PipeWire wpctl / PulseAudio pactl)
// ---------------------------------------------------------------------------

fn cmd_audio(args: &[String]) -> i32 {
    let sub = args.first().map(|s| s.as_str()).unwrap_or("status");
    match sub {
        "status" => {
            println!("=== Audio Settings ===");
            if has_cmd("wpctl") {
                return run_cmd("wpctl", &["status"]);
            }
            if has_cmd("pactl") {
                return run_cmd("pactl", &["info"]);
            }
            println!("  PipeWire (`wpctl`) / PulseAudio (`pactl`) not active in this session.");
            0
        }
        "volume" => {
            let Some(val) = args.get(1) else {
                eprintln!("Usage: seal-settings audio volume <0-150%>");
                return 2;
            };
            let pct = if val.ends_with('%') {
                val.clone()
            } else {
                format!("{}%", val)
            };
            if has_cmd("wpctl") {
                return run_cmd("wpctl", &["set-volume", "@DEFAULT_AUDIO_SINK@", &pct]);
            }
            if has_cmd("pactl") {
                return run_cmd("pactl", &["set-sink-volume", "@DEFAULT_SINK@", &pct]);
            }
            eprintln!("seal-settings: neither wpctl nor pactl found.");
            1
        }
        "mute" => {
            if has_cmd("wpctl") {
                return run_cmd("wpctl", &["set-mute", "@DEFAULT_AUDIO_SINK@", "toggle"]);
            }
            if has_cmd("pactl") {
                return run_cmd("pactl", &["set-sink-mute", "@DEFAULT_SINK@", "toggle"]);
            }
            eprintln!("seal-settings: neither wpctl nor pactl found.");
            1
        }
        "gui" => cmd_gui(Some("audio")),
        _ => {
            eprintln!("Usage: seal-settings audio [status|volume <0-150%>|mute|gui]");
            2
        }
    }
}

// ---------------------------------------------------------------------------
// Network & Wi-Fi Settings (NetworkManager nmcli / ip)
// ---------------------------------------------------------------------------

fn cmd_network(args: &[String]) -> i32 {
    let sub = args.first().map(|s| s.as_str()).unwrap_or("status");
    match sub {
        "status" => {
            println!("=== Network & Wi-Fi Settings ===");
            if has_cmd("nmcli") {
                let _ = run_cmd("nmcli", &["general", "status"]);
                return run_cmd("nmcli", &["device", "status"]);
            }
            if has_cmd("ip") {
                return run_cmd("ip", &["-br", "addr"]);
            }
            println!("  No network CLI (nmcli / ip) available.");
            0
        }
        "scan" => {
            if has_cmd("nmcli") {
                return run_cmd("nmcli", &["device", "wifi", "list", "--rescan", "yes"]);
            }
            eprintln!("seal-settings: NetworkManager (`nmcli`) not installed.");
            1
        }
        "wifi" => {
            let mode = args.get(1).map(|s| s.as_str()).unwrap_or("status");
            if !has_cmd("nmcli") {
                eprintln!("seal-settings: NetworkManager (`nmcli`) not installed.");
                return 1;
            }
            match mode {
                "on" | "enable" => run_cmd("nmcli", &["radio", "wifi", "on"]),
                "off" | "disable" => run_cmd("nmcli", &["radio", "wifi", "off"]),
                "status" => run_cmd("nmcli", &["radio", "wifi"]),
                _ => {
                    eprintln!("Usage: seal-settings network wifi <on|off|status>");
                    2
                }
            }
        }
        "connect" => {
            if args.len() < 2 {
                eprintln!("Usage: seal-settings network connect <SSID> [password]");
                eprintln!("       (leave the password out to type it hidden)");
                return 2;
            }
            if !has_cmd("nmcli") {
                eprintln!("seal-settings: NetworkManager (`nmcli`) not installed.");
                return 1;
            }
            wifi_connect(&args[1], args.get(2).map(|s| s.as_str()))
        }
        "saved" | "connections" => {
            if has_cmd("nmcli") {
                return run_cmd("nmcli", &["connection", "show"]);
            }
            eprintln!("seal-settings: NetworkManager (`nmcli`) not installed.");
            1
        }
        "forget" | "delete" => {
            let Some(name) = args.get(1) else {
                eprintln!("Usage: seal-settings network forget <connection-name>");
                return 2;
            };
            if has_cmd("nmcli") {
                return run_cmd("nmcli", &["connection", "delete", name]);
            }
            eprintln!("seal-settings: NetworkManager (`nmcli`) not installed.");
            1
        }
        "gui" => cmd_gui(Some("network")),
        _ => {
            eprintln!("Usage: seal-settings network [status|wifi <on|off>|scan|connect <ssid> [pass]|saved|forget <name>|gui]");
            2
        }
    }
}

// ---------------------------------------------------------------------------
// Bluetooth Settings (bluetoothctl)
// ---------------------------------------------------------------------------

fn cmd_bluetooth(args: &[String]) -> i32 {
    let sub = args.first().map(|s| s.as_str()).unwrap_or("status");
    if sub == "gui" {
        return cmd_gui(Some("bluetooth"));
    }
    println!("=== Bluetooth ===");
    if !has_cmd("bluetoothctl") {
        println!("  Bluetooth (`bluetoothctl` / BlueZ) is not installed (sudo apt install bluez).");
        return 0;
    }
    // Without an adapter bluetoothctl waits forever for one; check sysfs first.
    let adapters: Vec<String> = fs::read_dir("/sys/class/bluetooth")
        .map(|rd| {
            rd.flatten()
                .map(|e| e.file_name().to_string_lossy().into_owned())
                .filter(|n| n.starts_with("hci") && !n.contains(':'))
                .collect()
        })
        .unwrap_or_default();
    if adapters.is_empty() {
        println!("  No Bluetooth adapter found on this computer.");
        return 0;
    }
    if matches!(sub, "on" | "off") && has_cmd("rfkill") {
        let _ = Command::new("rfkill")
            .args([if sub == "on" { "unblock" } else { "block" }, "bluetooth"])
            .status();
    }
    let bt = |args: &[&str]| -> i32 {
        let mut full = vec!["15", "bluetoothctl"];
        full.extend_from_slice(args);
        if has_cmd("timeout") {
            run_cmd("timeout", &full)
        } else {
            run_cmd("bluetoothctl", args)
        }
    };
    match sub {
        "status" => {
            println!("  Adapters: {}", adapters.join(", "));
            bt(&["show"])
        }
        "on" => bt(&["power", "on"]),
        "off" => bt(&["power", "off"]),
        "scan" => bt(&["--timeout", "10", "scan", "on"]),
        "devices" => bt(&["devices"]),
        _ => {
            eprintln!("Usage: seal-settings bluetooth [status|on|off|scan|devices|gui]");
            2
        }
    }
}

// ---------------------------------------------------------------------------
// Power, CPU Governor & zram Swap Settings
// ---------------------------------------------------------------------------

fn cmd_power(args: &[String]) -> i32 {
    let sub = args.first().map(|s| s.as_str()).unwrap_or("status");
    match sub {
        "status" => {
            println!("=== Power & Performance Settings ===");
            if let Ok(gov) =
                fs::read_to_string("/sys/devices/system/cpu/cpu0/cpufreq/scaling_governor")
            {
                println!("  CPU Governor : {}", gov.trim());
            } else {
                println!("  CPU Governor : managed by firmware / host");
            }
            if has_cmd("powerprofilesctl") {
                let _ = run_cmd("powerprofilesctl", &["list"]);
            }
            if let Ok(entries) = fs::read_dir("/sys/class/power_supply") {
                for e in entries.flatten() {
                    let cap = fs::read_to_string(e.path().join("capacity"));
                    let st = fs::read_to_string(e.path().join("status"));
                    if let (Ok(c), Ok(s)) = (cap, st) {
                        println!(
                            "  Battery ({}) : {}% ({})",
                            e.file_name().to_string_lossy(),
                            c.trim(),
                            s.trim()
                        );
                    }
                }
            }
            if let Ok(swaps) = fs::read_to_string("/proc/swaps") {
                let zram_lines: Vec<&str> = swaps.lines().filter(|l| l.contains("zram")).collect();
                if zram_lines.is_empty() {
                    println!("  zram Swap    : inactive (configured in /etc/systemd/zram-generator.conf)");
                } else {
                    for l in zram_lines {
                        println!("  zram Swap    : {}", l);
                    }
                }
            }
            0
        }
        "profile" => {
            let Some(prof) = args.get(1) else {
                eprintln!("Usage: seal-settings power profile <performance|balanced|power-saver>");
                return 2;
            };
            if has_cmd("powerprofilesctl") {
                return run_cmd("powerprofilesctl", &["set", prof]);
            }
            let gov = match prof.as_str() {
                "performance" => "performance",
                "balanced" => "schedutil",
                "power-saver" | "powersave" => "powersave",
                _ => {
                    eprintln!("seal-settings: unknown profile '{}' (use performance, balanced, or power-saver)", prof);
                    return 2;
                }
            };
            let govs: Vec<String> = fs::read_dir("/sys/devices/system/cpu")
                .map(|rd| {
                    rd.flatten()
                        .map(|e| e.path().join("cpufreq/scaling_governor"))
                        .filter(|p| p.exists())
                        .map(|p| p.to_string_lossy().into_owned())
                        .collect()
                })
                .unwrap_or_default();
            if govs.is_empty() {
                eprintln!("seal-settings: this computer (or VM) does not let Linux change the CPU speed policy.");
                eprintln!("Install power profiles for laptops/desktops with: seal-store install power-profiles-daemon");
                return 1;
            }
            let applied = govs
                .iter()
                .filter(|p| write_root(p, &format!("{}\n", gov)))
                .count();
            if applied > 0 {
                println!("Set CPU governor '{}' on {} cores.", gov, applied);
                0
            } else {
                eprintln!(
                    "seal-settings: unable to set governor '{}' (try sudo).",
                    gov
                );
                1
            }
        }
        "gui" => cmd_gui(Some("power")),
        _ => {
            eprintln!("Usage: seal-settings power [status|profile <performance|balanced|power-saver>|gui]");
            2
        }
    }
}

// ---------------------------------------------------------------------------
// Customize Desktop, Widgets, Dock, Default Browser & Appearance
// ---------------------------------------------------------------------------

fn find_qdbus() -> Option<&'static str> {
    ["/opt/qt6/bin/qdbus", "qdbus6", "qdbus", "qdbus-qt5"]
        .iter()
        .find(|&c| Path::new(c).is_file() || has_cmd(c))
        .copied()
}

/// The laptop backlight devices under /sys/class/backlight, in name order.
fn backlight_devices() -> Vec<PathBuf> {
    let mut devs: Vec<PathBuf> = fs::read_dir("/sys/class/backlight")
        .map(|entries| entries.flatten().map(|e| e.path()).collect())
        .unwrap_or_default();
    devs.sort();
    devs
}

/// A number stored in a sysfs-style file.
fn read_u64(path: &Path) -> Option<u64> {
    fs::read_to_string(path).ok()?.trim().parse().ok()
}

fn eval_plasma_js(js: &str) -> i32 {
    let Some(qdbus) = find_qdbus() else {
        eprintln!("seal-settings: Qt qdbus not found.");
        return 1;
    };
    run_cmd(
        qdbus,
        &[
            "org.kde.plasmashell",
            "/PlasmaShell",
            "org.kde.PlasmaShell.evaluateScript",
            js,
        ],
    )
}

fn desktop_file_exists(name: &str) -> bool {
    let mut dirs = vec![
        "/usr/share/applications".to_string(),
        "/usr/local/share/applications".to_string(),
        "/var/lib/flatpak/exports/share/applications".to_string(),
    ];
    if let Ok(home) = env::var("HOME") {
        dirs.push(format!("{}/.local/share/applications", home));
        dirs.push(format!(
            "{}/.local/share/flatpak/exports/share/applications",
            home
        ));
    }
    dirs.iter().any(|d| Path::new(d).join(name).is_file())
}

/// Sets the web-browser MIME defaults in mimeapps.list text, keeping every other line.
fn set_default_apps(text: &str, desk: &str) -> String {
    const KEYS: [&str; 4] = [
        "text/html",
        "application/xhtml+xml",
        "x-scheme-handler/http",
        "x-scheme-handler/https",
    ];
    let mut out = Vec::new();
    let mut in_defaults = false;
    let mut wrote = false;
    for line in text.lines() {
        let t = line.trim();
        if t.starts_with('[') {
            if in_defaults && !wrote {
                out.extend(KEYS.iter().map(|k| format!("{}={}", k, desk)));
                wrote = true;
            }
            in_defaults = t == "[Default Applications]";
        } else if in_defaults && KEYS.iter().any(|k| t.starts_with(&format!("{}=", k))) {
            continue;
        }
        out.push(line.to_string());
    }
    if in_defaults && !wrote {
        out.extend(KEYS.iter().map(|k| format!("{}={}", k, desk)));
        wrote = true;
    }
    if !wrote {
        if !out.is_empty() {
            out.push(String::new());
        }
        out.push("[Default Applications]".into());
        out.extend(KEYS.iter().map(|k| format!("{}={}", k, desk)));
    }
    out.join("\n") + "\n"
}

fn kread(file: &str, group: &str, key: &str) -> Option<String> {
    let bin = ["kreadconfig6", "kreadconfig5"]
        .into_iter()
        .find(|b| has_cmd(b))?;
    capture_cmd(bin, &["--file", file, "--group", group, "--key", key])
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
}

fn kwin_reconfigure() {
    if let Some(q) = find_qdbus() {
        let _ = Command::new(q)
            .args(["org.kde.KWin", "/KWin", "reconfigure"])
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null())
            .status();
    }
}

fn cmd_appearance(args: &[String]) -> i32 {
    let sub = args.first().map(|s| s.as_str()).unwrap_or("status");
    match sub {
        "status" => {
            println!("=== Customize Desktop, Widgets, Dock & Default Browser ===");
            println!(
                "  Color scheme    : {}",
                kread("kdeglobals", "General", "ColorScheme").unwrap_or_else(|| "default".into())
            );
            println!(
                "  Icon theme      : {}",
                kread("kdeglobals", "Icons", "Theme").unwrap_or_else(|| "default".into())
            );
            println!(
                "  Look and feel   : {}",
                kread("kdeglobals", "KDE", "LookAndFeelPackage")
                    .unwrap_or_else(|| "default".into())
            );
            let browser = capture_cmd("xdg-settings", &["get", "default-web-browser"])
                .map(|s| s.trim().to_string())
                .filter(|s| !s.is_empty())
                .or_else(|| kread("kdeglobals", "General", "BrowserApplication"))
                .unwrap_or_else(|| "not set".into());
            println!("  Default browser : {}", browser);
            println!(
                "  Google Chrome   : {}",
                if Path::new("/opt/google/chrome/chrome").is_file() || has_cmd("google-chrome") {
                    "installed"
                } else {
                    "not installed (seal-store install chrome)"
                }
            );
            let effects = capture_cmd("seal-effects", &["status"])
                .map(|s| s.trim().trim_start_matches("effects: ").to_string())
                .unwrap_or_else(|| "unknown".into());
            println!("  Desktop effects : {}", effects);
            println!("  Change: widgets on|off | dock bottom|left|right | browser <app> | icons <theme> | theme dark|light | effects lite|full");
            0
        }
        "widgets" => {
            let mode = args.get(1).map(|s| s.as_str()).unwrap_or("on");
            match mode {
                "on" | "add" | "enable" => {
                    let js = r#"
var allDesktops = desktops();
if (allDesktops.length > 0) {
    var d = allDesktops[0];
    var olds = d.widgets();
    for (var k = 0; k < olds.length; k++) { olds[k].remove(); }
    var g = screenGeometry(d.screen);
    var wx = Math.max(60, ((g && g.width) ? g.width : 1280) - 290);
    try { d.addWidget("org.kde.plasma.analogclock", wx, 48, 240, 240); } catch (e) {}
    try { d.addWidget("org.kde.plasma.systemmonitor.cpu", wx, 304, 240, 160); } catch (e) {}
    try { d.addWidget("org.kde.plasma.systemmonitor.memory", wx, 480, 240, 160); } catch (e) {}
    try { d.addWidget("org.kde.plasma.systemmonitor.diskusage", wx, 656, 240, 140); } catch (e) {}
}
"#;
                    let rc = eval_plasma_js(js);
                    if rc == 0 {
                        println!("Enabled desktop widgets (Clock, CPU, Memory, Storage).");
                    }
                    rc
                }
                "off" | "remove" | "disable" | "clear" => {
                    let js = r#"
var allDesktops = desktops();
for (var i = 0; i < allDesktops.length; i++) {
    var ws = allDesktops[i].widgets();
    for (var j = 0; j < ws.length; j++) {
        ws[j].remove();
    }
}
"#;
                    let rc = eval_plasma_js(js);
                    if rc == 0 {
                        println!("Removed all desktop widgets.");
                    }
                    rc
                }
                "edit" | "explorer" => {
                    let js = r#"
var allDesktops = desktops();
if (allDesktops.length > 0) {
    allDesktops[0].showWidgetExplorer();
}
"#;
                    eval_plasma_js(js)
                }
                _ => {
                    eprintln!("Usage: seal-settings customize widgets <on|off|edit>");
                    2
                }
            }
        }
        "dock" => {
            let loc = args.get(1).map(|s| s.as_str()).unwrap_or("bottom");
            match loc {
                "bottom" | "left" | "right" => {
                    let js = format!(
                        "var ps = panels(); for (var i = 0; i < ps.length; i++) {{ if (ps[i].location !== 'top') {{ ps[i].location = '{}'; ps[i].floating = true; }} }}",
                        loc
                    );
                    let rc = eval_plasma_js(&js);
                    if rc == 0 {
                        println!("Moved floating app dock to '{}'.", loc);
                    }
                    rc
                }
                "floating" | "full" => {
                    let fl = if loc == "floating" { "true" } else { "false" };
                    let lm = if loc == "floating" { "fit" } else { "fill" };
                    let js = format!(
                        "var ps = panels(); for (var i = 0; i < ps.length; i++) {{ if (ps[i].location !== 'top') {{ ps[i].floating = {}; ps[i].lengthMode = '{}'; }} }}",
                        fl, lm
                    );
                    eval_plasma_js(&js)
                }
                _ => {
                    eprintln!(
                        "Usage: seal-settings customize dock <bottom|left|right|floating|full>"
                    );
                    2
                }
            }
        }
        "browser" => {
            let desktop = args
                .get(1)
                .map(|s| s.as_str())
                .unwrap_or("google-chrome.desktop");
            let desk_file = if desktop.ends_with(".desktop") {
                desktop.to_string()
            } else {
                format!("{}.desktop", desktop)
            };
            if !desktop_file_exists(&desk_file) {
                eprintln!(
                    "seal-settings: '{}' is not installed (look in /usr/share/applications for the right name)",
                    desk_file
                );
                return 1;
            }
            if let Ok(home) = env::var("HOME") {
                let cfg_dir = format!("{}/.config", home);
                let _ = fs::create_dir_all(&cfg_dir);
                let path = format!("{}/mimeapps.list", cfg_dir);
                let old = fs::read_to_string(&path).unwrap_or_default();
                let _ = fs::write(&path, set_default_apps(&old, &desk_file));
            }
            let kwrite = if Path::new("/opt/kf6/bin/kwriteconfig6").is_file() {
                "/opt/kf6/bin/kwriteconfig6"
            } else if has_cmd("kwriteconfig6") {
                "kwriteconfig6"
            } else {
                ""
            };
            if !kwrite.is_empty() {
                let _ = run_cmd(
                    kwrite,
                    &[
                        "--file",
                        "kdeglobals",
                        "--group",
                        "General",
                        "--key",
                        "BrowserApplication",
                        &desk_file,
                    ],
                );
            }
            if has_cmd("xdg-settings") {
                let _ = run_cmd("xdg-settings", &["set", "default-web-browser", &desk_file]);
            }
            println!("Default web browser set to '{}'.", desk_file);
            0
        }
        "icons" => {
            let theme = args.get(1).map(|s| s.as_str()).unwrap_or("Papirus-Dark");
            if has_cmd("plasma-apply-icon-theme") {
                return run_cmd("plasma-apply-icon-theme", &[theme]);
            }
            let kwrite = if Path::new("/opt/kf6/bin/kwriteconfig6").is_file() {
                "/opt/kf6/bin/kwriteconfig6"
            } else if has_cmd("kwriteconfig6") {
                "kwriteconfig6"
            } else if has_cmd("kwriteconfig5") {
                "kwriteconfig5"
            } else {
                eprintln!("seal-settings: KDE kwriteconfig not installed.");
                return 1;
            };
            run_cmd(
                kwrite,
                &[
                    "--file",
                    "kdeglobals",
                    "--group",
                    "Icons",
                    "--key",
                    "Theme",
                    theme,
                ],
            )
        }
        "theme" => {
            let mode = args.get(1).map(|s| s.as_str()).unwrap_or("dark");
            let seal = [
                "/usr/share/plasma/look-and-feel/org.kde.seal.arctic",
                "/opt/kf6/share/plasma/look-and-feel/org.kde.seal.arctic",
            ]
            .iter()
            .any(|p| Path::new(p).is_dir());
            let lnf = match mode {
                "light" => "org.kde.breeze.desktop",
                "breeze-dark" => "org.kde.breezedark.desktop",
                _ if seal => "org.kde.seal.arctic",
                _ => "org.kde.breezedark.desktop",
            };
            if Path::new("/opt/kf6/bin/plasma-apply-lookandfeel").is_file() {
                return run_cmd("/opt/kf6/bin/plasma-apply-lookandfeel", &["-a", lnf]);
            }
            if has_cmd("plasma-apply-lookandfeel") {
                return run_cmd("plasma-apply-lookandfeel", &["-a", lnf]);
            }
            1
        }
        "rice-reset" | "reset" => {
            let script = "/usr/share/seal/plasma-rice/apply-seal-rice.sh";
            if Path::new(script).is_file() {
                return run_cmd("sh", &[script, "--reset"]);
            }
            eprintln!("seal-settings: {} not found.", script);
            1
        }
        "baloo" => {
            let mode = args.get(1).map(|s| s.as_str()).unwrap_or("off");
            let val = if mode == "on" { "true" } else { "false" };
            let kwrite = if Path::new("/opt/kf6/bin/kwriteconfig6").is_file() {
                "/opt/kf6/bin/kwriteconfig6"
            } else if has_cmd("kwriteconfig6") {
                "kwriteconfig6"
            } else if has_cmd("kwriteconfig5") {
                "kwriteconfig5"
            } else {
                eprintln!("seal-settings: KDE kwriteconfig not installed.");
                return 1;
            };
            let rc = run_cmd(
                kwrite,
                &[
                    "--file",
                    "baloofilerc",
                    "--group",
                    "Basic Settings",
                    "--key",
                    "Indexing-Enabled",
                    val,
                ],
            );
            if rc == 0 {
                println!("KDE Baloo file indexer set to Indexing-Enabled={}", val);
            }
            rc
        }
        "effects" => {
            // lite = no blur/contrast/translucency (lightweight default); full = glass look.
            let mode = args.get(1).map(|s| s.as_str()).unwrap_or("status");
            if !matches!(mode, "lite" | "full" | "status") {
                eprintln!("Usage: seal-settings customize effects <lite|full|status>");
                return 2;
            }
            if !has_cmd("seal-effects") {
                eprintln!("seal-settings: seal-effects not installed (lfs-pkg/seal-lightweight.sh provides it).");
                return 1;
            }
            run_cmd("seal-effects", &[mode])
        }
        "gui" => cmd_gui(Some("appearance")),
        _ => {
            eprintln!("Usage: seal-settings customize [status|widgets <on|off|edit>|dock <bottom|left|right|floating|full>|browser [app]|icons <theme>|theme <dark|light>|rice-reset|baloo <on|off>|effects <lite|full>|gui]");
            2
        }
    }
}

// ---------------------------------------------------------------------------
// System Settings (Hostname, Timezone, Keyboard, Disks, Services)
// ---------------------------------------------------------------------------

fn cmd_system(args: &[String]) -> i32 {
    let sub = args.first().map(|s| s.as_str()).unwrap_or("status");
    match sub {
        "status" => {
            println!("=== System Settings (Hostname / Time / Keyboard / Storage) ===");
            let host = fs::read_to_string("/etc/hostname")
                .map(|s| s.trim().to_string())
                .unwrap_or_else(|_| "seal-linux".to_string());
            let tz = fs::read_to_string("/etc/timezone")
                .map(|s| s.trim().to_string())
                .or_else(|_| {
                    fs::read_link("/etc/localtime").map(|p| {
                        let s = p.to_string_lossy().into_owned();
                        s.split("zoneinfo/").nth(1).unwrap_or(&s).to_string()
                    })
                })
                .unwrap_or_else(|_| "UTC".to_string());
            println!("  Hostname : {}", host);
            println!("  Timezone : {}", tz);
            if has_cmd("localectl") {
                if let Some(out) = capture_cmd("localectl", &["status"]) {
                    for line in out.lines().take(4) {
                        println!("  {}", line.trim());
                    }
                }
            }
            if has_cmd("df") {
                if let Some(out) = capture_cmd("df", &["-h", "/"]) {
                    for line in out.lines().skip(1).take(1) {
                        println!("  Root FS  : {}", line);
                    }
                }
            }
            0
        }
        "hostname" => {
            let Some(name) = args.get(1) else {
                let cur = fs::read_to_string("/etc/hostname")
                    .map(|s| s.trim().to_string())
                    .unwrap_or_else(|_| "seal-linux".to_string());
                println!("Hostname: {}", cur);
                return 0;
            };
            if has_cmd("hostnamectl") {
                return run_cmd("hostnamectl", &["set-hostname", name]);
            }
            if !write_root("/etc/hostname", &format!("{}\n", name)) {
                eprintln!("seal-settings: failed updating /etc/hostname (try sudo)");
                return 1;
            }
            println!("Hostname updated to '{}'", name);
            0
        }
        "timezone" | "tz" => {
            let Some(tz) = args.get(1) else {
                if has_cmd("timedatectl") {
                    return run_cmd("timedatectl", &["status"]);
                }
                let link = fs::read_link("/etc/localtime")
                    .map(|p| p.to_string_lossy().into_owned())
                    .unwrap_or_else(|_| "UTC".to_string());
                println!("Timezone: {}", link);
                return 0;
            };
            if has_cmd("timedatectl") {
                return run_cmd("timedatectl", &["set-timezone", tz]);
            }
            eprintln!("seal-settings: timedatectl not found; set /etc/localtime manually.");
            1
        }
        "keyboard" | "keymap" => {
            let Some(layout) = args.get(1) else {
                if has_cmd("localectl") {
                    return run_cmd("localectl", &["status"]);
                }
                println!("Keyboard: use `seal-settings system keyboard <us|gb|de|fr|...>` or KDE System Settings.");
                return 0;
            };
            if has_cmd("localectl") {
                let _ = run_cmd("localectl", &["set-x11-keymap", layout]);
                return run_cmd("localectl", &["set-keymap", layout]);
            }
            if has_cmd("setxkbmap") {
                return run_cmd("setxkbmap", &[layout]);
            }
            eprintln!("seal-settings: neither localectl nor setxkbmap found.");
            1
        }
        "disk" | "storage" => {
            if has_cmd("lsblk") {
                let _ = run_cmd("lsblk", &["-f"]);
            }
            if has_cmd("df") {
                return run_cmd("df", &["-hT", "-x", "tmpfs", "-x", "devtmpfs"]);
            }
            0
        }
        "services" => {
            if has_cmd("systemctl") {
                return run_cmd("systemctl", &["--failed", "--no-pager"]);
            }
            println!("systemd (`systemctl`) not active in this session.");
            0
        }
        "gui" => cmd_gui(Some("datetime")),
        _ => {
            eprintln!("Usage: seal-settings system [status|hostname [name]|timezone [tz]|keyboard [layout]|disk|services|gui]");
            2
        }
    }
}

// ---------------------------------------------------------------------------
// SealBoot UEFI Bootloader Settings
// ---------------------------------------------------------------------------

fn find_sealboot_conf() -> Option<&'static str> {
    [
        "/boot/efi/EFI/SealBoot/sealboot.conf",
        "/efi/EFI/SealBoot/sealboot.conf",
        "/boot/EFI/SealBoot/sealboot.conf",
    ]
    .iter()
    .find(|&p| Path::new(p).is_file())
    .copied()
}

fn is_root() -> bool {
    capture_cmd("id", &["-u"])
        .map(|s| s.trim() == "0")
        .unwrap_or(false)
}

/// Runs a command as root (directly, or through sudo which asks for the password).
fn run_root(prog: &str, args: &[&str]) -> i32 {
    if is_root() {
        run_cmd(prog, args)
    } else if has_cmd("sudo") {
        let mut full = vec![prog];
        full.extend_from_slice(args);
        run_cmd("sudo", &full)
    } else {
        eprintln!(
            "seal-settings: '{}' needs administrator rights (run as root)",
            prog
        );
        1
    }
}

/// Writes a root-owned file, going through `sudo tee` when not root.
fn write_root(path: &str, content: &str) -> bool {
    if fs::write(path, content).is_ok() {
        return true;
    }
    if !has_cmd("sudo") {
        return false;
    }
    let child = Command::new("sudo")
        .args(["tee", path])
        .stdin(std::process::Stdio::piped())
        .stdout(std::process::Stdio::null())
        .spawn();
    let Ok(mut child) = child else { return false };
    if let Some(mut stdin) = child.stdin.take() {
        let _ = stdin.write_all(content.as_bytes());
    }
    child.wait().map(|s| s.success()).unwrap_or(false)
}

/// Replaces (or appends) `KEY=value` lines in shell-style config text.
fn set_kv(text: &str, key: &str, value: &str) -> String {
    let prefix = format!("{}=", key);
    let mut out = Vec::new();
    let mut done = false;
    for line in text.lines() {
        if line.trim_start().starts_with(&prefix) {
            if !done {
                out.push(format!("{}{}", prefix, value));
                done = true;
            }
        } else {
            out.push(line.to_string());
        }
    }
    if !done {
        out.push(format!("{}{}", prefix, value));
    }
    out.join("\n") + "\n"
}

fn grub_menu_entries() -> Vec<String> {
    fs::read_to_string("/boot/grub/grub.cfg")
        .unwrap_or_default()
        .lines()
        .filter(|l| {
            l.trim_start().starts_with("menuentry ") && !l.starts_with(' ') && !l.starts_with('\t')
        })
        .filter_map(|l| l.split(['\'', '"']).nth(1).map(|s| s.to_string()))
        .collect()
}

fn cmd_grub(sub: &str, val: Option<&String>) -> i32 {
    let path = "/etc/default/grub";
    let text = fs::read_to_string(path).unwrap_or_default();
    match sub {
        "status" => {
            println!("=== Boot menu (GRUB) ===");
            let get = |k: &str| {
                text.lines()
                    .find_map(|l| l.strip_prefix(&format!("{}=", k)))
                    .map(|v| v.trim_matches('"').to_string())
                    .unwrap_or_else(|| "-".into())
            };
            println!("  Wait time (timeout) : {} s", get("GRUB_TIMEOUT"));
            println!("  Default entry       : {}", get("GRUB_DEFAULT"));
            println!(
                "  Kernel options      : {}",
                get("GRUB_CMDLINE_LINUX_DEFAULT")
            );
            let entries = grub_menu_entries();
            if entries.is_empty() {
                println!("  Menu entries        : (only root can read /boot/grub/grub.cfg: sudo seal-settings bootloader)");
            } else {
                println!("  Menu entries:");
                for (i, e) in entries.iter().enumerate() {
                    println!("    {}) {}", i, e);
                }
            }
            println!("  Change: seal-settings bootloader timeout <seconds> | default <number>");
            0
        }
        "timeout" | "default" => {
            let Some(v) = val else {
                eprintln!("Usage: seal-settings bootloader {} <number>", sub);
                return 2;
            };
            if v.parse::<u32>().is_err() {
                eprintln!("seal-settings: {} must be a whole number", sub);
                return 2;
            }
            let key = if sub == "timeout" {
                "GRUB_TIMEOUT"
            } else {
                "GRUB_DEFAULT"
            };
            if !write_root(path, &set_kv(&text, key, v)) {
                eprintln!("seal-settings: could not write {} (try with sudo)", path);
                return 1;
            }
            let rc = run_root("update-grub", &[]);
            if rc == 0 {
                println!("Boot menu {} set to {}.", sub, v);
            }
            rc
        }
        _ => {
            eprintln!("Usage: seal-settings bootloader [status|timeout <sec>|default <idx>]");
            2
        }
    }
}

fn cmd_bootloader(args: &[String]) -> i32 {
    let sub = args.first().map(|s| s.as_str()).unwrap_or("status");
    // GRUB (what sealinstall sets up) first, then systemd-boot, then SealBoot.
    if Path::new("/etc/default/grub").is_file() {
        return cmd_grub(sub, args.get(1));
    }
    let sdboot = [
        "/boot/efi/loader/loader.conf",
        "/efi/loader/loader.conf",
        "/boot/loader/loader.conf",
    ]
    .into_iter()
    .find(|p| Path::new(p).is_file());
    if let Some(conf) = sdboot {
        let text = fs::read_to_string(conf).unwrap_or_default();
        return match sub {
            "status" => {
                println!("=== Boot menu (systemd-boot: {}) ===", conf);
                print!("{}", text);
                0
            }
            "timeout" => match args.get(1).filter(|v| v.parse::<u32>().is_ok()) {
                Some(v) => {
                    let new: String = text
                        .lines()
                        .filter(|l| !l.trim_start().starts_with("timeout"))
                        .map(|l| format!("{}\n", l))
                        .collect::<String>()
                        + &format!("timeout {}\n", v);
                    if write_root(conf, &new) {
                        println!("Boot menu timeout set to {}.", v);
                        0
                    } else {
                        eprintln!("seal-settings: could not write {}", conf);
                        1
                    }
                }
                None => {
                    eprintln!("Usage: seal-settings bootloader timeout <seconds>");
                    2
                }
            },
            _ => {
                eprintln!("seal-settings: systemd-boot supports: status, timeout <sec>");
                2
            }
        };
    }
    let Some(conf_path) = find_sealboot_conf() else {
        println!("=== Boot menu ===");
        println!(
            "  No GRUB, systemd-boot or SealBoot configuration found (is /boot/efi mounted?)."
        );
        return 0;
    };

    match sub {
        "status" => {
            println!("=== SealBoot UEFI Bootloader ({}) ===", conf_path);
            if let Ok(content) = fs::read_to_string(conf_path) {
                println!("{}", content);
            }
            0
        }
        "timeout" | "default" => {
            let Some(val) = args.get(1) else {
                eprintln!("Usage: seal-settings bootloader {} <number>", sub);
                return 2;
            };
            if val.parse::<u32>().is_err() {
                eprintln!("seal-settings: {} must be a non-negative integer", sub);
                return 2;
            }
            let Ok(content) = fs::read_to_string(conf_path) else {
                eprintln!("seal-settings: cannot read {}", conf_path);
                return 1;
            };
            let key_prefix = format!("{}=", sub);
            let mut replaced = false;
            let mut out = Vec::new();
            for line in content.lines() {
                if line.trim_start().starts_with(&key_prefix) {
                    out.push(format!("{}{}", key_prefix, val));
                    replaced = true;
                } else {
                    out.push(line.to_string());
                }
            }
            if !replaced {
                out.insert(0, format!("{}{}", key_prefix, val));
            }
            if !write_root(conf_path, &(out.join("\n") + "\n")) {
                eprintln!("seal-settings: failed writing {} (try sudo)", conf_path);
                return 1;
            }
            println!("Updated {} -> {}={}", conf_path, sub, val);
            0
        }
        _ => {
            eprintln!("Usage: seal-settings bootloader [status|timeout <sec>|default <idx>]");
            2
        }
    }
}

// ---------------------------------------------------------------------------
// Win32 / peloader + LiberNT DLLs Settings
// ---------------------------------------------------------------------------

fn cmd_win32(args: &[String]) -> i32 {
    let sub = args.first().map(|s| s.as_str()).unwrap_or("status");
    match sub {
        "status" => {
            println!("=== Windows PE32+ (peloader + LiberNT) ===");
            println!(
                "  peloader     : {}",
                if has_cmd("peloader") {
                    "installed"
                } else {
                    "not installed"
                }
            );
            println!(
                "  peloader-gui : {}",
                if Path::new("/usr/lib/peloader/libpeloader_gui.so").is_file() {
                    "installed (X11 user32/gdi32)"
                } else {
                    "not installed"
                }
            );
            let dll_count = fs::read_dir("/usr/lib/peloader/sys32")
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
                "  LiberNT DLLs : {} PE32+ .dll files in /usr/lib/peloader/sys32",
                dll_count
            );
            println!(
                "  binfmt_misc  : {}",
                if Path::new("/proc/sys/fs/binfmt_misc/peloader").exists() {
                    "active (double-click .exe enabled)"
                } else {
                    "inactive"
                }
            );
            0
        }
        "install-libernt" => {
            let script = "/usr/share/seal/libernt-dlls.sh";
            if Path::new(script).is_file() {
                return run_cmd("sh", &[script]);
            }
            eprintln!("seal-settings: {} not found.", script);
            1
        }
        _ => {
            eprintln!("Usage: seal-settings win32 [status|install-libernt]");
            2
        }
    }
}

// ---------------------------------------------------------------------------
// About / Hardware Info
// ---------------------------------------------------------------------------

fn cmd_info() {
    println!("=== About Seal Linux ===");
    let os_name = fs::read_to_string("/etc/os-release")
        .ok()
        .and_then(|s| {
            s.lines().find(|l| l.starts_with("PRETTY_NAME=")).map(|l| {
                l.trim_start_matches("PRETTY_NAME=")
                    .trim_matches('"')
                    .to_string()
            })
        })
        .unwrap_or_else(|| "Seal Linux 1.0".to_string());
    let kernel = capture_cmd("uname", &["-r"])
        .map(|s| s.trim().to_string())
        .unwrap_or_else(|| "unknown".to_string());
    let cpu = fs::read_to_string("/proc/cpuinfo")
        .ok()
        .and_then(|s| {
            s.lines()
                .find(|l| l.starts_with("model name"))
                .and_then(|l| l.split_once(':'))
                .map(|(_, v)| v.trim().to_string())
        })
        .unwrap_or_else(|| "x86_64".to_string());
    let mem_mib = fs::read_to_string("/proc/meminfo")
        .ok()
        .and_then(|s| {
            let mut total = 0u64;
            let mut avail = 0u64;
            for l in s.lines() {
                if l.starts_with("MemTotal:") {
                    total = l
                        .split_whitespace()
                        .nth(1)
                        .and_then(|v| v.parse().ok())
                        .unwrap_or(0);
                } else if l.starts_with("MemAvailable:") {
                    avail = l
                        .split_whitespace()
                        .nth(1)
                        .and_then(|v| v.parse().ok())
                        .unwrap_or(0);
                }
            }
            if total > 0 {
                Some(format!(
                    "{} MiB / {} MiB",
                    (total.saturating_sub(avail)) / 1024,
                    total / 1024
                ))
            } else {
                None
            }
        })
        .unwrap_or_else(|| "unknown".to_string());

    let desktop = capture_cmd("plasmashell", &["--version"])
        .map(|s| s.trim().replace("plasmashell", "KDE Plasma"))
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| {
            env::var("XDG_CURRENT_DESKTOP").unwrap_or_else(|_| "none (console)".into())
        });
    let session = env::var("XDG_SESSION_TYPE").unwrap_or_else(|_| "tty".into());
    let disk = capture_cmd("df", &["-h", "--output=used,size", "/"])
        .and_then(|s| {
            s.lines()
                .nth(1)
                .map(|l| l.split_whitespace().collect::<Vec<_>>().join(" used of "))
        })
        .unwrap_or_else(|| "unknown".into());

    println!("  OS          : {}", os_name);
    println!("  Kernel      : {}", kernel);
    println!("  CPU         : {}", cpu);
    println!("  Memory      : {}", mem_mib);
    println!("  Disk (/)    : {}", disk);
    println!("  Desktop     : {} ({})", desktop, session);
    println!(
        "  Icons       : {}",
        kread("kdeglobals", "Icons", "Theme").unwrap_or_else(|| "default".into())
    );
}

fn pause() {
    let _ = prompt("\nPress Enter to go back to the menu ");
}

// ---------------------------------------------------------------------------
// Interactive TUI Menu
// ---------------------------------------------------------------------------

fn run_interactive_menu() {
    loop {
        println!();
        println!("+--------------------------------------------------+");
        println!("|       Seal Linux — System Settings Center        |");
        println!("+--------------------------------------------------+");
        println!("  [1] Display & Monitor (Resolution, Hz, Scale, Brightness, Night Light)");
        println!("  [2] Audio & Sound (PipeWire / Volume / Mute)");
        println!("  [3] Network & Wi-Fi (NetworkManager)");
        println!("  [4] Bluetooth");
        println!("  [5] Power, CPU Profile & zram Swap");
        println!(
            "  [6] Customize Desktop (Widgets On/Off, App Dock, Default Browser, Theme, Icons)"
        );
        println!("  [7] System (Hostname, Timezone, Keyboard, Storage, Services)");
        println!("  [8] Boot Menu (GRUB / SealBoot: wait time & default entry)");
        println!("  [9] Windows .exe Compatibility (peloader & LiberNT DLLs)");
        println!("  [0] About This System (Hardware & Seal Info)");
        println!("  [g] Open KDE System Settings GUI");
        println!("  [q] Quit");
        println!();

        let choice = prompt("Select a settings panel [0-9, g, q]: ");
        let wait = !matches!(choice.as_str(), "q" | "Q" | "" | "g" | "G");
        match choice.as_str() {
            "1" => {
                let _ = cmd_display(&["list".into()]);
                let sub = prompt("Action (enter=back, `set <out> <WxH@Hz>`, `scale <out> <f>`, `rotate <out> <dir>`, `primary <out>`, `brightness <0-100>`, `nightlight on|off`, `gui`): ");
                if !sub.is_empty() {
                    let parts: Vec<String> =
                        sub.split_whitespace().map(|s| s.to_string()).collect();
                    let _ = cmd_display(&parts);
                }
            }
            "2" => {
                let _ = cmd_audio(&["status".into()]);
                let sub = prompt("Action (enter=back, `volume <0-150%>`, `mute`, `gui`): ");
                if !sub.is_empty() {
                    let parts: Vec<String> =
                        sub.split_whitespace().map(|s| s.to_string()).collect();
                    let _ = cmd_audio(&parts);
                }
            }
            "3" => {
                let _ = cmd_network(&["status".into()]);
                let sub = prompt("Action (enter=back, `scan`, `connect`, `gui`): ");
                if sub == "connect" || sub.starts_with("connect ") {
                    // Ask for the name on its own line (names can contain spaces); nmcli then
                    // asks for the password with hidden typing.
                    let ssid = prompt("Wi-Fi network name: ");
                    if !ssid.is_empty() && has_cmd("nmcli") {
                        let _ = wifi_connect(&ssid, None);
                    }
                } else if !sub.is_empty() {
                    let parts: Vec<String> =
                        sub.split_whitespace().map(|s| s.to_string()).collect();
                    let _ = cmd_network(&parts);
                }
            }
            "4" => {
                let _ = cmd_bluetooth(&["status".into()]);
                let sub = prompt("Action (enter=back, `on`, `off`, `scan`, `gui`): ");
                if !sub.is_empty() {
                    let parts: Vec<String> =
                        sub.split_whitespace().map(|s| s.to_string()).collect();
                    let _ = cmd_bluetooth(&parts);
                }
            }
            "5" => {
                let _ = cmd_power(&["status".into()]);
                let sub = prompt(
                    "Action (enter=back, `profile performance|balanced|power-saver`, `gui`): ",
                );
                if !sub.is_empty() {
                    let parts: Vec<String> =
                        sub.split_whitespace().map(|s| s.to_string()).collect();
                    let _ = cmd_power(&parts);
                }
            }
            "6" => {
                let _ = cmd_appearance(&["status".into()]);
                let sub = prompt("Action (enter=back, `widgets on|off|edit`, `dock bottom|left|right`, `browser google-chrome`, `icons Papirus-Dark`, `theme dark|light`, `rice-reset`, `gui`): ");
                if !sub.is_empty() {
                    let parts: Vec<String> =
                        sub.split_whitespace().map(|s| s.to_string()).collect();
                    let _ = cmd_appearance(&parts);
                }
            }
            "7" => {
                let _ = cmd_system(&["status".into()]);
                let sub = prompt("Action (enter=back, `hostname <name>`, `timezone <tz>`, `keyboard <layout>`, `disk`, `services`): ");
                if !sub.is_empty() {
                    let parts: Vec<String> =
                        sub.split_whitespace().map(|s| s.to_string()).collect();
                    let _ = cmd_system(&parts);
                }
            }
            "8" => {
                let _ = cmd_bootloader(&["status".into()]);
                let sub = prompt("Action (enter=back, `timeout <sec>`, `default <idx>`): ");
                if !sub.is_empty() {
                    let parts: Vec<String> =
                        sub.split_whitespace().map(|s| s.to_string()).collect();
                    let _ = cmd_bootloader(&parts);
                }
            }
            "9" => {
                let _ = cmd_win32(&["status".into()]);
                let sub = prompt("Action (enter=back, `install-libernt`): ");
                if !sub.is_empty() {
                    let parts: Vec<String> =
                        sub.split_whitespace().map(|s| s.to_string()).collect();
                    let _ = cmd_win32(&parts);
                }
            }
            "0" => cmd_info(),
            "g" | "G" => {
                let _ = cmd_gui(None);
            }
            "q" | "Q" | "" => break,
            _ => println!("Unknown selection."),
        }
        if wait {
            pause();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn default_browser_keeps_other_entries() {
        let old = "[Default Applications]\ntext/plain=org.kde.kate.desktop\ntext/html=firefox.desktop\n\n[Added Associations]\nimage/png=org.kde.gwenview.desktop\n";
        let new = set_default_apps(old, "google-chrome.desktop");
        assert!(new.contains("text/plain=org.kde.kate.desktop"));
        assert!(new.contains("image/png=org.kde.gwenview.desktop"));
        assert!(new.contains("text/html=google-chrome.desktop"));
        assert!(new.contains("x-scheme-handler/https=google-chrome.desktop"));
        assert!(!new.contains("firefox.desktop"));
        let fresh = set_default_apps("", "firefox.desktop");
        assert!(fresh.starts_with("[Default Applications]\n"));
        assert_eq!(fresh.matches("firefox.desktop").count(), 4);
    }

    #[test]
    fn grub_key_replace_and_append() {
        let t = "GRUB_DEFAULT=0\nGRUB_TIMEOUT=5\n";
        let n = set_kv(t, "GRUB_TIMEOUT", "2");
        assert_eq!(n, "GRUB_DEFAULT=0\nGRUB_TIMEOUT=2\n");
        let a = set_kv(t, "GRUB_DISABLE_OS_PROBER", "false");
        assert!(a.ends_with("GRUB_DISABLE_OS_PROBER=false\n"));
    }
}
