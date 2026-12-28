//! Seeds test tenants from a JSON spec through the kernel and the real HTTP routes, with the test clock and channel
//! capture (ADR 023). Shared by the `seeded` example (browser tests) and the acceptance tests, so both run on the
//! same data. Entity-agnostic: the spec names org units, members, blueprints, fields and routes.
//!
//! Per tenant, in order:
//! - `org`: `[key, parent key or null, name?]`;
//! - `members`: `{key, role, unit, scope?, extra_roles?, children?, sms?}` (bootstrapped; `children` are member
//!   keys; `sms` a verified number for session updates);
//! - `records`: `{entity: [{key?, field: value}]}`, created through the records port as the first member;
//! - `steps`: `{key?, as, method?, path, body?, idempotency_key?, status?}`, real requests through the app as
//!   member `as` (commands, `/test/clock`, `/test/timers/run`); `status` is the expected one (default: a success).
//!
//! `operators` (beside `tenants`): `[role, ...]`, the platform's own people (ADR 029), one per role; see [`operators`].
//!
//! `@key` strings (whole values in records and bodies, `/`-separated segments and query values in paths) are replaced
//! by the uuid of that org unit, member, record or step result. A step answering `{id}` names it `key`; one answering
//! `{series, occurrences}` (series create) names the series `key` and its occurrences `key.0`, `key.1`, ...;
//! one answering `{items}` (a list) names its rows the same way.
#![allow(dead_code)]

use std::collections::BTreeMap;
use std::sync::Arc;

use adapter_channels::CaptureChannels;
use axum::body::Body;
use axum::http::Request;
use http_body_util::BodyExt;
use kernel::SystemClock;
use kernel::testkit::TestDb;
use kernel_api::{ActorId, Clock, Records, RequestCtx, TenantId, Uuid};
use serde_json::{Value as J, json};
use server::{AppState, DevAuth, OPERATOR_ISSUER, Shared, app};
use tower::ServiceExt;

/// The scenario set of the planning cut (docs/planning-module.md §5 step 15, §6), at two agencies.
pub const CUT: &str = include_str!("cut.json");

/// Session reports: past sessions with their sections opened, one left as a draft to write and one validated (its
/// family reads it), for the reports screens and their live tests.
pub const REPORTS: &str = include_str!("reports.json");

/// One seeded tenant: its id, the uuid of every key, and a token per member.
#[derive(Debug, Clone)]
pub struct Seeded {
    pub tenant: TenantId,
    pub ids: BTreeMap<String, Uuid>,
    pub tokens: BTreeMap<String, String>,
}

impl Seeded {
    pub fn id(&self, key: &str) -> Uuid {
        *self
            .ids
            .get(key)
            .unwrap_or_else(|| panic!("no seeded key {key}"))
    }

    pub fn tok(&self, key: &str) -> &str {
        self.tokens
            .get(key)
            .unwrap_or_else(|| panic!("no token for {key}"))
    }

    pub fn json(&self) -> J {
        json!({
            "tenant": self.tenant.0.to_string(),
            "tokens": self.tokens,
            "ids": self.ids.iter().map(|(k, v)| (k.clone(), v.to_string())).collect::<BTreeMap<_, _>>(),
        })
    }
}

/// A throw-away database (`KERNEL_TEST_DB`) and the app state over it, with the test clock and captured channels.
pub async fn world() -> Option<(TestDb, Shared)> {
    world_of(DevAuth::generate()).await
}

/// As [`world`], for a spec with `operators`: the platform routes open to an operator's token. Without them there is no
/// such door, as in a deployment that names no operator audience.
pub async fn world_with_operators() -> Option<(TestDb, Shared)> {
    world_of(DevAuth::generate().with_operators()).await
}

async fn world_of(auth: DevAuth) -> Option<(TestDb, Shared)> {
    let db = TestDb::new().await?;
    let test_clock = Arc::new(testkit::ControlledClock::new(Arc::new(SystemClock)));
    let clock: Arc<dyn Clock> = test_clock.clone();
    let m = manifest::tutoring();
    let s = Arc::new(AppState {
        kernel: Arc::new(db.kernel(clock.clone())),
        channels: Arc::new(CaptureChannels::new()),
        clock,
        manifest: m,
        occurrence_blueprint: Arc::new(m.blueprint("occurrence").cloned().expect("pack")),
        auth: auth.into(),
        edge: Default::default(),
        test_clock,
    });
    // The modules' write checks, as every role registers them at start: a seed's `records` are created before any
    // request reaches `app` (which registers them again, harmlessly), and the kernel refuses a judged write without one.
    server::register_write_checks(&s.kernel, s.clock.clone(), s.manifest);
    Some((db, s))
}

