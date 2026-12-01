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
