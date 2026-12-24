//! ADR 037 decision 2: the `kernel_api::connections::Connections` port is for adapters only. It is named by
//! adapters (`crates/adapter-*`), by the port's own file (`crates/kernel-api/src/connections.rs`) and by the
//! connection store that implements it (`crates/kernel/src/connections/`), never by the edge or a module: a report
//! moves a connection's state, so only the code that sends may make one. Tests are exempt.
use fitness::*;
use regex::Regex;

const RULE: &str = "ADR037";

fn may_use(rel: &str) -> bool {
    rel.starts_with("crates/adapter-")
        || rel.starts_with("crates/kernel/src/connections/")
        || rel == "crates/kernel-api/src/connections.rs"
}

fn exempt(rel: &str) -> bool {
    rel.starts_with("crates/fitness/")
        || rel.starts_with("crates/kernel/src/tests/")
        || rel.contains("/tests/")
}

fn scan(file: &str, src: &str) -> Vec<Finding> {
    if may_use(file) {
        return vec![];
    }
    let code = rust_code(src);
    let port = Regex::new(r"\bConnections\b").unwrap();
    let mut out: Vec<Finding> = port
        .find_iter(&code)
        .map(|m| {
            let l = code[..m.start()].matches('\n').count() + 1;
            let text = code.lines().nth(l - 1).unwrap_or_default();
            Finding {
                rule: RULE.into(),
                file: file.into(),
                line: l,
                what: text.split_whitespace().collect::<Vec<_>>().join(" "),
                detail: "only an adapter uses the connections port (ADR 037 decision 2)".into(),
            }
        })
        .collect();
    out.sort();
    out.dedup();
    out
}

#[test]
fn only_adapters_use_the_connections_port() {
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
        "ADR037: the connections port used outside an adapter",
        &allow.unallowed(&found),
    );
    let stale = allow.stale(&[RULE], &found);
    assert!(
        stale.is_empty(),
        "allow.yaml entries that match nothing: {stale:#?}"
    );
}

/// Broken input: the port named by the edge or a module is reported; a comment, an adapter and the store are not.
#[test]
fn the_connections_port_outside_an_adapter_is_reported() {
    let src = "// Connections in a comment\n\
               use kernel_api::connections::Connections;\n\
               Connections::report(k, &ctx, \"email\", 2, o).await;\n";
    for file in ["crates/server/src/api.rs", "crates/mod-x/src/lib.rs"] {
        let lines: Vec<usize> = scan(file, src).iter().map(|f| f.line).collect();
        assert_eq!(
            lines,
            vec![2, 3],
            "PORT USED OUTSIDE AN ADAPTER NOT REPORTED: {file}"
        );
    }
    assert!(scan("crates/adapter-channels/src/smtp.rs", src).is_empty());
    assert!(scan("crates/kernel/src/connections/store.rs", src).is_empty());
}
