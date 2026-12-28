//! ADR 047, lesson check-own-1: kernel code that already holds a database connection reads and writes on it. A function
//! given a `Session` or a `TenantTx`, and a method of a type that holds a session (the unit a command's check, a write
//! check or a timer job works in), never opens another: once every other connection of the pool waits for a record the
//! first one holds, it would wait for ever, and nothing times out.
//!
//! What it sees: a call on the kernel (`self` in its own methods, `k`, `kernel`) of `open`, `begin` or any `async` method
//! that is not given a connection, as `kernel.get(..)` or `Records::get(kernel, ..)`, and `settings::*(kernel, ..)`.
//! What it does not: a function that opens its own session and then calls one of these, a kernel under another name,
//! and a method that shares its name with one that is given a connection or that waits for nothing,
//! or of one that may be given one and here is not (`None`).
use std::collections::BTreeSet;

use fitness::*;
use quote::ToTokens;
use syn::visit::Visit;

const RULE: &str = "check-own-1";

fn names(t: &syn::Type) -> BTreeSet<String> {
    let named = t.to_token_stream().to_string();
    let words = named.split(|c: char| !c.is_alphanumeric() && c != '_');
    words.map(String::from).collect()
}

fn takes(sig: &syn::Signature) -> impl Iterator<Item = BTreeSet<String>> {
    sig.inputs.iter().filter_map(|a| match a {
        syn::FnArg::Typed(t) => Some(names(&t.ty)),
        syn::FnArg::Receiver(_) => None,
    })
}

/// The types that are or have an open connection, the functions that are given one (or, in the kernel, wait for
/// nothing), and the kernel's own methods that are not and may wait (`async`): its records, settings and files ports
/// among them.
struct Known {
    holders: BTreeSet<String>,
    given: BTreeSet<String>,
    waits: BTreeSet<String>,
}

impl Known {
    fn holds(&self, n: &BTreeSet<String>) -> bool {
        !self.holders.is_disjoint(n)
    }
    /// One it may be given (`Option`) counts for who calls it, not for the function: it opens its own when it has none.
    fn has_one(&self, sig: &syn::Signature) -> bool {
        takes(sig).any(|n| self.holds(&n) && !n.contains("Option"))
    }
}

/// Collects the types that have a field of one of `holders`.
struct Holders(BTreeSet<String>);

impl<'a> Visit<'a> for Holders {
    fn visit_item_struct(&mut self, i: &'a syn::ItemStruct) {
        if i.fields.iter().any(|f| !self.0.is_disjoint(&names(&f.ty))) {
            self.0.insert(i.ident.to_string());
        }
    }
}

impl<'a> Visit<'a> for Known {
    fn visit_signature(&mut self, s: &'a syn::Signature) {
        if takes(s).any(|n| self.holds(&n)) {
            self.given.insert(s.ident.to_string());
        }
    }
    fn visit_item_impl(&mut self, i: &'a syn::ItemImpl) {
        if names(&i.self_ty) == BTreeSet::from(["Kernel".to_string()]) {
            let fns = i.items.iter().filter_map(|x| match x {
                syn::ImplItem::Fn(f) => Some(&f.sig),
                _ => None,
            });
            for s in fns {
                let to = if s.asyncness.is_some() {
                    &mut self.waits
                } else {
                    &mut self.given
                };
                to.insert(s.ident.to_string());
            }
        }
        syn::visit::visit_item_impl(self, i);
    }
}

struct Calls<'k> {
    known: &'k Known,
    /// Inside a function that has a connection.
    inside: bool,
    /// Inside the methods of a type that holds one.
    holder: bool,
    found: Vec<String>,
}

impl<'a> Visit<'a> for Calls<'_> {
    fn visit_item_mod(&mut self, m: &'a syn::ItemMod) {
        if m.ident != "tests" {
            syn::visit::visit_item_mod(self, m);
        }
    }
    fn visit_item_impl(&mut self, i: &'a syn::ItemImpl) {
        let of = match &*i.self_ty {
            syn::Type::Path(p) => p.path.segments.last().map(|s| s.ident.to_string()),
            _ => None,
        };
        let before = self.holder;
        self.holder = of.is_some_and(|n| self.known.holders.contains(&n));
        syn::visit::visit_item_impl(self, i);
        self.holder = before;
    }
    fn visit_impl_item_fn(&mut self, f: &'a syn::ImplItemFn) {
        let before = self.inside;
        self.inside = self.holder || self.known.has_one(&f.sig);
        syn::visit::visit_impl_item_fn(self, f);
        self.inside = before;
    }
    fn visit_item_fn(&mut self, f: &'a syn::ItemFn) {
        let before = self.inside;
        self.inside = self.known.has_one(&f.sig);
        syn::visit::visit_item_fn(self, f);
        self.inside = before;
    }
    fn visit_expr_method_call(&mut self, c: &'a syn::ExprMethodCall) {
        self.call(&c.method.to_string(), &c.receiver);
        syn::visit::visit_expr_method_call(self, c);
    }
    fn visit_expr_call(&mut self, c: &'a syn::ExprCall) {
        if let (syn::Expr::Path(p), Some(first)) = (&*c.func, c.args.first()) {
            let path: Vec<String> = p
                .path
                .segments
                .iter()
                .map(|s| s.ident.to_string())
                .collect();
            // `Settings::setting_for(kernel, ..)`, and the typed reads of `kernel_api::settings` given the kernel.
            if path.iter().any(|s| s == "settings") {
                self.on_kernel(first, path.join("::"));
            } else if path.len() > 1 {
                self.call(&path[path.len() - 1], first);
            }
        }
        syn::visit::visit_expr_call(self, c);
    }
}

