//! Client diagnostics (kernel `diagnostics`, k-client-diagnostics): a report is a closed schema, kept scrubbed with
//! only its tenant and its hour, only where the platform and the tenant both keep them; purged after the tenant's
//! retention (never more than the platform's).
use std::sync::Arc;

use chrono::{DateTime, TimeDelta, Utc};
use kernel_api::{ActorId, PortError, TenantId};
use serde_json::{Value as J, json};
use tokio_postgres::Client;
use uuid::Uuid;

use super::fixtures::*;
use super::harness::TestDb;
use crate::diagnostics::{Report, scrub};
use crate::{AccessEngine, Kernel, KernelError, PrincipalInfo, StaticDirectory};

fn now() -> DateTime<Utc> {
    DateTime::from_timestamp(NOW, 0).unwrap()
}

fn code(e: impl Into<PortError>) -> String {
    e.into().reason().code
}

fn crash(message: &str) -> J {
    json!({ "kind": "crash", "client": "web", "app_version": "1.4.2", "platform": "web 18",
            "route": "/sessions/today", "message": message, "stack": "at render (main.js:10:4)" })
}

#[test]
fn what_may_name_a_person_is_scrubbed() {
    for (raw, kept) in [
        ("no user ada.l@example.test here", "no user [x] here"),
        ("GET /v1/x?to=ada%40example.test failed", "GET [x] failed"),
        ("no user ada%40example.test here", "no user [x] here"),
    ] {
        assert_eq!(scrub(raw), kept, "DIAGNOSTICS: AN EMAIL IS SCRUBBED: {raw}");
    }
    for (raw, kept) in [
        (
            "GET /v1/people?q=ada&page=2 failed",
            "GET /v1/people?[x] failed",
        ),
        (
            "GET /v1/people?name=O'Brien failed",
            "GET /v1/people?[x] failed",
        ),
        ("open /people#ada-lovelace", "open /people#[x]"),
    ] {
        assert_eq!(
            scrub(raw),
            kept,
            "DIAGNOSTICS: A URL QUERY IS SCRUBBED: {raw}"
        );
    }
    for (raw, kept) in [
        (
            "bad value \"Ada Lovelace\" in 'surname'",
            "bad value [x] in [x]",
        ),
        ("Couldn't find 'Ada Lovelace'", "Couldn't find [x]"),
        (
            "Unexpected token 'D', \"Dear Ada,\n\"... is not valid JSON",
            "Unexpected token [x], [x]... is not valid JSON",
        ),
        ("said “Ada” and «Lovelace»", "said [x]"),
        ("‘Ada’ left", "[x] left"),
        ("‹Ada› left", "[x] left"),
        ("„Ada“ left", "[x] left"),
        ("unclosed „Ada Lovelace", "unclosed [x]"),
        // `’` alone is the French apostrophe: it opens nothing
        ("l’adresse n’existe pas", "l’adresse n’existe pas"),
        ("unclosed \"Ada Lovelace", "unclosed [x]"),
        ("unclosed 'Ada Lovelace", "unclosed [x]"),
        ("name 'O'Brien' refused", "name [x] refused"),
    ] {
        assert_eq!(
            scrub(raw),
            kept,
            "DIAGNOSTICS: QUOTED TEXT IS SCRUBBED: {raw}"
        );
    }
    for (raw, kept) in [
        (
            "GET /v1/records/individual/0193f6a2-7c1e-7d3a-9b2f-5e8c4d1a0b6f 404",
            "GET /v1/records/individual/[x] 404",
        ),
        ("at 0193F6A2-7C1E-7D3A-9B2F-5E8C4D1A0B6F", "at [x]"),
    ] {
        assert_eq!(
            scrub(raw),
            kept,
            "DIAGNOSTICS: A RECORD ID IS SCRUBBED: {raw}"
        );
    }
    for (raw, kept) in [
        ("call +33 6 12 34 56 78 back", "call [x] back"),
        ("id 0612345678 unknown", "id [x] unknown"),
        (
            "call 06\u{a0}12\u{a0}34\u{a0}56\u{a0}78 back",
            "call [x] back",
        ),
        (
            "call 06\u{202f}12\u{202f}34\u{202f}56\u{202f}78 back",
            "call [x] back",
        ),
        ("call 06/12/34/56/78 back", "call [x] back"),
    ] {
        assert_eq!(
            scrub(raw),
            kept,
            "DIAGNOSTICS: A DIGIT RUN IS SCRUBBED: {raw}"
        );
    }
    assert_eq!(
        scrub("a\u{0}b\u{7}c\nd\te"),
        "abc\nd\te",
        "DIAGNOSTICS: CONTROL CHARACTERS ARE DROPPED"
    );
    // what says where it broke stays
    for raw in [
        "at render (main.js:10:4)",
        "TypeError: x is undefined",
        "at Object.call (https://app.example.test/assets/index-4f3a2b1c.js:12:3456)",
        "version 1.4.2 on android 15",
    ] {
        assert_eq!(scrub(raw), raw, "DIAGNOSTICS: WHERE IT BROKE STAYS");
    }
}

