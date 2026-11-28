//! Starter templates of contract v1 (`docs/contract-v1.md` §4, `contracts/starter/`): one blueprint per record
//! kind, loaded as an external pack next to the built-in packs through the same validation, so a template that
//! drifts from the frozen blueprint format fails here (`contract-v1-3`).
use std::collections::BTreeSet;
use std::path::{Path, PathBuf};

use manifest::{PackOrigin, load_packs};

/// The record kinds of contract v1, as `docs/contract-v1.md` §4 lists them.
const KINDS: [&str; 6] = [
    "reference",
    "person",
    "link",
    "scheduled",
    "child",
    "document",
];

fn root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../..")
}

#[test]
fn every_record_kind_has_a_starter_template_that_loads() {
    let dir = root().join("contracts/starter");
    let packs = load_packs(Some(dir.as_os_str())).unwrap_or_else(|e| panic!("{e}"));
    let starter = packs
        .iter()
        .find(|p| p.manifest.pack == "starter")
        .expect("the starter pack is loaded");
    assert!(matches!(starter.origin, PackOrigin::External(_)));
    let mut kinds = BTreeSet::new();
    for b in &starter.manifest.blueprints {
        let p = dir.join(format!("blueprints/{}.yaml", b.entity));
        let text = std::fs::read_to_string(&p).unwrap();
        let kind = text
            .lines()
            .next()
            .and_then(|l| l.strip_prefix("# kind: "))
            .unwrap_or_else(|| panic!("{}: first line is `# kind: <kind>`", p.display()));
        assert!(
            KINDS.contains(&kind),
            "{}: unknown kind {kind}",
            p.display()
        );
        assert!(
            kinds.insert(kind.to_string()),
            "two templates of kind {kind}"
        );
    }
    let want: BTreeSet<String> = KINDS.iter().map(|k| k.to_string()).collect();
    assert_eq!(kinds, want, "one template per kind");
    // The contract document lists the same kinds.
    let doc = std::fs::read_to_string(root().join("docs/contract-v1.md")).unwrap();
    for k in KINDS {
        assert!(
            doc.contains(&format!("| `{k}` |")),
            "docs/contract-v1.md §4 does not list {k}"
        );
    }
}
