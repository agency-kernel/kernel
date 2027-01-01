//! H7 and H9 at the database and kernel boundary: the generated CHECK refuses a value the lifecycle does not
//! declare even for a writer that bypasses the kernel (owner, RLS off), and the kernel refuses a json value that
//! does not fit the field's declared schema. GT1: the migrated schema has no unprotected table.
use std::sync::Arc;

use kernel_api::{PortError, Record, Records, Utc, Value};
use uuid::Uuid;

use super::fixtures::*;
use super::harness::TestDb;
use crate::{PrincipalInfo, StaticDirectory};

#[tokio::test]
async fn h7_database_refuses_an_undeclared_lifecycle_value() {
    let Some(db) = TestDb::new().await else {
        return;
    };
    let admin = db.admin().await;
    let a = seed_tenant(&admin, "public").await;
    let declared = manifest::tutoring()
        .blueprint("occurrence")
        .and_then(|b| b.lifecycle.as_ref())
        .map(|l| l.initial.clone())
        .expect("lifecycle");
    let site = a.org.all_sites()[0];
    let mut o = Occ {
        site,
        provider: a.tutors[0],
        beneficiary: a.children[0],
        substitute: None,
        status: Box::leak(declared.into_boxed_str()),
        starts_at: NOW,
    };
    insert_occ(&admin, "public", a.id, &o).await;
    o.status = "not_a_declared_state";
    let sql = "INSERT INTO occurrences (tenant_id, id, site_id, provider_id, beneficiary_id, status, title, starts_at, ends_at)
               VALUES ($1, $2, $3, $4, $5, $6, 'x', now(), now())";
    let e = admin
        .execute(
            sql,
            &[
                &a.id.0,
                &Uuid::new_v4(),
                &o.site,
                &o.provider,
                &o.beneficiary,
                &o.status,
            ],
        )
        .await
        .expect_err("the CHECK refuses an undeclared state");
    assert!(
        e.to_string().contains("occurrences_status_values")
            || format!("{e:?}").contains("occurrences_status_values"),
        "{e:?}"
    );
    db.drop_all(&[]).await;
}

#[tokio::test]
async fn h9_kernel_refuses_json_that_does_not_fit_its_schema() {
    let Some(db) = TestDb::new().await else {
        return;
    };
    let admin = db.admin().await;
    let a = seed_tenant(&admin, "public").await;
    add_tenant(&admin, a.id.0, "shared", None, None).await;
    let coord = Uuid::new_v4();
    let dir = Arc::new(StaticDirectory::default());
    let role = manifest::tutoring().pack_config["admin.roles"][0]
        .as_str()
        .expect("an admin role")
        .to_string();
    // The admin role (`admin.roles`: manager) only views occurrences: the admin coordinates the network too.
    let mut who = PrincipalInfo::single(role, vec![a.org.net], vec![]);
    who.roles.push("coordinator".into());
    who.scopes.insert("coordinator".into(), vec![a.org.net]);
    who.children.insert("coordinator".into(), vec![]);
    dir.insert(a.id, kernel_api::ActorId(coord), who);
    let k = db.kernel(dir, NOW, 4, &[]);
    let x = ctx(a.id, coord);
    let now = Utc::now();
    let rec = |data: serde_json::Value| {
        Record::from([
            ("site_id".to_string(), Value::Uuid(a.org.all_sites()[0])),
            ("provider_id".to_string(), Value::Uuid(a.tutors[0])),
            ("beneficiary_id".to_string(), Value::Uuid(a.children[0])),
            ("title".to_string(), Value::Text("t".into())),
            ("starts_at".to_string(), Value::Time(now)),
            (
                "ends_at".to_string(),
                Value::Time(now + chrono::TimeDelta::hours(1)),
            ),
            ("data".to_string(), Value::Json(data)),
        ])
    };
    let bad = k
        .create(&x, "occurrences", rec(serde_json::json!({"anything": 1})))
        .await;
    match bad {
        Err(PortError::Invalid(r)) => {
            assert_eq!(r.code, "field.schema_mismatch");
            assert_eq!(r.params["path"], "$.anything");
        }
        other => panic!("expected field.schema_mismatch, got {other:?}"),
    }
    let ok = serde_json::json!({"cancel_requested": true});
    k.create(&x, "occurrences", rec(ok))
        .await
        .expect("a fitting value is stored");
    db.drop_all(&[]).await;
}

