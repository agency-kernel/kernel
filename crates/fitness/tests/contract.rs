//! Contract v1 (`docs/contract-v1.md`): the Rust shapes modules and packs build against, the wire names of their
//! enums and the manifest formats are frozen in `contracts/v<n>/surface.txt`; a change fails here until the
//! contract version is bumped (`contract-v1-1`). Planted changes show the check fails on a change of shape and
//! stays quiet on docs and bodies; an edited frozen file is reported too.
use std::collections::BTreeMap;

use fitness::contract::{self, RUST_FILES};
use fitness::*;
use kernel_api::Cause;
use kernel_api::messaging::{Audience, ChannelMode, Environment};
use kernel_api::targets::Dimension;
use manifest::{CauseName, InputFormat};

const SURFACE: &str = "surface.txt";
/// The registries frozen with the Rust surface.
const ROUTES: &str = "crates/server/routes.yaml";
const REASONS: &str = "packs/core/reasons.yaml";

/// The folder of reason files beside [`REASONS`] (`manifest` `pack_folders`).
const REASONS_D: &str = "packs/core/reasons.d/";

/// Every frozen source by path: the Rust files, the two registries and the reason folder's files.
fn sources() -> BTreeMap<String, String> {
    let folder = files(&root().join(REASONS_D), &["yaml"]);
    RUST_FILES
        .iter()
        .chain(&[ROUTES, REASONS])
        .map(|f| (f.to_string(), read(&root().join(f))))
        .chain(folder.iter().map(|p| {
            let name = p.file_name().unwrap().to_string_lossy();
            (format!("{REASONS_D}{name}"), read(p))
        }))
        .collect()
}

fn registries(src: &BTreeMap<String, String>) -> contract::Registries<'_> {
    contract::Registries {
        routes_yaml: &src[ROUTES],
        reasons_yaml: &src[REASONS],
        reasons_d: (src.iter())
            .filter(|(p, _)| p.starts_with(REASONS_D))
            .map(|(_, t)| t.as_str())
            .collect(),
    }
}

fn manifest_sources() -> Vec<String> {
    files(&root().join("crates/manifest/src"), &["rs"])
        .iter()
        .map(|p| read(p))
        .collect()
}

/// The names the enums of the contract have on the wire and in pack files (their bodies are not in the token
/// snapshot, so the mapping is frozen from its output).
fn wire() -> Vec<String> {
    let mut v = vec![];
    for c in [Cause::User, Cause::Timer, Cause::Webhook, Cause::Flow] {
        assert_eq!(Cause::parse(c.as_str()), Some(c), "cause {c:?} round trip");
        v.push(format!("cause {:?} = {}", c, c.as_str()));
    }
    for c in CauseName::ALL {
        v.push(format!("manifest cause {:?} = {}", c, c.as_str()));
    }
    for d in Dimension::ALL {
        v.push(format!("target dimension {:?} = {}", d, d.as_str()));
    }
    for m in [
        ChannelMode::Capture,
        ChannelMode::Sandbox,
        ChannelMode::Live,
    ] {
        v.push(format!("channel mode {:?} = {}", m, m.as_str()));
    }
    for e in [
        Environment::Test,
        Environment::Staging,
        Environment::Production,
    ] {
        v.push(format!("environment {:?} = {}", e, e.as_str()));
    }
    for a in Audience::ALL {
        v.push(format!("audience {:?} = {}", a, a.as_str()));
    }
    for f in [InputFormat::Email, InputFormat::Phone] {
        v.push(format!("input format {:?} = {}", f, f.as_str()));
    }
    v
}

fn bless() -> bool {
    std::env::var("CONTRACT_BLESS").as_deref() == Ok("1")
}

fn current(src: &BTreeMap<String, String>) -> String {
    let ms = manifest_sources();
    let ms: Vec<&str> = ms.iter().map(String::as_str).collect();
    contract::surface(src, &ms, &wire(), &registries(src)).unwrap_or_else(|e| panic!("{e}"))
}

#[test]
fn contract_v1_surface_is_unchanged_or_bumped() {
    let text = current(&sources());
    if let Ok(p) = std::env::var("CONTRACT_DUMP") {
        std::fs::write(p, &text).unwrap();
    }
    let git_ref = std::env::var("GITHUB_REF").unwrap_or_default();
    if let Err(e) = contract::next_on_main(&root(), &git_ref)
        .and_then(|()| contract::check(&root(), SURFACE, &text, bless()))
    {
        panic!("{e}");
    }
}

