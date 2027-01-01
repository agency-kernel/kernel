//! Contract v1 (`docs/contract-v1.md`): the shapes modules, packs and clients build against, frozen as text so a
//! change shows up as a diff and fails CI until the contract version is bumped.
//!
//! The Rust surface is read from the sources with `syn`, not from compiled types, so nothing in the frozen crates
//! has to change for it. Per file, an item is part of the contract when it is `pub` (outside `#[cfg(test)]`) or
//! derives serde's `Deserialize` / `Serialize` (a file format, whatever its visibility). Docs, comments, function
//! bodies and the private fields of non-serde structs are left out, so only a change of shape counts: a field, a
//! variant, a signature, a serde attribute, a constant's value. Trait impls are left out (blanket port impls,
//! `Display`); inherent impls give their `pub` functions' signatures and `pub` constants.
use std::collections::BTreeMap;
use std::path::Path;

use proc_macro2::{TokenStream, TokenTree};
use quote::{ToTokens, quote};

/// The Rust files whose items make up the surface, relative to the repository root.
pub const RUST_FILES: [&str; 14] = [
    // Ports, ids, request context, values, list query, reasons, errors, writes, capabilities, timers, messaging.
    "crates/kernel-api/src/lib.rs",
    // Manifest model: blueprint format and the in-memory manifest modules read.
    "crates/manifest/src/lib.rs",
    "crates/manifest/src/model/blueprint.rs",
    "crates/manifest/src/model/cascade.rs",
    "crates/manifest/src/model/variants.rs",
    "crates/manifest/src/model/automations.rs",
    "crates/manifest/src/model/messaging.rs",
    "crates/manifest/src/model/config.rs",
    "crates/manifest/src/model/files.rs",
    "crates/manifest/src/read_model.rs",
    // Module wiring: module manifest, dependency resolution, the kernel's per-tenant switch.
    "crates/manifest/src/modules.rs",
    "crates/kernel/src/modules.rs",
    // Job and automation runner a host drives.
    "crates/kernel/src/automations/mod.rs",
    "crates/kernel/src/automations/run.rs",
];

/// Removes every `#[doc = "..."]` (doc comments) from a token stream, at any depth.
fn strip_docs(ts: TokenStream) -> TokenStream {
    let mut out = vec![];
    let mut it = ts.into_iter().peekable();
    while let Some(t) = it.next() {
        match &t {
            TokenTree::Punct(p) if p.as_char() == '#' => {
                // `#` then `!`? then `[doc ...]`.
                let inner = matches!(it.peek(), Some(TokenTree::Punct(q)) if q.as_char() == '!');
                let mut look = it.clone();
                if inner {
                    look.next();
                }
                if let Some(TokenTree::Group(g)) = look.next()
                    && g.delimiter() == proc_macro2::Delimiter::Bracket
                    && matches!(g.stream().into_iter().next(), Some(TokenTree::Ident(i)) if i == "doc")
                {
                    if inner {
                        it.next();
                    }
                    it.next();
                    continue;
                }
                out.push(t);
            }
            TokenTree::Group(g) => {
                let mut ng = proc_macro2::Group::new(g.delimiter(), strip_docs(g.stream()));
                ng.set_span(g.span());
                out.push(TokenTree::Group(ng));
            }
            _ => out.push(t),
        }
    }
    out.into_iter().collect()
}

fn text(t: impl ToTokens) -> String {
    strip_docs(t.to_token_stream()).to_string()
}

fn is_pub(v: &syn::Visibility) -> bool {
    matches!(v, syn::Visibility::Public(_))
}

fn is_test(attrs: &[syn::Attribute]) -> bool {
    attrs
        .iter()
        .any(|a| a.path().is_ident("cfg") && a.meta.to_token_stream().to_string().contains("test"))
}

/// Derives serde (de)serialisation: its shape is a file or wire format.
fn is_serde(attrs: &[syn::Attribute]) -> bool {
    attrs.iter().any(|a| {
        a.path().is_ident("derive") && {
            let t = a.meta.to_token_stream().to_string();
            t.contains("Deserialize") || t.contains("Serialize")
        }
    })
}

