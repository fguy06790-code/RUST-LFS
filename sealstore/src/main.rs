//! `seal-store` — the Seal Linux app store.
//!
//! One place to find, install, remove and update software:
//!   - Debian packages (apt) — the system and thousands of desktop apps
//!   - Flathub apps (Flatpak) — the newest versions of popular desktop apps
//!   - Windows programs — peloader support, LiberNT DLLs, your own Windows DLLs,
//!     and the public winget catalog of Windows apps
//!
//! On the desktop, `seal-store` (or the Seal Store icon) opens KDE Discover with the apt and
//! Flathub backends; in a terminal it shows a menu. Every command also works directly.

use std::env;
use std::io::{self, IsTerminal, Write};
use std::path::{Path, PathBuf};
use std::process::{self, Command, Stdio};

const VERSION: &str = "0.2.0";
const HELPER_PY: &str = include_str!("store_helper.py");
const FLATHUB_URL: &str = "https://dl.flathub.org/repo/flathub.flatpakrepo";

const CYAN: &str = "\x1b[38;2;56;189;248m";
const ORANGE: &str = "\x1b[38;2;249;115;22m";
const GREEN: &str = "\x1b[32m";
const DIM: &str = "\x1b[2m";
const BOLD: &str = "\x1b[1m";
const RESET: &str = "\x1b[0m";

/// Popular apps that Debian does not package (or packages old versions of): name -> source.
const ALIASES: &[(&str, &str)] = &[
    ("chrome", "chrome"),
    ("google-chrome", "chrome"),
    ("google-chrome-stable", "chrome"),
    ("firefox", "flathub:org.mozilla.firefox"),
    ("discord", "flathub:com.discordapp.Discord"),
    ("spotify", "flathub:com.spotify.Client"),
    ("steam", "flathub:com.valvesoftware.Steam"),
    ("vscode", "flathub:com.visualstudio.code"),
    ("code", "flathub:com.visualstudio.code"),
    ("visual-studio-code", "flathub:com.visualstudio.code"),
    ("obs", "flathub:com.obsproject.Studio"),
    ("obs-studio", "flathub:com.obsproject.Studio"),
    ("zoom", "flathub:us.zoom.Zoom"),
    ("telegram", "flathub:org.telegram.desktop"),
    ("signal", "flathub:org.signal.Signal"),
    ("slack", "flathub:com.slack.Slack"),
    ("brave", "flathub:com.brave.Browser"),
    ("edge", "flathub:com.microsoft.Edge"),
    ("microsoft-edge", "flathub:com.microsoft.Edge"),
    ("minecraft", "flathub:com.mojang.Minecraft"),
    ("prismlauncher", "flathub:org.prismlauncher.PrismLauncher"),
    ("bottles", "flathub:com.usebottles.bottles"),
    ("heroic", "flathub:com.heroicgameslauncher.hgl"),
    ("lutris", "flathub:net.lutris.Lutris"),
];

fn print_usage() {
    println!(
        "{}{}Seal Store {}{} — apps for Seal Linux (Debian packages, Flathub, Windows)",
        BOLD, CYAN, VERSION, RESET
    );
    println!();
    println!("USAGE:");
    println!("    seal-store                       Open the store (window on the desktop, menu in a terminal)");
    println!("    seal-store search <words>        Search Debian packages and Flathub apps");
    println!("    seal-store install <app>...      Install apps: a name (firefox), a Debian package, or a Flathub ID");
    println!("    seal-store remove <app>...       Uninstall apps");
    println!("    seal-store update                Update the whole system and every app");
    println!("    seal-store list                  Show installed apps");
    println!("    seal-store info <app>            Details about an app");
    println!("    seal-store gui                   Open the Seal Store window (KDE Discover)");
    println!("    seal-store menu                  Terminal menu");
    println!();
    println!("  Windows programs:");
    println!("    seal-store windows               Status: peloader, .exe double-click, DLLs");
    println!(
        "    seal-store windows setup         Install or repair Windows support + LiberNT DLLs"
    );
    println!("    seal-store windows import [src]  Copy DLLs from your own Windows (partition or System32 folder)");
    println!("    seal-store windows search <q>    Search the Windows app catalog (winget)");
    println!("    seal-store windows get <id>      Download a Windows app's installer to ~/Downloads/Windows");
    println!();
    println!("  Shortcuts in the terminal: install <app>, remove <app>, search <words>, update");
}

// ---------------------------------------------------------------------------------------------
// Helpers
// ---------------------------------------------------------------------------------------------

fn prompt(msg: &str) -> String {
    print!("{}", msg);
    let _ = io::stdout().flush();
    let mut s = String::new();
    let _ = io::stdin().read_line(&mut s);
    s.trim().to_string()
}

fn interactive() -> bool {
    io::stdin().is_terminal() && io::stdout().is_terminal()
}

fn confirm(msg: &str) -> bool {
    if !interactive() {
        return true;
    }
    let a = prompt(&format!("{} [Y/n]: ", msg)).to_ascii_lowercase();
    a.is_empty() || a == "y" || a == "yes"
}