/// One planted edit of one contract file; the surface must change (`true`) or stay the same (`false`).
fn planted(file: &str, from: &str, to: &str) -> Vec<String> {
    let base = sources();
    let mut changed = base.clone();
    let t = changed.get_mut(file).unwrap();
    assert!(t.contains(from), "{file} does not contain {from:?}");
    *t = t.replacen(from, to, 1);
    contract::diff(&current(&base), &current(&changed))
}

#[test]
fn contract_check_reports_a_change_of_shape() {
    let api = "crates/kernel-api/src/lib.rs";
    let bp = "crates/manifest/src/model/blueprint.rs";
    let md = "crates/manifest/src/modules.rs";
    let run = "crates/kernel/src/automations/run.rs";
    let changes = [
        // A route renamed (review finding 1), a route's kind, a write that stops honouring previews.
        (
            ROUTES,
            r#"path: "/v1/series/{id}/extend""#,
            r#"path: "/v1/series/{id}/prolong""#,
        ),
        (
            ROUTES,
            r#"entity: series, kind: list"#,
            r#"entity: series, kind: detail"#,
        ),
        (
            ROUTES,
            r#"path: "/v1/records/{entity}", action: create, entity: "{entity}", preview: true"#,
            r#"path: "/v1/records/{entity}", action: create, entity: "{entity}""#,
        ),
        // A reason code renamed (review finding 2), its status, its parameters.
        (
            REASONS,
            "{ code: field.too_short,",
            "{ code: field.min_length,",
        ),
        (
            REASONS,
            "{ code: record.not_found, status: 404 }",
            "{ code: record.not_found, status: 410 }",
        ),
        (
            REASONS,
            "params: [entity, expected, current]",
            "params: [entity, expected]",
        ),
        // A field of the request context.
        (
            api,
            "    pub cause: Cause,\n}",
            "    pub cause: Cause,\n    pub trace: u64,\n}",
        ),
        // A port method (records).
        (
            api,
            "    fn dry_run(\n",
            "    fn peek(&self) -> u8;\n    fn dry_run(\n",
        ),
        // A capability version.
        (api, r#"("channels", "1.0.0")"#, r#"("channels", "1.1.0")"#),
        // A reason code's value.
        (
            api,
            r#"pub const STALE: &str = "record.stale";"#,
            r#"pub const STALE: &str = "record.old";"#,
        ),
        // A key of the blueprint format, and a serde attribute on one.
        (
            bp,
            "    pub generic_api: bool,\n",
            "    pub generic_api: bool,\n    pub archived: bool,\n",
        ),
        (
            bp,
            "#[serde(rename = \"ref\")]\n    pub ref_to",
            "#[serde(rename = \"reference\")]\n    pub ref_to",
        ),
        // A key of the module manifest.
        (
            md,
            "    pub jobs: Vec<String>,",
            "    pub jobs: Vec<String>,\n    pub hooks: Vec<String>,",
        ),
        // The outcome of a job.
        (run, "    Deferred,\n}", "    Deferred,\n    Paused,\n}"),
    ];
    for (f, from, to) in changes {
        let d = planted(f, from, to);
        assert!(
            !d.is_empty(),
            "{f}: {to:?} changed the contract and was not reported"
        );
    }
    // Docs, bodies, private fields of plain structs, comments and probe bodies of the registries are not the
    // contract.
    let quiet = [
        (
            ROUTES,
            "# Route registry (guard GA4",
            "# The route registry (guard GA4",
        ),
        (
            ROUTES,
            "probe_body: { until_on: \"2027-06-30\" }",
            "probe_body: { until_on: \"2027-07-01\" }",
        ),
        (
            REASONS,
            "# Reason codes (ADR 024).",
            "# The reason codes (ADR 024).",
        ),
        (api, "/// Tenant (agency) id.", "/// The agency."),
        (
            run,
            "    pub attempts: i64,\n    table: String,",
            "    pub attempts: i64,\n    table: String,\n    extra: u8,",
        ),
        (
            api,
            "        self.params.insert(name.to_string(), value.into());",
            "        let v = value.into();\n        self.params.insert(name.to_string(), v);",
        ),
    ];
    for (f, from, to) in quiet {
        let d = planted(f, from, to);
        assert!(
            d.is_empty(),
            "{f}: {to:?} is not a change of shape, reported {d:?}"
        );
    }
}

#[test]
fn contract_check_reports_wire_names_and_formats() {
    // A wire name is frozen from its output: the planted surface differs when a name does.
    let base = sources();
    let ms = manifest_sources();
    let ms: Vec<&str> = ms.iter().map(String::as_str).collect();
    let mut w = wire();
    let a = contract::surface(&base, &ms, &w, &registries(&base)).unwrap();
    w[1] = w[1].replace("= timer", "= timers");
    let b = contract::surface(&base, &ms, &w, &registries(&base)).unwrap();
    assert!(!contract::diff(&a, &b).is_empty());
    // A format the loader accepts.
    let f = contract::formats(&[
        r#"if b.format != "blueprint/1" {"#,
        r#"x.format != "blueprint/2""#,
    ]);
    assert_eq!(f, ["blueprint/1", "blueprint/2"]);
}

#[test]
fn an_edited_frozen_file_is_reported() {
    let dir = std::env::temp_dir().join(format!("contract-frozen-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(dir.join("contracts/v1")).unwrap();
    std::fs::create_dir_all(dir.join("docs")).unwrap();
    std::fs::write(dir.join("docs/contract-v1.md"), "v1").unwrap();
    std::fs::write(dir.join("contracts/v1/surface.txt"), "a\n").unwrap();
    let row = |d: &str| {
        format!(
            "format: contracts/1\nversions:\n  - {{ version: 1, files: {{ surface.txt: \"{d}\" }} }}\n"
        )
    };
    std::fs::write(
        dir.join("contracts/frozen.yaml"),
        row(&contract::digest("a\n")),
    )
    .unwrap();
    assert_eq!(contract::check(&dir, SURFACE, "a\n", false), Ok(()));
    let e = contract::check(&dir, SURFACE, "b\n", false).unwrap_err();
    assert!(
        e.contains("contract v1 changed without a version bump"),
        "{e}"
    );
    assert!(
        !dir.join("contracts/vnext").exists(),
        "written without bless"
    );
    // Bless writes the branch's next version (lane P1: the merge queue numbers it), never a numbered one.
    let e = contract::check(&dir, SURFACE, "b\n", true).unwrap_err();
    assert!(e.contains("Wrote contracts/vnext/surface.txt"), "{e}");
    assert!(e.contains(&contract::digest("b\n")), "{e}");
    assert_eq!(read(&dir.join("contracts/vnext/surface.txt")), "b\n");
    assert!(!dir.join("contracts/v2").exists());
    // A next version needs its document; then it is what the surface is compared with.
    let e = contract::check(&dir, SURFACE, "b\n", false)
        .expect_err("a vnext without its document must be refused");
    assert!(e.contains("docs/contract-vnext.md is missing"), "{e}");
    std::fs::write(dir.join("docs/contract-vnext.md"), "next").unwrap();
    assert_eq!(contract::check(&dir, SURFACE, "b\n", false), Ok(()));
    let e = contract::check(&dir, SURFACE, "c\n", false).unwrap_err();
    assert!(e.contains("contract vnext changed"), "{e}");
    // Not frozen yet: a second bless rewrites it; v1 stays as frozen.
    let _ = contract::check(&dir, SURFACE, "c\n", true).unwrap_err();
    assert_eq!(read(&dir.join("contracts/vnext/surface.txt")), "c\n");
    assert_eq!(read(&dir.join("contracts/v1/surface.txt")), "a\n");
    // Never on main (CI's GITHUB_REF), whatever the branch's own runs say.
    assert_eq!(contract::next_on_main(&dir, "refs/pull/1/merge"), Ok(()));
    let e = contract::next_on_main(&dir, "refs/heads/main")
        .expect_err("a vnext on main must be refused");
    assert!(e.contains("contracts/vnext/ on main"), "{e}");
    std::fs::remove_dir_all(dir.join("contracts/vnext")).unwrap();
    assert_eq!(contract::next_on_main(&dir, "refs/heads/main"), Ok(()));
    // Editing the frozen file to match is caught by its digest.
    std::fs::write(dir.join("contracts/v1/surface.txt"), "b\n").unwrap();
    let e = contract::check(&dir, SURFACE, "b\n", false).unwrap_err();
    assert!(e.contains("was edited after it was frozen"), "{e}");
    // Versions are numbered 1, 2, ... in order.
    std::fs::write(
        dir.join("contracts/frozen.yaml"),
        row(&contract::digest("b\n")).replace("version: 1", "version: 2"),
    )
    .unwrap();
    assert!(
        contract::check(&dir, SURFACE, "b\n", false)
            .unwrap_err()
            .contains("version 2 at position 1")
    );
    let _ = std::fs::remove_dir_all(&dir);
}

fn git(args: &[&str]) -> Option<String> {
    let out = std::process::Command::new("git")
        .arg("-C")
        .arg(root())
        .args(args)
        .output()
        .ok()?;
    out.status
        .success()
        .then(|| String::from_utf8_lossy(&out.stdout).trim_end().to_string())
}

/// The commit this tree lands on, as for migrations (kernel `tests::migration_lock`): `KERNEL_MIGRATIONS_BASE`, else
/// the first parent of a merge HEAD (the merge queue), else the merge base with `origin/main`, else HEAD's parent.
fn base() -> Option<String> {
    if let Ok(b) = std::env::var("KERNEL_MIGRATIONS_BASE") {
        return git(&["rev-parse", "--verify", &format!("{b}^{{commit}}")]);
    }
    let parents = git(&["rev-list", "--parents", "-n", "1", "HEAD"])?;
    let parents: Vec<&str> = parents.split_whitespace().skip(1).collect();
    if parents.len() == 2 {
        return Some(parents[0].to_string());
    }
    git(&["merge-base", "HEAD", "origin/main"]).or_else(|| parents.first().map(|p| p.to_string()))
}

#[test]
fn frozen_versions_are_unchanged_against_the_base() {
    let Some(base) = base() else {
        eprintln!("skipped: no base commit (set KERNEL_MIGRATIONS_BASE or fetch origin/main)");
        return;
    };
    let changed = git(&[
        "diff",
        "--name-status",
        "--diff-filter=MDR",
        &base,
        "--",
        "contracts/",
    ])
    .expect("git diff against the base");
    let base_frozen = git(&["show", &format!("{base}:contracts/frozen.yaml")]).unwrap_or_default();
    let p = contract::base_problems(
        &changed,
        &base_frozen,
        &read(&root().join("contracts/frozen.yaml")),
    );
    assert!(p.is_empty(), "against {base}:\n{}", p.join("\n"));
}

#[test]
fn a_changed_frozen_version_is_refused_against_the_base() {
    let rows = "format: contracts/1\nversions:\n  - version: 1\n    files:\n      a: \"x\"\n";
    let more = format!("{rows}  - version: 2\n    files:\n      a: \"y\"\n");
    assert!(contract::base_problems("", rows, &more).is_empty());
    assert!(contract::base_problems("M\tcontracts/vnext/surface.txt", rows, &more).is_empty());
    let p = contract::base_problems("M\tcontracts/v1/surface.txt", rows, rows);
    assert!(
        p.iter()
            .any(|m| m.contains("contracts/v1/surface.txt: frozen on the base")),
        "an edited frozen file must be refused: {p:?}"
    );
    let p = contract::base_problems("R100\tcontracts/v1/a\tcontracts/v9/a", rows, rows);
    assert!(
        !p.is_empty(),
        "a renamed frozen file must be refused: {p:?}"
    );
    let p = contract::base_problems("", &more, &more.replace("\"y\"", "\"z\""));
    assert!(
        p.iter().any(|m| m.contains("append only")),
        "an edited frozen row must be refused: {p:?}"
    );
}

/// A reason code declared in `packs/core/reasons.d/` is frozen like one of `reasons.yaml`: a new code there changes the
/// surface.
#[test]
fn a_folder_reason_is_in_the_surface() {
    let base = sources();
    let ms = manifest_sources();
    let ms: Vec<&str> = ms.iter().map(String::as_str).collect();
    let mut with = base.clone();
    with.insert(
        format!("{REASONS_D}planted.yaml"),
        "format: reasons/1\nreasons:\n  - { code: planted.from_folder, status: 422 }\n".into(),
    );
    let s = contract::surface(&with, &ms, &wire(), &registries(&with)).unwrap();
    assert!(
        s.contains("planted.from_folder "),
        "A FOLDER REASON IS NOT IN THE SURFACE"
    );
    let a = contract::surface(&base, &ms, &wire(), &registries(&base)).unwrap();
    assert!(!contract::diff(&a, &s).is_empty());
}
