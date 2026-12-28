//! Cedar property test (ADR 004, spike S2 in CI): for generated principals and actions, the rows the kernel's SQL
//! filter returns equal the records Cedar's normal authorizer allows one by one, over both tenants, with zero
//! cross-tenant rows. Runs on every Cedar upgrade (the `tpe` feature is experimental).
use std::collections::BTreeSet;
use std::str::FromStr;

use cedar_policy::{Authorizer, Context, Decision, Entities, Request, RestrictedExpression};
use kernel_api::{ActorId, TenantId};
use proptest::prelude::*;
use proptest::test_runner::{Config, TestCaseError, TestRunner};
use rand::{Rng, SeedableRng, rngs::StdRng};
use serde_json::{Value, json};
use uuid::Uuid;

use super::fixtures::*;
use super::harness::TestDb;
use crate::access::{
    ACTIONS, AccessEngine, PrincipalInfo, Residual, SqlColumn, SqlParam, SqlTarget,
    principal_entities, render, uid,
};
use crate::catalog::{Attr, Catalog};
use crate::db::Param;
use crate::db::tx::TenantTx;
use crate::query::{Binder, Built};
use crate::{Kernel, StaticDirectory};

const PER_TENANT: usize = 1_000;
const ROLES: [&str; 3] = ["coordinator", "tutor", "parent"];

struct Rec {
    id: Uuid,
    tenant: TenantId,
    o: Occ,
    kind: &'static str,
    /// Who its participations name.
    people: Vec<Uuid>,
    /// Who booked a place on it and still holds it.
    bookers: Vec<Uuid>,
}

#[derive(Debug, Clone)]
struct Case {
    tenant: usize,
    roles: u8,
    scope: Vec<usize>,
    children: Vec<usize>,
    actor: usize,
    action: usize,
}

fn ent(ty: &str, id: &str) -> Value {
    json!({"__entity": {"type": ty, "id": id}})
}

struct World {
    tenants: Vec<TenantFx>,
    recs: Vec<Rec>,
    tree: Vec<Value>,
}