fn cmd_exists(name: &str) -> bool {
    if name.contains('/') {
        return Path::new(name).is_file();
    }
    env::var_os("PATH")
        .map(|paths| env::split_paths(&paths).any(|d| d.join(name).is_file()))
        .unwrap_or(false)
}

fn is_root() -> bool {
    capture("id", &["-u"])
        .map(|s| s.trim() == "0")
        .unwrap_or(false)
}

fn capture(prog: &str, args: &[&str]) -> Option<String> {
    let out = Command::new(prog)
        .args(args)
        .stderr(Stdio::null())
        .output()
        .ok()?;
    if out.status.success() {
        Some(String::from_utf8_lossy(&out.stdout).into_owned())
    } else {
        None
    }
}

fn quiet_ok(prog: &str, args: &[&str]) -> bool {
    Command::new(prog)
        .args(args)
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()
        .map(|s| s.success())
        .unwrap_or(false)
}

/// Runs `prog` as root: directly when already root, otherwise through sudo (asks the password).
fn run_root(prog: &str, args: &[&str]) -> Result<(), String> {
    let status = if is_root() {
        Command::new(prog).args(args).status()
    } else if cmd_exists("sudo") {
        Command::new("sudo").arg(prog).args(args).status()
    } else {
        return Err(format!(
            "'{}' needs administrator rights and sudo is not installed",
            prog
        ));
    };
    match status {
        Ok(s) if s.success() => Ok(()),
        Ok(s) => Err(format!(
            "{} {} failed (exit {:?})",
            prog,
            args.join(" "),
            s.code()
        )),
        Err(e) => Err(format!("failed to run {}: {}", prog, e)),
    }
}

fn run_user(prog: &str, args: &[&str]) -> Result<(), String> {
    match Command::new(prog).args(args).status() {
        Ok(s) if s.success() => Ok(()),
        Ok(s) => Err(format!("{} failed (exit {:?})", prog, s.code())),
        Err(e) => Err(format!("failed to run {}: {}", prog, e)),
    }
}

fn helper(args: &[&str]) -> Result<String, String> {
    if !cmd_exists("python3") {
        return Err("python3 is needed for online search (sudo apt install python3)".into());
    }
    let out = Command::new("python3")
        .arg("-I")
        .arg("-c")
        .arg(HELPER_PY)
        .args(args)
        .stderr(Stdio::inherit())
        .output()
        .map_err(|e| format!("python3 failed: {}", e))?;
    if out.status.success() {
        Ok(String::from_utf8_lossy(&out.stdout).into_owned())
    } else {
        Err("online lookup failed".into())
    }
}

fn section(title: &str) {
    println!("\n{}{}{}{}", BOLD, CYAN, title, RESET);
}

fn home() -> PathBuf {
    PathBuf::from(env::var("HOME").unwrap_or_else(|_| "/root".into()))
}

// ---------------------------------------------------------------------------------------------
// apt (Debian packages)
// ---------------------------------------------------------------------------------------------

fn has_apt() -> bool {
    cmd_exists("apt-get") && cmd_exists("apt-cache")
}

fn apt_lists_ready() -> bool {
    std::fs::read_dir("/var/lib/apt/lists")
        .map(|rd| {
            rd.flatten()
                .any(|e| e.file_name().to_string_lossy().ends_with("_Packages"))
        })
        .unwrap_or(false)
}

fn ensure_apt_lists() -> Result<(), String> {
    if !has_apt() {
        return Err("apt is not available on this system".into());
    }
    if !apt_lists_ready() {
        println!(
            "{}Downloading the package lists (first time only)...{}",
            DIM, RESET
        );
        run_root("apt-get", &["update"])?;
    }
    Ok(())
}

fn apt_has(pkg: &str) -> bool {
    capture("apt-cache", &["show", "--no-all-versions", pkg])
        .map(|s| s.contains("Package:"))
        .unwrap_or(false)
}

fn dpkg_installed(pkg: &str) -> bool {
    capture("dpkg-query", &["-W", "-f=${db:Status-Abbrev}", pkg])
        .map(|s| s.starts_with("ii"))
        .unwrap_or(false)
}

fn apt_search(query: &str) -> Vec<(String, String)> {
    let words: Vec<&str> = query.split_whitespace().collect();
    let mut args = vec!["search", "--names-only"];
    args.extend(words.iter().copied());
    fn add(rows: &mut Vec<(String, String)>, text: Option<String>) {
        for line in text.unwrap_or_default().lines() {
            if let Some((n, d)) = line.split_once(" - ") {
                if !rows.iter().any(|(x, _)| x == n) {
                    rows.push((n.to_string(), d.to_string()));
                }
            }
        }
    }
    let mut rows: Vec<(String, String)> = Vec::new();
    add(&mut rows, capture("apt-cache", &args));
    if rows.len() < 8 {
        let mut full = vec!["search"];
        full.extend(words.iter().copied());
        add(&mut rows, capture("apt-cache", &full));
    }
    let ql = query.to_ascii_lowercase();
    rows.sort_by_key(|(n, _)| (n != &ql, !n.starts_with(&ql), n.len()));
    rows.truncate(12);
    rows
}

