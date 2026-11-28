//! The allow-list itself is checked: every exception has a reason and still matches a finding, every excluded
//! path exists and has a reason, so `allow.yaml` cannot grow silent or stale entries.
use fitness::*;

#[test]
fn every_allow_entry_has_a_reason_and_still_matches() {
    let allow = AllowList::load();
    let names = PackNames::load(&root().join("packs"));
    let mut found = scan_scope(&allow, "H1", |f, s| scan_names(f, s, &names));
    found.extend(scan_scope(&allow, "H6", scan_comparisons));
    found.extend(scan_scope(&allow, "H9", scan_json_fields));
    found.extend(scan_scope(&allow, "H11", scan_limits));
    let tables = names.by_kind.get("entity").cloned().unwrap_or_default();
    found.extend(scan_scope(&allow, "cw-1", |f, s| {
        scan_write_paths(f, s, &tables)
    }));
    for e in &allow.entries {
        assert!(
            e.reason.trim().len() >= 10,
            "allow.yaml: {} {} {} has no reason",
            e.rule,
            e.file,
            e.what
        );
    }
    // H9 jsonb columns are checked in their own test; the source rules here.
    found.extend(scan_scope(&allow, "cw-2", scan_refusal_lists));
    let stale = allow.stale(&["H1", "H6", "H11", "cw-1", "cw-2"], &found);
    let stale_h9: Vec<_> = allow
        .stale(&["H9"], &found)
        .into_iter()
        .filter(|e| e.file.ends_with(".rs"))
        .collect();
    assert!(
        stale.is_empty() && stale_h9.is_empty(),
        "allow.yaml entries that match nothing (remove them): {stale:#?} {stale_h9:#?}"
    );
    for s in &allow.scopes {
        for (p, reason) in &s.exclude {
            assert!(
                root().join(p).exists(),
                "allow.yaml {}: excluded path {p} does not exist",
                s.rule
            );
            assert!(
                !reason.trim().is_empty(),
                "allow.yaml {}: excluded path {p} has no reason",
                s.rule
            );
        }
    }
}

#[test]
fn an_allow_entry_without_a_match_is_reported() {
    let y: serde_yaml_ng::Value = serde_yaml_ng::from_str(
        "scope: {}\nallow:\n  - { rule: H1, file: crates/kernel/src/lib.rs, what: nothing_like_this, reason: \"a stale entry\" }\n",
    )
    .unwrap();
    let allow = AllowList::from_yaml(y);
    assert_eq!(allow.stale(&["H1"], &[]).len(), 1);
}

#[test]
fn an_allow_entry_covers_at_most_its_count() {
    let y: serde_yaml_ng::Value = serde_yaml_ng::from_str(
        "scope: {}\nallow:\n  - { rule: H1, file: a.rs, what: tutor, reason: \"one use is reviewed\" }\n  - { rule: H1, file: b.rs, what: tutor, max: 2, reason: \"two uses are reviewed\" }\n",
    )
    .unwrap();
    let allow = AllowList::from_yaml(y);
    let f = |file: &str, line: usize, what: &str| Finding {
        rule: "H1".into(),
        file: file.into(),
        line,
        what: what.into(),
        detail: String::new(),
    };
    // A later use in the same file, even spelled differently, is not covered by the first entry.
    let left = allow.unallowed(&[f("a.rs", 3, "tutor"), f("a.rs", 40, "Tutors")]);
    assert_eq!(left.len(), 1, "{left:#?}");
    assert_eq!(left[0].line, 40);
    let left = allow.unallowed(&[
        f("b.rs", 1, "tutor"),
        f("b.rs", 2, "tutor"),
        f("b.rs", 3, "tutor"),
    ]);
    assert_eq!(left.len(), 1, "{left:#?}");
    // Other rules match the reported code exactly, not a part of it.
    let y: serde_yaml_ng::Value = serde_yaml_ng::from_str(
        "scope: {}\nallow:\n  - { rule: H11, file: a.rs, what: \".take(50)\", reason: \"reviewed literal limit\" }\n",
    )
    .unwrap();
    let allow = AllowList::from_yaml(y);
    let mut g = f("a.rs", 1, ".take(500)");
    g.rule = "H11".into();
    assert_eq!(allow.unallowed(&[g]).len(), 1);
}

#[test]
fn every_crate_is_scanned_or_listed_with_a_reason() {
    let allow = AllowList::load();
    for rule in ["H1", "H6", "H9", "H11"] {
        let missing = allow.unaccounted_crates(rule, &root().join("crates"));
        assert!(
            missing.is_empty(),
            "{rule}: crates neither scanned nor under `unscanned` in allow.yaml: {missing:?}"
        );
    }
}

#[test]
fn a_new_crate_that_is_not_scanned_is_reported() {
    let dir = std::env::temp_dir().join(format!("fitness-crates-{}", std::process::id()));
    for c in ["kernel", "fitness", "newcomer"] {
        std::fs::create_dir_all(dir.join(c).join("src")).unwrap();
    }
    let y: serde_yaml_ng::Value = serde_yaml_ng::from_str(
        "scope: { H1: { dirs: [crates/kernel/src] } }\nunscanned:\n  - { path: crates/fitness/src, reason: \"the scanners themselves\" }\n",
    )
    .unwrap();
    let missing = AllowList::from_yaml(y).unaccounted_crates("H1", &dir);
    std::fs::remove_dir_all(&dir).unwrap();
    assert_eq!(missing, ["crates/newcomer/src"]);
}
