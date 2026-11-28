//! The two files every kernel or manifest branch used to edit stay wiring only (finding C115): module
//! declarations, `use` and re-exports, plus the `Kernel` struct, whose private fields every kernel module reads.
//! New logic goes in a feature module, so parallel branches stop conflicting in one file.
use fitness::*;

/// The hotspot files and the items each may still define (a line starting with one of these, trimmed).
const HOTSPOTS: [(&str, &[&str]); 2] = [
    ("crates/kernel/src/lib.rs", &["pub struct Kernel {"]),
    ("crates/manifest/src/model.rs", &[]),
];

/// An item definition that is not wiring, after any visibility (`pub`, `pub(crate)`, `pub(super)`, `pub(in ...)`)
/// and qualifiers (`async`, `const`, `unsafe`, `extern "C"`, `default`): functions, impls, types, traits,
/// constants, statics, type aliases, macros, extern blocks or crates, and inline modules (`mod x {`; `mod x;` is
/// wiring).
fn item() -> regex::Regex {
    regex::Regex::new(
        r#"^(?:pub(?:\s*\([^)]*\))?\s+)?(?:(?:async|const|unsafe|default|extern(?:\s+"[^"]*")?)\s+)*(?:fn|impl|struct|enum|union|trait|const|static|type|macro_rules!|extern|mod\s+\w+\s*\{)(?:\b|\s|<|!|\{|$)"#,
    )
    .expect("item pattern")
}

fn definitions(file: &str, text: &str, allowed: &[&str]) -> Vec<Finding> {
    let item = item();
    text.lines()
        .enumerate()
        .filter_map(|(i, l)| {
            let t = l.trim_start();
            (item.is_match(t) && !allowed.iter().any(|a| t.starts_with(a))).then(|| Finding {
                rule: "C115".into(),
                file: file.into(),
                line: i + 1,
                what: t.to_string(),
                detail: "a hotspot file holds wiring only: put this in a feature module".into(),
            })
        })
        .collect()
}

#[test]
fn hotspot_files_hold_wiring_only() {
    let mut found = vec![];
    for (file, allowed) in HOTSPOTS {
        found.extend(definitions(file, &read(&root().join(file)), allowed));
    }
    assert_none("C115: logic in a hotspot file", &found);
}

/// Broken input: every item kind is reported, whatever its visibility or qualifiers; wiring (`mod x;`, `use`,
/// re-exports with any visibility), comments, attributes and the allowed struct are not.
#[test]
fn logic_in_a_hotspot_file_is_reported() {
    let wiring = "//! docs mention fn, impl, static and type\nmod records;\npub(crate) mod hidden;\n\
                  pub use records::text_of;\npub(crate) use records::Session;\n#[cfg(test)]\n\
                  pub struct Kernel {\n    x: u32,\n    /// a type of thing\n}\n// static data lives elsewhere\n";
    let logic = [
        "const LIMIT: u32 = 3;",
        "impl Kernel {",
        "    pub(crate) async fn list(&self) {}",
        "pub(super) fn sneaky() {}",
        "pub(in crate::x) fn deep() {}",
        "pub (crate) fn spaced() {}",
        "static COUNT: u32 = 3;",
        "pub static mut LIVE: u32 = 0;",
        "type Alias = u32;",
        "pub(crate) type Json = u32;",
        "union Bits { a: u32 }",
        "unsafe fn raw() {}",
        "pub const fn make() -> u32 { 1 }",
        "unsafe impl Send for Kernel {}",
        "impl<T> From<T> for Kernel {}",
        "extern \"C\" fn ffi() {}",
        "extern \"C\" {",
        "extern crate alloc;",
        "mod inline {",
        "pub(crate) mod inline2 { }",
        "macro_rules! m { () => {} }",
        "pub trait Port {}",
        "pub(crate) enum E {}",
        "struct Other;",
    ];
    let text = format!("{wiring}{}\n", logic.join("\n"));
    let first = wiring.lines().count() + 1;
    let found: Vec<usize> = definitions("lib.rs", &text, &["pub struct Kernel {"])
        .iter()
        .map(|f| f.line)
        .collect();
    let expected: Vec<usize> = (first..first + logic.len()).collect();
    assert_eq!(
        found, expected,
        "every logic line and only those must be reported"
    );
}
