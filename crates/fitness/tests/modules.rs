//! Gap 4 (H4): module wiring is declared, not coded.
//! - Every slot a module's code runs (`Slot("...")`) is bound in its manifest (`packs/*/modules/<id>.yaml`,
//!   `bindings`), and every binding is used: a pack command is never named in module code.
//! - No H1 exception may allow a blueprint command name in code: commands are bound in module manifests, so the
//!   names scan has no way back to the old per-command exceptions.
//! - A route of `crates/server/routes.yaml` on an entity a module provides is listed by that module (it is
//!   hidden when the module is off), and a module lists no route the registry does not have.
use std::collections::{BTreeMap, BTreeSet};

use fitness::*;

/// Module manifests of every pack, by id.
fn manifests() -> BTreeMap<String, serde_yaml_ng::Value> {
    let mut out = BTreeMap::new();
    for f in files(&root().join("packs"), &["yaml"])
        .into_iter()
        .filter(|f| rel(f).contains("/modules/"))
    {
        let y = yaml(&f);
        let id = y["id"].as_str().unwrap_or_default().to_string();
        assert!(
            out.insert(id.clone(), y).is_none(),
            "module {id} declared twice"
        );
    }
    out
}

fn bindings(m: &serde_yaml_ng::Value) -> BTreeSet<String> {
    m["bindings"]
        .as_mapping()
        .into_iter()
        .flatten()
        .filter_map(|(k, _)| k.as_str().map(String::from))
        .collect()
}