fn install_chrome() -> Result<(), String> {
    if dpkg_installed("google-chrome-stable") {
        println!("Google Chrome is already installed.");
        return Ok(());
    }
    let dir = env::temp_dir().join(format!("seal-store-chrome-{}", process::id()));
    std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
    let deb = dir.join("google-chrome-stable_current_amd64.deb");
    println!("Downloading Google Chrome from dl.google.com ...");
    run_user(
        "curl",
        &[
            "-fL",
            "--retry",
            "3",
            "-o",
            &deb.to_string_lossy(),
            "https://dl.google.com/linux/direct/google-chrome-stable_current_amd64.deb",
        ],
    )?;
    let _ = Command::new("chmod")
        .args(["755", &dir.to_string_lossy()])
        .status();
    let res = run_root("apt-get", &["install", "-y", &deb.to_string_lossy()]);
    let _ = std::fs::remove_dir_all(&dir);
    res
}

// ---------------------------------------------------------------------------------------------
// Flatpak / Flathub
// ---------------------------------------------------------------------------------------------

fn ensure_flathub() -> Result<(), String> {
    if !cmd_exists("flatpak") {
        println!("Flatpak is not installed yet; installing it...");
        ensure_apt_lists()?;
        run_root("apt-get", &["install", "-y", "flatpak"])?;
    }
    let remotes = capture("flatpak", &["remotes", "--columns=name"]).unwrap_or_default();
    if !remotes.lines().any(|l| l.trim() == "flathub") {
        println!("Adding Flathub...");
        run_root(
            "flatpak",
            &["remote-add", "--if-not-exists", "flathub", FLATHUB_URL],
        )?;
    }
    Ok(())
}

fn looks_like_flatpak_id(s: &str) -> bool {
    let parts: Vec<&str> = s.split('.').collect();
    parts.len() >= 3
        && parts.iter().all(|p| {
            !p.is_empty()
                && p.chars()
                    .all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-')
        })
}

fn flathub_search(query: &str) -> Vec<(String, String, String)> {
    match helper(&["flathub-search", query]) {
        Ok(text) => text
            .lines()
            .filter_map(|l| {
                let mut c = l.splitn(3, '\t');
                Some((
                    c.next()?.to_string(),
                    c.next()?.to_string(),
                    c.next().unwrap_or("").to_string(),
                ))
            })
            .collect(),
        Err(_) => {
            // Offline fallback: flatpak's own (possibly older) copy of the Flathub catalog.
            capture(
                "flatpak",
                &["search", "--columns=application,name,description", query],
            )
            .unwrap_or_default()
            .lines()
            .filter_map(|l| {
                let mut c = l.splitn(3, '\t');
                Some((
                    c.next()?.to_string(),
                    c.next()?.to_string(),
                    c.next().unwrap_or("").to_string(),
                ))
            })
            .filter(|(id, _, _)| looks_like_flatpak_id(id))
            .take(12)
            .collect()
        }
    }
}

fn flatpak_installed() -> Vec<(String, String, String)> {
    capture(
        "flatpak",
        &["list", "--app", "--columns=application,name,version"],
    )
    .unwrap_or_default()
    .lines()
    .filter_map(|l| {
        let mut c = l.split('\t');
        Some((
            c.next()?.to_string(),
            c.next().unwrap_or("").to_string(),
            c.next().unwrap_or("").to_string(),
        ))
    })
    .collect()
}

fn flatpak_install(id: &str) -> Result<(), String> {
    ensure_flathub()?;
    println!("Installing {} from Flathub...", id);
    run_root(
        "flatpak",
        &["install", "-y", "--noninteractive", "flathub", id],
    )
}

// ---------------------------------------------------------------------------------------------
// Commands
// ---------------------------------------------------------------------------------------------

fn search(query: &str) -> Result<(), String> {
    if query.trim().is_empty() {
        return Err("usage: seal-store search <words>".into());
    }
    section(&format!("Debian packages matching \"{}\"", query));
    if has_apt() {
        ensure_apt_lists()?;
        let rows = apt_search(query);
        if rows.is_empty() {
            println!("  (none)");
        }
        for (name, desc) in rows {
            let mark = if dpkg_installed(&name) {
                format!(" {}[installed]{}", GREEN, RESET)
            } else {
                String::new()
            };
            println!("  {}{:<28}{} {}{}", ORANGE, name, RESET, desc, mark);
        }
    } else {
        println!("  (apt is not available here)");
    }

    section(&format!("Flathub apps matching \"{}\"", query));
    let installed = flatpak_installed();
    let hits = flathub_search(query);
    if hits.is_empty() {
        println!("  (none, or no internet connection)");
    }
    for (id, name, summary) in hits.iter().take(10) {
        let mark = if installed.iter().any(|(i, _, _)| i == id) {
            format!(" {}[installed]{}", GREEN, RESET)
        } else {
            String::new()
        };
        println!(
            "  {}{:<28}{} {} — {}{}",
            ORANGE, id, RESET, name, summary, mark
        );
    }
    println!(
        "\n{}Install with: seal-store install <name or id>   (or just: install <name>){}",
        DIM, RESET
    );
    Ok(())
}

