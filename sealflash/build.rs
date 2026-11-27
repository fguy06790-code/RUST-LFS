//! Windows builds: embed the manifest that asks for Administrator rights (writing a whole
//! USB drive needs them) and, for GNU builds, the seal icon. Other targets: nothing to do.
//!
//! SEALFLASH_NO_ELEVATION=1 leaves the manifest out (for running tests without a UAC prompt).

use std::env;
use std::path::Path;
use std::process::Command;

fn main() {
    println!("cargo:rerun-if-changed=windows/sealflash.manifest");
    println!("cargo:rerun-if-changed=windows/sealflash.rc");
    println!("cargo:rerun-if-changed=windows/seal.ico");
    println!("cargo:rerun-if-env-changed=SEALFLASH_NO_ELEVATION");
    if env::var("CARGO_CFG_TARGET_OS").as_deref() != Ok("windows") {
        return;
    }
    if env::var_os("SEALFLASH_NO_ELEVATION").is_some() {
        println!("cargo:warning=SEALFLASH_NO_ELEVATION set: no manifest or icon embedded");
        return;
    }
    let dir = Path::new(&env::var("CARGO_MANIFEST_DIR").unwrap()).join("windows");

    match env::var("CARGO_CFG_TARGET_ENV").as_deref() {
        Ok("msvc") => {
            // The MSVC linker embeds the manifest itself. /MANIFESTUAC:NO stops it adding its
            // own "asInvoker" UAC entry, which conflicts with ours (mt.exe error c1010001).
            let manifest = dir.join("sealflash.manifest");
            println!("cargo:rustc-link-arg-bins=/MANIFEST:EMBED");
            println!("cargo:rustc-link-arg-bins=/MANIFESTUAC:NO");
            println!(
                "cargo:rustc-link-arg-bins=/MANIFESTINPUT:{}",
                manifest.display()
            );
        }
        Ok("gnu") => {
            // MinGW: compile the .rc (icon + manifest) to an object file and link it in.
            let out = Path::new(&env::var("OUT_DIR").unwrap()).join("sealflash-res.o");
            let windres = ["x86_64-w64-mingw32-windres", "windres"]
                .into_iter()
                .find(|w| Command::new(w).arg("--version").output().is_ok());
            let Some(windres) = windres else {
                println!("cargo:warning=windres not found: sealflash.exe will not ask for Administrator rights by itself");
                return;
            };
            let ok = Command::new(windres)
                .current_dir(&dir)
                .args([
                    "--input",
                    "sealflash.rc",
                    "--output-format=coff",
                    "--output",
                ])
                .arg(&out)
                .status()
                .map(|s| s.success())
                .unwrap_or(false);
            if ok {
                println!("cargo:rustc-link-arg-bins={}", out.display());
            } else {
                println!("cargo:warning=windres failed: no manifest or icon embedded");
            }
        }
        _ => {}
    }
}
