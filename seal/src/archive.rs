//! Archive packing (.seal.tar.xz), inspection, installation, upgrades, and removal.

use std::collections::HashSet;
use std::env;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::{SystemTime, UNIX_EPOCH};

use crate::db::SealDb;
use crate::meta::{
    format_manifest, parse_manifest, FileEntry, FileKind, PackageMeta, SEALFILES_NAME,
    SEALINFO_NAME,
};
use crate::sha256;

pub struct TempDir {
    path: PathBuf,
}

impl TempDir {
    pub fn new(prefix: &str) -> Result<Self, String> {
        let pid = std::process::id();
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|d| d.as_nanos())
            .unwrap_or(0);
        let path = env::temp_dir().join(format!("{}-{}-{}", prefix, pid, nanos));
        fs::create_dir_all(&path)
            .map_err(|e| format!("failed to create temp dir {}: {}", path.display(), e))?;
        Ok(Self { path })
    }

    pub fn path(&self) -> &Path {
        &self.path
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.path);
    }
}

struct FileCleanup {
    paths: Vec<PathBuf>,
}

impl Drop for FileCleanup {
    fn drop(&mut self) {
        for p in &self.paths {
            let _ = fs::remove_file(p);
        }
    }
}

fn to_abs_path(p: &Path) -> Result<PathBuf, String> {
    if p.is_absolute() {
        Ok(p.to_path_buf())
    } else {
        env::current_dir()
            .map(|cwd| cwd.join(p))
            .map_err(|e| format!("failed to determine current directory: {}", e))
    }
}

fn walk_dir_rec(
    base: &Path,
    cur: &Path,
    out: &mut Vec<FileEntry>,
    total_size: &mut u64,
) -> Result<(), String> {
    let mut entries: Vec<PathBuf> = Vec::new();
    let rd = fs::read_dir(cur)
        .map_err(|e| format!("failed to read directory {}: {}", cur.display(), e))?;
    for item in rd {
        let item = item.map_err(|e| format!("dir entry error: {}", e))?;
        entries.push(item.path());
    }
    entries.sort();

    for path in entries {
        let rel = path
            .strip_prefix(base)
            .map_err(|_| "strip_prefix failed".to_string())?;
        let rel_str = rel.to_string_lossy().replace('\\', "/");
        if rel_str == SEALINFO_NAME || rel_str == SEALFILES_NAME {
            continue;
        }

        let meta = fs::symlink_metadata(&path)
            .map_err(|e| format!("failed to stat {}: {}", path.display(), e))?;
        let ft = meta.file_type();

        if ft.is_symlink() {
            out.push(FileEntry {
                kind: FileKind::Symlink,
                sha256: "-".to_string(),
                path: rel_str,
            });
        } else if ft.is_dir() {
            out.push(FileEntry {
                kind: FileKind::Dir,
                sha256: "-".to_string(),
                path: rel_str,
            });
            walk_dir_rec(base, &path, out, total_size)?;
        } else if ft.is_file() {
            let digest = sha256::hash_file(&path)
                .map_err(|e| format!("failed hashing {}: {}", path.display(), e))?;
            *total_size = total_size.saturating_add(meta.len());
            out.push(FileEntry {
                kind: FileKind::File,
                sha256: digest,
                path: rel_str,
            });
        }
    }
    Ok(())
}

pub fn pack_directory(
    stage_dir: &Path,
    mut meta: PackageMeta,
    out_path: &Path,
) -> Result<(PackageMeta, usize), String> {
    if !stage_dir.is_dir() {
        return Err(format!(
            "staging directory does not exist: {}",
            stage_dir.display()
        ));
    }

    let mut files = Vec::new();
    let mut total_size = 0u64;
    walk_dir_rec(stage_dir, stage_dir, &mut files, &mut total_size)?;

    meta.installed_size = total_size;
    meta.build_time = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0);

    let info_path = stage_dir.join(SEALINFO_NAME);
    let files_path = stage_dir.join(SEALFILES_NAME);
    let _cleanup = FileCleanup {
        paths: vec![info_path.clone(), files_path.clone()],
    };

    fs::write(&info_path, meta.to_sealinfo())
        .map_err(|e| format!("failed writing {}: {}", info_path.display(), e))?;
    fs::write(&files_path, format_manifest(&files))
        .map_err(|e| format!("failed writing {}: {}", files_path.display(), e))?;

    let abs_out = to_abs_path(out_path)?;
    if let Some(parent) = abs_out.parent() {
        fs::create_dir_all(parent)
            .map_err(|e| format!("failed creating output dir {}: {}", parent.display(), e))?;
    }

    let status = Command::new("tar")
        .arg("-C")
        .arg(stage_dir)
        .arg("--numeric-owner")
        .arg("-cJf")
        .arg(&abs_out)
        .arg(".")
        .status()
        .map_err(|e| format!("failed to run tar: {}", e))?;

    if !status.success() {
        return Err(format!(
            "tar failed while creating package archive {}",
            abs_out.display()
        ));
    }

    Ok((meta, files.len()))
}