fn install_one(app: &str) -> Result<(), String> {
    let lower = app.to_ascii_lowercase();
    if let Some((_, target)) = ALIASES.iter().find(|(a, _)| *a == lower) {
        if *target == "chrome" {
            return install_chrome();
        }
        if let Some(id) = target.strip_prefix("flathub:") {
            return flatpak_install(id);
        }
    }
    if looks_like_flatpak_id(app) {
        return flatpak_install(app);
    }
    if has_apt() {
        ensure_apt_lists()?;
        if apt_has(app) {
            if dpkg_installed(app) {
                println!("{} is already installed.", app);
                return Ok(());
            }
            println!("Installing the Debian package {}...", app);
            return run_root("apt-get", &["install", "-y", app]);
        }
    }
    // Not a Debian package: look it up on Flathub by name.
    let hits = flathub_search(app);
    let exact: Vec<&(String, String, String)> = hits
        .iter()
        .filter(|(id, name, _)| {
            name.eq_ignore_ascii_case(app)
                || id
                    .rsplit('.')
                    .next()
                    .map(|l| l.eq_ignore_ascii_case(app))
                    .unwrap_or(false)
        })
        .collect();
    if let Some((id, name, summary)) = exact.first() {
        if confirm(&format!(
            "Install {} ({}) — {} from Flathub?",
            name, id, summary
        )) {
            return flatpak_install(id);
        }
        return Err("cancelled".into());
    }
    if !hits.is_empty() && interactive() {
        println!("No app is called exactly \"{}\". Did you mean:", app);
        for (i, (id, name, summary)) in hits.iter().take(6).enumerate() {
            println!("  {}) {} ({}) — {}", i + 1, name, id, summary);
        }
        let a = prompt("Number to install (Enter to cancel): ");
        if let Ok(n) = a.parse::<usize>() {
            if n >= 1 && n <= hits.len().min(6) {
                return flatpak_install(&hits[n - 1].0);
            }
        }
        return Err("cancelled".into());
    }
    Err(format!(
        "no app called \"{}\" was found; try: seal-store search {}",
        app, app
    ))
}

fn install(apps: &[String]) -> Result<(), String> {
    if apps.is_empty() {
        return Err("usage: seal-store install <app>...".into());
    }
    let mut failed = Vec::new();
    for app in apps {
        if let Err(e) = install_one(app) {
            eprintln!("{}seal-store:{} {}: {}", ORANGE, RESET, app, e);
            failed.push(app.clone());
        } else {
            println!("{}Installed {}.{}", GREEN, app, RESET);
        }
    }
    if failed.is_empty() {
        Ok(())
    } else {
        Err(format!("not installed: {}", failed.join(", ")))
    }
}

fn remove_one(app: &str) -> Result<(), String> {
    let lower = app.to_ascii_lowercase();
    let mut target = app.to_string();
    if let Some((_, t)) = ALIASES.iter().find(|(a, _)| *a == lower) {
        if *t == "chrome" {
            target = "google-chrome-stable".into();
        } else if let Some(id) = t.strip_prefix("flathub:") {
            target = id.to_string();
        }
    }
    let flatpaks = flatpak_installed();
    if let Some((id, _, _)) = flatpaks
        .iter()
        .find(|(id, name, _)| id == &target || name.eq_ignore_ascii_case(&target))
    {
        return run_root("flatpak", &["uninstall", "-y", "--noninteractive", id]);
    }
    if dpkg_installed(&target) {
        return run_root("apt-get", &["remove", "-y", &target]);
    }
    Err(format!(
        "\"{}\" is not installed (see: seal-store list)",
        app
    ))
}

fn remove(apps: &[String]) -> Result<(), String> {
    if apps.is_empty() {
        return Err("usage: seal-store remove <app>...".into());
    }
    let mut failed = Vec::new();
    for app in apps {
        match remove_one(app) {
            Ok(()) => println!("{}Removed {}.{}", GREEN, app, RESET),
            Err(e) => {
                eprintln!("{}seal-store:{} {}", ORANGE, RESET, e);
                failed.push(app.clone());
            }
        }
    }
    if failed.is_empty() {
        Ok(())
    } else {
        Err(format!("not removed: {}", failed.join(", ")))
    }
}

fn update() -> Result<(), String> {
    let mut problems = Vec::new();
    if has_apt() {
        section("Updating the system (Debian packages, Google Chrome)");
        if let Err(e) = run_root("apt-get", &["update"]) {
            problems.push(e);
        } else if let Err(e) = run_root("apt-get", &["full-upgrade", "-y"]) {
            problems.push(e);
        }
        let _ = run_root("apt-get", &["autoremove", "-y"]);
    }
    if cmd_exists("flatpak") {
        section("Updating Flathub apps");
        if let Err(e) = run_root("flatpak", &["update", "-y", "--noninteractive"]) {
            problems.push(e);
        }
        let _ = run_root(
            "flatpak",
            &["uninstall", "--unused", "-y", "--noninteractive"],
        );
    }
    if problems.is_empty() {
        println!("\n{}Everything is up to date.{}", GREEN, RESET);
        Ok(())
    } else {
        Err(problems.join("; "))
    }
}