async fn seed(db: &TestDb) -> World {
    let admin = db.admin().await;
    let mut rng = StdRng::seed_from_u64(7);
    let mut tenants = vec![];
    let mut recs = vec![];
    let mut tree = vec![];
    for _ in 0..2 {
        let t = seed_tenant(&admin, "public").await;
        add_tenant(&admin, t.id.0, "shared", None, None).await;
        for n in t.org.all_nodes() {
            let parents: Vec<Value> = t
                .org
                .ancestors(n)
                .into_iter()
                .skip(1)
                .take(1)
                .map(|p| json!({"type": "OrgUnit", "id": p.to_string()}))
                .collect();
            tree.push(json!({"uid": {"type": "OrgUnit", "id": n.to_string()}, "attrs": {}, "parents": parents}));
        }
        let sites = t.org.all_sites();
        for _ in 0..PER_TENANT {
            let o = Occ {
                site: sites[rng.gen_range(0..sites.len())],
                provider: t.tutors[rng.gen_range(0..t.tutors.len())],
                beneficiary: t.children[rng.gen_range(0..t.children.len())],
                substitute: rng
                    .gen_bool(0.2)
                    .then(|| t.tutors[rng.gen_range(0..t.tutors.len())]),
                status: match rng.gen_range(0..20) {
                    0 | 1 => "archived",
                    2..=10 => "done",
                    _ => "planned",
                },
                starts_at: NOW + rng.gen_range(-864_000..864_000),
            };
            let id = insert_occ(&admin, "public", t.id, &o).await;
            let kind = match rng.gen_range(0..4) {
                0 => "field_event",
                1 => "meeting",
                _ => "tutorial",
            };
            let mut people: Vec<Uuid> = (0..rng.gen_range(0..4))
                .map(|_| t.tutors[rng.gen_range(0..t.tutors.len())])
                .collect();
            people.sort();
            people.dedup();
            admin
                .execute(
                    // An event is for nobody in particular.
                    "UPDATE occurrences SET kind = $2, beneficiary_id = CASE WHEN $2 = 'field_event' THEN NULL
                     ELSE beneficiary_id END WHERE id = $1",
                    &[&id, &kind],
                )
                .await
                .unwrap();
            admin
                .execute(
                    "INSERT INTO participations (tenant_id, id, occurrence_id, site_id, party_id, role)
                     SELECT $1, gen_random_uuid(), $2, $3, x, 'organiser' FROM unnest($4::uuid[]) x",
                    &[&t.id.0, &id, &o.site, &people],
                )
                .await
                .unwrap();
            // Some tutors were taken off: their row stays and gives nothing.
            let off: Vec<Uuid> = t
                .tutors
                .iter()
                .filter(|u| !people.contains(u) && rng.gen_bool(0.3))
                .copied()
                .collect();
            admin
                .execute(
                    "INSERT INTO participations (tenant_id, id, occurrence_id, site_id, party_id, role, status)
                     SELECT $1, gen_random_uuid(), $2, $3, x, 'organiser', 'removed' FROM unnest($4::uuid[]) x",
                    &[&t.id.0, &id, &o.site, &off],
                )
                .await
                .unwrap();
            // Others booked for a child: they are no participant, and a place given back gives nothing.
            let booked = |rng: &mut StdRng| -> Vec<Uuid> {
                let some = t.tutors.iter().filter(|_| rng.gen_bool(0.15));
                some.copied().collect()
            };
            let (bookers, gave_back) = (booked(&mut rng), booked(&mut rng));
            for (who, status) in [(&bookers, "active"), (&gave_back, "removed")] {
                admin
                    .execute(
                        "INSERT INTO participations (tenant_id, id, occurrence_id, site_id, party_id, role, status, booked_by)
                         SELECT $1, gen_random_uuid(), $2, $3, gen_random_uuid(), 'beneficiary', $5, x FROM unnest($4::uuid[]) x",
                        &[&t.id.0, &id, &o.site, who, &status],
                    )
                    .await
                    .unwrap();
            }
            recs.push(Rec {
                id,
                tenant: t.id,
                o,
                kind,
                people,
                bookers,
            });
        }
        tenants.push(t);
    }
    admin.batch_execute("ANALYZE").await.unwrap();
    World {
        tenants,
        recs,
        tree,
    }
}

fn principal(w: &World, c: &Case) -> (TenantId, ActorId, PrincipalInfo) {
    let t = &w.tenants[c.tenant];
    let nodes = t.org.all_nodes();
    let actor = if c.actor < t.tutors.len() {
        t.tutors[c.actor]
    } else {
        Uuid::new_v4()
    };
    let roles: Vec<String> = ROLES
        .iter()
        .enumerate()
        .filter(|(i, _)| c.roles & (1 << i) != 0)
        .map(|(_, r)| r.to_string())
        .collect();
    let mut scope: Vec<Uuid> = c.scope.iter().map(|i| nodes[i % nodes.len()]).collect();
    scope.sort();
    scope.dedup();
    let mut children: Vec<Uuid> = c
        .children
        .iter()
        .map(|i| t.children[i % t.children.len()])
        .collect();
    children.sort();
    children.dedup();
    (
        t.id,
        ActorId(actor),
        PrincipalInfo {
            // Each role its own scope: role i keeps every (i+1)-th unit, so roles held together differ in scope
            // and a Cedar decision reading another role's scope would disagree with the SQL.
            scopes: roles
                .iter()
                .enumerate()
                .map(|(i, r): (usize, &String)| {
                    let own = scope.iter().copied().step_by(i + 1).collect();
                    (r.clone(), own)
                })
                .collect(),
            // Each role its own children too: role i keeps every (i+1)-th child, from the last one back.
            children: roles
                .iter()
                .enumerate()
                .map(|(i, r): (usize, &String)| {
                    let own = children.iter().rev().copied().step_by(i + 1).collect();
                    (r.clone(), own)
                })
                .collect(),
            roles,
            units: Default::default(),
            paired: Default::default(),
            ..Default::default()
        },
    )
}