#[test]
fn a_report_outside_the_schema_is_refused_at_its_field() {
    assert!(Report::parse(&crash("boom")).is_ok());
    // a route is the screen's pattern, never its values
    let route = |r: &str| {
        let mut b = crash("boom");
        b["route"] = json!(r);
        Report::parse(&b).map(|_| ()).map_err(code)
    };
    assert_eq!(route("/people/{id}/sessions"), Ok(()));
    for r in [
        "/people/0193f6a2-7c1e-7d3a-9b2f-5e8c4d1a0b6f",
        "/call/0612345678",
    ] {
        assert_eq!(
            route(r),
            Err("diagnostics.invalid".to_string()),
            "DIAGNOSTICS: A ROUTE HOLDS ITS PATTERN, NOT ITS VALUES: {r}"
        );
    }
    let call = json!({ "kind": "call", "client": "native", "app_version": "1.4.2", "platform": "android 15",
                       "call_code": "media.permission_denied", "call_step": "join", "message": "no camera" });
    assert!(Report::parse(&call).is_ok());
    let with = |k: &str, v: J| {
        let mut b = crash("boom");
        b[k] = v;
        b
    };
    for (body, field) in [
        (json!([]), "body"),
        (with("email", json!("ada@example.test")), "email"),
        (with("actor", json!("x")), "actor"),
        (with("kind", json!("log")), "kind"),
        (with("client", json!("desktop")), "client"),
        (with("app_version", json!("1.0\nAda")), "app_version"),
        (with("route", json!("/people/Ada Lovelace")), "route"),
        (with("message", json!("  ")), "message"),
        (with("message", json!(3)), "message"),
        (with("call_code", json!("x")), "call_code"),
        (with("call_step", json!("join")), "call_step"),
    ] {
        let r = Report::parse(&body).map(|_| ()).map_err(code);
        assert_eq!(
            r,
            Err("diagnostics.invalid".to_string()),
            "DIAGNOSTICS: OUTSIDE THE SCHEMA IS REFUSED: {body}"
        );
        let Err(e) = Report::parse(&body) else {
            unreachable!()
        };
        assert_eq!(PortError::from(e).reason().params["field"], field, "{body}");
    }
    let mut no_code = call.clone();
    no_code.as_object_mut().unwrap().remove("call_code");
    assert!(
        Report::parse(&no_code).is_err(),
        "a call naming no call was kept"
    );
}

#[test]
fn a_long_message_or_stack_is_cut_not_refused() {
    let mut b = crash(&"a".repeat(5000));
    b["stack"] = json!("b".repeat(20_000));
    let r = Report::parse(&b).expect("kept").cut_to(1000, 8000);
    assert_eq!(r.message.chars().count(), 1000);
    assert_eq!(r.stack.unwrap().chars().count(), 8000);
}

struct World {
    _db: TestDb,
    admin: Client,
    k: Arc<Kernel>,
    a: TenantFx,
    b: TenantFx,
}

async fn world(platform: &[(&str, J)]) -> Option<World> {
    world_under(platform, AccessEngine::builtin().expect("policies")).await
}