fn keep_pub_fields(fields: &mut syn::Fields) {
    if let syn::Fields::Named(n) = fields {
        n.named = std::mem::take(&mut n.named)
            .into_iter()
            .filter(|f| is_pub(&f.vis))
            .collect();
    }
}

/// The contract items of one source file: item path → normalised tokens.
pub fn items(src: &str) -> Result<BTreeMap<String, String>, String> {
    let file = syn::parse_file(src).map_err(|e| e.to_string())?;
    let mut out = BTreeMap::new();
    walk(&file.items, "", &mut out);
    Ok(out)
}

fn walk(items: &[syn::Item], prefix: &str, out: &mut BTreeMap<String, String>) {
    use syn::Item;
    fn put_in(out: &mut BTreeMap<String, String>, prefix: &str, name: String, tokens: String) {
        out.insert(format!("{prefix}{name}"), tokens);
    }
    for it in items {
        match it {
            Item::Struct(s) if !is_test(&s.attrs) && (is_pub(&s.vis) || is_serde(&s.attrs)) => {
                let mut s = s.clone();
                if !is_serde(&s.attrs) {
                    keep_pub_fields(&mut s.fields);
                }
                put_in(out, prefix, s.ident.to_string(), text(&s));
            }
            Item::Enum(e) if !is_test(&e.attrs) && (is_pub(&e.vis) || is_serde(&e.attrs)) => {
                put_in(out, prefix, e.ident.to_string(), text(e));
            }
            Item::Const(c) if is_pub(&c.vis) && !is_test(&c.attrs) => {
                put_in(out, prefix, c.ident.to_string(), text(c))
            }
            Item::Static(c) if is_pub(&c.vis) && !is_test(&c.attrs) => {
                put_in(out, prefix, c.ident.to_string(), text(c))
            }
            Item::Type(t) if is_pub(&t.vis) && !is_test(&t.attrs) => {
                put_in(out, prefix, t.ident.to_string(), text(t))
            }
            Item::Use(u) if is_pub(&u.vis) && !is_test(&u.attrs) => {
                let t = text(&u.tree);
                put_in(out, prefix, format!("use {t}"), text(u));
            }
            Item::Fn(f) if is_pub(&f.vis) && !is_test(&f.attrs) => {
                let sig = &f.sig;
                put_in(
                    out,
                    prefix,
                    f.sig.ident.to_string(),
                    text(quote!(pub #sig;)),
                );
            }
            Item::Trait(t) if is_pub(&t.vis) && !is_test(&t.attrs) => {
                let mut t = t.clone();
                for ti in &mut t.items {
                    if let syn::TraitItem::Fn(f) = ti {
                        f.default = None;
                        f.semi_token = Some(Default::default());
                    }
                }
                put_in(out, prefix, t.ident.to_string(), text(&t));
            }
            Item::Mod(m) if is_pub(&m.vis) && !is_test(&m.attrs) => match &m.content {
                Some((_, inner)) => {
                    let mut sub = BTreeMap::new();
                    walk(inner, &format!("{prefix}{}::", m.ident), &mut sub);
                    out.extend(sub);
                }
                None => put_in(
                    out,
                    prefix,
                    format!("mod {}", m.ident),
                    text(quote!(pub mod #m;)),
                ),
            },
            Item::Impl(i) if i.trait_.is_none() && !is_test(&i.attrs) => {
                let ty = text(&i.self_ty);
                let generics = text(&i.generics);
                for ii in &i.items {
                    match ii {
                        syn::ImplItem::Fn(f) if is_pub(&f.vis) && !is_test(&f.attrs) => {
                            let sig = &f.sig;
                            out.insert(
                                format!("{prefix}impl {ty}::{}", f.sig.ident),
                                format!("impl {generics} {ty} {{ {} }}", text(quote!(pub #sig;))),
                            );
                        }
                        syn::ImplItem::Const(c) if is_pub(&c.vis) => {
                            out.insert(format!("{prefix}impl {ty}::{}", c.ident), text(c));
                        }
                        _ => {}
                    }
                }
            }
            _ => {}
        }
    }
}

/// The format strings the manifest loader accepts (`format != "<name>/<n>"` in its sources).
pub fn formats(srcs: &[&str]) -> Vec<String> {
    let re = regex::Regex::new(r#"format != "([a-z-]+/[0-9]+)""#).expect("regex");
    let mut v: Vec<String> = srcs
        .iter()
        .flat_map(|s| re.captures_iter(s).map(|c| c[1].to_string()))
        .collect();
    v.sort();
    v.dedup();
    v
}

/// One YAML mapping as `key=value` pairs, keys sorted, leaving out `skip`.
fn pairs(m: &serde_yaml_ng::Value, skip: &[&str]) -> String {
    let mut v: Vec<String> = m
        .as_mapping()
        .into_iter()
        .flatten()
        .filter_map(|(k, v)| {
            let k = k.as_str()?;
            if skip.contains(&k) {
                return None;
            }
            let v = match v {
                serde_yaml_ng::Value::String(s) => s.clone(),
                other => serde_json::to_string(other).unwrap_or_default(),
            };
            Some(format!("{k}={v}"))
        })
        .collect();
    v.sort();
    v.join(" ")
}

/// The routes a client calls (`crates/server/routes.yaml`, lists `routes`, `generic_api`, `kernel` and `guest`, a guest's
/// join without an account; the test API is not part of the contract), one sorted line each: method, path, then action, command, entity, kind, preview. Probe
/// bodies are test data and left out.
pub fn routes(routes_yaml: &str) -> Result<Vec<String>, String> {
    let y: serde_yaml_ng::Value =
        serde_yaml_ng::from_str(routes_yaml).map_err(|e| e.to_string())?;
    let mut out = vec![];
    for list in ["routes", "generic_api", "kernel", "guest"] {
        for r in y[list].as_sequence().into_iter().flatten() {
            let (Some(m), Some(p)) = (r["method"].as_str(), r["path"].as_str()) else {
                return Err(format!(
                    "routes.yaml {list}: a route without method or path"
                ));
            };
            out.push(format!(
                "{m} {p} {}",
                pairs(r, &["method", "path", "probe_body", "probe_bodies"])
            ));
        }
    }
    out.sort();
    Ok(out)
}

/// The declared reason codes (`packs/core/reasons.yaml`), one sorted line each: code, status, params, retryable.
pub fn reasons(reasons_yaml: &str) -> Result<Vec<String>, String> {
    let y: serde_yaml_ng::Value =
        serde_yaml_ng::from_str(reasons_yaml).map_err(|e| e.to_string())?;
    let mut out = vec![];
    for r in y["reasons"].as_sequence().into_iter().flatten() {
        let c = r["code"]
            .as_str()
            .ok_or_else(|| "reasons.yaml: a reason without code".to_string())?;
        out.push(format!("{c} {}", pairs(r, &["code"])));
    }
    out.sort();
    Ok(out)
}

/// The YAML registries frozen with the Rust surface: the route registry and the reason codes.
pub struct Registries<'a> {
    pub routes_yaml: &'a str,
    pub reasons_yaml: &'a str,
    /// Each `packs/core/reasons.d/*.yaml` (`manifest` `pack_folders`): its codes join those of `reasons_yaml`.
    pub reasons_d: Vec<&'a str>,
}

/// The whole surface as text: one section per Rust file, then the wire names, the accepted file formats, the
/// routes and the reason codes. `sources` maps each of [`RUST_FILES`] to its text; `manifest_sources` are every
/// manifest source (formats).
pub fn surface(
    sources: &BTreeMap<String, String>,
    manifest_sources: &[&str],
    wire: &[String],
    reg: &Registries<'_>,
) -> Result<String, String> {
    let mut out = String::from(
        "# Contract surface, generated by crates/fitness/tests/contract.rs (CONTRACT_BLESS=1). Never edit a frozen\n\
         # version: a change of shape is a new version (docs/contract-v1.md, \"Versioning\").\n",
    );
    for f in RUST_FILES {
        let src = sources.get(f).ok_or_else(|| format!("{f}: missing"))?;
        out.push_str(&format!("\n## rust {f}\n"));
        for (k, v) in items(src).map_err(|e| format!("{f}: {e}"))? {
            out.push_str(&format!("{k}: {v}\n"));
        }
    }
    out.push_str("\n## wire names\n");
    for w in wire {
        out.push_str(w);
        out.push('\n');
    }
    out.push_str("\n## manifest formats\n");
    for f in formats(manifest_sources) {
        out.push_str(&f);
        out.push('\n');
    }
    out.push_str("\n## routes (crates/server/routes.yaml)\n");
    for r in routes(reg.routes_yaml)? {
        out.push_str(&r);
        out.push('\n');
    }
    out.push_str("\n## reason codes (packs/core/reasons.yaml)\n");
    let mut all = reasons(reg.reasons_yaml)?;
    for f in &reg.reasons_d {
        all.extend(reasons(f)?);
    }
    all.sort();
    for r in all {
        out.push_str(&r);
        out.push('\n');
    }
    Ok(out)
}

/// FNV-1a, 64 bits: a digest of a frozen file (not a security boundary, a tripwire for edits in place).
pub fn digest(text: &str) -> String {
    let mut h: u64 = 0xcbf2_9ce4_8422_2325;
    for b in text.as_bytes() {
        h ^= u64::from(*b);
        h = h.wrapping_mul(0x0100_0000_01b3);
    }
    format!("fnv64:{h:016x}")
}

/// Lines only in `frozen` (`-`) and only in `current` (`+`), in order: what changed, for the failure message.
pub fn diff(frozen: &str, current: &str) -> Vec<String> {
    let a: std::collections::BTreeSet<&str> = frozen.lines().collect();
    let b: std::collections::BTreeSet<&str> = current.lines().collect();
    let mut out: Vec<String> = frozen
        .lines()
        .filter(|l| !b.contains(l))
        .map(|l| format!("- {l}"))
        .collect();
    out.extend(
        current
            .lines()
            .filter(|l| !a.contains(l))
            .map(|l| format!("+ {l}")),
    );
    out
}

/// One frozen version (`contracts/frozen.yaml`): its number and the digest of each of its files.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Frozen {
    pub version: u64,
    pub files: BTreeMap<String, String>,
}

/// Reads `contracts/frozen.yaml` and checks it: versions 1, 2, ... in order, each file of each version present
/// under `contracts/v<n>/` with its recorded digest (a frozen file edited in place fails here).
pub fn frozen(root: &Path) -> Result<Vec<Frozen>, Vec<String>> {
    let y = crate::yaml(&root.join("contracts/frozen.yaml"));
    let mut errs = vec![];
    let mut out = vec![];
    if y["format"].as_str() != Some("contracts/1") {
        errs.push("contracts/frozen.yaml: format must be contracts/1".to_string());
    }
    for (i, v) in y["versions"]
        .as_sequence()
        .into_iter()
        .flatten()
        .enumerate()
    {
        let n = v["version"].as_u64().unwrap_or(0);
        if n != i as u64 + 1 {
            errs.push(format!(
                "contracts/frozen.yaml: version {n} at position {}",
                i + 1
            ));
        }
        let mut files = BTreeMap::new();
        for (f, d) in v["files"].as_mapping().into_iter().flatten() {
            let (Some(f), Some(d)) = (f.as_str(), d.as_str()) else {
                errs.push(format!(
                    "contracts/frozen.yaml: version {n}: bad file entry"
                ));
                continue;
            };
            let p = root.join(format!("contracts/v{n}/{f}"));
            match std::fs::read_to_string(&p) {
                Ok(t) if digest(&t) == d => {}
                Ok(t) => errs.push(format!(
                    "contracts/v{n}/{f} was edited after it was frozen (digest {} instead of {d}): restore it and \
                     put the change in a new version",
                    digest(&t)
                )),
                Err(e) => errs.push(format!("contracts/v{n}/{f}: {e}")),
            }
            files.insert(f.to_string(), d.to_string());
        }
        out.push(Frozen { version: n, files });
    }
    if out.is_empty() {
        errs.push("contracts/frozen.yaml: no version".to_string());
    }
    if errs.is_empty() { Ok(out) } else { Err(errs) }
}

/// The version a branch adds (lane P1): `contracts/vnext/` and `docs/contract-vnext.md`, never a row of
/// `contracts/frozen.yaml`. The merge queue gives it its number when the branch lands (main's newest + 1) and freezes
/// it (tools/merge-queue/renumber.py), so a branch never renumbers; main never has one.
pub const NEXT: &str = "vnext";

/// Frozen versions never change against the commit a change lands on (like GO2 for migrations): `changed` is
/// `git diff --name-status --diff-filter=MDR <base> -- contracts/` (status, path), `base_frozen` the base's
/// `contracts/frozen.yaml`, `frozen` this tree's. No frozen file of the base is modified, deleted or renamed
/// (`contracts/vnext/` is not frozen), and the base's rows are the first rows here, unchanged.
pub fn base_problems(changed: &str, base_frozen: &str, frozen: &str) -> Vec<String> {
    let mut problems: Vec<String> = changed
        .lines()
        .filter(|l| !l.trim().is_empty())
        .filter_map(|l| {
            let path = l.split('\t').next_back()?;
            let version = path.strip_prefix("contracts/v")?.split('/').next()?;
            version.bytes().all(|b| b.is_ascii_digit()).then(|| {
                format!("{path}: frozen on the base, changed here: a frozen version never changes")
            })
        })
        .collect();
    let rows = |s: &str| -> String {
        s.split_once("versions:")
            .map(|(_, r)| r.trim_end().to_string())
            .unwrap_or_default()
    };
    if !rows(frozen).starts_with(&rows(base_frozen)) {
        problems.push(
            "contracts/frozen.yaml: the base's rows must stay the first rows, unchanged (append only)".to_string(),
        );
    }
    problems
}

/// A build of main (`GITHUB_REF` = `refs/heads/main` in CI) never has a `contracts/vnext/`: the merge queue numbers
/// it when its branch lands. One there came around the queue; fix main through the queue.
pub fn next_on_main(root: &Path, git_ref: &str) -> Result<(), String> {
    if git_ref == "refs/heads/main" && root.join(format!("contracts/{NEXT}")).is_dir() {
        return Err(format!(
            "contracts/{NEXT}/ on main: a contract version is numbered by the merge queue when its branch lands, \
             never on main (tools/merge-queue/renumber.py); fix main through the queue"
        ));
    }
    Ok(())
}

/// Compares the current text of one contract file with the newest version: the branch's `contracts/vnext/` when
/// there is one (not frozen yet), else the latest frozen `contracts/v<n>/`. On a difference, with `bless`
/// (`CONTRACT_BLESS=1`, read by the caller), writes it as `contracts/vnext/<file>` (a frozen file is never written).
/// It does not read the environment: the repository test calls [`next_on_main`] with `GITHUB_REF` itself, so the
/// unit tests on temporary trees give the same answer on main and on a pull request.
pub fn check(root: &Path, file: &str, current: &str, bless: bool) -> Result<(), String> {
    let versions = frozen(root).map_err(|e| e.join("\n"))?;
    let latest = versions.last().expect("checked non-empty");
    let n = latest.version;
    let next = root.join(format!("contracts/{NEXT}"));
    let (label, compared) = if next.is_dir() {
        if !root.join(format!("docs/contract-{NEXT}.md")).exists() {
            return Err(format!(
                "docs/contract-{NEXT}.md is missing: every contract version is written down (what changed, who \
                 must follow); tools/contract/bump.py starts it"
            ));
        }
        (NEXT.to_string(), next.join(file))
    } else {
        if !root.join(format!("docs/contract-v{n}.md")).exists() {
            return Err(format!(
                "docs/contract-v{n}.md is missing: every contract version is written down"
            ));
        }
        if !latest.files.contains_key(file) {
            return Err(format!(
                "contracts/frozen.yaml: version {n} does not freeze {file}"
            ));
        }
        (format!("v{n}"), root.join(format!("contracts/v{n}/{file}")))
    };
    let frozen_text = std::fs::read_to_string(&compared).map_err(|e| {
        format!("contracts/{label}/{file}: {e} (tools/contract/bump.py writes every file)")
    })?;
    if frozen_text == current {
        return Ok(());
    }
    let changes = diff(&frozen_text, current);
    let mut msg = format!(
        "contract {label} changed without a version bump ({file}, {} line(s)):\n{}\n\n\
         Revert the change, or bump the contract: tools/contract/bump.py (it reruns this with CONTRACT_BLESS=1, \
         which writes contracts/{NEXT}/{file}, and starts docs/contract-{NEXT}.md: what changed, who must follow). \
         The merge queue numbers {NEXT} when the branch lands.",
        changes.len(),
        changes.join("\n"),
    );
    if bless {
        std::fs::create_dir_all(&next).map_err(|e| e.to_string())?;
        std::fs::write(next.join(file), current).map_err(|e| e.to_string())?;
        msg.push_str(&format!(
            "\nWrote contracts/{NEXT}/{file} (digest {}).",
            digest(current)
        ));
    }
    Err(msg)
}

/// HTTP shapes (`contracts/v<n>/http*.json`): a response reduced to its JSON types and envelope keys.
pub mod http {
    use serde_json::{Map, Value as J, json};

    /// Keys a record carries whatever its blueprint: they keep their name in the shape.
    pub const RECORD_KEYS: [&str; 4] = ["id", "version", "_can", "tenant_id"];

    /// The JSON type of a scalar, or the merged shape of a container (array elements merged into one).
    pub fn shape(v: &J) -> J {
        match v {
            J::Null => json!("null"),
            J::Bool(_) => json!("bool"),
            J::Number(_) => json!("number"),
            J::String(_) => json!("string"),
            J::Array(a) => J::Array(
                a.iter()
                    .map(shape)
                    .reduce(|x, y| merge(&x, &y))
                    .into_iter()
                    .collect(),
            ),
            J::Object(o) => J::Object(o.iter().map(|(k, v)| (k.clone(), shape(v))).collect()),
        }
    }

    /// One shape for two: objects key by key, arrays element-wise, different scalars as `a|b`.
    pub fn merge(a: &J, b: &J) -> J {
        match (a, b) {
            _ if a == b => a.clone(),
            (J::Object(x), J::Object(y)) => {
                let mut m = x.clone();
                for (k, v) in y {
                    let n = m.get(k).map(|w| merge(w, v)).unwrap_or_else(|| v.clone());
                    m.insert(k.clone(), n);
                }
                J::Object(m)
            }
            (J::Array(x), J::Array(y)) => J::Array(
                x.iter()
                    .chain(y)
                    .cloned()
                    .reduce(|p, q| merge(&p, &q))
                    .into_iter()
                    .collect(),
            ),
            _ => {
                let name = |v: &J| match v {
                    J::String(s) => s.clone(),
                    J::Array(_) => "array".into(),
                    _ => "object".into(),
                };
                let mut parts: Vec<String> = name(a)
                    .split('|')
                    .chain(name(b).split('|'))
                    .map(String::from)
                    .collect();
                parts.sort();
                parts.dedup();
                json!(parts.join("|"))
            }
        }
    }

    /// A generic-edge record's shape: its own fields (the pack's) folded into `<field>`, `_can` into `<action>`.
    pub fn record(v: &J) -> J {
        let o = v.as_object().expect("a record is an object");
        let mut m = Map::new();
        for (k, x) in o {
            if k == "_can" {
                let can = x.as_object().expect("_can is an object");
                let s = can
                    .values()
                    .map(shape)
                    .reduce(|p, q| merge(&p, &q))
                    .unwrap_or(json!("bool"));
                m.insert(k.clone(), json!({ "<action>": s }));
            } else if RECORD_KEYS.contains(&k.as_str()) {
                m.insert(k.clone(), shape(x));
            } else {
                m.insert("<field>".into(), json!("value"));
            }
        }
        J::Object(m)
    }

    /// The key set of an object (the shape of anything else).
    pub fn keys(v: &J) -> J {
        match v {
            J::Object(o) => J::Array(o.keys().map(|k| json!(k)).collect()),
            _ => shape(v),
        }
    }

    /// `{ status, body }` of one response.
    pub fn answer(status: u16, body: J) -> J {
        json!({ "status": status, "body": body })
    }
}
