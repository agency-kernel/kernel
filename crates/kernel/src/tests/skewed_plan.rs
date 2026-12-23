//! Skewed-plan guardrail (ADR 003, spike S1 finding 1): a tiny and a huge tenant in the SAME partition; the generic
//! plan of each builder statement, planned first for the tiny tenant and reused for the huge one, must use the
//! intended index. With RLS-only predicates this is where S1 lost 300x.
use kernel_api::{Dir, ListQuery, Op, Record, Utc, Value};
use serde_json::Value as Json;
use uuid::Uuid;

use super::fixtures::*;
use super::harness::TestDb;
use crate::access::{AccessEngine, PrincipalInfo, Residual};
use crate::catalog::Catalog;
use crate::db::Param;
use crate::db::tx::TenantTx;
use crate::query::{self, Built};

const HUGE: i64 = 100_000;

fn pg_type(p: &Param) -> &'static str {
    match p {
        Param::Uuid(_) => "uuid",
        Param::Text(_) => "text",
        Param::Int8(_) => "bigint",
        Param::Numeric(_) => "numeric",
        Param::Time(_) => "timestamptz",
        Param::Date(_) => "date",
        Param::UuidArray(_) => "uuid[]",
        Param::TextArray(_) => "text[]",
        Param::Bool(_) => "boolean",
        Param::Json(_) => "jsonb",
        Param::Null => "text",
        Param::Bytes(_) => "bytea",
    }
}

fn literal(p: &Param) -> String {
    match p {
        Param::Uuid(u) => format!("'{u}'::uuid"),
        Param::Text(s) => format!("'{}'", s.replace('\'', "''")),
        Param::Int8(n) => n.to_string(),
        Param::Time(t) => format!("'{}'::timestamptz", t.to_rfc3339()),
        Param::UuidArray(v) => format!(
            "ARRAY[{}]::uuid[]",
            v.iter()
                .map(|u| format!("'{u}'"))
                .collect::<Vec<_>>()
                .join(",")
        ),
        other => panic!("not used here: {other:?}"),
    }
}

fn scans(plan: &Json, out: &mut Vec<(String, String, String)>) {
    if let Some(t) = plan.get("Node Type").and_then(Json::as_str) {
        let rel = plan
            .get("Relation Name")
            .and_then(Json::as_str)
            .unwrap_or("");
        // Only the occurrences partitions; the closure sub-select is not what this test is about.
        if t.contains("Scan") && rel.starts_with("occurrences") {
            let idx = plan
                .get("Index Name")
                .and_then(Json::as_str)
                .unwrap_or("")
                .to_string();
            let cond = plan
                .get("Index Cond")
                .and_then(Json::as_str)
                .unwrap_or("")
                .to_string();
            out.push((t.to_string(), idx, cond));
        }
    }
    if let Some(Json::Array(ch)) = plan.get("Plans") {
        for c in ch {
            scans(c, out);
        }
    }
}

/// PREPAREs `b` as a generic plan, EXPLAINs it with `exec` parameters, returns the scans on occurrences partitions.
async fn generic_scans(
    tx: &TenantTx,
    name: &str,
    b: &Built,
    exec: &[Param],
) -> Vec<(String, String, String)> {
    let types: Vec<&str> = b.params.iter().map(pg_type).collect();
    let c = tx.raw();
    c.batch_execute(&format!(
        "PREPARE {name}({}) AS {}",
        types.join(", "),
        b.sql
    ))
    .await
    .unwrap();
    let args: Vec<String> = exec.iter().map(literal).collect();
    let row = c
        .query_one(
            &format!("EXPLAIN (FORMAT JSON) EXECUTE {name}({})", args.join(", ")),
            &[],
        )
        .await
        .unwrap();
    c.batch_execute(&format!("DEALLOCATE {name}"))
        .await
        .unwrap();
    let plan: Json = row.get(0);
    let mut out = vec![];
    scans(&plan[0]["Plan"], &mut out);
    out
}