async fn world_under(platform: &[(&str, J)], policies: AccessEngine) -> Option<World> {
    let db = TestDb::new().await?;
    let admin = db.admin().await;
    let (a, b) = (
        seed_tenant(&admin, "public").await,
        seed_tenant(&admin, "public").await,
    );
    add_tenant(&admin, a.id.0, "shared", None, None).await;
    add_tenant(&admin, b.id.0, "shared", None, None).await;
    let dir = StaticDirectory::default();
    for t in [&a, &b] {
        let tutor = PrincipalInfo {
            roles: vec!["tutor".into()],
            ..Default::default()
        };
        dir.insert(t.id, ActorId(t.tutors[0]), tutor);
    }
    let mut k = db.kernel_under(Arc::new(dir), NOW, manifest::tutoring(), policies);
    for (key, v) in platform {
        k = k
            .with_platform_setting(key, v.clone())
            .expect("platform value");
    }
    Some(World {
        _db: db,
        admin,
        k: Arc::new(k),
        a,
        b,
    })
}

impl World {
    async fn set(&self, t: TenantId, key: &str, v: J) {
        self.admin
            .execute(
                "DELETE FROM config_values WHERE tenant_id = $1 AND key = $2",
                &[&t.0, &key],
            )
            .await
            .unwrap();
        self.admin
            .execute(
                "INSERT INTO config_values (tenant_id, id, key, value) VALUES ($1, $2, $3, $4::text::jsonb)",
                &[&t.0, &Uuid::new_v4(), &key, &v.to_string()],
            )
            .await
            .unwrap();
    }
    async fn send(&self, t: &TenantFx, body: &J) -> Result<bool, String> {
        self.k
            .record_diagnostic(&ctx(t.id, t.tutors[0]), body)
            .await
            .map_err(code)
    }
    /// Every kept report of `t` as the database holds it: (message, hour).
    async fn kept(&self, t: TenantId) -> Vec<(String, DateTime<Utc>)> {
        self.admin
            .query(
                "SELECT message, hour FROM client_diagnostics WHERE tenant_id = $1 ORDER BY hour, message",
                &[&t.0],
            )
            .await
            .unwrap()
            .iter()
            .map(|r| (r.get(0), r.get(1)))
            .collect()
    }
    async fn old(&self, t: TenantId, days: i64, message: &str) {
        self.admin
            .execute(
                "INSERT INTO client_diagnostics (tenant_id, id, kind, client, app_version, platform, message, hour) \
                 VALUES ($1, $2, 'crash', 'web', '1', 'web', $3, $4)",
                &[&t.0, &Uuid::new_v4(), &message, &(now() - TimeDelta::days(days))],
            )
            .await
            .unwrap();
    }
}