fn resolve(v: &J, ids: &BTreeMap<String, Uuid>) -> J {
    let look = |k: &str| {
        ids.get(k)
            .unwrap_or_else(|| panic!("unknown ref @{k}"))
            .to_string()
    };
    match v {
        J::String(s) if s.starts_with('@') => json!(look(&s[1..])),
        J::Array(a) => J::Array(a.iter().map(|x| resolve(x, ids)).collect()),
        J::Object(o) => J::Object(
            o.iter()
                .map(|(k, x)| (k.clone(), resolve(x, ids)))
                .collect(),
        ),
        other => other.clone(),
    }
}

fn resolve_path(p: &str, ids: &BTreeMap<String, Uuid>) -> String {
    let (path, query) = p.split_once('?').map_or((p, None), |(a, b)| (a, Some(b)));
    let path = path
        .split('/')
        .map(|seg| match seg.strip_prefix('@') {
            Some(k) => ids
                .get(k)
                .unwrap_or_else(|| panic!("unknown ref @{k} in {p}"))
                .to_string(),
            None => seg.to_string(),
        })
        .collect::<Vec<_>>()
        .join("/");
    // Query values may name a key too (`f.section_id=@key`).
    let query = query.map(|q| {
        q.split('&')
            .map(|kv| match kv.split_once("=@") {
                Some((k, key)) => format!(
                    "{k}={}",
                    ids.get(key)
                        .unwrap_or_else(|| panic!("unknown ref @{key} in {p}"))
                ),
                None => kv.to_string(),
            })
            .collect::<Vec<_>>()
            .join("&")
    });
    query.map_or(path.clone(), |q| format!("{path}?{q}"))
}

/// Sends one request through the app; answers (status, JSON body or null).
pub async fn call(
    s: &Shared,
    method: &str,
    path: &str,
    tok: &str,
    key: Option<&str>,
    body: Option<J>,
) -> (u16, J) {
    let mut b = Request::builder()
        .method(method)
        .uri(path)
        .header("authorization", format!("Bearer {tok}"));
    if let Some(k) = key {
        b = b.header("idempotency-key", k);
    }
    let req = match body {
        Some(j) => b
            .header("content-type", "application/json")
            .body(Body::from(j.to_string()))
            .unwrap(),
        None => b.body(Body::empty()).unwrap(),
    };
    let resp = app(s.clone()).oneshot(req).await.unwrap();
    let st = resp.status().as_u16();
    let bytes = resp.into_body().collect().await.unwrap().to_bytes();
    (st, serde_json::from_slice(&bytes).unwrap_or(J::Null))
}

/// Seeds every tenant of `spec`; answers them by tenant key, in spec order.
pub async fn seed(db: &TestDb, s: &Shared, spec: &J) -> Vec<(String, Seeded)> {
    let mut out = vec![];
    for t in spec["tenants"].as_array().expect("tenants") {
        let key = t["key"].as_str().expect("tenant key").to_string();
        out.push((key, seed_tenant(db, s, t).await));
    }
    out
}

/// The operators `spec` asks for: per role a listed operator and a token of theirs, valid as long as a member's. They
/// are no member of any tenant, and their tokens open the platform routes only.
pub async fn operators(db: &TestDb, s: &Shared, spec: &J) -> BTreeMap<String, String> {
    let mut out = BTreeMap::new();
    let Some(roles) = spec.get("operators") else {
        return out;
    };
    for role in roles.as_array().expect("operators: a list of roles") {
        let role = role.as_str().expect("operator role");
        db.add_operator(OPERATOR_ISSUER, role, role).await;
        let token = s.auth.issue_operator(role, 86_400).expect("operator token");
        out.insert(role.to_string(), token);
    }
    out
}

