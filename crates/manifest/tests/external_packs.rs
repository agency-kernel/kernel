//! External packs (`AP_PACKS_PATH`, `crates/manifest/src/packs.rs`): the fixture pack under `tests/packs/` loads
//! next to the built-in packs with the same validation, and every refusal the loader promises is shown on a broken
//! copy of it. Copies live in a fresh directory under the system temp dir, removed at the end of each test.
use std::ffi::{OsStr, OsString};
use std::path::{Path, PathBuf};

use manifest::packs::{external_dirs, load_external};
use manifest::{PackOrigin, load_candidates, load_packs};

fn fixture() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../tests/packs/facilities")
}

/// A scratch directory, removed on drop.
struct Scratch(PathBuf);

impl Scratch {
    fn new(name: &str) -> Self {
        let p = std::env::temp_dir().join(format!(
            "external-packs-{name}-{}-{:?}",
            std::process::id(),
            std::thread::current().id()
        ));
        let _ = std::fs::remove_dir_all(&p);
        std::fs::create_dir_all(&p).unwrap();
        Scratch(p)
    }

    /// A copy of the fixture pack at `<scratch>/<dir>`, with `edit` applied to one file.
    fn pack(&self, dir: &str, edit: Option<(&str, &str, &str)>) -> PathBuf {
        let to = self.0.join(dir);
        copy(&fixture(), &to);
        if let Some((file, from, with)) = edit {
            let p = to.join(file);
            let t = std::fs::read_to_string(&p).unwrap_or_default();
            assert!(t.contains(from), "{file} does not contain {from:?}");
            std::fs::write(&p, t.replacen(from, with, 1)).unwrap();
        }
        to
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn copy(from: &Path, to: &Path) {
    std::fs::create_dir_all(to).unwrap();
    for e in std::fs::read_dir(from).unwrap() {
        let e = e.unwrap();
        let t = to.join(e.file_name());
        if e.path().is_dir() {
            copy(&e.path(), &t);
        } else {
            std::fs::copy(e.path(), t).unwrap();
        }
    }
}

fn path_of(dirs: &[&Path]) -> OsString {
    std::env::join_paths(dirs).unwrap()
}

fn refused(value: impl AsRef<OsStr>, needle: &str) {
    let e = load_packs(Some(value.as_ref())).expect_err("should be refused");
    assert!(
        e.to_string().contains(needle),
        "expected {needle:?} in: {e}"
    );
}

#[test]
fn the_fixture_pack_loads_next_to_the_built_in_packs() {
    let packs = load_packs(Some(fixture().as_os_str())).unwrap_or_else(|e| panic!("{e}"));
    let ids: Vec<(&str, bool)> = packs
        .iter()
        .map(|p| {
            (
                p.manifest.pack.as_str(),
                matches!(p.origin, PackOrigin::External(_)),
            )
        })
        .collect();
    assert_eq!(ids, [("tutoring", false), ("facilities", true)]);
    let ext = &packs[1].manifest;
    assert!(ext.blueprint("site_visit").is_some());
    // The core files are shared: the platform registry and reasons come with every pack.
    // Only the choices a pack fills are its own; this one lists nothing for a CRM, so nothing can be chosen.
    let mut shared = packs[0].manifest.registry.clone();
    for k in shared.iter_mut().filter(|k| k.pack_choices) {
        k.allowed.clear();
    }
    assert_eq!(ext.registry, shared);
    let fields = ext.registry.iter().find(|k| k.key == "crm.fields").unwrap();
    assert!(
        !fields.accepts(&serde_json::json!(["birth_date"])),
        "A PACK WITH NO LIST LET ANY FIELD LEAVE"
    );
    assert_eq!(ext.reasons, packs[0].manifest.reasons);
}

#[test]
fn unset_or_empty_means_built_in_packs_only() {
    for v in [None, Some(OsString::new())] {
        let packs = load_packs(v.as_deref()).unwrap_or_else(|e| panic!("{e}"));
        assert_eq!(packs.len(), 1);
        assert_eq!(packs[0].origin, PackOrigin::BuiltIn);
    }
}

#[test]
fn every_entry_of_a_colon_separated_list_is_loaded_in_order() {
    let s = Scratch::new("list");
    let a = s.pack("facilities", None);
    let b = s.pack(
        "cleaning",
        Some(("pack.yaml", "id: facilities", "id: cleaning")),
    );
    // Its own entity and table: names are unique across the loaded set.
    let bp = b.join("blueprints/site_visit.yaml");
    let t = std::fs::read_to_string(&bp).unwrap();
    std::fs::write(
        &bp,
        t.replace("entity: site_visit", "entity: cleaning_visit")
            .replace("table: site_visits", "table: cleaning_visits"),
    )
    .unwrap();
    let pack = b.join("pack.yaml");
    let pt = std::fs::read_to_string(&pack).unwrap();
    std::fs::write(&pack, pt.replace("[site_visit]", "[cleaning_visit]")).unwrap();
    let packs = load_packs(Some(&path_of(&[&a, &b]))).unwrap_or_else(|e| panic!("{e}"));
    let ids: Vec<&str> = packs.iter().map(|p| p.manifest.pack.as_str()).collect();
    assert_eq!(ids, ["tutoring", "facilities", "cleaning"]);
    assert_eq!(packs[2].origin, PackOrigin::External(b));
}

#[test]
fn a_duplicate_pack_id_is_refused() {
    let s = Scratch::new("dup");
    let a = s.pack("facilities", None);
    // The same pack twice.
    refused(path_of(&[&a, &a]), "pack id facilities is defined twice");
    // An external pack with a built-in pack's id.
    let t = s.pack(
        "tutoring",
        Some(("pack.yaml", "id: facilities", "id: tutoring")),
    );
    refused(t, "pack id tutoring is defined twice (built in and ");
}

#[test]
fn a_pack_overriding_a_kernel_entity_is_refused() {
    let s = Scratch::new("kernel");
    for (from, to, name) in [
        ("table: site_visits", "table: trail", "trail"),
        ("entity: site_visit", "entity: jobs", "jobs"),
    ] {
        let p = s.pack(name, Some(("blueprints/site_visit.yaml", from, to)));
        // Keep the id equal to the directory name so only the kernel entity is wrong.
        let pack = p.join("pack.yaml");
        let t = std::fs::read_to_string(&pack).unwrap();
        let t = t.replace("id: facilities", &format!("id: {name}"));
        let t = if name == "jobs" {
            t.replace("blueprints: [site_visit]", "blueprints: [jobs]")
        } else {
            t
        };
        std::fs::write(&pack, t).unwrap();
        refused(
            p,
            &format!("{name} is a kernel entity: a pack cannot declare or override it"),
        );
    }
}

#[test]
fn a_missing_or_unreadable_entry_is_refused_with_its_path() {
    let s = Scratch::new("missing");
    let gone = s.0.join("no-such-pack");
    let e = load_packs(Some(gone.as_os_str())).expect_err("missing");
    assert!(e.to_string().contains("no-such-pack"), "{e}");
    assert!(e.to_string().contains("cannot read the directory"), "{e}");
    // A missing entry after a good one still fails the whole load: nothing is skipped.
    let good = s.pack("facilities", None);
    refused(path_of(&[&good, &gone]), "no-such-pack");
    // A file, not a directory.
    let file = good.join("pack.yaml");
    refused(file, "is not a directory");
    // A directory without pack.yaml.
    let empty = s.0.join("empty");
    std::fs::create_dir_all(&empty).unwrap();
    refused(empty, "it has no pack.yaml");
    // A file the loader cannot read as text.
    let bad = s.pack(
        "facilities2",
        Some(("pack.yaml", "id: facilities", "id: facilities2")),
    );
    std::fs::write(bad.join("blueprints/broken.yaml"), [0xff, 0xfe, 0x00]).unwrap();
    let e = load_external(&bad).expect_err("unreadable");
    assert!(e.to_string().contains("broken.yaml"), "{e}");
    assert!(e.to_string().contains("cannot read the file"), "{e}");
}

#[test]
fn an_empty_entry_is_refused_not_read_as_the_current_directory() {
    let f = fixture();
    let mut v = OsString::from(f.as_os_str());
    v.push("::");
    v.push(f.as_os_str());
    let e = external_dirs(Some(&v)).expect_err("empty entry");
    assert!(e.to_string().contains("has an empty entry"), "{e}");
    let mut trailing = OsString::from(f.as_os_str());
    trailing.push(":");
    assert!(external_dirs(Some(&trailing)).is_err());
}

#[test]
fn an_external_pack_gets_the_built_in_validation_with_its_real_path() {
    let s = Scratch::new("validation");
    // An untranslated label: the same refusal a built-in pack gets.
    let p = s.pack(
        "facilities",
        Some((
            "blueprints/site_visit.yaml",
            "label: field.site_visit.title",
            "label: field.site_visit.nope",
        )),
    );
    let e = load_external(&p).expect_err("label");
    assert!(
        e.to_string()
            .contains("label field.site_visit.nope has no translation"),
        "{e}"
    );
    // An unknown file is refused and named by its real path.
    std::fs::write(p.join("stray.yaml"), "a: 1\n").unwrap();
    let e = load_external(&p).expect_err("stray");
    assert!(
        e.file.ends_with("stray.yaml") && e.file.starts_with(&*p.to_string_lossy()),
        "{e}"
    );
    assert!(e.message.contains("unknown file"), "{e}");
    std::fs::remove_file(p.join("stray.yaml")).unwrap();
    // A misnamed rules block under access/policies.d/ is read and refused, never skipped (it may hold a forbid).
    std::fs::create_dir_all(p.join("access/policies.d")).unwrap();
    for name in ["inbox.ceder", "x.cedar.off", "x.txt"] {
        let f = p.join("access/policies.d").join(name);
        std::fs::write(&f, "forbid (principal, action, resource);\n").unwrap();
        let e = load_external(&p).expect_err(name);
        assert!(e.file.ends_with(name), "{name}: {e}");
        assert!(e.message.contains("unknown file"), "{name}: {e}");
        std::fs::remove_file(&f).unwrap();
    }
}

#[test]
fn the_pack_id_must_match_its_directory_and_core_is_not_a_pack() {
    let s = Scratch::new("ids");
    let p = s.pack("other_name", None);
    let e = load_external(&p).expect_err("id");
    assert!(
        e.to_string()
            .contains("pack id facilities differs from its directory name other_name"),
        "{e}"
    );
    let c = s.pack("core", None);
    let e = load_external(&c).expect_err("core");
    assert!(e.to_string().contains("not a pack"), "{e}");
}

#[test]
fn an_entity_or_table_of_another_pack_is_refused() {
    let s = Scratch::new("shared");
    // External against built-in: a pack reusing the tutoring pack's `learner` entity and `learners` table.
    let other = s.pack("other", Some(("pack.yaml", "id: facilities", "id: other")));
    let bp = other.join("blueprints/site_visit.yaml");
    let t = std::fs::read_to_string(&bp).unwrap();
    std::fs::write(&bp, t.replace("table: site_visits", "table: learners")).unwrap();
    refused(&other, "table learners of pack other (");
    std::fs::write(&bp, t.replace("entity: site_visit", "entity: learner")).unwrap();
    let pack = other.join("pack.yaml");
    let pt = std::fs::read_to_string(&pack).unwrap();
    std::fs::write(
        &pack,
        pt.replace("blueprints: [site_visit]", "blueprints: [learner]"),
    )
    .unwrap();
    refused(&other, "entity learner of pack other (");
    // External against external: two packs with the same `site_visits` table.
    let a = s.pack("facilities", None);
    let b = s.pack(
        "cleaning",
        Some(("pack.yaml", "id: facilities", "id: cleaning")),
    );
    let e = load_packs(Some(&path_of(&[&a, &b]))).expect_err("shared table");
    let m = e.to_string();
    assert!(
        m.contains("entity site_visit of pack cleaning (")
            && m.contains("is already defined by pack facilities ("),
        "{m}"
    );
}

/// What "version" means for a pack: the digest of its own files. The same files give the same digest wherever they
/// are, and a change of one file changes it. An operator sees the entry's name, never the server's path.
#[test]
fn a_pack_is_versioned_by_the_digest_of_its_own_files() {
    let s = Scratch::new("digest");
    let a = s.pack("a/facilities", None);
    let b = s.pack("b/facilities", None);
    let digest_of = |d: &Path| {
        let p = load_packs(Some(d.as_os_str())).unwrap_or_else(|e| panic!("{e}"));
        (p[1].digest.clone(), p[1].origin.name(), p[0].digest.clone())
    };
    let (da, name, builtin) = digest_of(&a);
    assert_eq!(name, "facilities", "THE OPERATOR SEES A SERVER PATH");
    assert!(da.starts_with("sha256:") && da.len() == 7 + 64, "{da}");
    assert_eq!(digest_of(&b).0, da, "THE SAME FILES GAVE ANOTHER DIGEST");
    // Same length, one letter changed: the digest reads the content, not only names and sizes.
    let d = s.pack(
        "d/facilities",
        Some((
            "pack.yaml",
            "# Fixture external pack",
            "# Fixture External pack",
        )),
    );
    assert_ne!(digest_of(&d).0, da, "A CHANGED FILE KEPT THE DIGEST");
    assert_ne!(builtin, da);
    assert_eq!(PackOrigin::BuiltIn.name(), "built-in");
}

/// Candidates (`AP_PACKS_CANDIDATE_PATH`): unset means none; each is validated like an external pack and must be the
/// next version of a loaded pack, one per pack.
#[test]
fn a_candidate_is_the_next_version_of_a_loaded_pack() {
    let s = Scratch::new("candidates");
    let live = s.pack("live/facilities", None);
    let loaded = load_packs(Some(live.as_os_str())).unwrap_or_else(|e| panic!("{e}"));
    for v in [None, Some(OsString::new())] {
        assert!(load_candidates(v.as_deref(), &loaded).unwrap().is_none());
    }
    let next = s.pack(
        "next/facilities",
        Some(("pack.yaml", "format: pack/1", "format: pack/1\n# next")),
    );
    let c = load_candidates(Some(next.as_os_str()), &loaded)
        .unwrap_or_else(|e| panic!("{e}"))
        .unwrap();
    assert_eq!(c.len(), 1);
    assert_eq!(
        (c[0].manifest.pack.as_str(), c[0].origin.name()),
        ("facilities", "facilities".to_string())
    );
    assert_ne!(c[0].digest, loaded[1].digest);

    let refused = |v: &OsStr, needle: &str| {
        let e = load_candidates(Some(v), &loaded).expect_err("should be refused");
        assert!(
            e.to_string().contains(needle),
            "expected {needle:?} in: {e}"
        );
    };
    // A pack the server does not run: only built-in tutoring is loaded here.
    let only_builtin = load_packs(None).unwrap();
    let e = load_candidates(Some(next.as_os_str()), &only_builtin).expect_err("no such pack");
    assert!(
        e.to_string().contains("is no pack this server loads"),
        "{e}"
    );
    let twice = s.pack("twice/facilities", None);
    refused(&path_of(&[&next, &twice]), "has two candidates");
    let broken = s.pack(
        "broken/facilities",
        Some(("pack.yaml", "format:", "format: nope\nx:")),
    );
    refused(broken.as_os_str(), "AP_PACKS_CANDIDATE_PATH: ");
    refused(OsStr::new("a::b"), "AP_PACKS_CANDIDATE_PATH");
}
