//! One extraction of the pack names for every scanner: `crates/fitness/generated/pack-names.json` is what
//! `PackNames::load` reads from `packs/*/`; the S4 renderer test reads the file instead of parsing packs itself.
//! `FITNESS_WRITE_GENERATED=1` rewrites it.
use fitness::*;

fn path() -> std::path::PathBuf {
    root().join("crates/fitness/generated/pack-names.json")
}

#[test]
fn pack_names_json_is_fresh() {
    let want = PackNames::load(&root().join("packs")).to_json();
    if std::env::var("FITNESS_WRITE_GENERATED").is_ok() {
        std::fs::create_dir_all(path().parent().unwrap()).unwrap();
        std::fs::write(path(), &want).unwrap();
    }
    let have = std::fs::read_to_string(path()).unwrap_or_default();
    assert!(
        have == want,
        "crates/fitness/generated/pack-names.json is stale: run FITNESS_WRITE_GENERATED=1 cargo test -p fitness"
    );
}

#[test]
fn a_new_pack_name_makes_the_json_stale() {
    let mut n = PackNames::load(&root().join("packs"));
    let before = n.to_json();
    n.by_kind
        .entry("role")
        .or_default()
        .insert("night_nurse".into());
    assert_ne!(before, n.to_json());
    // Names the TS side needs: every kind the Rust loader finds, lists in pack YAML included.
    let base = PackNames::load(&root().join("packs"));
    for k in ["entity", "status", "role", "relationship"] {
        assert!(base.by_kind.contains_key(k), "{k} missing");
    }
}

/// One name per line: on a longer line, two branches that each add a name conflict.
#[test]
fn each_name_has_its_own_line() {
    let json = include_str!("../generated/pack-names.json");
    for line in json.lines() {
        let names = line.matches('"').count() / 2;
        assert!(names <= 1, "{names} names on one line: {line}");
    }
}
