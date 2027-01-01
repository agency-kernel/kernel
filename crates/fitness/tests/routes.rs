//! GA4: no route without a declared action. Every route the server mounts is in `crates/server/routes.yaml` with a
//! Cedar action on a pack entity, a blueprint command, or (test API) a declared config key; nothing is listed that
//! is not mounted. Routes of the generic records edge are listed under `generic_api` with `entity: "{entity}"`.
use std::collections::BTreeSet;

use fitness::*;

/// (METHOD, path) of every `.route("path", get(..).post(..))` in a Rust source.
fn mounted(src: &str) -> BTreeSet<(String, String)> {
    let code = rust_code(src);
    let route =
        regex::Regex::new(r#"(?s)\.route\(\s*"([^"]+)",\s*(.*?)\)\s*(\.route|\}|$|\n\s*\n)"#)
            .unwrap();
    let method = regex::Regex::new(r"\b(get|post|put|patch|delete)\(").unwrap();
    let mut out = BTreeSet::new();
    let mut rest = code.as_str();
    while let Some(c) = route.captures(rest) {
        for m in method.captures_iter(&c[2]) {
            out.insert((m[1].to_uppercase(), c[1].to_string()));
        }
        rest = &rest[c.get(2).unwrap().end()..];
    }
    out
}

fn server_routes(extra: &str) -> BTreeSet<(String, String)> {
    let mut all = BTreeSet::new();
    for f in files(&root().join("crates/server/src"), &["rs"]) {
        all.extend(mounted(&read(&f)));
    }
    all.extend(mounted(extra));
    all
}

fn registry() -> serde_yaml_ng::Value {
    yaml(&root().join("crates/server/routes.yaml"))
}

fn problems(mounted: &BTreeSet<(String, String)>) -> Vec<String> {
    problems_in(&registry(), mounted)
}

fn problems_in(reg: &serde_yaml_ng::Value, mounted: &BTreeSet<(String, String)>) -> Vec<String> {
    let cedar = read(&root().join("packs/tutoring/access/schema.cedarschema"));
    let operator_schema = read(&root().join("crates/kernel/src/platform/operators.cedarschema"));
    let actions: BTreeSet<String> = regex::Regex::new(r#"action\s+((?:"\w+"\s*,?\s*)+)"#)
        .unwrap()
        .captures_iter(&cedar)
        .flat_map(|c| {
            regex::Regex::new(r#""(\w+)""#)
                .unwrap()
                .captures_iter(&c[1])
                .map(|x| x[1].to_string())
                .collect::<Vec<_>>()
        })
        .collect();
    let mut entities = BTreeSet::new();
    let mut commands = BTreeSet::new();
    let mut on_generic_route = BTreeSet::new();
    // Entities served by the generic records edge (`generic_api: true`), and whether any declares a command.
    let (mut generic, mut generic_commands) = (0, 0);
    for f in files(&root().join("packs"), &["yaml"])
        .iter()
        .filter(|f| rel(f).contains("/blueprints/"))
    {
        let b = yaml(f);
        let e = b["entity"].as_str().unwrap_or("").to_string();
        for (k, d) in b["commands"].as_mapping().into_iter().flatten() {
            let Some(c) = k.as_str() else { continue };
            commands.insert(format!("{e}.{c}"));
            // A module-only command is refused by the generic command route (`command.unknown`): it has no probe
            // body there, and the module route that runs it is a registry entry of its own.
            if d["module_only"].as_bool() != Some(true) {
                on_generic_route.insert(format!("{e}.{c}"));
            }
        }
        if b["generic_api"].as_bool() == Some(true) {
            generic += 1;
            generic_commands += b["commands"].as_mapping().map_or(0, |m| m.len());
        }
        entities.insert(e);
    }
    let keys: BTreeSet<String> = yaml(&root().join("packs/core/config-registry.yaml"))["keys"]
        .as_sequence()
        .unwrap()
        .iter()
        .map(|k| k["key"].as_str().unwrap().to_string())
        .collect();
    let mut out = vec![];
    let mut declared = BTreeSet::new();
    // Kernel entity types of the schema that no blueprint maps (`Settings`, `Inbox`, `Languages`, `Help`,
    // `Diagnostics`, `Prefs`): the resources of the `kernel` section.
    let kernel_types: BTreeSet<String> = regex::Regex::new(r"(?m)^entity (\w+)")
        .unwrap()
        .captures_iter(&cedar)
        .map(|c| c[1].to_string())
        .filter(|t| {
            [
                "Settings",
                "Inbox",
                "Languages",
                "Help",
                "Diagnostics",
                "Prefs",
                "Lookup",
            ]
            .contains(&t.as_str())
        })
        .collect();
    // `Popup` (ADR 036) is another; on its own lines, as the list above is one line that every new entity edits.
    let mut kernel_types = kernel_types;
    if cedar.contains("\nentity Popup ") {
        kernel_types.insert("Popup".into());
    }
    // `Account` (ADR 048), the caller's own.
    if cedar.contains("\nentity Account ") {
        kernel_types.insert("Account".into());
    }
    // `Devices` (ADR 045), the caller's own push devices.
    if cedar.contains("\nentity Devices ") {
        kernel_types.insert("Devices".into());
    }
    for section in [
        "routes",
        "test_api",
        "generic_api",
        "health",
        "kernel",
        "inbound",
        "signed_links",
        "guest",
        "platform",
        "ui",
    ] {
        for r in reg[section].as_sequence().into_iter().flatten() {
            let s = |k: &str| r[k].as_str().unwrap_or("").to_string();
            let key = (s("method"), s("path"));
            let ok = match (
                r["action"].as_str(),
                r["command"].as_str(),
                r["guard"].as_str(),
            ) {
                // Generic edge: the entity is the path's `{entity}` (only blueprints with `generic_api: true`),
                // checked per request against the declared action or the blueprint's own commands.
                // Health probes: no action, only `kind: health`, and no route of another kind may hide here.
                _ if section == "health" => {
                    s("kind") == "health"
                        && r["action"].is_null()
                        && r["command"].is_null()
                        && r["guard"].is_null()
                        && !key.1.contains('{')
                }
                // Signed provider messages: no action, only `kind: inbound`, only POST under /v1/inbound/.
                _ if section == "inbound" => {
                    s("kind") == "inbound"
                        && key.0 == "POST"
                        && key.1.starts_with("/v1/inbound/")
                        && r["action"].is_null()
                        && r["command"].is_null()
                        && r["guard"].is_null()
                        && r["entity"].is_null()
                }
                // Signed links of the test API: no action, only `kind: link`, only GET under /test/.
                _ if section == "signed_links" => {
                    s("kind") == "link"
                        && key.0 == "GET"
                        && key.1.starts_with("/test/")
                        && r["action"].is_null()
                        && r["command"].is_null()
                        && r["guard"].is_null()
                        && r["entity"].is_null()
                }
                // A guest's join with a guest link: no action, only `kind: guest`, only POST under /v1/guest-.
                _ if section == "guest" => {
                    s("kind") == "guest"
                        && key.0 == "POST"
                        && key.1.starts_with("/v1/guest-")
                        && !key.1.contains('{')
                        && r["action"].is_null()
                        && r["command"].is_null()
                        && r["guard"].is_null()
                        && r["entity"].is_null()
                }
                // The web app's static files: no action, only `kind: ui`, only GET under /app.
                _ if section == "ui" => {
                    s("kind") == "ui"
                        && key.0 == "GET"
                        && (key.1 == "/app" || key.1.starts_with("/app/"))
                        && r["action"].is_null()
                        && r["command"].is_null()
                        && r["guard"].is_null()
                        && r["entity"].is_null()
                }
                // The platform operator's routes (ADR 029): a declared action on an area of the operators' own schema,
                // under /v1/platform/ and nowhere else.
                _ if section == "platform" => {
                    key.1.starts_with("/v1/platform/")
                        && r["entity"].is_null()
                        && r["command"].is_null()
                        && r["guard"].is_null()
                        && r["action"]
                            .as_str()
                            .is_some_and(|a| operator_schema.contains(&format!("action \"{a}\" ")))
                        && operator_schema.contains(&format!("entity {};", s("resource")))
                }
                // And no other section holds a platform route.
                _ if key.1.starts_with("/v1/platform") => false,
                // Kernel resources: a declared action on a kernel entity type, no entity, command or guard.
                _ if section == "kernel" => {
                    r["entity"].is_null()
                        && r["command"].is_null()
                        && r["guard"].is_null()
                        && r["action"].as_str().is_some_and(|a| actions.contains(a))
                        && kernel_types.contains(&s("resource"))
                        && (key.0 == "GET" || !r["probe_body"].is_null())
                }
                _ if section == "generic_api" => {
                    s("entity") == "{entity}"
                        && generic > 0
                        && match (r["action"].as_str(), r["command"].as_str()) {
                            (Some(a), None) => actions.contains(a),
                            (None, Some("{command}")) => generic_commands > 0,
                            _ => false,
                        }
                }
                (Some(a), None, None) => actions.contains(a) && entities.contains(&s("entity")),
                // Generic: any declared command, named by the path; every one has a probe body.
                (None, Some("{command}"), None) => {
                    let bodies: BTreeSet<String> = r["probe_bodies"]
                        .as_mapping()
                        .into_iter()
                        .flatten()
                        .filter_map(|(k, _)| k.as_str().map(String::from))
                        .collect();
                    if bodies != on_generic_route {
                        out.push(format!(
                            "{} {}: probe_bodies {:?} are not the declared commands {:?}",
                            key.0, key.1, bodies, on_generic_route
                        ));
                    }
                    s("entity") == "{entity}"
                        && key.1.contains("{entity}")
                        && key.1.contains("{command}")
                }
                (None, Some(c), None) => commands.contains(&format!("{}.{c}", s("entity"))),
                (None, None, Some(g)) => section == "test_api" && keys.contains(g),
                _ => false,
            };
            if !ok {
                out.push(format!(
                    "{} {}: no declared action, command or guard",
                    key.0, key.1
                ));
            }
            if !declared.insert(key.clone()) {
                out.push(format!("{} {}: listed twice", key.0, key.1));
            }
        }
    }
    for m in mounted.difference(&declared) {
        out.push(format!("{} {}: mounted but not in routes.yaml", m.0, m.1));
    }
    for d in declared.difference(mounted) {
        out.push(format!("{} {}: in routes.yaml but not mounted", d.0, d.1));
    }
    out
}

#[test]
fn ga4_every_mounted_route_declares_an_action() {
    let m = server_routes("");
    assert!(m.len() >= 15, "routes were not read: {m:?}");
    let p = problems(&m);
    assert!(p.is_empty(), "route registry:\n  {}", p.join("\n  "));
}

#[test]
fn ga4_an_undeclared_route_is_reported() {
    let extra = r#"fn more() -> Router { Router::new().route("/v1/admin/purge", post(purge)) }"#;
    let p = problems(&server_routes(extra));
    assert_eq!(p, ["POST /v1/admin/purge: mounted but not in routes.yaml"]);
}

/// The generic command route covers every declared command: one without a probe body (a command added to a
/// blueprint and forgotten here) is reported, as is a probe body for a command nobody declares.
fn generic(reg: &mut serde_yaml_ng::Value) -> &mut serde_yaml_ng::Mapping {
    reg["routes"]
        .as_sequence_mut()
        .unwrap()
        .iter_mut()
        .find(|r| r["command"].as_str() == Some("{command}"))
        .expect("generic command route")["probe_bodies"]
        .as_mapping_mut()
        .unwrap()
}

#[test]
fn ga4_generic_command_route_lists_every_command() {
    let m = server_routes("");
    let mut reg = registry();
    generic(&mut reg).remove("occurrence.cancel");
    let p = problems_in(&reg, &m);
    assert!(
        p.len() == 1 && p[0].contains("are not the declared commands"),
        "{p:?}"
    );
    let mut reg = registry();
    generic(&mut reg).insert("occurrence.nope".into(), serde_yaml_ng::Value::Null);
    assert_eq!(problems_in(&reg, &m).len(), 1);
}
