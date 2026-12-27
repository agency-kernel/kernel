//! A policy reading a list of the record (`kind: list`, a multi-select): `resource.labels.contains("a")`. The SQL admits
//! exactly the rows Cedar's authorizer allows, an empty list and no list included; every other use of a list fails
//! closed.
use std::collections::BTreeSet;

use cedar_policy::{Authorizer, Context, Decision, Entities, Request, RestrictedExpression};
use kernel_api::{ActorId, TenantId};
use serde_json::{Value, json};
use uuid::Uuid;

use super::fixtures::NOW;
use super::harness::TestDb;
use crate::KernelError;
use crate::access::{
    AccessEngine, PrincipalInfo, Residual, SqlColumn, SqlParam, SqlTarget, principal_entities, uid,
};
use crate::catalog::{AccessMap, Attr, AttrKind, Catalog};

const SCHEMA: &str = r#"
entity Tenant;
entity OrgUnit in [OrgUnit];
entity Role { scope: Set<OrgUnit>, children: Set<User>, units: Set<OrgUnit>, paired: Set<User>,
              groups: Set<Group>, areas: Set<String>, reads: Set<String>, hides: Set<Group>, rights: Set<String>, };
entity Group;
entity User in [Role] { tenant: Tenant, };
entity Occurrence { tenant: Tenant, status: String, labels?: Set<String>, };
action "view" appliesTo { principal: [User], resource: [Occurrence], context: { now: Long } };
"#;

fn map() -> AccessMap {
    let mut m = Catalog::builtin()
        .table("occurrences")
        .unwrap()
        .access
        .clone()
        .unwrap();
    m.attrs.insert(
        "labels",
        Attr {
            column: "labels",
            kind: AttrKind::StringSet,
            ent_type: None,
            nullable: true,
            people: None,
        },
    );
    m
}

/// What a row may hold: nothing, an empty list, the value alone, among others, and values that only look like it.
fn rows() -> Vec<Option<Value>> {
    vec![
        None,
        Some(json!([])),
        Some(json!(["a"])),
        Some(json!(["b", "a"])),
        Some(json!(["b"])),
        Some(json!(["ab", "A", " a", "a,b"])),
    ]
}

/// Read only where the list is set, as strict validation asks.
const GUARDED: [&str; 4] = [
    r#"permit (principal, action, resource) when { if resource has labels then resource.labels.contains("a") else true };"#,
    r#"permit (principal in Role::"tutor", action, resource) when { resource has labels && resource.labels.contains("a") };"#,
    r#"permit (principal, action, resource);
       forbid (principal, action, resource) when { resource has labels && !resource.labels.contains("a") };"#,
    r#"permit (principal, action, resource) when { if resource has labels then resource.labels.isEmpty() else true };"#,
];

/// Read where it may be absent: an error in Cedar, so that policy does not apply, permit or forbid.
const UNGUARDED: [&str; 5] = [
    r#"permit (principal, action, resource) unless { resource.labels.contains("a") };"#,
    r#"permit (principal, action, resource) when { !resource.labels.contains("a") };"#,
    r#"permit (principal, action, resource);
       forbid (principal, action, resource) when { !resource.labels.contains("a") };"#,
    r#"permit (principal, action, resource) when { !resource.labels.isEmpty() };"#,
    r#"permit (principal, action, resource);
       forbid (principal, action, resource) when { !resource.labels.isEmpty() };"#,
];

fn allowed(eng: &AccessEngine, t: TenantId, a: ActorId, p: &PrincipalInfo) -> BTreeSet<usize> {
    let Value::Array(base) = principal_entities(t, a, p) else {
        unreachable!()
    };
    rows()
        .into_iter()
        .enumerate()
        .filter(|(i, labels)| {
            let mut attrs = json!({ "tenant": {"__entity": {"type": "Tenant", "id": t.to_string()}}, "status": "planned" });
            if let Some(l) = labels {
                attrs["labels"] = l.clone();
            }
            let mut ents = base.clone();
            ents.push(json!({"uid": {"type": "Occurrence", "id": i.to_string()}, "attrs": attrs, "parents": []}));
            let ents = Entities::from_json_value(Value::Array(ents), Some(&eng.schema)).unwrap();
            let ctx =
                Context::from_pairs([("now".to_string(), RestrictedExpression::new_long(NOW))])
                    .unwrap();
            let req = Request::new(
                uid("User", &a.0.to_string()).unwrap(),
                uid("Action", "view").unwrap(),
                uid("Occurrence", &i.to_string()).unwrap(),
                ctx,
                Some(&eng.schema),
            )
            .unwrap();
            let d = Authorizer::new().is_authorized(&req, &eng.policies, &ents);
            d.decision() == Decision::Allow
        })
        .map(|(i, _)| i)
        .collect()
}

