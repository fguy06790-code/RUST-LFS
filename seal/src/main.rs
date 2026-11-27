//! `seal` — Lightweight, zero-dependency Rust package manager for LFS/BLFS.

mod archive;
mod db;
mod meta;
mod recipe;
mod sha256;

use std::env;
use std::path::{Path, PathBuf};
use std::process;

use db::SealDb;
use meta::{split_list, PackageMeta};

const VERSION: &str = "0.1.0";

fn print_usage() {
    println!(
        "seal {} — Lightweight Rust package manager for LFS/BLFS",
        VERSION
    );
    println!();
    println!("USAGE:");
    println!("    seal [GLOBAL OPTIONS] <COMMAND> [ARGS...]");
    println!();
    println!("GLOBAL OPTIONS:");
    println!("    --root <path>    Target system root (default: /, e.g. /mnt/lfs)");
    println!("    --force          Bypass dependency, conflict, or reverse-dep checks");
    println!("    -V, --version    Show seal version");
    println!("    -h, --help       Show this help message");
    println!();
    println!("COMMANDS:");
    println!("    pack <stage_dir> --name <n> --version <v> [--release 1] [--arch x86_64]");
    println!("                     [--desc \"...\"] [--deps a,b] [--conflicts c] [-o <out>]");
    println!("    build <Sealfile> [--out-dir <dir>] [--install]");
    println!("    build-tree <recipes_dir> <pkg...> [--out-dir <dir>] [--install]");
    println!("    install <pkg.seal.tar.xz> [...]");
    println!("    remove <pkg_name> [...]");
    println!("    list");
    println!("    info <pkg_name | pkg.seal.tar.xz>");
    println!("    files <pkg_name>");
    println!("    owns <path>");
    println!("    verify [pkg_name]");
    println!("    resolve <recipes_dir> <pkg...>");
}

fn cmd_pack(args: &[String]) -> Result<(), String> {
    if args.is_empty() {
        return Err("usage: seal pack <stage_dir> --name <n> --version <v> [options]".into());
    }
    let stage_dir = PathBuf::from(&args[0]);
    let mut name = String::new();
    let mut version = String::new();
    let mut release: u32 = 1;
    let mut arch = "x86_64".to_string();
    let mut description = String::new();
    let mut depends = Vec::new();
    let mut conflicts = Vec::new();
    let mut out_path: Option<PathBuf> = None;

    let mut i = 1;
    while i < args.len() {
        match args[i].as_str() {
            "--name" => {
                i += 1;
                name = args.get(i).ok_or("--name requires a value")?.clone();
            }
            "--version" => {
                i += 1;
                version = args.get(i).ok_or("--version requires a value")?.clone();
            }
            "--release" => {
                i += 1;
                let s = args.get(i).ok_or("--release requires a value")?;
                release = s
                    .parse::<u32>()
                    .map_err(|_| format!("invalid --release '{}'", s))?;
            }
            "--arch" => {
                i += 1;
                arch = args.get(i).ok_or("--arch requires a value")?.clone();
            }
            "--desc" | "--description" => {
                i += 1;
                description = args.get(i).ok_or("--desc requires a value")?.clone();
            }
            "--deps" | "--depends" => {
                i += 1;
                let s = args.get(i).ok_or("--deps requires a value")?;
                depends.extend(split_list(s));
            }
            "--conflicts" => {
                i += 1;
                let s = args.get(i).ok_or("--conflicts requires a value")?;
                conflicts.extend(split_list(s));
            }
            "-o" | "--output" => {
                i += 1;
                out_path = Some(PathBuf::from(
                    args.get(i).ok_or("-o/--output requires a path")?,
                ));
            }
            other => return Err(format!("unknown pack option '{}'", other)),
        }
        i += 1;
    }

    if name.is_empty() || version.is_empty() {
        return Err("pack requires both --name and --version".into());
    }

    let meta = PackageMeta {
        name,
        version,
        release,
        arch,
        description,
        depends,
        conflicts,
        build_time: 0,
        installed_size: 0,
    };

    let target_out = out_path.unwrap_or_else(|| PathBuf::from(meta.archive_filename()));
    let (final_meta, count) = archive::pack_directory(&stage_dir, meta, &target_out)?;
    println!(
        "Packed {} ({} entries, {} bytes)",
        target_out.display(),
        count,
        final_meta.installed_size
    );
    Ok(())
}

fn cmd_build(db: &SealDb, force: bool, args: &[String]) -> Result<(), String> {
    if args.is_empty() {
        return Err("usage: seal build <Sealfile> [--out-dir <dir>] [--install]".into());
    }
    let recipe_path = PathBuf::from(&args[0]);
    let mut out_dir = PathBuf::from(".");
    let mut do_install = false;

    let mut i = 1;
    while i < args.len() {
        match args[i].as_str() {
            "--out-dir" => {
                i += 1;
                out_dir = PathBuf::from(args.get(i).ok_or("--out-dir requires a path")?);
            }
            "--install" => do_install = true,
            other => return Err(format!("unknown build option '{}'", other)),
        }
        i += 1;
    }

    let (_, pkg_file) = recipe::build_recipe(&recipe_path, &out_dir)?;
    if do_install {
        archive::install_archive(db, &pkg_file, force)?;
    }
    Ok(())
}