fn desktop_apps() -> Vec<String> {
    let mut names = Vec::new();
    for dir in ["/usr/share/applications", "/usr/local/share/applications"] {
        let Ok(rd) = std::fs::read_dir(dir) else {
            continue;
        };
        for e in rd.flatten() {
            let p = e.path();
            if p.extension().map(|x| x != "desktop").unwrap_or(true) {
                continue;
            }
            let Ok(text) = std::fs::read_to_string(&p) else {
                continue;
            };
            if text
                .lines()
                .any(|l| l.trim() == "NoDisplay=true" || l.trim() == "Hidden=true")
            {
                continue;
            }
            if let Some(n) = text.lines().find_map(|l| l.strip_prefix("Name=")) {
                if !names.iter().any(|x: &String| x == n) {
                    names.push(n.to_string());
                }
            }
        }
    }
    names.sort_by_key(|n| n.to_ascii_lowercase());
    names
}

fn list() -> Result<(), String> {
    section("Desktop apps");
    let apps = desktop_apps();
    if apps.is_empty() {
        println!("  (none)");
    } else {
        for chunk in apps.chunks(4) {
            println!(
                "  {}",
                chunk
                    .iter()
                    .map(|s| format!("{:<26}", s))
                    .collect::<String>()
            );
        }
    }
    section("Flathub apps");
    let flatpaks = flatpak_installed();
    if flatpaks.is_empty() {
        println!("  (none yet — try: seal-store install firefox)");
    }
    for (id, name, ver) in flatpaks {
        println!("  {:<28} {} {}", id, name, ver);
    }
    if let Some(n) = capture("dpkg-query", &["-f", ".\n", "-W"]) {
        section("System");
        println!("  {} Debian packages installed", n.lines().count());
    }
    let dlls = count_dlls(Path::new("/usr/lib/peloader/sys32"));
    let own = count_dlls(&home().join(".local/share/peloader/drive_c/windows/system32"));
    println!(
        "  Windows support: {} LiberNT DLLs, {} DLLs from your Windows",
        dlls, own
    );
    Ok(())
}

fn info(app: &str) -> Result<(), String> {
    if looks_like_flatpak_id(app) {
        ensure_flathub()?;
        return run_user("flatpak", &["remote-info", "flathub", app]);
    }
    if has_apt() {
        ensure_apt_lists()?;
        if let Some(text) = capture("apt-cache", &["show", "--no-all-versions", app]) {
            let keep = [
                "Package:",
                "Version:",
                "Installed-Size:",
                "Homepage:",
                "Description:",
            ];
            for line in text.lines() {
                if keep.iter().any(|k| line.starts_with(k)) || line.starts_with(' ') {
                    println!("{}", line);
                }
            }
            println!(
                "Status: {}",
                if dpkg_installed(app) {
                    "installed"
                } else {
                    "not installed (seal-store install it)"
                }
            );
            return Ok(());
        }
    }
    let hits = flathub_search(app);
    if let Some((id, name, summary)) = hits.first() {
        println!("{} ({}) on Flathub — {}", name, id, summary);
        println!("More: seal-store info {}", id);
        return Ok(());
    }
    Err(format!("nothing found for \"{}\"", app))
}

fn gui() -> Result<(), String> {
    let graphical = env::var_os("WAYLAND_DISPLAY").is_some() || env::var_os("DISPLAY").is_some();
    if graphical && cmd_exists("plasma-discover") {
        Command::new("plasma-discover")
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .map_err(|e| format!("failed to open the Seal Store window: {}", e))?;
        return Ok(());
    }
    if graphical && !interactive() && cmd_exists("konsole") {
        Command::new("konsole")
            .args(["-e", "seal-store", "menu"])
            .spawn()
            .map_err(|e| format!("failed to open konsole: {}", e))?;
        return Ok(());
    }
    if !cmd_exists("plasma-discover") {
        println!(
            "{}The Seal Store window (KDE Discover) is not installed; using the terminal store.{}",
            DIM, RESET
        );
        println!(
            "{}Install it with: seal-store install plasma-discover{}",
            DIM, RESET
        );
    }
    menu();
    Ok(())
}

// ---------------------------------------------------------------------------------------------
// Windows support
// ---------------------------------------------------------------------------------------------

fn count_dlls(dir: &Path) -> usize {
    std::fs::read_dir(dir)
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
        .unwrap_or(0)
}