async fn admitted(db: &TestDb, r: &Residual) -> BTreeSet<usize> {
    // The target calls the column non-null: an optional attribute keeps its check anyway.
    let column = |a: &Attr| {
        Ok(SqlColumn {
            sql: format!("v.{}", a.column),
            nullable: false,
        })
    };
    let closure = |c: &'static str| Ok(c.to_string());
    let out = r
        .to_sql(&SqlTarget {
            tenant: "$1",
            params_before: 1,
            column: &column,
            closure: &closure,
        })
        .unwrap();
    let rows = Value::Array(
        rows()
            .into_iter()
            .enumerate()
            .map(|(i, l)| json!({ "n": i, "labels": l }))
            .collect(),
    );
    let sql = format!(
        "SELECT v.n FROM (SELECT (x->>'n')::int8 AS n, NULLIF(x->'labels', 'null'::jsonb) AS labels
           FROM jsonb_array_elements($1::text::jsonb) x) v WHERE {}",
        out.sql
    );
    let rows = rows.to_string();
    let mut params: Vec<Box<dyn tokio_postgres::types::ToSql + Sync>> = vec![Box::new(rows)];
    for p in out.params {
        params.push(match p {
            SqlParam::Text(s) => Box::new(s),
            SqlParam::Int8(n) => Box::new(n),
            other => panic!("no reference is bound here: {other:?}"),
        });
    }
    let params: Vec<_> = params.iter().map(|p| p.as_ref()).collect();
    let admin = db.admin().await;
    admin
        .query(&sql, &params)
        .await
        .unwrap_or_else(|e| panic!("{e}\n{sql}"))
        .iter()
        .map(|r| r.get::<_, i64>(0) as usize)
        .collect()
}

#[tokio::test]
async fn a_list_admits_the_rows_cedar_allows() {
    let Some(db) = TestDb::new().await else {
        return;
    };
    let (t, a) = (TenantId(Uuid::new_v4()), ActorId(Uuid::new_v4()));
    let mut seen = vec![];
    for role in ["tutor", "learner"] {
        let p = PrincipalInfo::single(role, vec![], vec![]);
        for (src, guarded) in GUARDED
            .map(|p| (p, true))
            .into_iter()
            .chain(UNGUARDED.map(|p| (p, false)))
        {
            assert_eq!(
                AccessEngine::new(SCHEMA, src).is_ok(),
                guarded,
                "strict validation: {src}"
            );
            let eng = AccessEngine::unvalidated(SCHEMA, src).unwrap();
            // A guarded policy goes the way a request does; the others only show the SQL on its own.
            let r = if guarded {
                eng.residual(&map(), t, a, &p, "view", NOW).unwrap()
            } else {
                eng.residual_without_tpe(&map()).unwrap()
            };
            let (sql, cedar) = (admitted(&db, &r).await, allowed(&eng, t, a, &p));
            let asked = if src.contains("isEmpty") {
                "whether it is empty"
            } else {
                "for a value"
            };
            assert_eq!(
                sql.contains(&0),
                cedar.contains(&0),
                "a record without a list, asked {asked}, is not answered as in Cedar, as a {role}: {src}"
            );
            assert_eq!(
                sql, cedar,
                "a list read in SQL is not the list Cedar reads, as a {role}: {src}\n{r:?}"
            );
            seen.push(sql);
        }
    }
    // The answers themselves, so that both sides being wrong together shows: every row without a list or with "a".
    assert_eq!(
        seen[0],
        BTreeSet::from([0, 2, 3]),
        "no list, or one with it"
    );
    assert_eq!(seen[1], BTreeSet::from([2, 3]), "a tutor, by the list");
    assert_eq!(seen[3], BTreeSet::from([0, 1]), "no list, or an empty one");
    assert_eq!(
        seen[10],
        BTreeSet::new(),
        "a learner, by the tutors' policy"
    );
    db.drop_all(&[]).await;
}

/// Anything but `contains` with one value and `isEmpty` is refused, so it denies.
#[test]
fn any_other_use_of_a_list_fails_closed() {
    for body in [
        r#"resource.labels == ["a"]"#,
        r#"resource.labels == resource.labels"#,
        r#"resource.labels.containsAny(["a", "b"])"#,
        r#"resource.labels.containsAll(["a"])"#,
        r#"resource.labels.contains(resource.status)"#,
    ] {
        let src = format!(
            "permit (principal, action, resource) when {{ resource has labels && {body} }};"
        );
        let eng = AccessEngine::new(SCHEMA, &src).unwrap();
        let r = eng.residual(
            &map(),
            TenantId(Uuid::new_v4()),
            ActorId(Uuid::new_v4()),
            &PrincipalInfo::default(),
            "view",
            NOW,
        );
        assert!(
            matches!(r, Err(KernelError::AccessShape(_))),
            "a list used otherwise than by `contains` is translated: {body}: {r:?}"
        );
    }
}

/// The roles page words it.
#[test]
fn a_list_is_worded() {
    use crate::access::{Clause, StandIns};
    let t = TenantId(Uuid::new_v4());
    let p = StandIns::new(NOW);
    let said = |body: &str| {
        let src = format!(
            r#"permit (principal, action, resource is Occurrence) when {{ resource.tenant == principal.tenant && resource has labels && {body} }};"#
        );
        let eng = AccessEngine::new(SCHEMA, &src).unwrap();
        let r = eng
            .residual(
                &map(),
                t,
                ActorId(p.actor()),
                &p.principal("tutor"),
                "view",
                NOW,
            )
            .unwrap();
        p.explain(&r, t).when
    };
    let clause = |op| {
        vec![vec![Clause::Compare {
            field: "labels".into(),
            op,
            value: json!("a"),
        }]]
    };
    assert_eq!(
        said(r#"resource.labels.contains("a")"#),
        clause("holds"),
        "a list with a value is not worded"
    );
    assert_eq!(said(r#"!resource.labels.contains("a")"#), clause("lacks"));
    let empty = Clause::IsUnset {
        field: "labels".into(),
    };
    assert_eq!(said("resource.labels.isEmpty()"), vec![vec![empty]]);
}
