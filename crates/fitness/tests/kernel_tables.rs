//! A pack may not declare or override a kernel entity: the manifest loader refuses a blueprint whose entity or
//! table is in `manifest::KERNEL_TABLES` (external packs included, `crates/manifest/tests/external_packs.rs`). This
//! keeps that list equal to the tables the kernel creates: every table of every kernel migration that is not a
//! blueprint table of an in-repo pack or its partition (`<table>_p`). Read from the migration files and the pack
//! YAML, not from the catalog builder, so a new kernel table cannot be left out of the list.
use std::collections::BTreeSet;

use fitness::*;

fn pack_tables() -> BTreeSet<String> {
    let mut out = BTreeSet::new();
    for pack in std::fs::read_dir(root().join("packs")).unwrap() {
        let dir = pack.unwrap().path().join("blueprints");
        let Ok(rd) = std::fs::read_dir(&dir) else {
            continue;
        };
        for f in rd {
            let t = yaml(&f.unwrap().path())["table"]
                .as_str()
                .unwrap()
                .to_string();
            out.insert(format!("{t}_p"));
            out.insert(t);
        }
    }
    out
}

fn kernel_created(pack: &BTreeSet<String>) -> BTreeSet<String> {
    let re = regex::Regex::new(r"(?i)create table (?:if not exists )?([a-z_]+)").unwrap();
    let mut out = BTreeSet::new();
    for e in std::fs::read_dir(root().join("crates/kernel/migrations")).unwrap() {
        let text = std::fs::read_to_string(e.unwrap().path()).unwrap();
        for c in re.captures_iter(&text) {
            if !pack.contains(&c[1]) {
                out.insert(c[1].to_string());
            }
        }
    }
    out
}

#[test]
fn kernel_tables_are_the_ones_packs_may_not_declare() {
    let declared: BTreeSet<String> = manifest::KERNEL_TABLES
        .iter()
        .map(|s| s.to_string())
        .collect();
    assert_eq!(kernel_created(&pack_tables()), declared);
}

#[test]
fn a_kernel_table_missing_from_the_list_is_reported() {
    // A pack table counted as a kernel one (as a new kernel table would be) breaks the equality.
    let mut pack = pack_tables();
    let first = pack.iter().find(|t| !t.ends_with("_p")).cloned().unwrap();
    pack.remove(&first);
    let declared: BTreeSet<String> = manifest::KERNEL_TABLES
        .iter()
        .map(|s| s.to_string())
        .collect();
    assert_ne!(kernel_created(&pack), declared);
}

/// A counted array (`[&str; N]`): two branches that each add a table both raise N, git merges that line cleanly, and
/// the merged list no longer compiles. A slice has no count to collide on.
fn counted(src: &str) -> bool {
    regex::Regex::new(r"KERNEL_TABLES: \[&str; *\d+\]")
        .unwrap()
        .is_match(src)
}

#[test]
fn the_kernel_table_list_is_a_slice_without_a_count() {
    let src = std::fs::read_to_string(root().join("crates/manifest/src/validate.rs")).unwrap();
    assert!(
        src.contains("pub const KERNEL_TABLES: &[&str] = &["),
        "KERNEL_TABLES IS NOT DECLARED AS A SLICE"
    );
    assert!(!counted(&src), "KERNEL_TABLES HAS A COUNT");
}

#[test]
fn a_counted_kernel_table_list_is_reported() {
    assert!(counted("pub const KERNEL_TABLES: [&str; 25] = ["));
    assert!(!counted("pub const KERNEL_TABLES: &[&str] = &["));
}