fn windows_status() -> Result<(), String> {
    section("Windows program support");
    let pel =
        capture("peloader", &["--version"]).map(|s| s.lines().next().unwrap_or("").to_string());
    match pel {
        Some(v) => println!("  peloader          : {}{}{}", GREEN, v.trim(), RESET),
        None => println!(
            "  peloader          : {}not installed{} (seal-store windows setup)",
            ORANGE, RESET
        ),
    }
    println!(
        "  Windows windows   : {}",
        if Path::new("/usr/lib/peloader/libpeloader_gui.so").is_file() {
            "yes (GUI backend installed)"
        } else {
            "no GUI backend"
        }
    );
    let binfmt = Path::new("/proc/sys/fs/binfmt_misc/PE64").exists()
        || Path::new("/proc/sys/fs/binfmt_misc/peloader").exists();
    println!(
        "  .exe double-click : {}",
        if binfmt {
            "on"
        } else {
            "off (seal-store windows setup turns it on)"
        }
    );
    println!(
        "  LiberNT DLLs      : {} in /usr/lib/peloader/sys32",
        count_dlls(Path::new("/usr/lib/peloader/sys32"))
    );
    let own = home().join(".local/share/peloader/drive_c/windows/system32");
    println!(
        "  Your Windows DLLs : {} in {}",
        count_dlls(&own),
        own.display()
    );
    match capture("wine", &["--version"]) {
        Some(v) => println!(
            "  Wine              : {}{}{} (32-bit programs, installers, what peloader cannot run yet)",
            GREEN,
            v.trim(),
            RESET
        ),
        None => println!("  Wine              : {}not installed{} (seal-store windows setup)", ORANGE, RESET),
    }
    println!(
        "\n{}Open a program: double-click it, or seal-run-exe program.exe (peloader first, then Wine){}",
        DIM, RESET
    );
    Ok(())
}

fn windows_setup() -> Result<(), String> {
    section("Setting up Windows program support");
    if has_apt() {
        ensure_apt_lists()?;
        let need: Vec<&str> = [
            "cabextract",
            "p7zip-full",
            "python3",
            "curl",
            "wine",
            "wine64",
        ]
        .into_iter()
        .filter(|p| !dpkg_installed(p) && apt_has(p))
        .collect();
        if !need.is_empty() {
            let mut args = vec!["install", "-y", "--no-install-recommends"];
            args.extend(need.iter().copied());
            run_root("apt-get", &args)?;
        }
        // 32-bit Windows programs: Wine's 32-bit half (Debian's i386 multiarch).
        let foreign = capture("dpkg", &["--print-foreign-architectures"]).unwrap_or_default();
        if !dpkg_installed("wine32:i386") && cmd_exists("wine") {
            if !foreign.lines().any(|l| l.trim() == "i386") {
                run_root("dpkg", &["--add-architecture", "i386"])?;
                run_root("apt-get", &["update"])?;
            }
            if let Err(e) = run_root(
                "apt-get",
                &["install", "-y", "--no-install-recommends", "wine32:i386"],
            ) {
                println!(
                    "{}32-bit Wine not installed ({}); 64-bit programs still work.{}",
                    ORANGE, e, RESET
                );
            }
        }
    }
    if !cmd_exists("peloader") {
        return Err("peloader is missing; reinstall it with: sudo seal-setup-desktop".into());
    }
    if !Path::new("/usr/lib/binfmt.d/peloader.conf").is_file() {
        // ./program.exe goes through seal-run-exe (peloader first, Wine for the rest) when it is
        // installed; plain peloader otherwise.
        let interpreter = if Path::new("/usr/bin/seal-run-exe").is_file() {
            "/usr/bin/seal-run-exe"
        } else {
            "/usr/bin/peloader"
        };
        let script = format!(
            "mkdir -p /usr/lib/binfmt.d && printf ':PE64:M::MZ::{}:\\n' > /usr/lib/binfmt.d/peloader.conf",
            interpreter
        );
        run_root("sh", &["-c", &script])?;
    }
    let _ = run_root("systemctl", &["restart", "systemd-binfmt"]);
    let script = "/usr/share/seal/libernt-dlls.sh";
    if Path::new(script).is_file() {
        println!("Downloading the LiberNT DLLs (open-source Windows libraries)...");
        run_root("sh", &[script])?;
    } else {
        println!(
            "{}libernt-dlls.sh is not on this system; skipping the LiberNT download.{}",
            DIM, RESET
        );
    }
    windows_status()
}

fn find_system32(root: &Path) -> Option<PathBuf> {
    let find = |dir: &Path, name: &str| -> Option<PathBuf> {
        std::fs::read_dir(dir)
            .ok()?
            .flatten()
            .find(|e| e.file_name().to_string_lossy().eq_ignore_ascii_case(name))
            .map(|e| e.path())
    };
    if find(root, "msvcrt.dll").is_some() {
        return Some(root.to_path_buf());
    }
    let sys32 = find(&find(root, "Windows")?, "System32")?;
    find(&sys32, "msvcrt.dll").map(|_| sys32)
}