impl Calls<'_> {
    fn call(&mut self, name: &str, on: &syn::Expr) {
        let opens = matches!(name, "open" | "begin")
            || (self.known.waits.contains(name) && !self.known.given.contains(name));
        if opens {
            self.on_kernel(on, name.to_string());
        }
    }
    /// `self` is the kernel in its own methods; in a unit's it is the unit.
    fn on_kernel(&mut self, on: &syn::Expr, name: String) {
        let on = on.to_token_stream().to_string();
        let on = on.rsplit([' ', '.', '&']).next().unwrap_or_default();
        if self.inside && (matches!(on, "k" | "kernel") || (on == "self" && !self.holder)) {
            self.found.push(name);
        }
    }
}

fn scan(sources: &[(String, String)]) -> Vec<Finding> {
    let parsed: Vec<(&String, syn::File)> = sources
        .iter()
        .map(|(f, s)| (f, syn::parse_file(s).unwrap_or_else(|e| panic!("{f}: {e}"))))
        .collect();
    let mut holders = Holders(BTreeSet::from(["Session".into(), "TenantTx".into()]));
    for (_, f) in &parsed {
        holders.visit_file(f);
    }
    let mut known = Known {
        holders: holders.0,
        given: BTreeSet::new(),
        waits: BTreeSet::new(),
    };
    for (_, f) in &parsed {
        known.visit_file(f);
    }
    let mut out = vec![];
    for (file, f) in &parsed {
        let mut c = Calls {
            known: &known,
            inside: false,
            holder: false,
            found: vec![],
        };
        c.visit_file(f);
        out.extend(c.found.into_iter().map(|name| Finding {
            rule: RULE.into(),
            file: file.to_string(),
            line: 0,
            what: format!("{name}()"),
            detail: "opens a second connection while it holds one: read on the session or transaction it has".into(),
        }));
    }
    out
}

#[test]
fn kernel_code_that_holds_a_connection_opens_no_other() {
    let sources: Vec<(String, String)> = files(&root().join("crates/kernel/src"), &["rs"])
        .iter()
        .map(|f| (rel(f), read(f)))
        .filter(|(f, _)| {
            !f.contains("/tests/") && !f.ends_with("/tests.rs") && !f.contains("testkit")
        })
        .collect();
    assert!(
        sources.len() > 50,
        "the scan reads the kernel ({})",
        sources.len()
    );
    let allow = AllowList::load();
    let found = scan(&sources);
    assert_none(
        "ONE CONNECTION: kernel code opens a second connection while it holds one",
        &allow.unallowed(&found),
    );
    let stale = allow.stale(&[RULE], &found);
    assert!(
        stale.is_empty(),
        "allow.yaml entries that match nothing: {stale:#?}"
    );
}

/// Broken input: each way to hold a connection and ask for another is reported; asking on the one held is not.
#[test]
fn a_second_connection_is_reported() {
    let of = |body: &str| scan(&[("crates/kernel/src/x.rs".into(), body.into())]).len();
    let unit = "struct Unit<'a> { kernel: &'a Kernel, session: &'a Session }\n";
    assert_eq!(
        of(
            "impl Kernel { async fn k_setting(&self) {} async fn a(&self, s: &Session) { self.k_setting(c, K).await; } }"
        ),
        1
    );
    assert_eq!(
        of("impl Kernel { async fn a(&self, tx: &TenantTx) { self.begin(t, false).await; } }"),
        1
    );
    assert_eq!(
        of("async fn a(k: &Kernel, s: &Session) { k.open(c, true).await; }"),
        1
    );
    assert_eq!(
        of(&format!(
            "{unit}impl Kernel {{ async fn k_setting(&self) {{}} }} impl Y for Unit<'_> {{ async fn b(&self) {{ self.kernel.k_setting(c, K).await; }} }}"
        )),
        1
    );
    assert_eq!(
        of(
            "impl Kernel { async fn k_log(&self, s: &Session) {} async fn a(&self, s: &Session) { self.k_log(s).await; } }"
        ),
        0
    );
    assert_eq!(
        of("impl Kernel { async fn a(&self, c: &RequestCtx) { self.open(c, true).await; } }"),
        0
    );
    assert_eq!(of("fn a(keys: &Keys, tx: &TenantTx) { keys.open(t); }"), 0);
    let maybe = "impl Kernel { async fn k_read(&self, on: Option<&Session>) { self.open(c, false).await; } ";
    assert_eq!(
        of(&format!("{maybe} }}")),
        0,
        "given none, it opens its own"
    );
    assert_eq!(
        of(&format!(
            "{maybe} async fn a(&self, s: &Session) {{ self.k_read(Some(s)).await; }} }}"
        )),
        0
    );
    let kernel = "impl Settings for Kernel { async fn setting_for(&self, c: &RequestCtx) {} } ";
    for (call, n) in [
        ("self.kernel.setting_for(c).await", 1),
        ("Settings::setting_for(self.kernel, c).await", 1),
        ("settings::int(self.kernel, c, K).await", 1),
        ("self.setting_for(c).await", 0),
    ] {
        let body =
            format!("{kernel}{unit}impl X for Unit<'_> {{ async fn b(&self) {{ {call}; }} }}");
        assert_eq!(of(&body), n, "{call}");
    }
}
