//! A member's own notification settings (G35, `packs/tutoring/blueprints/notification_setting.yaml`) over HTTP on a
//! real database: every member creates, reads and changes the record that names them, and nobody reads, changes or
//! lists anyone else's (staff included, another agency included); a create naming another user is refused. Every
//! refusal follows the positive case.
#![cfg(feature = "testkit")]

use std::collections::BTreeMap;
use std::sync::Arc;

use adapter_channels::CaptureChannels;
use axum::body::Body;
use axum::http::{Request, StatusCode};
use http_body_util::BodyExt;
use kernel::SystemClock;
use kernel::testkit::TestDb;
use kernel_api::{
    ActorId, Cause, Clock, ListQuery, Record, RecordId, Records, RequestCtx, TenantId, Uuid, Value,
};
use serde_json::{Value as J, json};
use server::{AppState, DevAuth, Shared, app};
use tower::ServiceExt;

/// `coord`, `tutor`, `parent` and `child` are at the site, the manager on the network; `other` manages another agency.
const PEOPLE: [&str; 6] = ["manager", "coord", "tutor", "parent", "child", "other"];

struct W {
    s: Shared,
    tenant: TenantId,
    site: Uuid,
    id: BTreeMap<&'static str, Uuid>,
    _db: TestDb,
    tok: BTreeMap<&'static str, String>,
}

async fn world() -> Option<W> {
    let db = TestDb::new().await?;
    let tenant = TenantId(Uuid::new_v4());
    db.add_tenant(tenant, true).await;
    let (net, site) = (Uuid::new_v4(), Uuid::new_v4());
    db.add_org_named(
        tenant,
        &[(net, None, "Network"), (site, Some(net), "North site")],
    )
    .await;
    let id: BTreeMap<&'static str, Uuid> = PEOPLE.iter().map(|k| (*k, Uuid::new_v4())).collect();
    for (who, unit, role, scope) in [
        ("manager", net, "manager", vec![]),
        ("coord", site, "coordinator", vec![site]),
        ("tutor", site, "tutor", vec![]),
        ("parent", site, "parent", vec![]),
        ("child", site, "learner", vec![]),
    ] {
        db.bootstrap_member(tenant, ActorId(id[who]), unit, role, &scope)
            .await;
    }
    let other_tenant = TenantId(Uuid::new_v4());
    db.add_tenant(other_tenant, true).await;
    let other_site = Uuid::new_v4();
    db.add_org(other_tenant, &[(other_site, None)]).await;
    db.bootstrap_member(
        other_tenant,
        ActorId(id["other"]),
        other_site,
        "manager",
        &[],
    )
    .await;
    let test_clock = Arc::new(testkit::ControlledClock::new(Arc::new(SystemClock)));
    let clock: Arc<dyn Clock> = test_clock.clone();
    let man = manifest::tutoring();
    let s = Arc::new(AppState {
        kernel: Arc::new(server::edge::widest_rates(man).into_iter().fold(
            db.kernel(clock.clone()).with_manifest(man),
            |k, (key, v)| k.with_platform_setting(key, v).unwrap(),
        )),
        channels: Arc::new(CaptureChannels::new()),
        clock,
        manifest: man,
        occurrence_blueprint: Arc::new(man.blueprint("occurrence").cloned().unwrap()),
        auth: DevAuth::generate().into(),
        test_clock,
        edge: Default::default(),
    });
    let mut tok = BTreeMap::new();
    for who in PEOPLE {
        let t = if who == "other" { other_tenant } else { tenant };
        tok.insert(who, s.auth.issue(t, ActorId(id[who]), 3600).unwrap());
    }
    Some(W {
        s,
        tenant,
        site,
        id,
        _db: db,
        tok,
    })
}

impl W {
    async fn call(&self, method: &str, path: &str, who: &str, body: Option<J>) -> (StatusCode, J) {
        let b = Request::builder()
            .method(method)
            .uri(path)
            .header("authorization", format!("Bearer {}", self.tok[who]));
        let req = match body {
            Some(j) => b
                .header("content-type", "application/json")
                .body(Body::from(j.to_string()))
                .unwrap(),
            None => b.body(Body::empty()).unwrap(),
        };
        let resp = app(self.s.clone()).oneshot(req).await.unwrap();
        let st = resp.status();
        let bytes = resp.into_body().collect().await.unwrap().to_bytes();
        (st, serde_json::from_slice(&bytes).unwrap_or(J::Null))
    }