fn cmd_build_tree(db: &SealDb, force: bool, args: &[String]) -> Result<(), String> {
    if args.len() < 2 {
        return Err(
            "usage: seal build-tree <recipes_dir> <pkg...> [--out-dir <dir>] [--install]".into(),
        );
    }
    let recipes_dir = PathBuf::from(&args[0]);
    let mut targets = Vec::new();
    let mut out_dir = PathBuf::from(".");
    let mut do_install = false;

    let mut i = 1;
    while i < args.len() {
        match args[i].as_str() {
            "--out-dir" => {
                i += 1;
                out_dir = PathBuf::from(args.get(i).ok_or("--out-dir requires a path")?);
            }
            "--install" => do_install = true,
            s if s.starts_with('-') => return Err(format!("unknown build-tree option '{}'", s)),
            pkg => targets.push(pkg.to_string()),
        }
        i += 1;
    }

    if targets.is_empty() {
        return Err("build-tree requires at least one target package name".into());
    }

    let order = recipe::resolve_order(&recipes_dir, &targets)?;
    println!("Build order ({} packages):", order.len());
    for (idx, r) in order.iter().enumerate() {
        println!("  {}. {} {}-{}", idx + 1, r.name, r.version, r.release);
    }

    for r in &order {
        let (_, pkg_file) = recipe::build_recipe(&r.path, &out_dir)?;
        if do_install {
            archive::install_archive(db, &pkg_file, force)?;
        }
    }
    Ok(())
}

fn cmd_install(db: &SealDb, force: bool, args: &[String]) -> Result<(), String> {
    if args.is_empty() {
        return Err("usage: seal install <pkg.seal.tar.xz> [...]".into());
    }
    for path_str in args {
        archive::install_archive(db, Path::new(path_str), force)?;
    }
    Ok(())
}

fn cmd_remove(db: &SealDb, force: bool, args: &[String]) -> Result<(), String> {
    if args.is_empty() {
        return Err("usage: seal remove <pkg_name> [...]".into());
    }
    for name in args {
        archive::remove_package(db, name, force)?;
    }
    Ok(())
}

fn cmd_list(db: &SealDb) -> Result<(), String> {
    let pkgs = db.list_installed()?;
    if pkgs.is_empty() {
        println!("(no packages installed in {})", db.root().display());
        return Ok(());
    }
    for (meta, file_count) in pkgs {
        println!(
            "{:<24} {:<14} ({} entries)  {}",
            meta.name,
            format!("{}-{}", meta.version, meta.release),
            file_count,
            meta.description
        );
    }
    Ok(())
}

fn cmd_info(db: &SealDb, args: &[String]) -> Result<(), String> {
    if args.len() != 1 {
        return Err("usage: seal info <pkg_name | pkg.seal.tar.xz>".into());
    }
    let target = &args[0];
    let p = Path::new(target);
    if p.is_file() && target.ends_with(".tar.xz") {
        let (meta, files) = archive::inspect_archive(p)?;
        print!("{}", meta);
        println!("Entries:        {}", files.len());
    } else {
        let (meta, files) = db.read_pkg(target)?;
        print!("{}", meta);
        println!("Entries:        {}", files.len());
    }
    Ok(())
}

fn cmd_files(db: &SealDb, args: &[String]) -> Result<(), String> {
    if args.len() != 1 {
        return Err("usage: seal files <pkg_name>".into());
    }
    let (_, files) = db.read_pkg(&args[0])?;
    for f in files {
        println!("{} /{}", f.kind.as_tag(), f.path);
    }
    Ok(())
}

fn cmd_owns(db: &SealDb, args: &[String]) -> Result<(), String> {
    if args.len() != 1 {
        return Err("usage: seal owns <path>".into());
    }
    let owners = db.find_owner(&args[0])?;
    if owners.is_empty() {
        return Err(format!("no installed package owns '{}'", args[0]));
    }
    for o in owners {
        println!("{} owns /{}", o, args[0].trim_start_matches('/'));
    }
    Ok(())
}

fn cmd_verify(db: &SealDb, args: &[String]) -> Result<(), String> {
    let names: Vec<String> = if args.is_empty() {
        db.list_installed()?
            .into_iter()
            .map(|(m, _)| m.name)
            .collect()
    } else {
        args.to_vec()
    };

    if names.is_empty() {
        println!("(no installed packages to verify)");
        return Ok(());
    }

    let mut total_bad = 0usize;
    for name in &names {
        let (ok, modified, missing) = db.verify_pkg(name)?;
        if modified == 0 && missing == 0 {
            println!("OK       {} ({} entries verified)", name, ok);
        } else {
            println!(
                "FAILED   {} ({} ok, {} modified, {} missing)",
                name, ok, modified, missing
            );
            total_bad += modified + missing;
        }
    }

    if total_bad > 0 {
        return Err(format!("verification failed ({} issue(s))", total_bad));
    }
    Ok(())
}