/// GT1 at the database: in the migrated schema every relation the app role can reach is a tenant table with a
/// `tenant_id` column, forced RLS and the `tenant_isolation` policy, or a listed platform table
/// (`crates/fitness/allow.yaml` `platform_tables`). Partitions are reachable only through their parent.
#[tokio::test]
async fn gt1_every_reachable_table_is_a_protected_tenant_table() {
    let Some(db) = TestDb::new().await else {
        return;
    };
    let admin = db.admin().await;
    let allow: serde_yaml_ng::Value =
        serde_yaml_ng::from_str(include_str!("../../../fitness/allow.yaml")).expect("allow.yaml");
    let platform: Vec<String> = allow["platform_tables"]
        .as_sequence()
        .expect("platform_tables")
        .iter()
        .map(|e| e["table"].as_str().unwrap().to_string())
        .collect();
    let rows = admin
        .query(
            "SELECT c.relname::text, c.relispartition, c.relrowsecurity, c.relforcerowsecurity,
                    EXISTS (SELECT 1 FROM pg_attribute a WHERE a.attrelid = c.oid AND a.attname = 'tenant_id' AND NOT a.attisdropped),
                    EXISTS (SELECT 1 FROM pg_policy p WHERE p.polrelid = c.oid AND p.polname = 'tenant_isolation'),
                    has_table_privilege('kernel_app', c.oid, 'SELECT, INSERT, UPDATE, DELETE')
             FROM pg_class c JOIN pg_namespace n ON n.oid = c.relnamespace
             WHERE n.nspname = 'public' AND c.relkind IN ('r', 'p')",
            &[],
        )
        .await
        .expect("catalogue");
    assert!(rows.len() >= 10, "tables were not read");
    let mut bad = vec![];
    for r in &rows {
        let (name, part, rls, force, tenant, policy, reach): (
            String,
            bool,
            bool,
            bool,
            bool,
            bool,
            bool,
        ) = (
            r.get(0),
            r.get(1),
            r.get(2),
            r.get(3),
            r.get(4),
            r.get(5),
            r.get(6),
        );
        if platform.contains(&name) {
            continue;
        }
        if part && !reach {
            continue; // reached only through the protected parent
        }
        if !(tenant && rls && force && policy) {
            bad.push(format!("{name}: tenant_id={tenant} rls={rls} forced={force} policy={policy} app_role_reaches={reach}"));
        }
    }
    db.drop_all(&[]).await;
    assert!(bad.is_empty(), "GT1:\n  {}", bad.join("\n  "));
}

/// ADR 031: a `file` field is a jsonb column holding the file's metadata, written only through the files port: a
/// record create or update naming it is refused (`field.kernel_owned`), even when its blueprint lists it as an update
/// field (an upload is an update of the field, so a role's update fields say who may upload).
#[test]
fn a_file_field_is_never_written_by_a_record_write() {
    let notes = "  - { name: notes, type: text, nullable: true, label: field.partner.notes, rules: { max_len: 4000 } }\n";
    let m = super::commands::pack_with(&[
        (
            "packs/tutoring/blueprints/partner.yaml",
            notes,
            &format!(
                "{notes}  - {{ name: charter, type: file, nullable: true, label: field.partner.notes, file: {{ types: [pdf] }} }}\n"
            ),
        ),
        (
            "packs/tutoring/blueprints/partner.yaml",
            "update:\n  fields: [agreement,",
            "update:\n  fields: [charter, agreement,",
        ),
    ]);
    let cat = crate::catalog::Catalog::from_manifest(m);
    let t = cat.table("partners").expect("partners");
    let c = t.column("charter").expect("column");
    assert_eq!(c.ty, crate::catalog::SqlType::Jsonb);
    let mut fields = Record::new();
    fields.insert(
        "charter".into(),
        Value::Json(serde_json::json!({ "name": "a.pdf" })),
    );
    let tenant = kernel_api::TenantId(Uuid::nil());
    let refused = |r: Result<(), crate::KernelError>| match r {
        Err(crate::KernelError::Invalid(reason)) => assert_eq!(
            reason.code, "field.kernel_owned",
            "ADR 031: a record write took a file field"
        ),
        other => panic!(
            "ADR 031: a record write took a file field ({:?})",
            other.is_ok()
        ),
    };
    // Otherwise a complete partner: the file field alone is what is refused.
    let mut row = fields.clone();
    for (f, v) in [
        ("kind", "partner"),
        ("name", "A club"),
        ("status", "active"),
    ] {
        row.insert(f.into(), Value::Text(v.into()));
    }
    let w = crate::integrity::RecordWrite::for_tests();
    let none = Record::new();
    refused(crate::query::insert_with(t, tenant, &row, &none, &[], &w).map(|_| ()));
    let always = crate::access::Residual::Always;
    refused(
        crate::query::update_with(t, tenant, Uuid::nil(), &fields, &none, &always, &[], &w)
            .map(|_| ()),
    );
}

/// A relation whose key is a list of ids reads the records of each, once; an empty list, or none, reaches nothing.
#[test]
fn a_relation_on_a_list_reads_each_of_its_ids() {
    let k = crate::Catalog::from_manifest(manifest::tutoring());
    let rel = &k.table("memberships").unwrap().relations["scope_sheets"];
    let (a, b) = (Uuid::from_u128(1), Uuid::from_u128(2));
    let keys = |scope: Value| {
        let rec = Record::from([("scope".to_string(), scope)]);
        (rel.lookups(&rec).iter())
            .map(|q| q.filters[0].value.clone())
            .collect::<Vec<_>>()
    };
    assert_eq!(
        keys(Value::Json(serde_json::json!([b, a, b]))),
        [Value::Uuid(a), Value::Uuid(b)],
        "each id of the list, once"
    );
    assert!(keys(Value::Json(serde_json::json!([]))).is_empty());
    assert!(keys(Value::Null).is_empty());
}
