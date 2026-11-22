//! Sealfile recipe parser, isolated DESTDIR builder, and topological dependency resolver.

use std::collections::BTreeMap;
use std::env;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

use crate::archive::{pack_directory, TempDir};
use crate::meta::{split_list, PackageMeta};

#[derive(Debug, Clone)]
pub struct Recipe {
    pub name: String,
    pub version: String,
    pub release: u32,
    pub arch: String,
    pub description: String,
    pub depends: Vec<String>,
    pub conflicts: Vec<String>,
    pub path: PathBuf,
}

fn unquote(raw: &str) -> String {
    let s = raw.trim();
    if (s.starts_with('"') && s.ends_with('"') && s.len() >= 2)
        || (s.starts_with('\'') && s.ends_with('\'') && s.len() >= 2)
    {
        s[1..s.len() - 1].to_string()
    } else {
        s.to_string()
    }
}

pub fn parse_recipe(path: &Path) -> Result<Recipe, String> {
    let text = fs::read_to_string(path)
        .map_err(|e| format!("failed to read recipe {}: {}", path.display(), e))?;

    let mut name = String::new();
    let mut version = String::new();
    let mut release: u32 = 1;
    let mut arch = "x86_64".to_string();
    let mut description = String::new();
    let mut depends = Vec::new();
    let mut conflicts = Vec::new();

    for line in text.lines() {
        let trimmed = line.trim();
        if trimmed.is_empty() || trimmed.starts_with('#') {
            continue;
        }
        // Stop parsing header fields once build() starts
        if trimmed.starts_with("build()") || trimmed.starts_with("build ()") {
            break;
        }
        if let Some((k, v)) = trimmed.split_once('=') {
            let key = k.trim();
            let val = unquote(v);
            match key {
                "name" => name = val,
                "version" => version = val,
                "release" => {
                    release = val
                        .parse::<u32>()
                        .map_err(|_| format!("invalid release '{}' in {}", val, path.display()))?;
                }
                "arch" => arch = val,
                "description" => description = val,
                "depends" => depends = split_list(&val),
                "conflicts" => conflicts = split_list(&val),
                _ => {}
            }
        }
    }

    if name.is_empty() {
        return Err(format!("recipe {} is missing 'name='", path.display()));
    }
    if version.is_empty() {
        return Err(format!("recipe {} is missing 'version='", path.display()));
    }

    Ok(Recipe {
        name,
        version,
        release,
        arch,
        description,
        depends,
        conflicts,
        path: path.to_path_buf(),
    })
}