pub fn inspect_archive(pkg_path: &Path) -> Result<(PackageMeta, Vec<FileEntry>), String> {
    if !pkg_path.is_file() {
        return Err(format!("package archive not found: {}", pkg_path.display()));
    }
    let tmp = TempDir::new("seal-inspect")?;
    let status = Command::new("tar")
        .arg("-xf")
        .arg(pkg_path)
        .arg("-C")
        .arg(tmp.path())
        .status()
        .map_err(|e| format!("failed to execute tar: {}", e))?;
    if !status.success() {
        return Err(format!("failed to extract archive {}", pkg_path.display()));
    }

    let info_text = fs::read_to_string(tmp.path().join(SEALINFO_NAME)).map_err(|_| {
        format!(
            "{} is not a valid seal archive (missing .SEALINFO)",
            pkg_path.display()
        )
    })?;
    let files_text = fs::read_to_string(tmp.path().join(SEALFILES_NAME)).map_err(|_| {
        format!(
            "{} is not a valid seal archive (missing .SEALFILES)",
            pkg_path.display()
        )
    })?;

    let meta = PackageMeta::from_sealinfo(&info_text)?;
    let files = parse_manifest(&files_text)?;
    Ok((meta, files))
}

fn has_shared_libs(files: &[FileEntry]) -> bool {
    files
        .iter()
        .any(|f| f.kind != FileKind::Dir && (f.path.ends_with(".so") || f.path.contains(".so.")))
}

fn has_desktop_files(files: &[FileEntry]) -> bool {
    files
        .iter()
        .any(|f| f.path.starts_with("usr/share/applications/") && f.path.ends_with(".desktop"))
}

fn run_post_hooks(root: &Path, files: &[FileEntry]) {
    if root != Path::new("/") {
        return;
    }
    if has_shared_libs(files) {
        if Path::new("/sbin/ldconfig").exists() {
            let _ = Command::new("/sbin/ldconfig").status();
        } else {
            let _ = Command::new("ldconfig").status();
        }
    }
    if has_desktop_files(files) {
        let _ = Command::new("update-desktop-database")
            .arg("/usr/share/applications")
            .status();
    }
}

