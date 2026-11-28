//! S13: every mutation a rule cites exists. `docs/lessons.md`, `docs/guards.md` and `docs/lessons.d/*.md` name the
//! mutations that prove their checks can fail; an id missing from the registry `tests/mutations.d/*.yaml` (renamed,
//! never added) is a claim with nothing behind it (review finding on branch applies-when).
use std::collections::BTreeSet;

use fitness::*;

/// The ids of every file of the registry (tools/mutations/registry.py reads the same files; `scripts/mutate.sh
/// --check` refuses a duplicate id, this refuses one too so a set never hides it).
fn mutation_ids() -> BTreeSet<String> {
    let dir = root().join("tests/mutations.d");
    let mut ids = BTreeSet::new();
    for f in files(&dir, &["yaml"]) {
        let doc = yaml(&f);
        let entries = doc["mutations"]
            .as_sequence()
            .unwrap_or_else(|| panic!("{}: mutations", rel(&f)));
        for id in entries.iter().filter_map(|m| m["id"].as_str()) {
            assert!(
                ids.insert(id.to_string()),
                "{}: mutation {id} listed twice",
                rel(&f)
            );
        }
    }
    assert!(
        ids.len() > 10,
        "the registry {} has its entries ({})",
        rel(&dir),
        ids.len()
    );
    ids
}

#[test]
fn s13_every_cited_mutation_exists() {
    let ids = mutation_ids();
    let mut docs = vec![
        root().join("docs/lessons.md"),
        root().join("docs/guards.md"),
    ];
    docs.extend(files(&root().join("docs/lessons.d"), &["md"]));
    let mut found = vec![];
    let mut cited = 0;
    for d in &docs {
        let text = read(d);
        cited += cited_mutations(&text).len();
        found.extend(missing_mutations(&rel(d), &text, &ids));
    }
    assert!(cited > 10, "the scan finds the cited mutations ({cited})");
    assert_none("S13: mutations cited in the rule tables", &found);
}

/// Broken input: a renamed id, a prefix that matches nothing; spike-internal names and paths are not ids.
#[test]
fn s13_a_missing_cited_mutation_is_reported() {
    let ids: BTreeSet<String> = ["tenant-predicate", "target-ambiguity"]
        .map(String::from)
        .into();
    let text = "| X1 | rule | test; mutations `tenant-predicate`, `message-audience-from-dispatcher` and `target-*` | 1 | enforced |\n\
                | X2 | rule | mutation `nothing-*`; mutation `ViewKeepsSynthetic`; mutation check `tools/x.py` | 1 | enforced |\n";
    let found: Vec<(usize, String)> = missing_mutations("doc.md", text, &ids)
        .into_iter()
        .map(|f| (f.line, f.what))
        .collect();
    assert_eq!(
        found,
        [
            (1, "message-audience-from-dispatcher".to_string()),
            (2, "nothing-*".to_string())
        ],
        "missing cited mutations must be reported"
    );
}
