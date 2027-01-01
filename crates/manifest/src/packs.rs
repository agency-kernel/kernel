//! The packs a server loads (ADR 019): the in-repo packs embedded at build time, plus external packs from the
//! directories listed in `AP_PACKS_PATH` (colon-separated, one pack directory per entry). An external pack goes
//! through exactly the validation of a built-in one (`Manifest::from_sources` with the same core files, and its
//! automation lock), and the set is refused as a whole when:
//! - an entry is empty, missing, unreadable, not a directory, or has no `pack.yaml` (no entry is ever skipped);
//! - a pack id is used twice (built-in or external), or a pack's id differs from its directory name;
//! - an entity or table name is defined by two packs (built-in or external);
//! - a pack declares a kernel entity (`KERNEL_TABLES`, checked by the shared validation).
//!
//! Each loaded pack carries its [`LoadedPack::digest`], which is what "version" means for a pack: packs declare no
//! version of their own. Candidates ([`load_candidates`], `AP_PACKS_CANDIDATE_PATH`) are the next versions of loaded
//! packs, validated the same way and kept for the upgrade dry run only: they serve no tenant.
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

impl PackOrigin {
    /// What an operator is shown: `built-in`, or the entry's directory name, never the server's full path.
    pub fn name(&self) -> String {
        match self {
            PackOrigin::BuiltIn => "built-in".into(),
            PackOrigin::External(p) => p
                .file_name()
                .map(|n| n.to_string_lossy().into_owned())
                .unwrap_or_default(),
        }
    }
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
    /// `sha256:<hex>` of the pack's own files (`packs/<id>/...`, the core files left out) in path order, each as its
    /// path, a NUL, its length, a NUL and its text: two loads of the same files give the same digest, and any
    /// change of a file, a name or the set changes it. The automation lock is a check, not content: it is left out.
    pub digest: String,
}

/// The digest of [`LoadedPack::digest`] over `files`, keeping those under `packs/<id>/`.
pub fn digest<'a>(id: &str, files: impl IntoIterator<Item = (&'a str, &'a str)>) -> String {
    use sha2::{Digest, Sha256};
    let prefix = format!("packs/{id}/");
    let mut own: Vec<(&str, &str)> = files
        .into_iter()
        .filter(|(p, _)| p.starts_with(&prefix))
        .collect();
    own.sort();
    let mut h = Sha256::new();
    for (p, t) in own {
        h.update(p.as_bytes());
        h.update([0]);
        h.update(t.len().to_string().as_bytes());
        h.update([0]);
        h.update(t.as_bytes());
    }
    let hex: String = h.finalize().iter().map(|b| format!("{b:02x}")).collect();
    format!("sha256:{hex}")
}