fn windows_import(src: Option<&str>) -> Result<(), String> {
    let tool = "peloader-import-windows-dlls";
    if !cmd_exists(tool) {
        return Err(format!("{} is not installed", tool));
    }
    println!(
        "{}These DLLs belong to Microsoft: use only your own licensed Windows, on this computer.{}",
        DIM, RESET
    );
    // A folder: import from it directly.
    if let Some(s) = src.filter(|s| !s.starts_with("/dev/")) {
        let dir = find_system32(Path::new(s))
            .ok_or_else(|| format!("no Windows System32 folder found in {}", s))?;
        return run_user(tool, &[&dir.to_string_lossy()]);
    }
    // Already-mounted Windows (Dolphin mounts NTFS under /media/<user>/...)?
    if src.is_none() && quiet_ok(tool, &["--list"]) {
        return run_user(tool, &[]);
    }
    // A partition: mount it read-only, import, unmount.
    let parts: Vec<String> = match src {
        Some(dev) => vec![dev.to_string()],
        None => capture("lsblk", &["-pnr", "-o", "NAME,FSTYPE,TYPE"])
            .unwrap_or_default()
            .lines()
            .filter_map(|l| {
                let c: Vec<&str> = l.split(' ').collect();
                (c.len() >= 3 && c[1] == "ntfs" && c[2] == "part").then(|| c[0].to_string())
            })
            .collect(),
    };
    if parts.is_empty() {
        return Err("no Windows partition found; plug in the disk or pass a folder: seal-store windows import /path/to/Windows/System32".into());
    }
    let mnt = "/mnt/seal-windows";
    for dev in parts {
        println!("Looking for Windows on {}...", dev);
        let _ = run_root("mkdir", &["-p", mnt]);
        let mounted = run_root("mount", &["-t", "ntfs3", "-o", "ro", &dev, mnt]).is_ok()
            || run_root("mount", &["-t", "ntfs-3g", "-o", "ro", &dev, mnt]).is_ok();
        if !mounted {
            continue;
        }
        let res =
            find_system32(Path::new(mnt)).map(|dir| run_user(tool, &[&dir.to_string_lossy()]));
        let _ = run_root("umount", &[mnt]);
        if let Some(r) = res {
            return r;
        }
    }
    Err("none of the NTFS partitions has a Windows\\System32 folder".into())
}

fn windows_search(query: &str) -> Result<(), String> {
    if query.trim().is_empty() {
        return Err("usage: seal-store windows search <words>".into());
    }
    section(&format!(
        "Windows apps matching \"{}\" (winget catalog)",
        query
    ));
    let text = helper(&["winget-search", query])?;
    if text.trim().is_empty() {
        println!("  (none)");
    }
    for line in text.lines() {
        let c: Vec<&str> = line.splitn(3, '\t').collect();
        if c.len() == 3 {
            println!("  {}{:<36}{} {} {}", ORANGE, c[0], RESET, c[1], c[2]);
        }
    }
    println!(
        "\n{}Download one with: seal-store windows get <id>{}",
        DIM, RESET
    );
    Ok(())
}

fn windows_get(id: &str) -> Result<(), String> {
    let out = home().join("Downloads/Windows");
    let text = helper(&["winget-get", id, &out.to_string_lossy()])?;
    let path = text.lines().last().unwrap_or("").trim().to_string();
    println!("{}Saved {}{}", GREEN, path, RESET);
    println!("Run it with: peloader \"{}\"", path);
    println!(
        "{}peloader runs many simple and portable Windows programs; big installers and apps that need\n\
         drivers, DirectX 12 or anti-cheat may not work yet.{}",
        DIM, RESET
    );
    Ok(())
}

fn windows(args: &[String]) -> Result<(), String> {
    let sub = args.first().map(|s| s.as_str()).unwrap_or("status");
    match sub {
        "status" => windows_status(),
        "setup" | "repair" | "install" => windows_setup(),
        "import" => windows_import(args.get(1).map(|s| s.as_str())),
        "search" => windows_search(&args[1.min(args.len())..].join(" ")),
        "get" | "download" => match args.get(1) {
            Some(id) => windows_get(id),
            None => Err("usage: seal-store windows get <id>  (find ids with: seal-store windows search <name>)".into()),
        },
        other => Err(format!("unknown windows command '{}' (status, setup, import, search, get)", other)),
    }
}

// ---------------------------------------------------------------------------------------------
// Terminal menu
// ---------------------------------------------------------------------------------------------

fn pause() {
    let _ = prompt(&format!(
        "\n{}Press Enter to go back to the menu{}",
        DIM, RESET
    ));
}

fn report(res: Result<(), String>) {
    if let Err(e) = res {
        eprintln!("{}seal-store:{} {}", ORANGE, RESET, e);
    }
}