#[tokio::test]
async fn a_report_is_kept_scrubbed_with_only_its_tenant_and_hour() {
    let Some(w) = world(&[]).await else {
        return;
    };
    let mut first = crash("no user ada@example.test");
    first["stack"] = json!("at load (ada@example.test:1:2)\nat open (/people?name=Ada:3:4)");
    assert_eq!(w.send(&w.a, &first).await, Ok(true));
    let hour = DateTime::from_timestamp(NOW - NOW % 3600, 0).unwrap();
    let kept = w.kept(w.a.id).await;
    assert_eq!(kept.len(), 1);
    let stack: String = w
        .admin
        .query_one(
            "SELECT stack FROM client_diagnostics WHERE tenant_id = $1",
            &[&w.a.id.0],
        )
        .await
        .unwrap()
        .get(0);
    assert_eq!(
        stack, "at load ([x]:1:2)\nat open (/people?[x])",
        "DIAGNOSTICS: THE STACK IS KEPT SCRUBBED"
    );
    let mut long = crash(&"é".repeat(3000));
    long["stack"] = json!("s".repeat(30_000));
    assert_eq!(w.send(&w.a, &long).await, Ok(true));
    let cut: (i32, i32) = {
        let r = w
            .admin
            .query_one(
                "SELECT length(message), length(stack) FROM client_diagnostics WHERE tenant_id = $1 AND message LIKE 'é%'",
                &[&w.a.id.0],
            )
            .await
            .unwrap();
        (r.get(0), r.get(1))
    };
    assert_eq!(
        cut,
        (1000, 8000),
        "DIAGNOSTICS: CUT TO THE PLATFORM'S LENGTHS"
    );
    assert_eq!(kept[0].0, "no user [x]", "DIAGNOSTICS: KEPT SCRUBBED");
    assert_eq!(kept[0].1, hour, "DIAGNOSTICS: KEPT BY THE HOUR ONLY");
    assert!(
        w.kept(w.b.id).await.is_empty(),
        "DIAGNOSTICS: A REPORT LANDED IN ANOTHER TENANT"
    );
    // the table holds no column that could name who sent it
    let cols: Vec<String> = w
        .admin
        .query(
            "SELECT column_name::text FROM information_schema.columns WHERE table_name = 'client_diagnostics'",
            &[],
        )
        .await
        .unwrap()
        .iter()
        .map(|r| r.get(0))
        .collect();
    for c in &cols {
        assert!(
            ![
                "actor",
                "actor_id",
                "account",
                "address",
                "ip",
                "created_at",
                "user_agent"
            ]
            .contains(&c.as_str()),
            "client_diagnostics keeps {c}"
        );
    }
    assert_eq!(
        w.send(&w.a, &json!({"kind": "crash"})).await,
        Err("diagnostics.invalid".to_string())
    );
    // someone who is not a member of the tenant sends nothing to it
    let stranger =
        w.k.record_diagnostic(&ctx(w.a.id, w.b.tutors[0]), &crash("from b"))
            .await;
    assert_eq!(stranger.map_err(code), Err(code(KernelError::Forbidden)));
    assert_eq!(
        w.kept(w.a.id).await.len(),
        2,
        "DIAGNOSTICS: A STRANGER'S REPORT WAS KEPT"
    );
}

#[tokio::test]
async fn diagnostics_off_for_the_platform_or_the_tenant_keep_nothing() {
    let Some(w) = world(&[]).await else {
        return;
    };
    w.set(w.b.id, "diagnostics.enabled", json!(false)).await;
    assert_eq!(w.send(&w.a, &crash("kept")).await, Ok(true));
    assert_eq!(
        w.send(&w.b, &crash("not kept")).await,
        Ok(false),
        "DIAGNOSTICS: KEPT WHERE THE TENANT TURNED THEM OFF"
    );
    assert_eq!(w.kept(w.a.id).await.len(), 1);
    assert!(
        w.kept(w.b.id).await.is_empty(),
        "DIAGNOSTICS: KEPT WHERE THE TENANT TURNED THEM OFF"
    );

    let Some(w) = world(&[("diagnostics.enabled", json!(false))]).await else {
        return;
    };
    w.set(w.a.id, "diagnostics.enabled", json!(true)).await;
    assert_eq!(
        w.send(&w.a, &crash("not kept")).await,
        Ok(false),
        "DIAGNOSTICS: A TENANT TURNED ON WHAT THE PLATFORM TURNED OFF"
    );
    assert!(
        w.kept(w.a.id).await.is_empty(),
        "DIAGNOSTICS: A TENANT TURNED ON WHAT THE PLATFORM TURNED OFF"
    );
}

#[tokio::test]
async fn reports_past_the_retention_go_and_a_tenant_only_shortens_it() {
    let Some(w) = world(&[("diagnostics.retention_days", json!(20))]).await else {
        return;
    };
    for t in [w.a.id, w.b.id] {
        w.old(t, 5, "5 days").await;
        w.old(t, 15, "15 days").await;
        w.old(t, 25, "25 days").await;
    }
    w.set(w.a.id, "diagnostics.retention_days", json!(10)).await;
    // above the platform's 20: the platform's holds
    w.set(w.b.id, "diagnostics.retention_days", json!(60)).await;
    assert_eq!(
        w.k.purge_diagnostics(w.a.id).await.map_err(code),
        Ok(2),
        "DIAGNOSTICS: PAST THE RETENTION GOES"
    );
    let left = |v: Vec<(String, DateTime<Utc>)>| v.into_iter().map(|(m, _)| m).collect::<Vec<_>>();
    assert_eq!(
        left(w.kept(w.a.id).await),
        ["5 days"],
        "DIAGNOSTICS: PAST THE RETENTION GOES"
    );
    assert_eq!(
        left(w.kept(w.b.id).await).len(),
        3,
        "DIAGNOSTICS: A PURGE REACHED ANOTHER TENANT"
    );
    assert_eq!(
        w.k.purge_diagnostics(w.b.id).await.map_err(code),
        Ok(1),
        "DIAGNOSTICS: THE PLATFORM'S RETENTION HOLDS"
    );
    assert_eq!(
        left(w.kept(w.b.id).await),
        ["15 days", "5 days"],
        "DIAGNOSTICS: THE PLATFORM'S RETENTION HOLDS"
    );
}

