//! Assisted access over HTTP: asked by a member, answered by the person on their own sign-in, ended by either; nobody else
//! sees it, not even someone who may act for that person.
#![cfg(feature = "testkit")]

use std::sync::Arc;

use adapter_channels::CaptureChannels;
use axum::body::Body;
use axum::http::Request;
use http_body_util::BodyExt;
use kernel::SystemClock;
use kernel::testkit::TestDb;
use kernel_api::{ActorId, Clock, RequestCtx, TenantId, Uuid};
use serde_json::{Value as J, json};
use server::{AppState, DevAuth, Shared, app};
use tower::ServiceExt;

const PATH: &str = "/v1/assisted-access";

struct W {
    db: TestDb,
    s: Shared,
    t: TenantId,
}

impl W {
    async fn send(
        &self,
        m: &str,
        path: &str,
        who: (TenantId, Uuid),
        act: Option<Uuid>,
        body: J,
    ) -> (u16, J) {
        let tok = self.s.auth.issue(who.0, ActorId(who.1), 3600).unwrap();
        let mut b = Request::builder()
            .method(m)
            .uri(path)
            .header("content-type", "application/json")
            .header("authorization", format!("Bearer {tok}"));
        if let Some(a) = act {
            b = b.header("x-acting-for", a.to_string());
        }
        let r = b.body(Body::from(body.to_string())).unwrap();
        let r = app(self.s.clone()).oneshot(r).await.unwrap();
        let st = r.status().as_u16();
        let b = r.into_body().collect().await.unwrap().to_bytes();
        (st, serde_json::from_slice(&b).unwrap_or(J::Null))
    }

    async fn member(&self, role: &str, unit: Uuid, scope: &[Uuid]) -> (TenantId, Uuid) {
        let a = Uuid::new_v4();
        self.db
            .bootstrap_member(self.t, ActorId(a), unit, role, scope)
            .await;
        self.db
            .exec(&format!(
                "INSERT INTO individuals (tenant_id, id, site_id, first_name, last_name, kind, actor_id, birth_date)
                 VALUES ('{}', gen_random_uuid(), '{unit}', 'Sam', '{role}', 'staff', '{a}', '1980-01-01')",
                self.t.0
            ))
            .await;
        (self.t, a)
    }
}