pub fn build_recipe(recipe_path: &Path, out_dir: &Path) -> Result<(PackageMeta, PathBuf), String> {
    let abs_recipe = if recipe_path.is_absolute() {
        recipe_path.to_path_buf()
    } else {
        env::current_dir()
            .map_err(|e| format!("cwd error: {}", e))?
            .join(recipe_path)
    };
    let recipe = parse_recipe(&abs_recipe)?;
    let src_dir = abs_recipe
        .parent()
        .map(|p| p.to_path_buf())
        .unwrap_or_else(|| PathBuf::from("."));

    let work = TempDir::new(&format!("seal-build-{}", recipe.name))?;
    let build_dir = work.path().join("build");
    let dest_dir = work.path().join("dest");
    fs::create_dir_all(&build_dir)
        .map_err(|e| format!("failed creating build dir: {}", e))?;
    fs::create_dir_all(&dest_dir)
        .map_err(|e| format!("failed creating dest dir: {}", e))?;

    let jobs = env::var("JOBS").unwrap_or_else(|_| "1".to_string());
    let prefix = env::var("PREFIX").unwrap_or_else(|_| "/usr".to_string());

    println!(
        "==> [seal] Building {} {}-{} from {}",
        recipe.name,
        recipe.version,
        recipe.release,
        abs_recipe.display()
    );

    let status = Command::new("sh")
        .arg("-eu")
        .arg("-c")
        .arg(". \"$1\" && build")
        .arg("seal-build")
        .arg(&abs_recipe)
        .current_dir(&build_dir)
        .env("SRCDIR", &src_dir)
        .env("BUILDDIR", &build_dir)
        .env("DESTDIR", &dest_dir)
        .env("PREFIX", &prefix)
        .env("JOBS", &jobs)
        .status()
        .map_err(|e| format!("failed launching sh for recipe: {}", e))?;

    if !status.success() {
        return Err(format!(
            "recipe build() failed for {} (exit code {:?})",
            recipe.name,
            status.code()
        ));
    }

    let meta = PackageMeta {
        name: recipe.name,
        version: recipe.version,
        release: recipe.release,
        arch: recipe.arch,
        description: recipe.description,
        depends: recipe.depends,
        conflicts: recipe.conflicts,
        build_time: 0,
        installed_size: 0,
    };

    let out_file = out_dir.join(meta.archive_filename());
    let (final_meta, count) = pack_directory(&dest_dir, meta, &out_file)?;
    println!(
        "==> [seal] Packed {} ({} entries, {} bytes)",
        out_file.display(),
        count,
        final_meta.installed_size
    );
    Ok((final_meta, out_file))
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Mark {
    Visiting,
    Done,
}

fn load_recipe_repo(dir: &Path) -> Result<BTreeMap<String, Recipe>, String> {
    if !dir.is_dir() {
        return Err(format!("recipes directory not found: {}", dir.display()));
    }
    let mut map = BTreeMap::new();
    let entries = fs::read_dir(dir)
        .map_err(|e| format!("failed reading recipes dir {}: {}", dir.display(), e))?;
    for entry in entries {
        let entry = entry.map_err(|e| format!("dir entry error: {}", e))?;
        let p = entry.path();
        let candidate = if p.is_dir() {
            let sf = p.join("Sealfile");
            if sf.is_file() {
                Some(sf)
            } else {
                None
            }
        } else if p.extension().and_then(|s| s.to_str()) == Some("sealfile") {
            Some(p)
        } else {
            None
        };

        if let Some(rf) = candidate {
            let r = parse_recipe(&rf)?;
            map.insert(r.name.clone(), r);
        }
    }
    Ok(map)
}

fn visit(
    name: &str,
    repo: &BTreeMap<String, Recipe>,
    marks: &mut BTreeMap<String, Mark>,
    stack: &mut Vec<String>,
    order: &mut Vec<Recipe>,
) -> Result<(), String> {
    if let Some(&m) = marks.get(name) {
        if m == Mark::Done {
            return Ok(());
        }
        let mut cycle = stack.clone();
        cycle.push(name.to_string());
        return Err(format!("dependency cycle detected: {}", cycle.join(" -> ")));
    }

    let recipe = match repo.get(name) {
        Some(r) => r,
        None => return Ok(()), // External/base system dependency (e.g., glibc, libX11)
    };

    marks.insert(name.to_string(), Mark::Visiting);
    stack.push(name.to_string());

    for dep in &recipe.depends {
        visit(dep, repo, marks, stack, order)?;
    }

    stack.pop();
    marks.insert(name.to_string(), Mark::Done);
    order.push(recipe.clone());
    Ok(())
}

pub fn resolve_order(recipes_dir: &Path, targets: &[String]) -> Result<Vec<Recipe>, String> {
    let repo = load_recipe_repo(recipes_dir)?;
    let mut marks = BTreeMap::new();
    let mut stack = Vec::new();
    let mut order = Vec::new();

    for t in targets {
        if !repo.contains_key(t) {
            return Err(format!(
                "recipe '{}' not found in {}",
                t,
                recipes_dir.display()
            ));
        }
        visit(t, &repo, &mut marks, &mut stack, &mut order)?;
    }

    Ok(order)
}
