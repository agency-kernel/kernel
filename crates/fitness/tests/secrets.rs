//! ADR 034 decision 5: a tenant secret is opened only for the adapter that sends with it. `secret_for` is called from
//! adapters (`crates/adapter-*`, through the `kernel_api::secrets::Secrets` port, `crates/kernel-api/src/secrets.rs`)
//! and the secret store itself, never from the edge or a module, and a
//! `SecretValue` never reaches a contract type (`crates/kernel-api`: records, events, outbox payloads), a module or
//! an edge handler other than the write-only secrets route (`crates/server/src/settings_secrets.rs`), so no
//! response, event or log line can carry one. Tests are exempt (they read back what they wrote).
use fitness::*;
use regex::Regex;

const RULE: &str = "ADR034";

fn finding(file: &str, line: usize, what: &str, detail: &str) -> Finding {
    Finding {
        rule: RULE.into(),
        file: file.into(),
        line,
        what: what.split_whitespace().collect::<Vec<_>>().join(" "),
        detail: detail.into(),
    }
}

fn may_open(rel: &str) -> bool {
    rel.starts_with("crates/adapter-")
        || rel.starts_with("crates/kernel/src/secrets/")
        || rel == "crates/kernel-api/src/secrets.rs"
}

fn may_hold(rel: &str) -> bool {
    may_open(rel) || rel == "crates/server/src/settings_secrets.rs"
}

fn exempt(rel: &str) -> bool {
    rel.starts_with("crates/fitness/")
        || rel.starts_with("crates/kernel/src/tests/")
        || rel.contains("/tests/")
}

fn scan(file: &str, src: &str) -> Vec<Finding> {
    let code = rust_code(src);
    let line_of = |at: usize| code[..at].matches('\n').count() + 1;
    let text = |l: usize| {
        code.lines()
            .nth(l - 1)
            .unwrap_or_default()
            .trim()
            .to_string()
    };
    let call = Regex::new(r"\bsecret_for\s*\(").unwrap();
    let def = Regex::new(r"\bfn\s+secret_for\b").unwrap();
    let held = Regex::new(r"\bSecretValue\b").unwrap();
    let mut out = vec![];
    if !may_open(file) {
        for m in call.find_iter(&code) {
            let l = line_of(m.start());
            if !def.is_match(&text(l)) {
                out.push(finding(
                    file,
                    l,
                    &text(l),
                    "only an adapter opens a tenant secret, at the moment it sends (ADR 034 decision 5)",
                ));
            }
        }
    }
    if !may_hold(file) {
        for m in held.find_iter(&code) {
            let l = line_of(m.start());
            out.push(finding(
                file,
                l,
                &text(l),
                "a SecretValue outside an adapter could reach a response, an event or a log line (ADR 034)",
            ));
        }
    }
    out.sort();
    out.dedup();
    out
}

#[test]
fn a_tenant_secret_is_opened_only_by_an_adapter() {
    let allow = AllowList::load();
    let mut found = vec![];
    let mut scanned = 0;
    for dir in ["crates", "spikes"] {
        for f in files(&root().join(dir), &["rs"]) {
            let r = rel(&f);
            if exempt(&r) {
                continue;
            }
            scanned += 1;
            found.extend(scan(&r, &read(&f)));
        }
    }
    assert!(scanned > 50, "the scan reads the Rust sources ({scanned})");
    assert_none(
        "ADR034: a tenant secret opened or held outside an adapter",
        &allow.unallowed(&found),
    );
    let stale = allow.stale(&[RULE], &found);
    assert!(
        stale.is_empty(),
        "allow.yaml entries that match nothing: {stale:#?}"
    );
}

/// Broken input: a call from the edge, a module or a contract type, and a `SecretValue` held there, are reported;
/// the definition, a comment and an adapter's call are not.
#[test]
fn a_secret_opened_outside_an_adapter_is_reported() {
    let src = "// secret_for(ctx, name) and SecretValue in a comment\n\
               pub async fn secret_for(&self) {}\n\
               let v = k.secret_for(&ctx, \"n\").await;\n\
               struct Payload { key: SecretValue }\n";
    for file in [
        "crates/server/src/api.rs",
        "crates/mod-x/src/lib.rs",
        "crates/kernel-api/src/outbox.rs",
    ] {
        let lines: Vec<usize> = scan(file, src).iter().map(|f| f.line).collect();
        assert_eq!(lines, vec![3, 4], "{file}");
    }
    assert!(scan("crates/adapter-channels/src/sms.rs", src).is_empty());
    assert!(
        scan("crates/kernel-api/src/secrets.rs", src).is_empty(),
        "the port's own file"
    );
    let edge: Vec<usize> = scan("crates/server/src/settings_secrets.rs", src)
        .iter()
        .map(|f| f.line)
        .collect();
    assert_eq!(
        edge,
        vec![3],
        "the secrets route holds a value it writes, never one it opens"
    );
}