#[tokio::test]
async fn generic_plans_use_the_intended_index() {
    let Some(db) = TestDb::new().await else {
        return;
    };
    let admin = db.admin().await;
    // Two tenants hashing to the same partition.
    let mut by_part: std::collections::BTreeMap<i32, Vec<Uuid>> = Default::default();
    let (tiny, huge) = loop {
        let id = Uuid::new_v4();
        let r: i32 = admin
            .query_one(
                "SELECT r FROM generate_series(0, 15) r WHERE satisfies_hash_partition('occurrences'::regclass, 16, r, $1::uuid)",
                &[&id],
            )
            .await
            .unwrap()
            .get(0);
        let v = by_part.entry(r).or_default();
        v.push(id);
        if v.len() == 2 {
            break (v[0], v[1]);
        }
    };
    for t in [tiny, huge] {
        add_tenant(&admin, t, "shared", None, None).await;
    }
    let site = Uuid::new_v4();
    admin
        .execute(
            "INSERT INTO occurrences (tenant_id, id, site_id, provider_id, beneficiary_id, status, title, starts_at, ends_at)
             SELECT $1, gen_random_uuid(), $3, $3, $3, 'planned', 'x', ts, ts + interval '1 hour'
             FROM generate_series(1, $2::int) n, LATERAL (SELECT now() - n * interval '1 minute' AS ts) s",
            &[&huge, &(HUGE as i32), &site],
        )
        .await
        .unwrap();
    for i in 0..5 {
        let o = Occ {
            site,
            provider: site,
            beneficiary: site,
            substitute: None,
            status: "planned",
            starts_at: NOW + i,
        };
        insert_occ(&admin, "public", kernel_api::TenantId(tiny), &o).await;
    }
    admin
        .batch_execute("ANALYZE occurrences; ANALYZE org_closure")
        .await
        .unwrap();
    let huge_id: Uuid = admin
        .query_one(
            "SELECT id FROM occurrences WHERE tenant_id = $1 LIMIT 1",
            &[&huge],
        )
        .await
        .unwrap()
        .get(0);

    let cat = Catalog::builtin();
    let t = cat.table("occurrences").unwrap();
    let tiny_t = kernel_api::TenantId(tiny);
    let coord = PrincipalInfo::single("coordinator", vec![site], vec![]);
    let access = AccessEngine::builtin()
        .unwrap()
        .residual(
            t.access.as_ref().unwrap(),
            tiny_t,
            kernel_api::ActorId(Uuid::new_v4()),
            &coord,
            "view",
            NOW,
        )
        .unwrap();
    assert!(matches!(access, Residual::Conditional(_)));

    let k = db.kernel(
        std::sync::Arc::new(crate::StaticDirectory::default()),
        NOW,
        1,
        &[],
    );
    let (pool, _) = k.router.route(tiny_t).await.unwrap();
    let tx = TenantTx::begin(pool, tiny_t, false).await.unwrap();
    tx.raw()
        .batch_execute("SET LOCAL plan_cache_mode = force_generic_plan")
        .await
        .unwrap();

    let swap = |b: &Built, id: Option<Uuid>| -> Vec<Param> {
        // Same statement, executed for the huge tenant (and one of its ids).
        let mut p = b.params.clone();
        p[0] = Param::Uuid(huge);
        if let Some(id) = id {
            for x in p.iter_mut() {
                if *x == Param::Uuid(Uuid::nil()) {
                    *x = Param::Uuid(id);
                }
            }
        }
        p
    };
    let list_q = ListQuery::default()
        .filter("starts_at", Op::Lt, Value::Time(Utc::now()))
        .order("starts_at", Dir::Desc)
        .limit(50);
    let mut rec = Record::new();
    rec.insert("status".into(), Value::Text("done".into()));
    let cases: Vec<(&str, Built, &str)> = vec![
        (
            "detail",
            query::select_by_id(t, tiny_t, Uuid::nil(), &Residual::Always).unwrap(),
            "pkey",
        ),
        (
            "detail_acl",
            query::select_by_id(t, tiny_t, Uuid::nil(), &access).unwrap(),
            "pkey",
        ),
        (
            "list",
            query::select_list(
                t,
                tiny_t,
                &list_q,
                &Residual::Always,
                crate::Limits::declared().list,
            )
            .unwrap(),
            "starts_at",
        ),
        (
            "list_acl",
            query::select_list(t, tiny_t, &list_q, &access, crate::Limits::declared().list)
                .unwrap(),
            "starts_at",
        ),
        (
            "upd",
            query::update_with(
                t,
                tiny_t,
                Uuid::nil(),
                &rec,
                &Record::new(),
                &Residual::Always,
                &[],
                &crate::integrity::RecordWrite::for_tests(),
            )
            .unwrap(),
            "pkey",
        ),
    ];
    for (name, b, want) in &cases {
        // Plan first for the tiny tenant (as S1's first planner did), then reuse it for the huge one.
        let first = generic_scans(&tx, name, b, &b.params).await;
        let reused = generic_scans(&tx, name, b, &swap(b, Some(huge_id))).await;
        for scans in [&first, &reused] {
            assert!(!scans.is_empty(), "{name}: no scan found");
            for (node, idx, cond) in scans.iter() {
                assert!(
                    node.starts_with("Index"),
                    "{name}: {node} on {idx}\n{}",
                    b.sql
                );
                assert!(idx.contains(want), "{name}: used {idx}, wanted *{want}*");
                // A bound parameter, not a constant from the first tenant. With a plain (three-valued) ACL, an
                // ACL equality on tenant_id (`resource.tenant == principal.tenant`) joins the same equivalence class
                // as `tenant_id = $1`, and the planner may show either parameter.
                assert!(cond.contains('$'), "{name}: not a generic plan ({cond})");
            }
        }
    }
    tx.rollback().await.unwrap();
    drop(k);
    db.drop_all(&[]).await;
}
