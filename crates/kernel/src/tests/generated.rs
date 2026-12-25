//! The generated tenant schema and Cedar schema are committed; this fails when they drift from the blueprints.
//! `KERNEL_WRITE_GENERATED=1 cargo test -p kernel generated` (tools/regen.sh) rewrites them.
use crate::catalog::Catalog;
use crate::schema::{cedar_schema, closed_values_ts};

use super::migration_schema::{
    SCHEMA_FILE, newest, pending, schema_body, schema_drift, schema_file,
};

fn check(rel: &str, want: String) {
    let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join(rel);
    if std::env::var("KERNEL_WRITE_GENERATED").as_deref() == Ok("1") {
        if let Some(dir) = path.parent() {
            let _ = std::fs::create_dir_all(dir);
        }
        std::fs::write(&path, &want).unwrap_or_else(|e| panic!("write {rel}: {e}"));
        return;
    }
    let have = std::fs::read_to_string(&path).unwrap_or_default();
    assert!(
        have == want,
        "{rel} is stale: run KERNEL_WRITE_GENERATED=1 cargo test -p kernel generated"
    );
}

/// The tenant schema the blueprints generate (not a migration: 0002 is frozen). A change with no new migration
/// fails here, before any database test, and is never written (`schema changed: add migrations/NEXT_<name>.sql`);
/// with a new migration the file is rewritten and `tests::migration_schema` checks that the migrations give it.
#[test]
fn generated_tenant_schema_is_current() {
    let body = schema_body(&Catalog::from_manifest(manifest::tutoring()));
    let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join(SCHEMA_FILE);
    let have = std::fs::read_to_string(&path).unwrap_or_default();
    match schema_drift(&have, &body, newest(), pending()) {
        Ok(()) => {}
        Err(e) if e.starts_with("schema changed") => panic!("{e}"),
        Err(e) => {
            if std::env::var("KERNEL_WRITE_GENERATED").as_deref() != Ok("1") {
                panic!("{e}");
            }
            check(SCHEMA_FILE, schema_file(&body, newest()));
        }
    }
}

#[test]
fn generated_cedar_schema_is_current() {
    check(
        "../../packs/tutoring/access/schema.cedarschema",
        cedar_schema(&Catalog::from_manifest(manifest::tutoring())),
    );
}

#[test]
fn generated_closed_values_contract_is_current() {
    check(
        "../../packs/tutoring/generated/closed-values.ts",
        closed_values_ts(&Catalog::from_manifest(manifest::tutoring())),
    );
}

#[test]
fn generated_filter_operator_table_is_current() {
    let m = manifest::tutoring();
    let table = crate::filter::operator_table(&Catalog::from_manifest(m), m);
    check(
        "../../packs/tutoring/generated/filter-operators.json",
        format!("{}\n", serde_json::to_string_pretty(&table).unwrap()),
    );
}

/// The Cedar resource list is written one entity type per line in name order, so branches adding different
/// entities touch different lines. To Cedar it is a set: the schema parses to the same entity types and the same
/// resources per action as the earlier form, all types on one line in table (declaration) order.
#[test]
fn cedar_resource_list_compiles_like_one_line_in_table_order() {
    use cedar_policy::{EntityUid, Schema};
    use std::collections::BTreeSet;
    let text = cedar_schema(&Catalog::from_manifest(manifest::tutoring()));
    let start = text.find("  resource: [\n").expect("the resource list");
    let tail = "\n  ],\n";
    let end = start + text[start..].find(tail).expect("the list's end") + tail.len();
    let declared: Vec<&str> = text
        .lines()
        .filter_map(|l| l.strip_prefix("entity "))
        .filter_map(|l| l.split([' ', ';']).next())
        .filter(|t| !["Tenant", "OrgUnit", "Role", "User", "People", "Group"].contains(t))
        .collect();
    let one_line = format!(
        "{}  resource: [{}],\n{}",
        &text[..start],
        declared.join(", "),
        &text[end..]
    );
    let parse = |s: &str| {
        Schema::from_cedarschema_str(s)
            .unwrap_or_else(|e| panic!("{e}"))
            .0
    };
    let (new, old) = (parse(&text), parse(&one_line));
    for a in crate::access::ACTIONS {
        let uid: EntityUid = format!("Action::\"{a}\"").parse().unwrap();
        let resources = |s: &Schema| -> BTreeSet<String> {
            s.resources_for_action(&uid)
                .expect("the action is declared")
                .map(|t| t.to_string())
                .collect()
        };
        assert_eq!(resources(&new), resources(&old), "{a}");
        assert_eq!(
            resources(&new).len(),
            declared.len(),
            "{a}: every record type, once"
        );
    }
    let types =
        |s: &Schema| -> BTreeSet<String> { s.entity_types().map(|t| t.to_string()).collect() };
    assert_eq!(types(&new), types(&old));
}
