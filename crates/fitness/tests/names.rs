//! H1, H6 (GA1, GD8): no entity, role, relationship, status or site name declared in a pack appears in kernel,
//! module, adapter or host code, and no role, type or status value is compared with a literal. Names are read from
//! `packs/*/` at test time; exceptions only through `allow.yaml`.
use fitness::*;

fn names() -> PackNames {
    PackNames::load(&root().join("packs"))
}

#[test]
fn h1_no_pack_names_in_kernel_module_adapter_or_host_code() {
    let n = names();
    assert!(
        ["entity", "status", "role", "relationship"]
            .iter()
            .all(|k| n.by_kind.contains_key(k)),
        "pack names were not read: {:?}",
        n.by_kind.keys()
    );
    let allow = AllowList::load();
    let found = scan_scope(&allow, "H1", |f, s| scan_names(f, s, &n));
    assert_none("H1: pack names in code", &allow.unallowed(&found));
}

#[test]
fn h6_no_comparisons_of_roles_types_or_states_with_literals() {
    let allow = AllowList::load();
    let found = scan_scope(&allow, "H6", scan_comparisons);
    assert_none("H6: comparisons with literals", &allow.unallowed(&found));
}

// The scanners can fail: broken fixtures.

#[test]
fn h1_scanner_reports_the_broken_fixture() {
    let src = read(&root().join("crates/fitness/fixtures/h1_h6_broken.rs"));
    let found = scan_names("fixture", &src, &names());
    let what: Vec<String> = found.iter().map(|f| fold(&f.what)).collect();
    let what: Vec<&str> = what.iter().map(String::as_str).collect();
    // A role, a state, an entity type, a participation role and a table inside SQL text; nothing from comments.
    for want in [
        "coordinator",
        "planned",
        "occurrence",
        "provider",
        "membership",
    ] {
        assert!(what.contains(&want), "{want} not reported: {what:?}");
    }
    assert!(
        !what.contains(&"tutor"),
        "a name in a comment was reported: {what:?}"
    );
    assert!(
        !what.contains(&"cancelled"),
        "a name in a test module was reported: {what:?}"
    );
}

#[test]
fn h1_names_come_from_the_packs_not_from_a_list() {
    // A pack the scanner has never seen: its names are reported once it is in the packs folder.
    let extra = PackNames::load(&root().join("crates/fitness/fixtures/packs"));
    let src = r#"fn f(r: &str) -> bool { r == "night_nurse" || r == "home_visit" }"#;
    assert!(scan_names("x", src, &names()).is_empty());
    let found: Vec<String> = scan_names("x", src, &extra)
        .into_iter()
        .map(|f| f.what)
        .collect();
    assert_eq!(found, ["night_nurse", "home_visit"]);
}

#[test]
fn h1_matches_words_of_a_literal_in_any_case_or_number() {
    // Every form the whole-literal match missed: case, plural, path, list, dotted key, prefixed value.
    let n = names();
    for (lit, name) in [
        ("Coordinator", "coordinator"),
        ("tutors", "tutor"),
        ("/occurrences/{id}", "occurrences"),
        ("coordinator,tutor", "coordinator"),
        ("coordinator,tutor", "tutor"),
        ("occurrence.status", "occurrence"),
        ("role:tutor", "tutor"),
        ("TUTOR", "tutor"),
        (
            "SELECT id FROM memberships WHERE tenant_id = $1",
            "memberships",
        ),
        // Planted cases of the back-office scan (H1): an entity in a dotted command key, a lifecycle command
        // in a route, a table in SQL text.
        ("learner.update", "learner"),
        ("/v1/records/learner/{id}/reactivate", "reactivate"),
        ("SELECT 1 FROM cohorts x", "cohorts"),
    ] {
        let src = format!("fn f() -> &'static str {{ {lit:?} }}");
        let found = scan_names("x", &src, &n);
        assert!(
            found.iter().any(|f| fold(&f.what) == fold(name)),
            "{lit:?}: {name} not reported: {found:#?}"
        );
    }
    // Words that only contain a name are not the name: compounds and hyphenated words stay whole.
    for lit in ["tutor_id", "fail-closed", "coordinatorship", "tenant_id"] {
        let src = format!("fn f() -> &'static str {{ {lit:?} }}");
        assert!(
            scan_names("x", &src, &n).is_empty(),
            "{lit:?} reported: {:#?}",
            scan_names("x", &src, &n)
        );
    }
    // A declared reason code, config key or route path is read as a whole; the same words undeclared are not.
    let declared = r#"fn f() -> [&'static str; 3] { ["series.rrule_invalid", "/v1/periods", "series.max_occurrences"] }"#;
    assert!(scan_names("x", declared, &n).is_empty());
    let undeclared = r#"fn f() -> &'static str { "series.rrule_wrong" }"#;
    assert_eq!(scan_names("x", undeclared, &n).len(), 1);
    assert_eq!(fold("Deliveries"), "delivery");
    assert_eq!(fold("home_visits"), "home_visit");
    assert_eq!(
        words("homeVisit role:tutor"),
        ["home_visit", "role", "tutor"]
    );
}

#[test]
fn h6_scanner_reports_the_broken_fixture() {
    let src = read(&root().join("crates/fitness/fixtures/h1_h6_broken.rs"));
    let found = scan_comparisons("fixture", &src);
    assert!(found.len() >= 4, "{found:#?}");
    // A literal no pack declares is still a comparison on a role.
    assert!(
        found
            .iter()
            .any(|f| f.what.contains("\"some_future_role\"")),
        "{found:#?}"
    );
}

/// A quote inside a char literal ('"', '\'') never opens a string: only the real literals are scanned.
#[test]
fn char_literals_do_not_open_strings() {
    let src = "fn f(c: char) -> &'static str {\n    match c {\n        '\"' => \"&quot;\",\n        '\\'' => \"&#39;\",\n        '\\u{200B}' => \" \",\n        _ => \"open\",\n    }\n}\n";
    let lits: Vec<(usize, String)> = rust_literals(src)
        .into_iter()
        .map(|l| (l.line, l.text))
        .collect();
    assert_eq!(
        lits,
        vec![
            (3, "&quot;".to_string()),
            (4, "&#39;".to_string()),
            (5, " ".to_string()),
            (6, "open".to_string()),
        ]
    );
}