async fn seed_tenant(db: &TestDb, s: &Shared, t: &J) -> Seeded {
    let tenant = TenantId(Uuid::new_v4());
    db.add_tenant(tenant, true).await;
    let mut ids: BTreeMap<String, Uuid> = BTreeMap::new();
    let mut nodes = vec![];
    for n in t["org"].as_array().expect("org") {
        let (k, parent) = (n[0].as_str().expect("org key"), n[1].as_str());
        // Optional third item: the unit's name (its label wherever a record references it).
        let name = n.get(2).and_then(J::as_str).unwrap_or(k).to_string();
        let id = Uuid::new_v4();
        ids.insert(k.into(), id);
        nodes.push((id, parent.map(|p| ids[p]), name));
    }
    let named: Vec<(Uuid, Option<Uuid>, &str)> =
        nodes.iter().map(|(i, p, n)| (*i, *p, n.as_str())).collect();
    db.add_org_named(tenant, &named).await;
    let members = t["members"].as_array().expect("members");
    for mb in members {
        ids.insert(mb["key"].as_str().unwrap().into(), Uuid::new_v4());
    }
    let mut tokens = BTreeMap::new();
    for mb in members {
        let key = mb["key"].as_str().unwrap();
        let actor = ids[key];
        let scope: Vec<Uuid> = mb["scope"]
            .as_array()
            .map(|a| a.iter().map(|x| ids[x.as_str().unwrap()]).collect())
            .unwrap_or_default();
        let unit = ids[mb["unit"].as_str().unwrap()];
        let role = mb["role"].as_str().unwrap();
        match mb["children"].as_array() {
            // A guardian of these children (the testkit's bound-parameter insert; its role is `parent`).
            Some(children) => {
                assert_eq!(role, "parent", "{key}: only a parent has children");
                let list: Vec<Uuid> = children.iter().map(|c| ids[c.as_str().unwrap()]).collect();
                db.add_guardian(tenant, ActorId(actor), unit, &list).await;
            }
            None => {
                db.bootstrap_member(tenant, ActorId(actor), unit, role, &scope)
                    .await
            }
        }
        for r in mb["extra_roles"].as_array().into_iter().flatten() {
            db.bootstrap_member(tenant, ActorId(actor), unit, r.as_str().unwrap(), &[])
                .await;
        }
        if let Some(number) = mb["sms"].as_str() {
            db.add_contact_point(
                tenant,
                kernel::testkit::ContactPoint::verified(actor, "sms", number, &["session_updates"]),
            )
            .await;
        }
        tokens.insert(
            key.to_string(),
            s.auth.issue(tenant, ActorId(actor), 86_400).expect("token"),
        );
    }
    let first = ids[members[0]["key"].as_str().unwrap()];
    let ctx = RequestCtx::user(tenant, ActorId(first));
    for (entity, rows) in t["records"].as_object().into_iter().flatten() {
        let table = &s
            .manifest
            .blueprint(entity)
            .unwrap_or_else(|| panic!("no blueprint {entity}"))
            .table;
        for row in rows.as_array().expect("rows") {
            let mut rec = kernel_api::Record::new();
            for (f, v) in row.as_object().unwrap() {
                if f == "key" {
                    continue;
                }
                rec.insert(
                    f.clone(),
                    s.kernel
                        .value_of(table, f, &resolve(v, &ids))
                        .expect("value"),
                );
            }
            let r = s
                .kernel
                .create(&ctx, table, rec)
                .await
                .unwrap_or_else(|e| panic!("{entity}: {e}"));
            if let (Some(k), Some(kernel_api::Value::Uuid(id))) = (row["key"].as_str(), r.get("id"))
            {
                ids.insert(k.into(), *id);
            }
        }
    }
    for step in t["steps"].as_array().into_iter().flatten() {
        let who = step["as"].as_str().expect("step.as");
        let path = resolve_path(step["path"].as_str().expect("step.path"), &ids);
        let body = step.get("body").map(|b| resolve(b, &ids));
        let method = step["method"]
            .as_str()
            .unwrap_or(if body.is_some() { "POST" } else { "GET" });
        let (st, j) = call(
            s,
            method,
            &path,
            &tokens[who],
            step["idempotency_key"].as_str(),
            body,
        )
        .await;
        match step["status"].as_u64() {
            Some(want) => assert_eq!(u64::from(st), want, "{method} {path}: {j}"),
            None => assert!((200..300).contains(&st), "{method} {path}: {st} {j}"),
        }
        if let Some(k) = step["key"].as_str() {
            let id_of = |v: &J| v.as_str().and_then(|x| Uuid::parse_str(x).ok());
            if let Some(id) = id_of(&j["id"]).or_else(|| id_of(&j["series"]["id"])) {
                ids.insert(k.into(), id);
            }
            let listed = j["occurrences"]
                .as_array()
                .or_else(|| j["items"].as_array());
            for (i, o) in listed.into_iter().flatten().enumerate() {
                if let Some(id) = id_of(&o["id"]) {
                    ids.insert(format!("{k}.{i}"), id);
                }
            }
        }
    }
    Seeded {
        tenant,
        ids,
        tokens,
    }
}