    /// Creates a record as `who`, expecting 201, and returns its id.
    async fn create(&self, who: &str, entity: &str, body: J) -> String {
        let (st, j) = self
            .call(
                "POST",
                &format!("/v1/records/{entity}"),
                who,
                Some(body.clone()),
            )
            .await;
        assert_eq!(
            st,
            StatusCode::CREATED,
            "{who} creates {entity} {body}: {j}"
        );
        j["id"].as_str().expect("id").to_string()
    }

    /// A PATCH with the version `reader` reads first.
    async fn patch(&self, who: &str, reader: &str, id: &str, mut body: J) -> (StatusCode, J) {
        let path = format!("/v1/records/notification_setting/{id}");
        let (_, cur) = self.call("GET", &path, reader, None).await;
        body["version"] = cur["version"].clone();
        self.call("PATCH", &path, who, Some(body)).await
    }

    fn code(j: &J) -> Option<&str> {
        j["code"].as_str()
    }
}

/// Each member keeps their own settings, and only theirs.
#[tokio::test]
async fn a_member_keeps_their_own_notification_settings_only() {
    let Some(w) = world().await else { return };
    let mut mine = BTreeMap::new();
    for who in ["manager", "coord", "tutor", "parent", "child"] {
        let id = w
            .create(
                who,
                "notification_setting",
                json!({ "actor_id": w.id[who].to_string() }),
            )
            .await;
        let (st, j) = w
            .call(
                "GET",
                &format!("/v1/records/notification_setting/{id}"),
                who,
                None,
            )
            .await;
        assert_eq!(st, StatusCode::OK, "{who} reads their own: {j}");
        assert_eq!(
            (
                &j["session_reminders"],
                &j["session_reminder_hours"],
                &j["report_reminders"]
            ),
            (&json!(true), &json!(24), &json!(true)),
            "{who}: the defaults: {j}"
        );
        mine.insert(who, id);
    }
    let (st, j) = w
        .patch(
            "tutor",
            "tutor",
            &mine["tutor"],
            json!({ "session_reminders": false, "session_reminder_hours": 2 }),
        )
        .await;
    assert_eq!(st, StatusCode::OK, "the tutor changes their own: {j}");
    assert_eq!(j["session_reminder_hours"], json!(2), "{j}");
    // Each list holds the reader's own record only, staff's too.
    for (who, id) in &mine {
        let (st, j) = w
            .call(
                "GET",
                "/v1/records/notification_setting?limit=100",
                who,
                None,
            )
            .await;
        assert_eq!(st, StatusCode::OK, "{who}: {j}");
        let ids: Vec<&str> = j["items"]
            .as_array()
            .unwrap()
            .iter()
            .map(|x| x["id"].as_str().unwrap())
            .collect();
        assert_eq!(
            ids,
            [id.as_str()],
            "OWN ONLY: {who} lists another member's settings: {j}"
        );
    }
    // Another member's record answers like an unknown id, for a read and a write, staff included.
    for (who, theirs) in [
        ("manager", "tutor"),
        ("coord", "tutor"),
        ("parent", "child"),
        ("tutor", "manager"),
        ("other", "tutor"),
    ] {
        let path = format!("/v1/records/notification_setting/{}", mine[theirs]);
        let (st, j) = w.call("GET", &path, who, None).await;
        assert_eq!(
            st,
            StatusCode::NOT_FOUND,
            "OWN ONLY: {who} reads {theirs}'s settings: {j}"
        );
        let (st, j) = w
            .patch(
                who,
                theirs,
                &mine[theirs],
                json!({ "report_reminders": false }),
            )
            .await;
        assert_eq!(
            st,
            StatusCode::NOT_FOUND,
            "OWN ONLY: {who} changes {theirs}'s settings: {j}"
        );
    }
    let (_, j) = w
        .call(
            "GET",
            &format!("/v1/records/notification_setting/{}", mine["tutor"]),
            "tutor",
            None,
        )
        .await;
    assert_eq!(
        j["report_reminders"],
        json!(true),
        "unchanged by the refused writes: {j}"
    );
    // The hours keep their bounds.
    for (hours, code) in [(0, "field.too_small"), (73, "field.too_large")] {
        let (st, j) = w
            .patch(
                "tutor",
                "tutor",
                &mine["tutor"],
                json!({ "session_reminder_hours": hours }),
            )
            .await;
        assert_eq!(
            (st, W::code(&j)),
            (StatusCode::UNPROCESSABLE_ENTITY, Some(code)),
            "{hours} hours: {j}"
        );
    }
}

