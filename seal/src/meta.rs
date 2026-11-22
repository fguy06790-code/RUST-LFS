//! Package metadata (.SEALINFO) and file manifest (.SEALFILES) serialization.

use std::fmt;

pub const SEALINFO_NAME: &str = ".SEALINFO";
pub const SEALFILES_NAME: &str = ".SEALFILES";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FileKind {
    File,
    Symlink,
    Dir,
}

impl FileKind {
    pub fn as_tag(self) -> &'static str {
        match self {
            FileKind::File => "f",
            FileKind::Symlink => "l",
            FileKind::Dir => "d",
        }
    }

    pub fn from_tag(s: &str) -> Result<Self, String> {
        match s {
            "f" => Ok(FileKind::File),
            "l" => Ok(FileKind::Symlink),
            "d" => Ok(FileKind::Dir),
            _ => Err(format!("unknown manifest file kind '{}'", s)),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FileEntry {
    pub kind: FileKind,
    pub sha256: String,
    pub path: String,
}

#[derive(Debug, Clone)]
pub struct PackageMeta {
    pub name: String,
    pub version: String,
    pub release: u32,
    pub arch: String,
    pub description: String,
    pub depends: Vec<String>,
    pub conflicts: Vec<String>,
    pub build_time: u64,
    pub installed_size: u64,
}

impl PackageMeta {
    pub fn archive_filename(&self) -> String {
        format!(
            "{}-{}-{}-{}.seal.tar.xz",
            self.name, self.version, self.release, self.arch
        )
    }

    pub fn to_sealinfo(&self) -> String {
        let mut out = String::new();
        out.push_str(&format!("name={}\n", self.name));
        out.push_str(&format!("version={}\n", self.version));
        out.push_str(&format!("release={}\n", self.release));
        out.push_str(&format!("arch={}\n", self.arch));
        out.push_str(&format!(
            "description={}\n",
            self.description.replace('\n', " ")
        ));
        out.push_str(&format!("depends={}\n", self.depends.join(",")));
        out.push_str(&format!("conflicts={}\n", self.conflicts.join(",")));
        out.push_str(&format!("build_time={}\n", self.build_time));
        out.push_str(&format!("installed_size={}\n", self.installed_size));
        out
    }

    pub fn from_sealinfo(text: &str) -> Result<Self, String> {
        let mut name = String::new();
        let mut version = String::new();
        let mut release: u32 = 1;
        let mut arch = "x86_64".to_string();
        let mut description = String::new();
        let mut depends = Vec::new();
        let mut conflicts = Vec::new();
        let mut build_time: u64 = 0;
        let mut installed_size: u64 = 0;

        for line in text.lines() {
            let line = line.trim();
            if line.is_empty() || line.starts_with('#') {
                continue;
            }
            if let Some((k, v)) = line.split_once('=') {
                let k = k.trim();
                let v = v.trim();
                match k {
                    "name" => name = v.to_string(),
                    "version" => version = v.to_string(),
                    "release" => {
                        release = v
                            .parse::<u32>()
                            .map_err(|_| format!("invalid release '{}'", v))?;
                    }
                    "arch" => arch = v.to_string(),
                    "description" => description = v.to_string(),
                    "depends" => depends = split_list(v),
                    "conflicts" => conflicts = split_list(v),
                    "build_time" => {
                        build_time = v.parse::<u64>().unwrap_or(0);
                    }
                    "installed_size" => {
                        installed_size = v.parse::<u64>().unwrap_or(0);
                    }
                    _ => {}
                }
            }
        }

        if name.is_empty() {
            return Err("missing 'name' in .SEALINFO".into());
        }
        if version.is_empty() {
            return Err("missing 'version' in .SEALINFO".into());
        }

        Ok(Self {
            name,
            version,
            release,
            arch,
            description,
            depends,
            conflicts,
            build_time,
            installed_size,
        })
    }
}

impl fmt::Display for PackageMeta {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        writeln!(f, "Name:           {}", self.name)?;
        writeln!(f, "Version:        {}-{}", self.version, self.release)?;
        writeln!(f, "Architecture:   {}", self.arch)?;
        writeln!(f, "Description:    {}", self.description)?;
        writeln!(
            f,
            "Depends:        {}",
            if self.depends.is_empty() {
                "(none)".to_string()
            } else {
                self.depends.join(", ")
            }
        )?;
        writeln!(
            f,
            "Conflicts:      {}",
            if self.conflicts.is_empty() {
                "(none)".to_string()
            } else {
                self.conflicts.join(", ")
            }
        )?;
        writeln!(f, "Installed Size: {} bytes", self.installed_size)
    }
}

pub fn split_list(raw: &str) -> Vec<String> {
    raw.split(|c: char| c == ',' || c.is_whitespace())
        .map(|s| s.trim())
        .filter(|s| !s.is_empty())
        .map(|s| s.to_string())
        .collect()
}

pub fn format_manifest(entries: &[FileEntry]) -> String {
    let mut out = String::new();
    for e in entries {
        out.push_str(&format!("{}\t{}\t{}\n", e.kind.as_tag(), e.sha256, e.path));
    }
    out
}

pub fn parse_manifest(text: &str) -> Result<Vec<FileEntry>, String> {
    let mut entries = Vec::new();
    for (idx, raw_line) in text.lines().enumerate() {
        let line = raw_line.trim_end_matches(&['\r', '\n'][..]);
        if line.is_empty() {
            continue;
        }
        let mut parts = line.splitn(3, '\t');
        let kind_str = parts
            .next()
            .ok_or_else(|| format!("malformed manifest line {}", idx + 1))?;
        let sha256 = parts
            .next()
            .ok_or_else(|| format!("malformed manifest line {}", idx + 1))?
            .to_string();
        let path = parts
            .next()
            .ok_or_else(|| format!("malformed manifest line {}", idx + 1))?
            .to_string();
        let kind = FileKind::from_tag(kind_str)?;
        entries.push(FileEntry { kind, sha256, path });
    }
    Ok(entries)
}
