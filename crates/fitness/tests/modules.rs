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
fn route_problems(
    ms: &BTreeMap<String, serde_yaml_ng::Value>,
    reg: &serde_yaml_ng::Value,
) -> Vec<String> {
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
        // A `module:` on an entity that a module owns must name that owner: no module claims another's route.
        let named = Some(s("module")).filter(|m| !m.is_empty());
        let owner = owner_of_entity.get(&s("entity"));
        if let (Some(n), Some(o)) = (&named, owner)
            && n != o
        {
            out.push(format!(
                "{} {}: names module {n} on an entity of module {o}",
                key.0, key.1
            ));
        }
        let want = named.as_ref().or(owner);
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
    let p = route_problems(&ms, &yaml(&root().join("crates/server/routes.yaml")));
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
    let p = route_problems(&ms, &yaml(&root().join("crates/server/routes.yaml")));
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

/// Review of kmod/onboarding-dossier-2 (#121): a route on an entity one module owns, claimed with `module:` by
/// another module that lists it, is refused, though the listing then matches the claim.
#[test]
fn a_route_claimed_for_another_modules_entity_is_reported() {
    let mut ms = manifests();
    let mut reg = yaml(&root().join("crates/server/routes.yaml"));
    let owned: BTreeMap<String, String> = ms
        .iter()
        .flat_map(|(id, m)| {
            m["provides"]["entities"]
                .as_sequence()
                .into_iter()
                .flatten()
                .map(move |e| (e.as_str().unwrap_or_default().to_string(), id.clone()))
        })
        .collect();
    let route = reg["routes"]
        .as_sequence_mut()
        .unwrap()
        .iter_mut()
        .find(|r| owned.contains_key(r["entity"].as_str().unwrap_or_default()))
        .expect("a route on a module's entity");
    let owner = owned[route["entity"].as_str().unwrap()].clone();
    let other = ms
        .keys()
        .find(|k| **k != owner)
        .expect("another module")
        .clone();
    route["module"] = other.clone().into();
    let (method, path) = (
        route["method"].as_str().unwrap().to_string(),
        route["path"].as_str().unwrap().to_string(),
    );
    // The other module lists it and the owner no longer does, so only the claim itself is wrong.
    for (id, m) in ms.iter_mut() {
        let rs = m["provides"]["routes"].as_sequence_mut();
        if *id == owner {
            if let Some(rs) = rs {
                rs.retain(|r| {
                    !(r["method"].as_str() == Some(&method) && r["path"].as_str() == Some(&path))
                });
            }
        } else if *id == other {
            let entry: serde_yaml_ng::Value =
                serde_yaml_ng::from_str(&format!("{{ method: {method}, path: \"{path}\" }}"))
                    .unwrap();
            match rs {
                Some(rs) => rs.push(entry),
                None => m["provides"]["routes"] = serde_yaml_ng::Value::Sequence(vec![entry]),
            }
        }
    }
    let p = route_problems(&ms, &reg);
    assert_eq!(
        p,
        [format!(
            "{method} {path}: names module {other} on an entity of module {owner}"
        )],
        "{p:?}"
    );
}
