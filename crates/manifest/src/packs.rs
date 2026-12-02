//! The packs a server loads (ADR 019): the in-repo packs embedded at build time, plus external packs from the
//! directories listed in `AP_PACKS_PATH` (colon-separated, one pack directory per entry). An external pack goes
//! through exactly the validation of a built-in one (`Manifest::from_sources` with the same core files, and its
//! automation lock), and the set is refused as a whole when:
//! - an entry is empty, missing, unreadable, not a directory, or has no `pack.yaml` (no entry is ever skipped);
//! - a pack id is used twice (built-in or external), or a pack's id differs from its directory name;
//! - an entity or table name is defined by two packs (built-in or external);
//! - a pack declares a kernel entity (`KERNEL_TABLES`, checked by the shared validation).
use std::collections::BTreeMap;
use std::ffi::OsStr;
use std::path::{Path, PathBuf};

use crate::{Manifest, ManifestError, Sources, check_automation_lock, err, tutoring_sources};

/// Where a loaded pack came from.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PackOrigin {
    /// Embedded from this repository's `packs/`.
    BuiltIn,
    /// Loaded from this directory (an `AP_PACKS_PATH` entry).
    External(PathBuf),
}

impl std::fmt::Display for PackOrigin {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            PackOrigin::BuiltIn => f.write_str("built in"),
            PackOrigin::External(p) => write!(f, "{}", p.display()),
        }
    }
}

/// One loaded and validated pack.
#[derive(Debug, Clone)]
pub struct LoadedPack {
    pub origin: PackOrigin,
    pub manifest: Manifest,
}

/// Loads the built-in packs, then the external packs listed in `packs_path` (the value of `AP_PACKS_PATH`; `None`
/// or an empty value: built-in packs only), in that order. Any refusal stops the whole load.
pub fn load_packs(packs_path: Option<&OsStr>) -> Result<Vec<LoadedPack>, ManifestError> {
    let mut out = vec![];
    for (id, files) in builtin_packs() {
        let m = Manifest::from_sources(&Sources { files })
            .map_err(|e| err(&e.file, format!("built-in pack {id}: {}", e.message)))?;
        out.push(LoadedPack {
            origin: PackOrigin::BuiltIn,
            manifest: m,
        });
    }
    for dir in external_dirs(packs_path)? {
        let m = load_external(&dir)?;
        out.push(LoadedPack {
            origin: PackOrigin::External(dir),
            manifest: m,
        });
    }
    let mut seen: BTreeMap<&str, &PackOrigin> = BTreeMap::new();
    for p in &out {
        if let Some(first) = seen.insert(&p.manifest.pack, &p.origin) {
            return Err(err(
                "AP_PACKS_PATH",
                format!(
                    "pack id {} is defined twice ({first} and {})",
                    p.manifest.pack, p.origin
                ),
            ));
        }
    }
    unique_entities_and_tables(&out)?;
    Ok(out)
}

/// The loaded set as a whole: an entity name or a table name belongs to one pack only, so no pack (external or
/// built-in) redefines another's entity or table. The first pack keeps it; the later one is named in the refusal.
fn unique_entities_and_tables(packs: &[LoadedPack]) -> Result<(), ManifestError> {
    let mut entities: BTreeMap<&str, &LoadedPack> = BTreeMap::new();
    let mut tables: BTreeMap<&str, &LoadedPack> = BTreeMap::new();
    for p in packs {
        for b in &p.manifest.blueprints {
            for (what, name, seen) in [
                ("entity", b.entity.as_str(), &mut entities),
                ("table", b.table.as_str(), &mut tables),
            ] {
                if let Some(first) = seen.insert(name, p) {
                    return Err(err(
                        "AP_PACKS_PATH",
                        format!(
                            "{what} {name} of pack {} ({}) is already defined by pack {} ({})",
                            p.manifest.pack, p.origin, first.manifest.pack, first.origin
                        ),
                    ));
                }
            }
        }
    }
    Ok(())
}

/// The entries of an `AP_PACKS_PATH` value. An empty entry (`a::b`, a leading or trailing colon) is refused rather
/// than read as the current directory or skipped.
pub fn external_dirs(packs_path: Option<&OsStr>) -> Result<Vec<PathBuf>, ManifestError> {
    let Some(v) = packs_path.filter(|v| !v.is_empty()) else {
        return Ok(vec![]);
    };
    let dirs: Vec<PathBuf> = std::env::split_paths(v).collect();
    if dirs.iter().any(|d| d.as_os_str().is_empty()) {
        return Err(err(
            "AP_PACKS_PATH",
            format!("{v:?} has an empty entry: list pack directories separated by ':'"),
        ));
    }
    Ok(dirs)
}