#[tokio::test]
async fn a_pack_that_lets_nobody_send_keeps_nothing() {
    let m = manifest::tutoring();
    let permit = "permit (principal, action == Action::\"create\", resource is Diagnostics)";
    assert_eq!(
        m.policies.matches(permit).count(),
        1,
        "the pack's grant moved"
    );
    let schema = crate::schema::cedar_schema(&crate::Catalog::from_manifest(m));
    let closed = AccessEngine::new(
        &schema,
        &m.policies
            .replace(permit, &permit.replace("permit", "forbid")),
    )
    .expect("policies");
    let Some(w) = world_under(&[], closed).await else {
        return;
    };
    let r = w.send(&w.a, &crash("not kept")).await;
    assert_eq!(
        r,
        Err(code(KernelError::Forbidden)),
        "DIAGNOSTICS: SENT WITHOUT THE PACK'S GRANT"
    );
    assert!(
        w.kept(w.a.id).await.is_empty(),
        "DIAGNOSTICS: SENT WITHOUT THE PACK'S GRANT"
    );
}

#[tokio::test]
async fn parallel_reports_keep_no_more_than_the_day_allows() {
    let Some(w) = world(&[("diagnostics.reports_per_day", json!(10))]).await else {
        return;
    };
    let tasks: Vec<_> = (0..30)
        .map(|_| {
            let k = w.k.clone();
            let c = ctx(w.a.id, w.a.tutors[0]);
            tokio::spawn(async move {
                k.record_diagnostic(&c, &crash("at once"))
                    .await
                    .map_err(code)
            })
        })
        .collect();
    let mut kept = 0;
    for t in tasks {
        if t.await.unwrap() == Ok(true) {
            kept += 1;
        }
    }
    assert_eq!(kept, 10, "DIAGNOSTICS: PARALLEL REPORTS PASS THE DAY'S CAP");
    assert_eq!(
        w.kept(w.a.id).await.len(),
        10,
        "DIAGNOSTICS: PARALLEL REPORTS PASS THE DAY'S CAP"
    );
}

#[tokio::test]
async fn past_the_reports_a_day_more_are_not_kept() {
    let Some(w) = world(&[("diagnostics.reports_per_day", json!(20))]).await else {
        return;
    };
    w.set(w.a.id, "diagnostics.reports_per_day", json!(10))
        .await;
    // above the platform's 20: the platform's holds
    w.set(w.b.id, "diagnostics.reports_per_day", json!(500))
        .await;
    w.old(w.a.id, 2, "two days ago").await;
    for _ in 0..10 {
        assert_eq!(w.send(&w.a, &crash("kept")).await, Ok(true));
    }
    assert_eq!(
        w.send(&w.a, &crash("one too many")).await,
        Ok(false),
        "DIAGNOSTICS: MORE THAN A DAY'S REPORTS KEPT"
    );
    assert_eq!(w.kept(w.a.id).await.len(), 11);
    for _ in 0..20 {
        assert_eq!(
            w.send(&w.b, &crash("kept")).await,
            Ok(true),
            "another tenant's day counted"
        );
    }
    assert_eq!(
        w.send(&w.b, &crash("one too many")).await,
        Ok(false),
        "DIAGNOSTICS: A TENANT RAISED THE PLATFORM'S DAY"
    );
}