/// A create names its caller only (`create.as_caller`): left out, the member is the caller; another user is refused
/// before any read, with the same answer whether they have a record or not (never a 409 that tells one exists).
#[tokio::test]
async fn a_create_names_the_caller_only() {
    let Some(w) = world().await else { return };
    for who in ["coord", "child", "other"] {
        let (st, j) = w
            .call(
                "POST",
                "/v1/records/notification_setting",
                who,
                Some(json!({})),
            )
            .await;
        assert_eq!(st, StatusCode::CREATED, "{who}: {j}");
        assert_eq!(
            j["actor_id"],
            json!(w.id[who].to_string()),
            "the caller's own: {j}"
        );
    }
    let nobody = Uuid::new_v4().to_string();
    let mut answers = vec![];
    for (who, theirs) in [
        ("manager", w.id["coord"].to_string()),
        ("manager", nobody.clone()),
        ("parent", w.id["child"].to_string()),
        ("parent", nobody),
    ] {
        let body = json!({ "actor_id": theirs });
        let (st, j) = w
            .call("POST", "/v1/records/notification_setting", who, Some(body))
            .await;
        assert_eq!(
            st,
            StatusCode::FORBIDDEN,
            "OWN ONLY: {who} creates settings for another user: {j}"
        );
        answers.push(j);
    }
    assert!(
        answers.windows(2).all(|p| p[0] == p[1]),
        "SAME ANSWER: a refused create tells a record apart: {answers:?}"
    );
    // Their own id, named: allowed, once (one record per member).
    let own = json!({ "actor_id": w.id["coord"].to_string() });
    let (st, j) = w
        .call(
            "POST",
            "/v1/records/notification_setting",
            "coord",
            Some(own),
        )
        .await;
    assert_eq!(
        st,
        StatusCode::CONFLICT,
        "a second record for the coordinator: {j}"
    );
}

/// A member's own settings never put them out of a writer's reach: the coordinator still delegates the tutor of
/// their site after the tutor saved settings (a person record with no unit would fail every reach check closed).
#[tokio::test]
async fn own_settings_leave_the_member_in_reach() {
    let Some(w) = world().await else { return };
    let coord = RequestCtx::user(w.tenant, ActorId(w.id["coord"]));
    let delegate = || -> Record {
        Record::from([
            ("actor_id".into(), Value::Uuid(w.id["coord"])),
            ("subject_id".into(), Value::Uuid(w.id["tutor"])),
            ("org_unit_id".into(), Value::Uuid(w.site)),
        ])
    };
    let code = |r: Result<Record, kernel_api::PortError>| match r {
        Ok(_) => "ok".to_string(),
        Err(e) => e.reason().code,
    };
    assert_eq!(
        code(w.s.kernel.create(&coord, "delegations", delegate()).await),
        "ok",
        "before"
    );
    w.create("tutor", "notification_setting", json!({})).await;
    assert_eq!(
        code(w.s.kernel.create(&coord, "delegations", delegate()).await),
        "ok",
        "REACH: the tutor's own settings put them out of the coordinator's reach"
    );
}

/// The system timer reads every record of the agency (`system-timer-read`) but none of these: a blanket reader stays
/// out of a member's own settings.
#[tokio::test]
async fn the_timer_reads_no_notification_settings() {
    let Some(w) = world().await else { return };
    let id = w.create("tutor", "notification_setting", json!({})).await;
    let timer = RequestCtx::system(w.tenant, Cause::Timer);
    let rid = RecordId(Uuid::parse_str(&id).unwrap());
    assert!(
        w.s.kernel
            .get(&timer, "notification_settings", rid)
            .await
            .is_err(),
        "TIMER: the timer reads a member's notification settings"
    );
    let all =
        w.s.kernel
            .list(&timer, "notification_settings", ListQuery::default())
            .await
            .unwrap_or_default();
    assert!(
        all.is_empty(),
        "TIMER: the timer lists notification settings: {all:?}"
    );
}
