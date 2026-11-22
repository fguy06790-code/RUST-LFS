//! Local package database stored under <root>/var/lib/seal/db/<pkg>/.

use std::collections::{BTreeMap, HashSet};
use std::fs::{self, OpenOptions};
use std::io::Write;
use std::path::{Path, PathBuf};

use crate::meta::{format_manifest, parse_manifest, FileEntry, FileKind, PackageMeta};
use crate::sha256;

pub struct DbLock {
    path: PathBuf,
}

impl Drop for DbLock {
    fn drop(&mut self) {
        let _ = fs::remove_file(&self.path);
    }
}

pub struct SealDb {
    root: PathBuf,
}

impl SealDb {
    pub fn new(root: PathBuf) -> Self {
        Self { root }
    }

    pub fn root(&self) -> &Path {
        &self.root
    }

    fn base_dir(&self) -> PathBuf {
        self.root.join("var/lib/seal")
    }

    fn db_dir(&self) -> PathBuf {
        self.base_dir().join("db")
    }

    fn pkg_dir(&self, name: &str) -> PathBuf {
        self.db_dir().join(name)
    }

    pub fn lock(&self) -> Result<DbLock, String> {
        let base = self.base_dir();
        fs::create_dir_all(&base)
            .map_err(|e| format!("failed to create {}: {}", base.display(), e))?;
        let lock_path = base.join("lock");
        let mut f = OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&lock_path)
            .map_err(|_| {
                format!(
                    "database is locked ({}); if no other seal process is running, remove it",
                    lock_path.display()
                )
            })?;
        let _ = writeln!(f, "{}", std::process::id());
        Ok(DbLock { path: lock_path })
    }

    pub fn is_installed(&self, name: &str) -> bool {
        self.pkg_dir(name).join("meta").is_file()
    }

    pub fn read_pkg(&self, name: &str) -> Result<(PackageMeta, Vec<FileEntry>), String> {
        let dir = self.pkg_dir(name);
        let meta_text = fs::read_to_string(dir.join("meta"))
            .map_err(|_| format!("package '{}' is not installed", name))?;
        let files_text = fs::read_to_string(dir.join("files"))
            .map_err(|e| format!("failed reading manifest for '{}': {}", name, e))?;
        let meta = PackageMeta::from_sealinfo(&meta_text)?;
        let files = parse_manifest(&files_text)?;
        Ok((meta, files))
    }

    pub fn write_pkg(&self, meta: &PackageMeta, files: &[FileEntry]) -> Result<(), String> {
        let dir = self.pkg_dir(&meta.name);
        fs::create_dir_all(&dir)
            .map_err(|e| format!("failed creating db entry {}: {}", dir.display(), e))?;
        fs::write(dir.join("meta"), meta.to_sealinfo())
            .map_err(|e| format!("failed writing meta: {}", e))?;
        fs::write(dir.join("files"), format_manifest(files))
            .map_err(|e| format!("failed writing files manifest: {}", e))?;
        Ok(())
    }

    pub fn delete_pkg(&self, name: &str) -> Result<(), String> {
        let dir = self.pkg_dir(name);
        if dir.exists() {
            fs::remove_dir_all(&dir)
                .map_err(|e| format!("failed removing db entry {}: {}", dir.display(), e))?;
        }
        Ok(())
    }

    pub fn list_installed_names(&self) -> Result<Vec<String>, String> {
        let dir = self.db_dir();
        if !dir.exists() {
            return Ok(Vec::new());
        }
        let mut names = Vec::new();
        let entries = fs::read_dir(&dir)
            .map_err(|e| format!("failed reading db dir {}: {}", dir.display(), e))?;
        for entry in entries {
            let entry = entry.map_err(|e| format!("db dir entry error: {}", e))?;
            if entry.path().is_dir() {
                if let Some(name) = entry.file_name().to_str() {
                    if entry.path().join("meta").is_file() {
                        names.push(name.to_string());
                    }
                }
            }
        }
        names.sort();
        Ok(names)
    }

    pub fn read_meta_only(&self, name: &str) -> Result<PackageMeta, String> {
        let meta_text = fs::read_to_string(self.pkg_dir(name).join("meta"))
            .map_err(|_| format!("package '{}' is not installed", name))?;
        PackageMeta::from_sealinfo(&meta_text)
    }

    pub fn read_files_only(&self, name: &str) -> Result<Vec<FileEntry>, String> {
        let files_text = fs::read_to_string(self.pkg_dir(name).join("files"))
            .map_err(|e| format!("failed reading manifest for '{}': {}", name, e))?;
        parse_manifest(&files_text)
    }

    pub fn list_installed(&self) -> Result<Vec<(PackageMeta, usize)>, String> {
        let mut by_name: BTreeMap<String, (PackageMeta, usize)> = BTreeMap::new();
        for name in self.list_installed_names()? {
            if let Ok((meta, files)) = self.read_pkg(&name) {
                by_name.insert(meta.name.clone(), (meta, files.len()));
            }
        }
        Ok(by_name.into_values().collect())
    }

    pub fn missing_depends(&self, meta: &PackageMeta) -> Vec<String> {
        meta.depends
            .iter()
            .filter(|dep| !self.is_installed(dep))
            .cloned()
            .collect()
    }

    pub fn installed_conflicts(&self, meta: &PackageMeta) -> Result<Vec<String>, String> {
        let mut hits = Vec::new();
        for c in &meta.conflicts {
            if c != &meta.name && self.is_installed(c) {
                hits.push(c.clone());
            }
        }
        for name in self.list_installed_names()? {
            if name != meta.name {
                if let Ok(installed) = self.read_meta_only(&name) {
                    if installed.conflicts.iter().any(|c| c == &meta.name) {
                        hits.push(installed.name);
                    }
                }
            }
        }
        Ok(hits)
    }

    pub fn reverse_depends(&self, pkg_name: &str) -> Result<Vec<String>, String> {
        let mut rdeps = Vec::new();
        for name in self.list_installed_names()? {
            if name != pkg_name {
                if let Ok(meta) = self.read_meta_only(&name) {
                    if meta.depends.iter().any(|d| d == pkg_name) {
                        rdeps.push(meta.name);
                    }
                }
            }
        }
        Ok(rdeps)
    }

    /// Returns `(path, owning_package)` for any regular file or symlink already owned
    /// by a different installed package.
    pub fn check_file_conflicts(
        &self,
        pkg_name: &str,
        new_files: &[FileEntry],
    ) -> Result<Vec<(String, String)>, String> {
        let wanted: HashSet<&str> = new_files
            .iter()
            .filter(|e| e.kind != FileKind::Dir)
            .map(|e| e.path.as_str())
            .collect();

        let mut conflicts = Vec::new();
        for name in self.list_installed_names()? {
            if name == pkg_name {
                continue;
            }
            if let Ok(files) = self.read_files_only(&name) {
                for f in files {
                    if f.kind != FileKind::Dir && wanted.contains(f.path.as_str()) {
                        conflicts.push((f.path, name.clone()));
                    }
                }
            }
        }
        Ok(conflicts)
    }

    pub fn find_owner(&self, query: &str) -> Result<Vec<String>, String> {
        let norm = query.trim_start_matches('/').trim_end_matches('/');
        let mut owners = Vec::new();
        for name in self.list_installed_names()? {
            if let Ok(files) = self.read_files_only(&name) {
                if files.iter().any(|f| f.path == norm) {
                    owners.push(name);
                }
            }
        }
        Ok(owners)
    }

    pub fn verify_pkg(&self, name: &str) -> Result<(usize, usize, usize), String> {
        let (_, files) = self.read_pkg(name)?;
        let mut ok = 0usize;
        let mut modified = 0usize;
        let mut missing = 0usize;

        for entry in &files {
            let full = self.root.join(&entry.path);
            match entry.kind {
                FileKind::Dir => {
                    if full.is_dir() {
                        ok += 1;
                    } else {
                        println!("MISSING  /{}", entry.path);
                        missing += 1;
                    }
                }
                FileKind::Symlink => {
                    if fs::symlink_metadata(&full).is_ok() {
                        ok += 1;
                    } else {
                        println!("MISSING  /{}", entry.path);
                        missing += 1;
                    }
                }
                FileKind::File => match sha256::hash_file(&full) {
                    Ok(actual) if actual == entry.sha256 => ok += 1,
                    Ok(_) => {
                        println!("MODIFIED /{}", entry.path);
                        modified += 1;
                    }
                    Err(_) => {
                        println!("MISSING  /{}", entry.path);
                        missing += 1;
                    }
                },
            }
        }
        Ok((ok, modified, missing))
    }
}