fn cmd_resolve(args: &[String]) -> Result<(), String> {
    if args.len() < 2 {
        return Err("usage: seal resolve <recipes_dir> <pkg...>".into());
    }
    let recipes_dir = Path::new(&args[0]);
    let targets = &args[1..];
    let order = recipe::resolve_order(recipes_dir, targets)?;
    for (idx, r) in order.iter().enumerate() {
        println!(
            "{}. {} {}-{}  ({})",
            idx + 1,
            r.name,
            r.version,
            r.release,
            r.path.display()
        );
    }
    Ok(())
}

/// An app name such as `firefox` or `org.mozilla.firefox`, as opposed to a package file path.
fn looks_like_app_name(s: &str) -> bool {
    !s.is_empty()
        && !s.starts_with('-')
        && !s.contains('/')
        && !s.ends_with(".tar.xz")
        && !s.ends_with(".tar.zst")
        && !s.ends_with(".tar.gz")
        && !std::path::Path::new(s).exists()
        && s.chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.' | '+'))
}

fn store_available() -> bool {
    env::var_os("PATH")
        .map(|p| env::split_paths(&p).any(|d| d.join("seal-store").is_file()))
        .unwrap_or(false)
}

/// Runs `seal-store <cmd> <args>` and passes on its exit code.
fn hand_to_store(cmd: &str, args: &[String]) -> Result<(), String> {
    println!(
        "seal: '{}' is an app name; installing it with the Seal Store (seal-store {})",
        args.join(" "),
        cmd
    );
    let status = process::Command::new("seal-store")
        .arg(cmd)
        .args(args)
        .status()
        .map_err(|e| format!("failed to run seal-store: {}", e))?;
    if status.success() {
        Ok(())
    } else {
        process::exit(status.code().unwrap_or(1));
    }
}

fn main() {
    let args: Vec<String> = env::args().collect();
    let mut root = PathBuf::from("/");
    let mut force = false;
    let mut idx = 1;

    while idx < args.len() {
        match args[idx].as_str() {
            "--root" => {
                idx += 1;
                if idx >= args.len() {
                    eprintln!("seal: --root requires a path");
                    process::exit(2);
                }
                root = PathBuf::from(&args[idx]);
                idx += 1;
            }
            "--force" => {
                force = true;
                idx += 1;
            }
            "-V" | "--version" => {
                println!("seal {}", VERSION);
                return;
            }
            "-h" | "--help" => {
                print_usage();
                return;
            }
            _ => break,
        }
    }

    if idx >= args.len() {
        print_usage();
        process::exit(2);
    }

    let cmd = args[idx].as_str();
    let rest = &args[idx + 1..];
    let db = SealDb::new(root);

    let res = match cmd {
        "pack" => cmd_pack(rest),
        "build" => cmd_build(&db, force, rest),
        "build-tree" => cmd_build_tree(&db, force, rest),
        // `seal install firefox`: an app name, not a .seal package file -> the Seal Store.
        "install" if !rest.is_empty() && rest.iter().all(|a| looks_like_app_name(a)) && store_available() => {
            hand_to_store("install", rest)
        }
        "install" => cmd_install(&db, force, rest),
        "remove" | "rm" => cmd_remove(&db, force, rest),
        "list" | "ls" => cmd_list(&db),
        "info" => cmd_info(&db, rest),
        "files" => cmd_files(&db, rest),
        "owns" => cmd_owns(&db, rest),
        "verify" => cmd_verify(&db, rest),
        "resolve" => cmd_resolve(rest),
        "version" => {
            println!("seal {}", VERSION);
            Ok(())
        }
        "help" => {
            print_usage();
            Ok(())
        }
        other if looks_like_app_name(other) && store_available() => Err(format!(
            "unknown command '{}'. seal builds Seal source packages; to install an app use:\n  install {}      (or: seal-store install {})\nSee every command with: /help",
            other, other, other
        )),
        other => Err(format!("unknown command '{}' (try 'seal --help')", other)),
    };

    if let Err(err) = res {
        eprintln!("seal: {}", err);
        process::exit(1);
    }
}

#[cfg(test)]
mod app_name_tests {
    use super::looks_like_app_name;

    #[test]
    fn app_names_vs_package_files() {
        assert!(looks_like_app_name("cava"));
        assert!(looks_like_app_name("org.mozilla.firefox"));
        assert!(looks_like_app_name("g++"));
        assert!(!looks_like_app_name("./hello.seal.tar.xz"));
        assert!(!looks_like_app_name("hello-1.0.seal.tar.xz"));
        assert!(!looks_like_app_name("/tmp/pkg"));
        assert!(!looks_like_app_name("--force"));
    }
}