/// Rows the kernel's own renderer admits, and the rows the public renderer admits written into another query: the
/// table under an alias, two parameters bound before the residual's, and a target that calls every column
/// non-null (an optional Cedar attribute must keep its NULL check anyway). Both must be the same set.
async fn via_sql(k: &Kernel, t: TenantId, r: &Residual) -> Result<BTreeSet<Uuid>, TestCaseError> {
    let fail = |e: crate::KernelError| TestCaseError::fail(e.to_string());
    let mut b = Binder::new(t);
    let cond = match r {
        Residual::Never => return Ok(BTreeSet::new()),
        Residual::Always => "true".to_string(),
        Residual::Conditional(c) => render(c, &mut b).map_err(fail)?,
    };
    let own = Built {
        sql: format!("SELECT id, tenant_id FROM occurrences WHERE tenant_id = $1 AND ({cond})"),
        params: b.into_params(),
    };
    let column = |a: &Attr| {
        Ok(SqlColumn {
            sql: format!("o.{}", a.column),
            nullable: false,
        })
    };
    let closure = |c: &'static str| Ok(c.to_string());
    let target = SqlTarget {
        tenant: "$1",
        params_before: 2,
        column: &column,
        closure: &closure,
    };
    let rs = r.to_sql(&target).map_err(fail)?;
    let mut params = vec![Param::Uuid(t.0), Param::Int8(0)];
    params.extend(rs.params.into_iter().map(|p| match p {
        SqlParam::Uuid(u) => Param::Uuid(u),
        SqlParam::Text(s) => Param::Text(s),
        SqlParam::Int8(n) => Param::Int8(n),
        SqlParam::UuidArray(v) => Param::UuidArray(v),
        SqlParam::TextArray(v) => Param::TextArray(v),
    }));
    let mapped = Built {
        sql: format!(
            "SELECT o.id, o.tenant_id FROM occurrences o WHERE o.tenant_id = $1 AND $2::bigint = 0 AND ({})",
            rs.sql
        ),
        params,
    };
    let (pool, _) = k.router.route(t).await.unwrap();
    let mut sets = vec![];
    for built in [own, mapped] {
        let tx = TenantTx::begin(pool, t, true).await.unwrap();
        let rows = tx
            .query(&built)
            .await
            .map_err(|e| TestCaseError::fail(format!("{e}\n{}", built.sql)))?;
        tx.commit().await.unwrap();
        let mut out = BTreeSet::new();
        for row in rows {
            let tenant: Uuid = row.get(1);
            prop_assert_eq!(tenant, t.0, "cross-tenant row");
            out.insert(row.get::<_, Uuid>(0));
        }
        sets.push(out);
    }
    let diff: Vec<_> = sets[0].symmetric_difference(&sets[1]).take(3).collect();
    prop_assert!(
        diff.is_empty(),
        "public renderer differs from the kernel's: own {} mapped {} e.g. {diff:?}\nresidual {}",
        sets[0].len(),
        sets[1].len(),
        r.to_text()
    );
    Ok(sets.swap_remove(0))
}