fn menu() {
    loop {
        println!();
        println!(
            "{}{}================================================================{}",
            BOLD, CYAN, RESET
        );
        println!("{}{}  SEAL STORE {}{}", BOLD, CYAN, VERSION, RESET);
        println!(
            "{}{}================================================================{}",
            BOLD, CYAN, RESET
        );
        println!("  1) Search apps");
        println!("  2) Install an app");
        println!("  3) Remove an app");
        println!("  4) Update everything");
        println!("  5) Installed apps");
        println!("  6) Open the Seal Store window (Discover)");
        println!("  7) Windows support: status, set up, copy DLLs from your Windows");
        println!("  8) Search Windows apps (winget catalog)");
        println!("  q) Quit");
        let choice = prompt("seal-store> ");
        match choice.as_str() {
            "1" => {
                let q = prompt("Search for: ");
                if !q.is_empty() {
                    report(search(&q));
                    pause();
                }
            }
            "2" => {
                let a = prompt("App to install (name, Debian package or Flathub ID): ");
                if !a.is_empty() {
                    report(install(
                        &a.split_whitespace().map(String::from).collect::<Vec<_>>(),
                    ));
                    pause();
                }
            }
            "3" => {
                let a = prompt("App to remove: ");
                if !a.is_empty() {
                    report(remove(
                        &a.split_whitespace().map(String::from).collect::<Vec<_>>(),
                    ));
                    pause();
                }
            }
            "4" => {
                report(update());
                pause();
            }
            "5" => {
                report(list());
                pause();
            }
            "6" => {
                if cmd_exists("plasma-discover") {
                    report(gui());
                } else {
                    println!("The Seal Store window (KDE Discover) is not installed. Install it with option 2: plasma-discover");
                    pause();
                }
            }
            "7" => {
                report(windows_status());
                println!("\n  s) Set up / repair Windows support   i) Copy DLLs from your Windows   Enter) back");
                match prompt("> ").as_str() {
                    "s" | "S" => report(windows_setup()),
                    "i" | "I" => {
                        let src =
                            prompt("Windows partition or System32 folder (Enter = find it): ");
                        report(windows_import(if src.is_empty() {
                            None
                        } else {
                            Some(&src)
                        }));
                    }
                    _ => continue,
                }
                pause();
            }
            "8" => {
                let q = prompt("Search Windows apps for: ");
                if !q.is_empty() {
                    report(windows_search(&q));
                    let id = prompt("ID to download (Enter to skip): ");
                    if !id.is_empty() {
                        report(windows_get(&id));
                    }
                    pause();
                }
            }
            "q" | "Q" | "" => break,
            _ => println!("Choose 1-8 or q."),
        }
    }
}

// ---------------------------------------------------------------------------------------------

fn install_seal_recipe(pkg: &str) -> Result<(), String> {
    if !cmd_exists("seal") {
        return Err("the seal package manager is not installed".into());
    }
    let recipes = if Path::new("/usr/share/seal/recipes").is_dir() {
        "/usr/share/seal/recipes"
    } else {
        "seal/recipes"
    };
    run_root(
        "seal",
        &[
            "build-tree",
            recipes,
            pkg,
            "--out-dir",
            "/var/cache/seal",
            "--install",
        ],
    )
}

/// Exit quietly when the reader of our output goes away (`seal-store search x | head`)
/// instead of panicking on a broken pipe.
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
        let res = if interactive() {
            menu();
            Ok(())
        } else {
            gui()
        };
        if let Err(e) = res {
            eprintln!("seal-store: {}", e);
            process::exit(1);
        }
        return;
    }
    let rest = &args[2..];
    let res = match args[1].as_str() {
        "-h" | "--help" | "help" => {
            print_usage();
            Ok(())
        }
        "-V" | "--version" | "version" => {
            println!("seal-store {}", VERSION);
            Ok(())
        }
        "gui" | "open" | "window" => gui(),
        "menu" => {
            menu();
            Ok(())
        }
        "search" | "find" => search(&rest.join(" ")),
        "install" | "add" | "get" => install(rest),
        "remove" | "uninstall" | "delete" => remove(rest),
        "update" | "upgrade" => update(),
        "list" | "ls" | "installed" => list(),
        "info" | "show" => match rest.first() {
            Some(a) => info(a),
            None => Err("usage: seal-store info <app>".into()),
        },
        "windows" | "win" | "exe" => windows(rest),
        // Older command names keep working.
        "install-linux" => install(rest),
        "search-win" => windows_search(&rest.join(" ")),
        "install-libernt" => windows_setup(),
        "install-seal" => match rest.first() {
            Some(p) => install_seal_recipe(p),
            None => Err("usage: seal-store install-seal <recipe>".into()),
        },
        other => Err(format!(
            "unknown command '{}' (try: seal-store --help)",
            other
        )),
    };
    if let Err(e) = res {
        eprintln!("{}seal-store:{} {}", ORANGE, RESET, e);
        process::exit(1);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn flatpak_ids() {
        assert!(looks_like_flatpak_id("org.mozilla.firefox"));
        assert!(looks_like_flatpak_id("com.visualstudio.code"));
        assert!(!looks_like_flatpak_id("firefox"));
        assert!(!looks_like_flatpak_id("libreoffice-writer"));
        assert!(!looks_like_flatpak_id("a..b"));
        assert!(!looks_like_flatpak_id("python3.13"));
    }

    #[test]
    fn aliases_resolve() {
        assert!(ALIASES
            .iter()
            .any(|(a, t)| *a == "chrome" && *t == "chrome"));
        for (_, t) in ALIASES {
            assert!(*t == "chrome" || looks_like_flatpak_id(t.trim_start_matches("flathub:")));
        }
    }
}
