//! seal-settings — Lightweight zero-dependency System Settings CLI/TUI & KDE KCM bridge
//! for Seal Linux (Display, Audio, Network, Bluetooth, Power, Appearance, Bootloader, Win32).

use std::env;
use std::fs;
use std::io::{self, Write};
use std::path::Path;
use std::process::{self, Command};

const VERSION: &str = "0.1.0";

fn main() {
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
    println!("seal-settings {} — Seal Linux System Settings Center", VERSION);
    println!();
    println!("USAGE:");
    println!("    seal-settings                                 Interactive settings menu");
    println!("    seal-settings gui [panel]                     Open KDE System Settings GUI");
    println!("        panels: display | audio | network | bluetooth | power | appearance | keyboard | datetime | users | sddm | about");
    println!("    seal-settings display [list|set|scale|rotate|primary|enable|disable|brightness|nightlight|gui]");
    println!("    seal-settings audio [status|volume <0-150%>|mute|gui]");
    println!("    seal-settings network [status|wifi <on|off>|scan|connect <ssid> <pass>|saved|forget <name>|gui]");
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
        eprintln!("seal-settings: KDE System Settings GUI is not installed (running in console mode).");
        eprintln!("Use `seal-settings display`, `audio`, `network`, `power`, etc. in the terminal.");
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
                println!("  On KDE Plasma, use `seal-settings gui display` or `kscreen-doctor -o`.");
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
                eprintln!("Usage: seal-settings display rotate <output> <normal|left|right|inverted>");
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
            if args.len() < 2 {
                // Show backlight status
                if let Ok(entries) = fs::read_dir("/sys/class/backlight") {
                    for e in entries.flatten() {
                        let cur = fs::read_to_string(e.path().join("brightness"))
                            .ok()
                            .and_then(|s| s.trim().parse::<u64>().ok())
                            .unwrap_or(0);
                        let max = fs::read_to_string(e.path().join("max_brightness"))
                            .ok()
                            .and_then(|s| s.trim().parse::<u64>().ok())
                            .unwrap_or(1)
                            .max(1);
                        println!(
                            "  Backlight {}: {}% ({}/{})",
                            e.file_name().to_string_lossy(),
                            cur * 100 / max,
                            cur,
                            max
                        );
                    }
                } else {
                    println!("  No laptop backlight sysfs device found.");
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
            if let Ok(entries) = fs::read_dir("/sys/class/backlight") {
                for e in entries.flatten() {
                    let max = fs::read_to_string(e.path().join("max_brightness"))
                        .ok()
                        .and_then(|s| s.trim().parse::<u64>().ok())
                        .unwrap_or(100);
                    let target = (max * pct) / 100;
                    if let Err(err) = fs::write(e.path().join("brightness"), format!("{}\n", target)) {
                        eprintln!("seal-settings: failed setting brightness (try sudo): {}", err);
                        return 1;
                    }
                    println!("Brightness set to {}%", pct);
                    return 0;
                }
            }
            eprintln!("seal-settings: no adjustable backlight found.");
            1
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
                &["--file", "kwinrc", "--group", "NightColor", "--key", "Active", val],
            );
            if rc == 0 {
                println!("KDE Night Light Active={}", val);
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
            if args.len() < 3 {
                eprintln!("Usage: seal-settings network connect <SSID> <password>");
                return 2;
            }
            if has_cmd("nmcli") {
                return run_cmd(
                    "nmcli",
                    &["device", "wifi", "connect", &args[1], "password", &args[2]],
                );
            }
            eprintln!("seal-settings: NetworkManager (`nmcli`) not installed.");
            1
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
            eprintln!("Usage: seal-settings network [status|wifi <on|off>|scan|connect <ssid> <pass>|saved|forget <name>|gui]");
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
    if !has_cmd("bluetoothctl") {
        println!("Bluetooth (`bluetoothctl` / BlueZ) is not installed in this session.");
        return 0;
    }
    match sub {
        "status" => run_cmd("bluetoothctl", &["show"]),
        "on" => run_cmd("bluetoothctl", &["power", "on"]),
        "off" => run_cmd("bluetoothctl", &["power", "off"]),
        "scan" => run_cmd("bluetoothctl", &["--timeout", "8", "scan", "on"]),
        _ => {
            eprintln!("Usage: seal-settings bluetooth [status|on|off|scan|gui]");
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
            if let Ok(gov) = fs::read_to_string("/sys/devices/system/cpu/cpu0/cpufreq/scaling_governor") {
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
            let mut applied = 0usize;
            if let Ok(entries) = fs::read_dir("/sys/devices/system/cpu") {
                for e in entries.flatten() {
                    let p = e.path().join("cpufreq/scaling_governor");
                    if p.exists() && fs::write(&p, format!("{}\n", gov)).is_ok() {
                        applied += 1;
                    }
                }
            }
            if applied > 0 {
                println!("Set CPU governor '{}' on {} cores.", gov, applied);
                0
            } else {
                eprintln!("seal-settings: unable to set governor '{}' (try sudo or install power-profiles-daemon).", gov);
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
    for c in &["/opt/qt6/bin/qdbus", "qdbus6", "qdbus", "qdbus-qt5"] {
        if Path::new(c).is_file() || has_cmd(c) {
            return Some(c);
        }
    }
    None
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

fn cmd_appearance(args: &[String]) -> i32 {
    let sub = args.first().map(|s| s.as_str()).unwrap_or("status");
    match sub {
        "status" => {
            println!("=== Customize Desktop, Widgets, Dock & Default Browser ===");
            println!("  Color Scheme    : SealArctic (Cyan/Frost Dark)");
            println!("  Icon Theme      : Papirus-Dark");
            println!("  Desktop Layout  : Top Menu Launcher + Centered Floating App Dock (Widgets optional)");
            println!("  Default Browser : Google Chrome (google-chrome.desktop)");
            println!(
                "  Google Chrome   : {}",
                if Path::new("/opt/google/chrome/chrome").is_file() || has_cmd("google-chrome") {
                    "installed (/usr/bin/google-chrome)"
                } else {
                    "not installed (run /usr/share/seal/google-chrome.sh)"
                }
            );
            println!(
                "  Papirus Path    : {}",
                if Path::new("/usr/share/icons/Papirus-Dark").is_dir() {
                    "installed (/usr/share/icons/Papirus-Dark)"
                } else {
                    "not installed yet (run /usr/share/seal/papirus-icons.sh)"
                }
            );
            println!(
                "  Logo Image      : {}",
                if Path::new("/usr/share/pixmaps/seal-logo.jpg").is_file() {
                    "/usr/share/pixmaps/seal-logo.jpg"
                } else {
                    "not installed"
                }
            );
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
                    eprintln!("Usage: seal-settings customize dock <bottom|left|right|floating|full>");
                    2
                }
            }
        }
        "browser" => {
            let desktop = args.get(1).map(|s| s.as_str()).unwrap_or("google-chrome.desktop");
            let desk_file = if desktop.ends_with(".desktop") {
                desktop.to_string()
            } else {
                format!("{}.desktop", desktop)
            };
            if let Ok(home) = env::var("HOME") {
                let cfg_dir = format!("{}/.config", home);
                let _ = fs::create_dir_all(&cfg_dir);
                let mime = format!(
                    "[Default Applications]\ntext/html={d}\napplication/xhtml+xml={d}\nx-scheme-handler/http={d}\nx-scheme-handler/https={d}\n",
                    d = desk_file
                );
                let _ = fs::write(format!("{}/mimeapps.list", cfg_dir), mime);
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
            run_cmd(kwrite, &["--file", "kdeglobals", "--group", "Icons", "--key", "Theme", theme])
        }
        "theme" => {
            let mode = args.get(1).map(|s| s.as_str()).unwrap_or("dark");
            let lnf = if mode == "light" {
                "org.kde.breeze.desktop"
            } else {
                "org.kde.breezedark.desktop"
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
                &["--file", "baloofilerc", "--group", "Basic Settings", "--key", "Indexing-Enabled", val],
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
            if let Err(e) = fs::write("/etc/hostname", format!("{}\n", name)) {
                eprintln!("seal-settings: failed updating /etc/hostname (try sudo): {}", e);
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
    for p in &[
        "/boot/efi/EFI/SealBoot/sealboot.conf",
        "/efi/EFI/SealBoot/sealboot.conf",
        "/boot/EFI/SealBoot/sealboot.conf",
    ] {
        if Path::new(p).is_file() {
            return Some(p);
        }
    }
    None
}

fn cmd_bootloader(args: &[String]) -> i32 {
    let sub = args.first().map(|s| s.as_str()).unwrap_or("status");
    let Some(conf_path) = find_sealboot_conf() else {
        println!("=== SealBoot UEFI Bootloader ===");
        println!("  sealboot.conf not found on /boot/efi (EFI partition may not be mounted).");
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
            if let Err(e) = fs::write(conf_path, out.join("\n") + "\n") {
                eprintln!("seal-settings: failed writing {} (try sudo): {}", conf_path, e);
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
                if has_cmd("peloader") { "installed" } else { "not installed" }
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
            println!("  LiberNT DLLs : {} PE32+ .dll files in /usr/lib/peloader/sys32", dll_count);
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
            s.lines()
                .find(|l| l.starts_with("PRETTY_NAME="))
                .map(|l| l.trim_start_matches("PRETTY_NAME=").trim_matches('"').to_string())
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
                    total = l.split_whitespace().nth(1).and_then(|v| v.parse().ok()).unwrap_or(0);
                } else if l.starts_with("MemAvailable:") {
                    avail = l.split_whitespace().nth(1).and_then(|v| v.parse().ok()).unwrap_or(0);
                }
            }
            if total > 0 {
                Some(format!("{} MiB / {} MiB", (total.saturating_sub(avail)) / 1024, total / 1024))
            } else {
                None
            }
        })
        .unwrap_or_else(|| "unknown".to_string());

    println!("  OS          : {}", os_name);
    println!("  Kernel      : {}", kernel);
    println!("  CPU         : {}", cpu);
    println!("  Memory      : {}", mem_mib);
    println!("  Icons       : Papirus-Dark");
    println!("  Desktop     : KDE Plasma 6 (SealArctic Rice)");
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
        println!("  [6] Customize Desktop (Widgets On/Off, App Dock, Default Browser, Theme, Icons)");
        println!("  [7] System (Hostname, Timezone, Keyboard, Storage, Services)");
        println!("  [8] SealBoot UEFI Bootloader (Default OS & Timeout)");
        println!("  [9] Windows .exe Compatibility (peloader & LiberNT DLLs)");
        println!("  [0] About This System (Hardware & Seal Info)");
        println!("  [g] Open KDE System Settings GUI");
        println!("  [q] Quit");
        println!();

        let choice = prompt("Select a settings panel [0-9, g, q]: ");
        match choice.as_str() {
            "1" => {
                let _ = cmd_display(&["list".into()]);
                let sub = prompt("Action (enter=back, `set <out> <WxH@Hz>`, `scale <out> <f>`, `rotate <out> <dir>`, `primary <out>`, `brightness <0-100>`, `nightlight on|off`, `gui`): ");
                if !sub.is_empty() {
                    let parts: Vec<String> = sub.split_whitespace().map(|s| s.to_string()).collect();
                    let _ = cmd_display(&parts);
                }
            }
            "2" => {
                let _ = cmd_audio(&["status".into()]);
                let sub = prompt("Action (enter=back, `volume <0-150%>`, `mute`, `gui`): ");
                if !sub.is_empty() {
                    let parts: Vec<String> = sub.split_whitespace().map(|s| s.to_string()).collect();
                    let _ = cmd_audio(&parts);
                }
            }
            "3" => {
                let _ = cmd_network(&["status".into()]);
                let sub = prompt("Action (enter=back, `scan`, `connect <ssid> <pass>`, `gui`): ");
                if !sub.is_empty() {
                    let parts: Vec<String> = sub.split_whitespace().map(|s| s.to_string()).collect();
                    let _ = cmd_network(&parts);
                }
            }
            "4" => {
                let _ = cmd_bluetooth(&["status".into()]);
                let sub = prompt("Action (enter=back, `on`, `off`, `scan`, `gui`): ");
                if !sub.is_empty() {
                    let parts: Vec<String> = sub.split_whitespace().map(|s| s.to_string()).collect();
                    let _ = cmd_bluetooth(&parts);
                }
            }
            "5" => {
                let _ = cmd_power(&["status".into()]);
                let sub = prompt("Action (enter=back, `profile performance|balanced|power-saver`, `gui`): ");
                if !sub.is_empty() {
                    let parts: Vec<String> = sub.split_whitespace().map(|s| s.to_string()).collect();
                    let _ = cmd_power(&parts);
                }
            }
            "6" => {
                let _ = cmd_appearance(&["status".into()]);
                let sub = prompt("Action (enter=back, `widgets on|off|edit`, `dock bottom|left|right`, `browser google-chrome`, `icons Papirus-Dark`, `theme dark|light`, `rice-reset`, `gui`): ");
                if !sub.is_empty() {
                    let parts: Vec<String> = sub.split_whitespace().map(|s| s.to_string()).collect();
                    let _ = cmd_appearance(&parts);
                }
            }
            "7" => {
                let _ = cmd_system(&["status".into()]);
                let sub = prompt("Action (enter=back, `hostname <name>`, `timezone <tz>`, `keyboard <layout>`, `disk`, `services`): ");
                if !sub.is_empty() {
                    let parts: Vec<String> = sub.split_whitespace().map(|s| s.to_string()).collect();
                    let _ = cmd_system(&parts);
                }
            }
            "8" => {
                let _ = cmd_bootloader(&["status".into()]);
                let sub = prompt("Action (enter=back, `timeout <sec>`, `default <idx>`): ");
                if !sub.is_empty() {
                    let parts: Vec<String> = sub.split_whitespace().map(|s| s.to_string()).collect();
                    let _ = cmd_bootloader(&parts);
                }
            }
            "9" => {
                let _ = cmd_win32(&["status".into()]);
                let sub = prompt("Action (enter=back, `install-libernt`): ");
                if !sub.is_empty() {
                    let parts: Vec<String> = sub.split_whitespace().map(|s| s.to_string()).collect();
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
    }
}