fn via_point(
    eng: &AccessEngine,
    w: &World,
    t: TenantId,
    actor: ActorId,
    p: &PrincipalInfo,
    action: &str,
) -> BTreeSet<Uuid> {
    let mut base: Vec<Value> = match principal_entities(t, actor, p) {
        Value::Array(v) => v
            .into_iter()
            .filter(|e| e["uid"]["type"] != "OrgUnit" && e["uid"]["type"] != "Tenant")
            .collect(),
        _ => unreachable!(),
    };
    for x in &w.tenants {
        base.push(
            json!({"uid": {"type": "Tenant", "id": x.id.to_string()}, "attrs": {}, "parents": []}),
        );
    }
    base.extend(w.tree.iter().cloned());
    // All records in one entity store: each decision only names its resource.
    for r in &w.recs {
        let mut attrs = json!({
            "tenant": ent("Tenant", &r.tenant.to_string()), "site": ent("OrgUnit", &r.o.site.to_string()),
            "provider": ent("User", &r.o.provider.to_string()),
            "status": r.o.status, "starts_at": r.o.starts_at, "ends_at": r.o.starts_at + 3600,
            // The column's default: the seed rows do not set a delivery mode.
            "mode": "in_person",
            "kind": r.kind, "participants": ent("People", &r.id.to_string()),
            "bookers": ent("People", &format!("{}-bookers", r.id)),
        });
        if r.kind != "field_event" {
            attrs["beneficiary"] = ent("User", &r.o.beneficiary.to_string());
        }
        if let Some(s) = r.o.substitute {
            attrs["substitute"] = ent("User", &s.to_string());
        }
        for (id, who) in [
            (r.id.to_string(), &r.people),
            (format!("{}-bookers", r.id), &r.bookers),
        ] {
            let on = who
                .iter()
                .map(|u| json!({"type": "User", "id": u.to_string()}));
            let on: Vec<Value> = on.collect();
            base.push(json!({"uid": {"type": "People", "id": id}, "attrs": {}, "parents": on}));
        }
        base.push(json!({"uid": {"type": "Occurrence", "id": r.id.to_string()}, "attrs": attrs, "parents": []}));
    }
    let ents = Entities::from_json_value(Value::Array(base), Some(&eng.schema)).unwrap();
    let ctx =
        Context::from_pairs([("now".to_string(), RestrictedExpression::new_long(NOW))]).unwrap();
    let az = Authorizer::new();
    let principal = uid("User", &actor.0.to_string()).unwrap();
    let act = uid("Action", action).unwrap();
    let mut out = BTreeSet::new();
    for r in &w.recs {
        let res = uid("Occurrence", &r.id.to_string()).unwrap();
        let req = Request::new(
            principal.clone(),
            act.clone(),
            res,
            ctx.clone(),
            Some(&eng.schema),
        )
        .unwrap();
        if az.is_authorized(&req, &eng.policies, &ents).decision() == Decision::Allow {
            out.insert(r.id);
        }
    }
    out
}

#[test]
fn sql_filter_equals_point_decisions() {
    property(AccessEngine::builtin().unwrap(), "pack policies");
}

/// Optional attributes read without `has` (here `substitute`, a nullable column). In Cedar the read is an error
/// when the attribute is absent, and an erroring policy does not apply, permit or forbid; `unless` and `!` must
/// not turn that error into a grant. Strict validation refuses these policies (see
/// `access_shapes::unguarded_optional_attribute_is_refused_at_publish`); this checks the SQL rendering on its own,
/// against Cedar's authorizer, one policy set at a time. `{u}` is a tutor of the first tenant.
const NULLABLE_POLICIES: [&str; 8] = [
    r#"permit (principal, action, resource) when { ["planned", "archived"].contains(resource.status) && !(["field_event"].contains(resource.kind)) };"#,
    r#"permit (principal, action, resource) unless { resource.substitute == User::"{u}" };"#,
    r#"permit (principal, action, resource) when { resource.substitute == User::"{u}" || resource.status == "planned" };"#,
    r#"permit (principal, action, resource) when { resource.status == "done" || resource.substitute == User::"{u}" };"#,
    r#"permit (principal, action, resource) when { !(resource.substitute == User::"{u}" && resource.status == "done") };"#,
    r#"permit (principal, action, resource) when { if resource.substitute == User::"{u}" then resource.status == "done" else false };"#,
    r#"permit (principal, action, resource) when { resource.substitute != User::"{u}" };"#,
    r#"permit (principal, action, resource) when { resource.status != "archived" };
       forbid (principal, action, resource) unless { resource.substitute != User::"{u}" || resource.status == "done" };"#,
];