pub fn install_archive(db: &SealDb, pkg_path: &Path, force: bool) -> Result<(), String> {
    let _lock = db.lock()?;
    let (meta, new_files) = inspect_archive(pkg_path)?;

    if !force {
        let missing = db.missing_depends(&meta);
        if !missing.is_empty() {
            return Err(format!(
                "missing dependencies for '{}': {} (install them first or pass --force)",
                meta.name,
                missing.join(", ")
            ));
        }

        let pkg_conflicts = db.installed_conflicts(&meta)?;
        if !pkg_conflicts.is_empty() {
            return Err(format!(
                "package '{}' conflicts with installed package(s): {}",
                meta.name,
                pkg_conflicts.join(", ")
            ));
        }

        let file_conflicts = db.check_file_conflicts(&meta.name, &new_files)?;
        if !file_conflicts.is_empty() {
            let preview: Vec<String> = file_conflicts
                .iter()
                .take(10)
                .map(|(p, owner)| format!("  /{} (owned by {})", p, owner))
                .collect();
            return Err(format!(
                "file conflicts detected for '{}':\n{}\n(use --force to overwrite)",
                meta.name,
                preview.join("\n")
            ));
        }
    }

    let previous = if db.is_installed(&meta.name) {
        Some(db.read_pkg(&meta.name)?)
    } else {
        None
    };

    fs::create_dir_all(db.root())
        .map_err(|e| format!("failed to ensure root {}: {}", db.root().display(), e))?;

    // Extract directly into <root>, preserving merged-/usr directory symlinks on LFS.
    let status = Command::new("tar")
        .arg("--exclude=.SEALINFO")
        .arg("--exclude=./.SEALINFO")
        .arg("--exclude=.SEALFILES")
        .arg("--exclude=./.SEALFILES")
        .arg("--keep-directory-symlink")
        .arg("-C")
        .arg(db.root())
        .arg("-xf")
        .arg(pkg_path)
        .status()
        .map_err(|e| format!("failed to execute tar: {}", e))?;

    if !status.success() {
        return Err(format!(
            "tar failed while installing {} into {}",
            pkg_path.display(),
            db.root().display()
        ));
    }

    // If upgrading, prune obsolete files that no longer belong to the new version.
    if let Some((old_meta, old_files)) = previous {
        let new_set: HashSet<&str> = new_files.iter().map(|e| e.path.as_str()).collect();
        let mut obsolete_dirs: Vec<&str> = Vec::new();
        for old in &old_files {
            if new_set.contains(old.path.as_str()) {
                continue;
            }
            let target = db.root().join(&old.path);
            match old.kind {
                FileKind::File | FileKind::Symlink => {
                    let _ = fs::remove_file(&target);
                }
                FileKind::Dir => {
                    obsolete_dirs.push(old.path.as_str());
                }
            }
        }
        // A child path is always longer than its parent, so longest-first removes children first.
        obsolete_dirs.sort_by_key(|d| std::cmp::Reverse(d.len()));
        for d in obsolete_dirs {
            let _ = fs::remove_dir(db.root().join(d));
        }
        println!(
            "Upgraded {} ({}-{} -> {}-{}, {} entries)",
            meta.name,
            old_meta.version,
            old_meta.release,
            meta.version,
            meta.release,
            new_files.len()
        );
    } else {
        println!(
            "Installed {} {}-{} ({} entries, {} bytes)",
            meta.name,
            meta.version,
            meta.release,
            new_files.len(),
            meta.installed_size
        );
    }

    db.write_pkg(&meta, &new_files)?;
    run_post_hooks(db.root(), &new_files);
    Ok(())
}

pub fn remove_package(db: &SealDb, pkg_name: &str, force: bool) -> Result<(), String> {
    let _lock = db.lock()?;
    let (meta, files) = db.read_pkg(pkg_name)?;

    if !force {
        let rdeps = db.reverse_depends(pkg_name)?;
        if !rdeps.is_empty() {
            return Err(format!(
                "cannot remove '{}': required by installed package(s): {} (use --force to override)",
                pkg_name,
                rdeps.join(", ")
            ));
        }
    }

    // Build set of non-directory paths still owned by other packages (zero redundant meta reads).
    let mut other_owned: HashSet<String> = HashSet::new();
    for other_name in db.list_installed_names()? {
        if other_name == pkg_name {
            continue;
        }
        if let Ok(ofiles) = db.read_files_only(&other_name) {
            for f in ofiles {
                if f.kind != FileKind::Dir {
                    other_owned.insert(f.path);
                }
            }
        }
    }

    let mut dirs: Vec<&str> = Vec::new();
    for entry in &files {
        match entry.kind {
            FileKind::File | FileKind::Symlink => {
                if !other_owned.contains(&entry.path) {
                    let target = db.root().join(&entry.path);
                    let _ = fs::remove_file(&target);
                }
            }
            FileKind::Dir => dirs.push(entry.path.as_str()),
        }
    }

    // Prune directories deepest-first; fs::remove_dir safely skips non-empty dirs.
    dirs.sort_by_key(|d| std::cmp::Reverse(d.len()));
    for d in dirs {
        let _ = fs::remove_dir(db.root().join(d));
    }

    db.delete_pkg(pkg_name)?;
    run_post_hooks(db.root(), &files);
    println!("Removed {} {}-{}", meta.name, meta.version, meta.release);
    Ok(())
}