/// The core files shared by every pack (`packs/core/...`).
fn core_files() -> Vec<(&'static str, &'static str)> {
    tutoring_sources()
        .files
        .into_iter()
        .filter(|(p, _)| p.starts_with("packs/core/"))
        .collect()
}

/// Built-in packs by id, each with the core files and its own.
fn builtin_packs() -> BTreeMap<&'static str, Vec<(&'static str, &'static str)>> {
    let mut packs: BTreeMap<&str, Vec<_>> = BTreeMap::new();
    for (p, t) in tutoring_sources().files {
        if let Some(id) = p.split('/').nth(1).filter(|id| *id != "core") {
            packs.entry(id).or_insert_with(core_files).push((p, t));
        }
    }
    packs
}

fn io_err(path: &Path, what: &str, e: std::io::Error) -> ManifestError {
    err(
        &path.display().to_string(),
        format!("AP_PACKS_PATH entry: cannot {what}: {e}"),
    )
}

/// Loads one external pack directory: every `.yaml` and `.cedar` file under it (the files `build.rs` embeds for a
/// built-in pack), read as `packs/<directory name>/<relative path>`, validated with the core files.
pub fn load_external(dir: &Path) -> Result<Manifest, ManifestError> {
    let shown = dir.display().to_string();
    let meta = std::fs::metadata(dir).map_err(|e| io_err(dir, "read the directory", e))?;
    if !meta.is_dir() {
        return Err(err(&shown, "AP_PACKS_PATH entry is not a directory"));
    }
    let id = dir
        .file_name()
        .and_then(OsStr::to_str)
        .ok_or_else(|| err(&shown, "AP_PACKS_PATH entry has no directory name"))?;
    if id == "core" {
        return Err(err(
            &shown,
            "core holds the platform's own files, not a pack",
        ));
    }
    let pack_yaml = dir.join("pack.yaml");
    if !pack_yaml.is_file() {
        return Err(err(
            &shown,
            "AP_PACKS_PATH entry is not a pack directory: it has no pack.yaml",
        ));
    }
    let mut rel = vec![];
    walk(dir, "", &mut rel)?;
    let mut owned = vec![];
    for r in &rel {
        let p = dir.join(r);
        let text = std::fs::read_to_string(&p).map_err(|e| io_err(&p, "read the file", e))?;
        owned.push((format!("packs/{id}/{r}"), text));
    }
    let mut files = core_files();
    files.extend(owned.iter().map(|(p, t)| (p.as_str(), t.as_str())));
    let prefix = format!("packs/{id}/");
    let located = |e: ManifestError| {
        let file = match e.file.strip_prefix(&prefix) {
            Some(r) => dir.join(r).display().to_string(),
            None => format!("{shown} ({})", e.file),
        };
        ManifestError {
            file,
            message: e.message,
        }
    };
    let m = Manifest::from_sources(&Sources { files }).map_err(located)?;
    if m.pack != id {
        return Err(err(
            &pack_yaml.display().to_string(),
            format!("pack id {} differs from its directory name {id}", m.pack),
        ));
    }
    let lock_path = dir.join("automations.lock");
    let lock = match std::fs::read_to_string(&lock_path) {
        Ok(t) => t,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => String::new(),
        Err(e) => return Err(io_err(&lock_path, "read the file", e)),
    };
    let lock_file = lock_path.display().to_string();
    let missing = check_automation_lock(&m, &lock).map_err(|e| err(&lock_file, e))?;
    if !missing.is_empty() {
        return Err(err(
            &lock_file,
            format!(
                "automation versions are not locked (ADR 008); add these lines: {}",
                missing.join("; ")
            ),
        ));
    }
    Ok(m)
}

/// Relative paths of the pack files under `root` (`pack_files::is_pack_file`), sorted, like `build.rs`.
fn walk(root: &Path, rel: &str, out: &mut Vec<String>) -> Result<(), ManifestError> {
    let dir = root.join(rel);
    let mut entries = vec![];
    for e in std::fs::read_dir(&dir).map_err(|e| io_err(&dir, "read the directory", e))? {
        entries.push(e.map_err(|e| io_err(&dir, "read the directory", e))?);
    }
    entries.sort_by_key(|e| e.file_name());
    for e in entries {
        let path = e.path();
        let name = e
            .file_name()
            .to_str()
            .map(str::to_string)
            .ok_or_else(|| err(&path.display().to_string(), "file name is not UTF-8"))?;
        let r = if rel.is_empty() {
            name.clone()
        } else {
            format!("{rel}/{name}")
        };
        if path.is_dir() {
            walk(root, &r, out)?;
        } else if crate::pack_files::is_pack_file(rel, &name) {
            out.push(r);
        }
    }
    Ok(())
}