/// Loads the built-in packs, then the external packs listed in `packs_path` (the value of `AP_PACKS_PATH`; `None`
/// or an empty value: built-in packs only), in that order. Any refusal stops the whole load.
pub fn load_packs(packs_path: Option<&OsStr>) -> Result<Vec<LoadedPack>, ManifestError> {
    let mut out = vec![];
    for (id, files) in builtin_packs() {
        let digest = digest(id, files.iter().copied());
        let m = Manifest::from_sources(&Sources { files })
            .map_err(|e| err(&e.file, format!("built-in pack {id}: {}", e.message)))?;
        out.push(LoadedPack {
            origin: PackOrigin::BuiltIn,
            manifest: m,
            digest,
        });
    }
    for dir in external_dirs(packs_path)? {
        out.push(load_dir(dir)?);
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

/// The candidates listed in `candidate_path` (the value of `AP_PACKS_CANDIDATE_PATH`, colon-separated like
/// `AP_PACKS_PATH`; `None` or empty: no candidate, `Ok(None)`). Each is validated as an external pack is, and must be
/// the next version of a pack of `loaded` (same id): a candidate for a pack the server does not run has nothing to
/// compare with, and two candidates for one pack would make the dry run ambiguous. Both refuse the start.
pub fn load_candidates(
    candidate_path: Option<&OsStr>,
    loaded: &[LoadedPack],
) -> Result<Option<Vec<LoadedPack>>, ManifestError> {
    const VAR: &str = "AP_PACKS_CANDIDATE_PATH";
    if candidate_path.is_none_or(OsStr::is_empty) {
        return Ok(None);
    }
    let mut out: Vec<LoadedPack> = vec![];
    for dir in entries(candidate_path, VAR)? {
        // The checks name AP_PACKS_PATH entries; here the entry is a candidate's.
        let c = load_dir(dir).map_err(|e| ManifestError {
            file: e.file,
            message: format!("{VAR}: {}", e.message),
        })?;
        let id = c.manifest.pack.as_str();
        if !loaded.iter().any(|p| p.manifest.pack == id) {
            return Err(err(
                VAR,
                format!("candidate {id} ({}) is no pack this server loads", c.origin),
            ));
        }
        if let Some(first) = out.iter().find(|p| p.manifest.pack == id) {
            return Err(err(
                VAR,
                format!(
                    "pack id {id} has two candidates ({} and {})",
                    first.origin, c.origin
                ),
            ));
        }
        out.push(c);
    }
    Ok(Some(out))
}

fn load_dir(dir: PathBuf) -> Result<LoadedPack, ManifestError> {
    let (manifest, digest) = load_external_with_digest(&dir)?;
    Ok(LoadedPack {
        origin: PackOrigin::External(dir),
        manifest,
        digest,
    })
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
    entries(packs_path, "AP_PACKS_PATH")
}

/// The entries of `value`, the value of the colon-separated list `var`.
fn entries(value: Option<&OsStr>, var: &str) -> Result<Vec<PathBuf>, ManifestError> {
    let Some(v) = value.filter(|v| !v.is_empty()) else {
        return Ok(vec![]);
    };
    let dirs: Vec<PathBuf> = std::env::split_paths(v).collect();
    if dirs.iter().any(|d| d.as_os_str().is_empty()) {
        return Err(err(
            var,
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
    load_external_with_digest(dir).map(|(m, _)| m)
}

fn load_external_with_digest(dir: &Path) -> Result<(Manifest, String), ManifestError> {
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
    let digest = digest(id, owned.iter().map(|(p, t)| (p.as_str(), t.as_str())));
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
    let lock = locks(dir)?;
    let lock_file = dir.join("automations.lock").display().to_string();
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
    Ok((m, digest))
}

/// What pins a pack's automation versions: `automations.lock`, then each `automations.d/*.lock` and the lock of each
/// message of `messaging.d`, beside its file, so a new automation or message changes no file another branch changes.
pub(crate) fn locks(dir: &Path) -> Result<String, ManifestError> {
    let read = |p: &Path| match std::fs::read_to_string(p) {
        Ok(t) => Ok(t + "\n"),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(String::new()),
        Err(e) => Err(io_err(p, "read the file", e)),
    };
    let mut out = read(&dir.join("automations.lock"))?;
    for folder in ["automations.d", "messaging.d"] {
        let entries = dir.join(folder);
        if !entries.is_dir() {
            continue;
        }
        let mut locks = vec![];
        for e in
            std::fs::read_dir(&entries).map_err(|e| io_err(&entries, "read the directory", e))?
        {
            let p = e
                .map_err(|e| io_err(&entries, "read the directory", e))?
                .path();
            if p.extension().is_some_and(|x| x == "lock") {
                // A lock sits beside its file: one left over from a file that is gone is named.
                if !p.with_extension("yaml").is_file() {
                    return Err(err(
                        &p.display().to_string(),
                        format!("a lock without its file: no {folder}/<name>.yaml beside it"),
                    ));
                }
                locks.push(p);
            }
        }
        locks.sort();
        for p in locks {
            out.push_str(&read(&p)?);
        }
    }
    Ok(out)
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
