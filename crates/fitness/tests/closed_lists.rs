//! H7 (GD1): every closed value list in the blueprints has one source. For each lifecycle the generated database
//! CHECK (committed migration), the API type and the UI options (committed client contract) hold exactly the
//! declared values, in order, and every option label is translated. Each artefact is parsed here on its own, not
//! through the generator, so a hand edit or a generator bug shows as drift.
use std::collections::BTreeMap;

use fitness::*;

type Lists = BTreeMap<String, Vec<String>>;

/// `table.field` → declared states, from the blueprints of one pack folder.
fn declared(pack: &std::path::Path) -> (Lists, BTreeMap<String, String>) {
    let mut lists = Lists::new();
    let mut labels = BTreeMap::new();
    for f in files(&pack.join("blueprints"), &["yaml"]) {
        let b = yaml(&f);
        let Some(states) = b["lifecycle"]["states"].as_sequence() else {
            continue;
        };
        let key = format!(
            "{}.{}",
            b["table"].as_str().unwrap(),
            b["lifecycle"]["field"].as_str().unwrap()
        );
        lists.insert(
            key.clone(),
            states
                .iter()
                .map(|s| s["id"].as_str().unwrap().to_string())
                .collect(),
        );
        for s in states {
            labels.insert(
                format!("{key}={}", s["id"].as_str().unwrap()),
                s["label"].as_str().unwrap().to_string(),
            );
        }
    }
    (lists, labels)
}

fn quoted(s: &str) -> Vec<String> {
    regex::Regex::new(r"'([^']*)'")
        .unwrap()
        .captures_iter(s)
        .map(|c| c[1].to_string())
        .collect()
}

fn sql_checks(sql: &str) -> Lists {
    let re = regex::Regex::new(
        r"CREATE TABLE IF NOT EXISTS (\w+) \(|CONSTRAINT \w+ CHECK \((\w+) IN \(([^)]*)\)\)",
    )
    .unwrap();
    let (mut table, mut out) = (String::new(), Lists::new());
    for c in re.captures_iter(sql) {
        if let Some(t) = c.get(1) {
            table = t.as_str().to_string();
        } else {
            out.insert(format!("{table}.{}", &c[2]), quoted(&c[3]));
        }
    }
    out
}

fn ts_types(ts: &str) -> Lists {
    let body = ts
        .split("export type ClosedValues = {")
        .nth(1)
        .and_then(|b| b.split("};").next())
        .unwrap_or("");
    let re = regex::Regex::new(r"'([\w.]+)':\s*([^;]*);").unwrap();
    re.captures_iter(body)
        .map(|c| (c[1].to_string(), quoted(&c[2])))
        .collect()
}

fn ts_options(ts: &str) -> (Lists, BTreeMap<String, String>) {
    let body = ts.split("export const closedOptions").nth(1).unwrap_or("");
    let block = regex::Regex::new(r"(?s)'([\w.]+)':\s*\[(.*?)\]").unwrap();
    let opt = regex::Regex::new(r"value:\s*'([^']*)',\s*label:\s*'([^']*)'").unwrap();
    let (mut lists, mut labels) = (Lists::new(), BTreeMap::new());
    for b in block.captures_iter(body) {
        let mut v = vec![];
        for o in opt.captures_iter(&b[2]) {
            v.push(o[1].to_string());
            labels.insert(format!("{}={}", &b[1], &o[1]), o[2].to_string());
        }
        lists.insert(b[1].to_string(), v);
    }
    (lists, labels)
}

/// The operator roles, from their one source: the enum of the platform's own Cedar schema (ADR 029). No blueprint
/// declares a platform table, so its closed list is checked against that schema.
fn operator_roles() -> Vec<String> {
    let schema = read(&root().join("crates/kernel/src/platform/operators.cedarschema"));
    regex::Regex::new(r"entity OperatorRole enum \[([^\]]*)\]")
        .unwrap()
        .captures(&schema)
        .map(|c| c[1].replace('"', "'"))
        .map(|l| quoted(&l))
        .unwrap_or_default()
}

/// Differences between the declared lists and the three artefacts.
fn drift(pack: &std::path::Path, sql: &str, ts: &str, i18n: &[String]) -> Vec<String> {
    let (want, want_labels) = declared(pack);
    let (opts, opt_labels) = ts_options(ts);
    let mut out = vec![];
    let mut checks = sql_checks(sql);
    let (roles, key) = (operator_roles(), "platform_operators.role");
    match checks.remove(key) {
        Some(h) if h == roles && !roles.is_empty() => {}
        h => out.push(format!(
            "database CHECK {key}: {h:?}, operator schema {roles:?}"
        )),
    }
    for (what, have) in [
        ("database CHECK", checks),
        ("API type", ts_types(ts)),
        ("UI options", opts),
    ] {
        for (k, v) in &want {
            match have.get(k) {
                Some(h) if h == v => {}
                Some(h) => out.push(format!("{what} {k}: {h:?}, declared {v:?}")),
                None => out.push(format!("{what} {k}: missing")),
            }
        }
        for k in have.keys().filter(|k| !want.contains_key(*k)) {
            out.push(format!("{what} {k}: not a declared closed list"));
        }
    }
    for (k, l) in &opt_labels {
        if want_labels.get(k) != Some(l) {
            out.push(format!(
                "UI option {k}: label {l}, declared {:?}",
                want_labels.get(k)
            ));
        }
        if !i18n
            .iter()
            .any(|t| t.lines().any(|line| line.starts_with(&format!("{l}:"))))
        {
            out.push(format!("UI option {k}: label {l} has no translation"));
        }
    }
    out
}

fn i18n() -> Vec<String> {
    files(&root().join("packs"), &["yaml"])
        .into_iter()
        .filter(|f| f.to_string_lossy().contains("/i18n/"))
        .map(|f| read(&f))
        .collect()
}

#[test]
fn h7_database_api_type_and_ui_options_equal_the_blueprints() {
    let pack = root().join("packs/tutoring");
    let sql = read(&root().join("crates/kernel/generated/tenant_tables.sql"));
    let ts = read(&pack.join("generated/closed-values.ts"));
    let (lists, _) = declared(&pack);
    assert!(lists.len() >= 4, "closed lists were not read: {lists:?}");
    let d = drift(&pack, &sql, &ts, &i18n());
    assert!(
        d.is_empty(),
        "closed value lists drifted:\n  {}",
        d.join("\n  ")
    );
}

#[test]
fn h7_drift_is_reported_on_broken_artefacts() {
    let pack = root().join("packs/tutoring");
    let sql = read(&root().join("crates/kernel/generated/tenant_tables.sql"));
    let ts = read(&pack.join("generated/closed-values.ts"));
    // The database constraint lost a value, the API type gained one, an option label points nowhere.
    let sql_bad = sql.replacen("'draft', 'signed'", "'draft'", 1).replacen(
        "'support', 'read_only'",
        "'support'",
        1,
    );
    let ts_bad = ts
        .replacen("'active' | 'ended'", "'active' | 'ended' | 'paused'", 1)
        .replacen(
            "label: 'state.report.signed'",
            "label: 'state.report.sealed'",
            1,
        );
    let d = drift(&pack, &sql_bad, &ts_bad, &i18n());
    for want in [
        "database CHECK reports.status",
        "database CHECK platform_operators.role",
        "API type series.status",
        "label state.report.sealed",
    ] {
        assert!(
            d.iter().any(|x| x.contains(want)),
            "{want} not reported: {d:#?}"
        );
    }
    assert!(drift(&pack, &sql, &ts, &i18n()).is_empty());
}