#[test]
fn nullable_attributes_under_unless_match_cedar() {
    let schema = crate::schema::cedar_schema(&Catalog::builtin());
    assert!(
        schema.contains("substitute?: User"),
        "substitute must be optional in the schema"
    );
    let rt = tokio::runtime::Runtime::new().unwrap();
    let Some(db) = rt.block_on(TestDb::new()) else {
        return;
    };
    let w = rt.block_on(seed(&db));
    let k = db.kernel(std::sync::Arc::new(StaticDirectory::default()), NOW, 2, &[]);
    let cat = Catalog::builtin();
    let map = cat.table("occurrences").unwrap().access.clone().unwrap();
    let t = &w.tenants[0];
    let mut checked = 0;
    for tutor in t.tutors.iter().take(3) {
        let p = PrincipalInfo::default();
        for src in NULLABLE_POLICIES {
            let src = src.replace("{u}", &tutor.to_string());
            let eng = AccessEngine::unvalidated(&schema, &src).unwrap();
            let r = eng.residual_without_tpe(&map).unwrap();
            let sql = rt.block_on(via_sql(&k, t.id, &r)).unwrap();
            let point = via_point(&eng, &w, t.id, ActorId(*tutor), &p, "view");
            // Only this tenant's records can be in the SQL result; Cedar's answer is restricted the same way.
            let point: BTreeSet<Uuid> = point
                .into_iter()
                .filter(|id| w.recs.iter().any(|r| r.id == *id && r.tenant == t.id))
                .collect();
            let diff: Vec<_> = sql.symmetric_difference(&point).take(3).collect();
            assert!(
                diff.is_empty(),
                "{src}\nsql {} point {} e.g. {diff:?}\nresidual {r:?}",
                sql.len(),
                point.len()
            );
            checked += 1;
        }
    }
    eprintln!("nullable property: {checked} policy sets, 0 mismatches");
    drop(k);
    rt.block_on(db.drop_all(&[]));
}

fn property(eng: AccessEngine, label: &str) {
    let rt = tokio::runtime::Runtime::new().unwrap();
    let Some(db) = rt.block_on(TestDb::new()) else {
        return;
    };
    let w = rt.block_on(seed(&db));
    let k = db.kernel(std::sync::Arc::new(StaticDirectory::default()), NOW, 2, &[]);
    let cat = Catalog::builtin();
    let map = cat.table("occurrences").unwrap().access.clone().unwrap();
    let cases = std::env::var("KERNEL_PROPTEST_CASES")
        .ok()
        .and_then(|s| u32::from_str(&s).ok())
        .unwrap_or(32);

    let strategy = (
        0..2usize,
        0..8u8,
        prop::collection::vec(0..16usize, 0..3),
        prop::collection::vec(0..60usize, 0..3),
        0..21usize,
        0..3usize,
    )
        .prop_map(|(tenant, roles, scope, children, actor, action)| Case {
            tenant,
            roles,
            scope,
            children,
            actor,
            action,
        });
    let mut runner = TestRunner::new(Config {
        cases,
        failure_persistence: None,
        ..Config::default()
    });
    let decisions = std::cell::Cell::new(0usize);
    let result = runner.run(&strategy, |c| {
        let (t, actor, p) = principal(&w, &c);
        let action = ACTIONS[c.action];
        let r = eng
            .residual(&map, t, actor, &p, action, NOW)
            .map_err(|e| TestCaseError::fail(e.to_string()))?;
        let sql = rt.block_on(via_sql(&k, t, &r))?;
        let point = via_point(&eng, &w, t, actor, &p, action);
        decisions.set(decisions.get() + w.recs.len());
        let diff: Vec<_> = sql.symmetric_difference(&point).take(3).collect();
        prop_assert!(
            diff.is_empty(),
            "{c:?} {action}: sql {} point {} e.g. {diff:?}\nresidual {r:?}",
            sql.len(),
            point.len()
        );
        Ok(())
    });
    if let Err(e) = result {
        panic!("{e}");
    }
    eprintln!(
        "cedar property ({label}): {cases} cases, {} decisions, 0 mismatches",
        decisions.get()
    );
    drop(k);
    rt.block_on(db.drop_all(&[]));
}