/// The module id a crate's code declares (`pub const MODULE: &str = "..."`), if any.
fn module_id(src: &str) -> Option<String> {
    regex::Regex::new(r#"pub const MODULE: &str = "([a-z_]+)";"#)
        .unwrap()
        .captures(&rust_code(src))
        .map(|c| c[1].to_string())
}

/// Slots named in code.
fn slots(src: &str) -> BTreeSet<String> {
    regex::Regex::new(r#"\bSlot\("([^"]*)"\)"#)
        .unwrap()
        .captures_iter(&rust_code(src))
        .map(|c| c[1].to_string())
        .collect()
}

fn slot_problems(
    id: &str,
    used: &BTreeSet<String>,
    bound: Option<&BTreeSet<String>>,
) -> Vec<String> {
    let Some(bound) = bound else {
        return vec![format!("module {id}: no manifest declares it")];
    };
    let mut out = vec![];
    for s in used.difference(bound) {
        out.push(format!(
            "module {id}: slot {s} is not bound in its manifest"
        ));
    }
    for s in bound.difference(used) {
        out.push(format!("module {id}: binding {s} is used by no code"));
    }
    out
}

#[test]
fn h4_module_slots_are_bound_and_bindings_used() {
    let ms = manifests();
    let mut checked = 0;
    for dir in std::fs::read_dir(root().join("crates")).unwrap().flatten() {
        let src: String = files(&dir.path().join("src"), &["rs"])
            .iter()
            .map(|f| read(f))
            .collect::<Vec<_>>()
            .join("\n");
        let Some(id) = module_id(&src) else { continue };
        let bound = ms.get(&id).map(bindings);
        let p = slot_problems(&id, &slots(&src), bound.as_ref());
        assert!(p.is_empty(), "{}", p.join("\n"));
        checked += 1;
    }
    assert!(checked >= 1, "no module crate declares its id");
}

#[test]
fn h4_an_unbound_slot_and_an_unused_binding_are_reported() {
    let src = r#"pub const MODULE: &str = "demo"; const A: Slot = Slot("seal"); const B: Slot = Slot("ghost");"#;
    assert_eq!(module_id(src).as_deref(), Some("demo"));
    let bound: BTreeSet<String> = ["seal".to_string(), "unused".to_string()].into();
    assert_eq!(
        slot_problems("demo", &slots(src), Some(&bound)),
        [
            "module demo: slot ghost is not bound in its manifest",
            "module demo: binding unused is used by no code"
        ]
    );
    assert_eq!(
        slot_problems("demo", &slots(src), None),
        ["module demo: no manifest declares it"]
    );
}

/// H1 exceptions whose allowed name is a blueprint command.
fn command_exceptions(allow: &AllowList, names: &PackNames) -> Vec<String> {
    let commands: BTreeSet<String> = names
        .by_kind
        .get("command")
        .into_iter()
        .flatten()
        .map(|c| fold(c))
        .collect();
    allow
        .entries
        .iter()
        .filter(|e| e.rule == "H1" && commands.contains(&fold(&e.what)))
        .map(|e| {
            format!(
                "{} allows command {} (bind it in the module manifest)",
                e.file, e.what
            )
        })
        .collect()
}

#[test]
fn h4_no_exception_allows_a_command_name() {
    let names = PackNames::load(&root().join("packs"));
    assert!(
        names.by_kind.get("command").is_some_and(|c| c.len() >= 2),
        "commands were not read"
    );
    let p = command_exceptions(&AllowList::load(), &names);
    assert!(p.is_empty(), "{}", p.join("\n"));
}

#[test]
fn h4_a_command_exception_is_reported() {
    let names = PackNames::load(&root().join("packs"));
    let y: serde_yaml_ng::Value = serde_yaml_ng::from_str(
        "scope: {}\nallow:\n  - { rule: H1, file: crates/mod-occurrences/src/reports.rs, what: sign, reason: \"the old code binding\" }\n",
    )
    .unwrap();
    assert_eq!(
        command_exceptions(&AllowList::from_yaml(y), &names),
        [
            "crates/mod-occurrences/src/reports.rs allows command sign (bind it in the module manifest)"
        ]
    );
}

/// (method, path) → module of every module route, and the registry's routes with their entity.
fn route_problems(ms: &BTreeMap<String, serde_yaml_ng::Value>) -> Vec<String> {
    let reg = yaml(&root().join("crates/server/routes.yaml"));
    let mut owner_of_entity = BTreeMap::new();
    let mut listed = BTreeMap::new();
    for (id, m) in ms {
        for e in m["provides"]["entities"]
            .as_sequence()
            .into_iter()
            .flatten()
        {
            owner_of_entity.insert(e.as_str().unwrap_or_default().to_string(), id.clone());
        }
        for r in m["provides"]["routes"].as_sequence().into_iter().flatten() {
            let key = (
                r["method"].as_str().unwrap_or_default().to_string(),
                r["path"].as_str().unwrap_or_default().to_string(),
            );
            listed.insert(key, id.clone());
        }
    }
    let mut out = vec![];
    let mut registry = BTreeSet::new();
    for r in reg["routes"].as_sequence().into_iter().flatten() {
        let s = |k: &str| r[k].as_str().unwrap_or_default().to_string();
        let key = (s("method"), s("path"));
        registry.insert(key.clone());
        // A route on a module's entity is that module's; a module that owns no entity of the route (one that reads
        // core records, ADR 032) names itself with `module:` in routes.yaml, so the claim is explicit on both sides.
        let named = Some(s("module")).filter(|m| !m.is_empty());
        let want = named.as_ref().or(owner_of_entity.get(&s("entity")));
        let have = listed.get(&key);
        if want != have {
            out.push(format!(
                "{} {}: on an entity of module {want:?}, listed by {have:?}",
                key.0, key.1
            ));
        }
    }
    for (k, id) in &listed {
        if !registry.contains(k) {
            out.push(format!(
                "{} {}: listed by module {id}, not in routes.yaml",
                k.0, k.1
            ));
        }
    }
    out
}

#[test]
fn module_routes_match_the_route_registry() {
    let ms = manifests();
    assert!(ms.len() >= 2, "module manifests were not read");
    let p = route_problems(&ms);
    assert!(p.is_empty(), "{}", p.join("\n"));
}

#[test]
fn a_module_route_missing_or_extra_is_reported() {
    let mut ms = manifests();
    let routes = ms
        .values_mut()
        .find_map(|m| {
            m["provides"]["routes"]
                .as_sequence_mut()
                .filter(|r| !r.is_empty())
        })
        .expect("a module with routes");
    let dropped = routes.remove(0);
    routes.push(serde_yaml_ng::from_str("{ method: GET, path: /v1/nowhere }").unwrap());
    let p = route_problems(&ms);
    let path = dropped["path"].as_str().unwrap();
    assert!(
        p.iter()
            .any(|x| x.contains(path) && x.contains("listed by None")),
        "{p:?}"
    );
    assert!(
        p.iter()
            .any(|x| x.contains("/v1/nowhere") && x.contains("not in routes.yaml")),
        "{p:?}"
    );
}
