//! H9: no untyped JSON for business data. Every `jsonb` column of the generated schema is a blueprint field with a
//! declared schema or a multi-select's option list (the loader refuses one without, `manifest` tests), a label
//! copying such a multi-select, or a
//! kernel-internal column on the allow-list; no struct field in kernel, module, adapter or host code is typed `serde_json::Value`.
//! H11: no numeric limit written as a literal in that code; limits are declared config keys.
use std::collections::BTreeSet;

use fitness::*;

/// `table.column` of every jsonb column in the generated migration.
fn jsonb_columns(sql: &str) -> BTreeSet<String> {
    let re =
        regex::Regex::new(r"CREATE TABLE IF NOT EXISTS (\w+) \(|(?m)^\s+(\w+) jsonb\b").unwrap();
    let (mut table, mut out) = (String::new(), BTreeSet::new());
    for c in re.captures_iter(sql) {
        match (c.get(1), c.get(2)) {
            (Some(t), _) => table = t.as_str().to_string(),
            (_, Some(col)) => {
                out.insert(format!("{table}.{}", col.as_str()));
            }
            _ => {}
        }
    }
    out
}

/// `table.column` of blueprint json fields that declare a schema, or are a multi-select (`rules.multiple` with
/// `options`: the option list is its schema, checked on every write and by a database CHECK) or a list of references
/// (`rules.multiple` with `ref`: each id is checked against the target on every write), and computed maps.
fn declared_json() -> BTreeSet<String> {
    let mut out = BTreeSet::new();
    for f in files(&root().join("packs"), &["yaml"])
        .iter()
        .filter(|f| rel(f).contains("/blueprints/"))
    {
        let b = yaml(f);
        for fd in b["fields"].as_sequence().into_iter().flatten() {
            // A list of references (G79: `multiple` with a `ref`) holds ids the kernel checks against the target.
            let multi = fd["rules"]["multiple"].as_bool() == Some(true)
                && (fd["rules"]["options"]
                    .as_sequence()
                    .is_some_and(|o| !o.is_empty())
                    || fd["ref"].as_str().is_some());
            // A file field (ADR 031) holds the metadata the files port builds (name, type, size, digest): no caller
            // writes it (`field.kernel_owned`).
            let file = fd["type"].as_str() == Some("file");
            if file
                || fd["type"].as_str() == Some("json") && (fd["schema"].as_str().is_some() || multi)
            {
                out.insert(format!(
                    "{}.{}",
                    b["table"].as_str().unwrap(),
                    fd["name"].as_str().unwrap()
                ));
            }
        }
        // A label copying a json field (k-programme-window-site): the loader accepts only a copy of a multi-select of
        // a closed set (manifest validate.rs), kept in step with it, so the source's option list is its schema.
        for l in b["read_model"]["labels"]
            .as_sequence()
            .into_iter()
            .flatten()
        {
            if l["type"].as_str() == Some("json") && l["field"].as_str().is_some() {
                out.insert(format!(
                    "{}.{}",
                    b["table"].as_str().unwrap(),
                    l["name"].as_str().unwrap()
                ));
            }
        }
        // A computed map (G-PCA-5): its keys are the expression's own identifier literals and its values bools, all
        // checked at load (manifest expr.rs), so the expression is its schema.
        for c in b["read_model"]["computed"]
            .as_sequence()
            .into_iter()
            .flatten()
        {
            if c["expr"]
                .as_str()
                .is_some_and(|e| e.trim_start().starts_with('{'))
            {
                out.insert(format!(
                    "{}.{}",
                    b["table"].as_str().unwrap(),
                    c["name"].as_str().unwrap()
                ));
            }
        }
    }
    out
}

fn json_column_findings(sql: &str) -> Vec<Finding> {
    let declared = declared_json();
    jsonb_columns(sql)
        .into_iter()
        .filter(|c| !declared.contains(c))
        .map(|c| Finding {
            rule: "H9".into(),
            file: "crates/kernel/generated/tenant_tables.sql".into(),
            line: 0,
            what: c,
            detail: "jsonb column without a declared schema".into(),
        })
        .collect()
}

fn migration() -> String {
    read(&root().join("crates/kernel/generated/tenant_tables.sql"))
}

#[test]
fn h9_every_jsonb_column_has_a_declared_schema() {
    let allow = AllowList::load();
    let found = json_column_findings(&migration());
    assert_none("H9: jsonb columns", &allow.unallowed(&found));
}

#[test]
fn h9_no_untyped_json_fields_in_code() {
    let allow = AllowList::load();
    let found = scan_scope(&allow, "H9", scan_json_fields);
    assert_none("H9: untyped JSON fields", &allow.unallowed(&found));
}

#[test]
fn h9_checks_report_broken_inputs() {
    // A new jsonb column nobody declared.
    let sql = migration().replacen(
        "  title text NOT NULL,",
        "  title text NOT NULL,\n  extra jsonb NOT NULL,",
        1,
    );
    let found = AllowList::load().unallowed(&json_column_findings(&sql));
    assert_eq!(found.len(), 1, "{found:#?}");
    assert!(found[0].what.ends_with(".extra"), "{found:#?}");
    let src = read(&root().join("crates/fitness/fixtures/h9_h11_broken.rs"));
    let found = scan_json_fields("fixture", &src);
    assert_eq!(found.len(), 2, "{found:#?}");
}

#[test]
fn h11_no_literal_limits_in_code() {
    let allow = AllowList::load();
    let found = scan_scope(&allow, "H11", scan_limits);
    assert_none("H11: literal limits", &allow.unallowed(&found));
}

#[test]
fn h11_scanner_reports_the_broken_fixture() {
    let src = read(&root().join("crates/fitness/fixtures/h9_h11_broken.rs"));
    let found = scan_limits("fixture", &src);
    let what: Vec<&str> = found.iter().map(|f| f.what.as_str()).collect();
    // The known case (occurrences of one series capped at 500) and its siblings; `.limit(1)` is not a limit.
    for want in [
        ".limit(500)",
        "LIMIT 20",
        ".clamp(1, 200)",
        "const MAX_PAGE: u32 = 200",
        ".take(50)",
    ] {
        assert!(what.contains(&want), "{want} not reported: {what:?}");
    }
    assert!(!what.iter().any(|w| w.contains("limit(1)")), "{what:?}");
}
