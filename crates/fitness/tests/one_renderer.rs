//! GR5 / M15: one residual renderer. A Cedar residual (`kernel::access::Cond`) is written as SQL only by the
//! kernel's renderer (`crates/kernel/src/access`); every other query goes through `Residual::to_sql` with an
//! `SqlTarget`. Code elsewhere that takes a residual apart is a second translator in the making, so it is reported
//! (finding C125): a variant (`Cond::Cmp`), and any way of naming `Cond` that hides the variants
//! from that scan (an import of `Cond`, an alias, a glob over `kernel::access`, a type alias). Kernel tests may
//! inspect shapes. A type-only use outside the kernel needs an `allow.yaml` entry under this rule, with a reason.
use fitness::*;
use regex::Regex;

const RULE: &str = "C125";

fn finding(file: &str, line: usize, what: &str, detail: &str) -> Finding {
    Finding {
        rule: RULE.into(),
        file: file.into(),
        line,
        what: what.split_whitespace().collect::<Vec<_>>().join(" "),
        detail: detail.into(),
    }
}

fn scan(file: &str, src: &str) -> Vec<Finding> {
    let code = rust_code(src);
    let line_of = |at: usize| code[..at].matches('\n').count() + 1;
    let variant =
        Regex::new(r"\bCond::(And|Or|Not|Cmp|Has|InTree|AnyOf|If|Fixed|Applies)\b").unwrap();
    let use_stmt = Regex::new(r"\buse\s+[^;]*;").unwrap();
    let type_alias = Regex::new(r"\btype\s+\w+[^=;]*=[^;]*\bCond\b[^;]*;").unwrap();
    let names_cond = Regex::new(r"\bCond\b").unwrap();
    let access_glob = Regex::new(r"\baccess::(\*|\{[^}]*\*)").unwrap();
    let mut out = vec![];
    for m in variant.find_iter(&code) {
        let l = line_of(m.start());
        let text = code.lines().nth(l - 1).unwrap_or_default();
        out.push(finding(
            file,
            l,
            text.trim(),
            "render residuals with kernel::access::Residual::to_sql, not by matching on Cond",
        ));
    }
    for m in use_stmt.find_iter(&code) {
        let u = m.as_str();
        if names_cond.is_match(u) || access_glob.is_match(u) {
            out.push(finding(
                file,
                line_of(m.start()),
                u,
                "imports the residual's condition tree (or all of kernel::access): pass a Residual and render it",
            ));
        }
    }
    for m in type_alias.find_iter(&code) {
        out.push(finding(
            file,
            line_of(m.start()),
            m.as_str(),
            "a type alias for Cond hides its variants from this scan",
        ));
    }
    out.sort();
    out.dedup();
    out
}

fn exempt(rel: &str) -> bool {
    [
        "crates/kernel/src/access/",
        "crates/kernel/src/tests/",
        "crates/fitness/",
    ]
    .iter()
    .any(|p| rel.starts_with(p))
}

#[test]
fn residuals_are_rendered_by_the_kernel_only() {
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
        "C125: a residual taken apart outside the kernel",
        &allow.unallowed(&found),
    );
    let stale = allow.stale(&[RULE], &found);
    assert!(
        stale.is_empty(),
        "allow.yaml entries that match nothing: {stale:#?}"
    );
}

/// Broken input: variants, every way of naming `Cond` (plain, aliased, grouped, a glob over the module or over the
/// variants, a type alias, a multi-line import) are reported; comments, `Residual` and the public renderer are not.
#[test]
fn a_second_translator_is_reported() {
    let src = r#"// Cond::Cmp and use kernel::access::Cond; in a comment
use kernel::access::{Residual, SqlTarget};
use kernel::access::Cond as C;
use kernel::access::{
    Cond,
    Residual as R,
};
use kernel::access::*;
use kernel::access::{SqlTarget as T, *};
use kernel::access::Cond::*;
type K = kernel::access::Cond;
fn f(r: &Residual, t: &SqlTarget) -> String {
    match c {
        kernel::access::Cond::InTree { attr, .. } => attr.column.to_string(),
        _ => r.to_sql(t).unwrap().sql,
    }
}
"#;
    let lines: Vec<usize> = scan("x.rs", src).iter().map(|f| f.line).collect();
    assert_eq!(lines, vec![3, 4, 8, 9, 10, 11, 14]);
}

/// A type-only use is accepted only through an allow-list entry for this rule, which covers that import alone.
#[test]
fn an_allowed_import_covers_only_itself() {
    let src = "use kernel::access::{Cond, Residual};\nuse kernel::access::Cond as C;\n";
    let found = scan("spikes/x/src/a.rs", src);
    let allow = AllowList::from_yaml(
        serde_yaml_ng::from_str(
            "allow:\n  - { rule: C125, file: spikes/x/src/a.rs, what: \"use kernel::access::{Cond, Residual};\", reason: \"type-only use in a signature\" }\n",
        )
        .unwrap(),
    );
    let left: Vec<usize> = allow.unallowed(&found).iter().map(|f| f.line).collect();
    assert_eq!(left, vec![2]);
}
