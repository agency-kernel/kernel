//! GC2: no business rules in environment variables. Every variable the code reads is in `config/env.yaml` with a
//! kind (infra, secret, test, build); none is named like a config key or after a pack name.
use std::collections::BTreeSet;

use fitness::*;

fn read_vars(src: &str) -> BTreeSet<String> {
    let re = regex::Regex::new(r#"(?:env::var(?:_os)?|env!|option_env!)\(\s*"([A-Za-z0-9_]+)""#)
        .unwrap();
    re.captures_iter(&strip_comments(src))
        .map(|c| c[1].to_string())
        .collect()
}

fn problems(used: &BTreeSet<String>, schema: &serde_yaml_ng::Value) -> Vec<String> {
    let kinds: Vec<&str> = schema["kinds"]
        .as_sequence()
        .unwrap()
        .iter()
        .filter_map(|k| k.as_str())
        .collect();
    let keys: BTreeSet<String> = yaml(&root().join("packs/core/config-registry.yaml"))["keys"]
        .as_sequence()
        .unwrap()
        .iter()
        .map(|k| {
            k["key"]
                .as_str()
                .unwrap()
                .replace(['.', '_'], "")
                .to_lowercase()
        })
        .collect();
    let names = PackNames::load(&root().join("packs")).all();
    let mut out = vec![];
    let mut declared = BTreeSet::new();
    for v in schema["vars"].as_sequence().unwrap() {
        let name = v["name"].as_str().unwrap().to_string();
        if !kinds.contains(&v["kind"].as_str().unwrap_or("")) {
            out.push(format!(
                "{name}: kind {:?} is not one of {kinds:?}",
                v["kind"]
            ));
        }
        if keys.contains(&name.replace('_', "").to_lowercase()) {
            out.push(format!(
                "{name}: a config key in an environment variable (business rule)"
            ));
        }
        if let Some(n) = name.to_lowercase().split('_').find(|w| names.contains(*w)) {
            out.push(format!("{name}: holds the pack name {n} (business rule)"));
        }
        declared.insert(name);
    }
    for u in used.difference(&declared) {
        out.push(format!(
            "{u}: read in code but not declared in config/env.yaml"
        ));
    }
    for d in declared.difference(used) {
        out.push(format!("{d}: declared but read nowhere"));
    }
    out
}

fn used() -> BTreeSet<String> {
    files(&root().join("crates"), &["rs"])
        .iter()
        .filter(|f| !rel(f).starts_with("crates/fitness/"))
        .flat_map(|f| read_vars(&read(f)))
        .chain(["CARGO_MANIFEST_DIR".to_string()])
        .collect()
}

#[test]
fn gc2_environment_variables_are_infrastructure_only() {
    let p = problems(&used(), &yaml(&root().join("config/env.yaml")));
    assert!(p.is_empty(), "GC2:\n  {}", p.join("\n  "));
}

#[test]
fn gc2_reports_business_rules_in_the_environment() {
    let mut schema = yaml(&root().join("config/env.yaml"));
    let extra: serde_yaml_ng::Value = serde_yaml_ng::from_str(
        "[{ name: SERIES_MAX_OCCURRENCES, kind: infra }, { name: TUTOR_REMINDERS_ON, kind: infra }, { name: SMTP_HOST, kind: config }]",
    )
    .unwrap();
    schema["vars"]
        .as_sequence_mut()
        .unwrap()
        .extend(extra.as_sequence().unwrap().iter().cloned());
    let mut u = used();
    u.extend(
        [
            "SERIES_MAX_OCCURRENCES",
            "TUTOR_REMINDERS_ON",
            "SMTP_HOST",
            "LATE_ALERT",
        ]
        .map(String::from),
    );
    let p = problems(&u, &schema);
    for want in [
        "SERIES_MAX_OCCURRENCES: a config key",
        "TUTOR_REMINDERS_ON: holds the pack name tutor",
        "SMTP_HOST: kind",
        "LATE_ALERT: read in code but not declared",
    ] {
        assert!(
            p.iter().any(|x| x.starts_with(want)),
            "{want} not reported: {p:#?}"
        );
    }
}