#[tokio::test]
async fn a_member_asks_and_the_person_answers_over_http() {
    let Some(db) = TestDb::new().await else {
        return;
    };
    let t = TenantId(Uuid::new_v4());
    db.add_tenant(t, true).await;
    let (net, site) = (Uuid::new_v4(), Uuid::new_v4());
    db.add_org(t, &[(net, None), (site, Some(net))]).await;
    let test_clock = Arc::new(testkit::ControlledClock::new(Arc::new(SystemClock)));
    let clock: Arc<dyn Clock> = test_clock.clone();
    let m = manifest::tutoring();
    let s = Arc::new(AppState {
        kernel: Arc::new(db.kernel(clock.clone())),
        channels: Arc::new(CaptureChannels::new()),
        clock,
        manifest: m,
        occurrence_blueprint: Arc::new(m.blueprint("occurrence").cloned().unwrap()),
        auth: DevAuth::generate().into(),
        edge: Default::default(),
        test_clock,
    });
    let w = W { db, s, t };
    let admin = w.member("coordinator", net, &[net]).await;
    // The admin role (`admin.roles`) is the manager: the admin holds it too.
    w.db.bootstrap_member(w.t, ActorId(admin.1), net, "manager", &[net])
        .await;
    let helper = w.member("coordinator", site, &[site]).await;
    let person = w.member("learner", site, &[]).await;
    let guardian = w.member("parent", site, &[]).await;
    w.db.exec(&format!(
        "UPDATE memberships SET children = '[\"{}\"]' WHERE actor_id = '{}'",
        person.1, guardian.1
    ))
    .await;
    let ask = json!({ "person": person.1, "minutes": 10, "reason": "the page is empty" });
    let (st, b) = w.send("POST", PATH, helper, None, ask.clone()).await;
    assert_eq!((st, &b["code"]), (403, &json!("access.forbidden")), "{b}");
    w.s.kernel
        .set_tenant_setting(
            &RequestCtx::user(t, ActorId(admin.1)),
            "assisted.roles",
            json!(["coordinator"]),
        )
        .await
        .unwrap();

    for (body, want) in [
        (
            json!({ "person": person.1, "reason": "x" }),
            "field.missing",
        ),
        (
            json!({ "person": "sam", "minutes": 5, "reason": "x" }),
            "field.wrong_type",
        ),
        (
            json!({ "person": person.1, "minutes": "5", "reason": "x" }),
            "field.wrong_type",
        ),
        (
            json!({ "person": person.1, "minutes": 5, "reason": "x", "accepted": true }),
            "field.unknown",
        ),
    ] {
        let (st, b) = w.send("POST", PATH, helper, None, body).await;
        assert_eq!((st, &b["code"]), (422, &json!(want)), "{b}");
    }
    let (st, r) = w.send("POST", PATH, helper, None, ask.clone()).await;
    assert_eq!((st, &r["state"]), (201, &json!("waiting")), "{r}");
    let one = format!("{PATH}/{}", r["id"].as_str().unwrap());

    // The person sees who asks and why; nobody else sees it, a guardian acting for them neither.
    let (st, l) = w.send("GET", PATH, person, None, json!({})).await;
    assert_eq!((st, &l["me"]), (200, &json!(person.1)), "{l}");
    let i = &l["items"][0];
    assert_eq!(
        (
            &i["helper_name"],
            &i["helper_role"],
            &i["reason"],
            &i["minutes"]
        ),
        (
            &json!("Sam coordinator"),
            &json!("coordinator"),
            &json!("the page is empty"),
            &json!(10)
        )
    );
    let (st, l) = w.send("GET", PATH, admin, None, json!({})).await;
    assert_eq!((st, &l["items"]), (200, &json!([])), "{l}");
    for verb in ["accept", "refuse", "end"] {
        let at = format!("{one}/{verb}");
        let (st, b) = w
            .send("POST", &at, guardian, Some(person.1), json!({}))
            .await;
        assert_eq!(st, 403, "A GUARDIAN used {verb}: {b}");
        let (st, _) = w.send("POST", &at, admin, None, json!({})).await;
        assert_eq!(st, 404, "someone else's request: {verb}");
        let (st, _) = w
            .send("POST", &format!("{PATH}/x/{verb}"), person, None, json!({}))
            .await;
        assert_eq!(st, 422, "not an id: {verb}");
    }
    let (st, _) = w
        .send("GET", PATH, guardian, Some(person.1), json!({}))
        .await;
    assert_eq!(st, 403);
    let (st, b) = w
        .send("POST", &format!("{one}/accept"), helper, None, json!({}))
        .await;
    assert_eq!((st, &b["code"]), (403, &json!("assisted.not_yours")));

    let (st, b) = w
        .send(
            "POST",
            &format!("{one}/accept"),
            person,
            None,
            json!({ "minutes": 30 }),
        )
        .await;
    assert_eq!((st, &b["code"]), (422, &json!("field.unknown")));
    let (st, b) = w
        .send("POST", &format!("{one}/accept"), person, None, json!({}))
        .await;
    assert_eq!((st, &b["state"]), (200, &json!("live")), "{b}");
    // The look: the person's view, logged; the list of looks is for the two of them.
    let people = format!("{one}/records/individual");
    let (st, b) = w
        .send("GET", &format!("{people}?limit=5"), helper, None, json!({}))
        .await;
    assert_eq!((st, &b["total"]), (200, &json!(0)), "{b}");
    // Its search and its page are the ones asked for.
    w.db.exec(&format!(
        "UPDATE individuals SET kind = 'learner' WHERE actor_id = '{}'",
        person.1
    ))
    .await;
    for (q, total, rows) in [("", 1, 1), ("?q=Sam", 1, 1), ("?q=Zed", 0, 0)] {
        let (st, b) = w
            .send("GET", &format!("{people}{q}"), helper, None, json!({}))
            .await;
        let n = b["items"].as_array().map(Vec::len);
        assert_eq!(
            (st, &b["total"], n),
            (200, &json!(total), Some(rows)),
            "THE SEARCH WAS NOT ASKED: {q} {b}"
        );
    }
    let (st, _) = w
        .send(
            "GET",
            &format!("{people}/{}", Uuid::new_v4()),
            helper,
            None,
            json!({}),
        )
        .await;
    assert_eq!(st, 404);
    for (who, act) in [(admin, None), (person, None), (guardian, Some(person.1))] {
        let (st, _) = w.send("GET", &people, who, act, json!({})).await;
        assert_eq!(st, 403, "someone else used the look");
    }
    let reads = format!("{one}/reads");
    let (st, b) = w.send("GET", &reads, person, None, json!({})).await;
    assert_eq!((st, b["items"].as_array().unwrap().len()), (200, 5), "{b}");
    assert_eq!(
        b["items"][1]["route"],
        json!(people),
        "the filters are not logged"
    );
    let (st, _) = w.send("GET", &reads, admin, None, json!({})).await;
    assert_eq!(st, 404);
    let (st, b) = w
        .send("POST", &format!("{one}/end"), person, None, json!({}))
        .await;
    assert_eq!(
        (st, &b["state"], &b["ended_by"]),
        (200, &json!("stopped"), &json!(person.1))
    );

    let (st, b) = w.send("GET", &people, helper, None, json!({})).await;
    assert_eq!((st, &b["code"]), (403, &json!("assisted.no_look")));
    let (_, r) = w.send("POST", PATH, helper, None, ask.clone()).await;
    let no = format!("{PATH}/{}/refuse", r["id"].as_str().unwrap());
    let (st, b) = w.send("POST", &no, person, None, json!({})).await;
    assert_eq!((st, &b["state"]), (200, &json!("refused")), "{b}");
    let (st, b) = w.send("POST", PATH, helper, None, ask).await;
    assert_eq!((st, &b["code"]), (409, &json!("assisted.refused_recently")));
    w.db.drop_db().await;
}
