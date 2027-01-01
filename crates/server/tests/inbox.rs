//! Back office D19 (G34) over HTTP on a real database: `/v1/inbox`, the signed-in person's own messages on an inbox
//! channel, read under their view of each message's record, with a read mark only they set. Same walls as a post-it:
//! owner-only (another person's message, another tenant's, a message about a record the reader does not see answer
//! as an unknown id), nobody reads an inbox while acting for someone, and the inbox lends no reach.
#![cfg(feature = "testkit")]

use std::sync::Arc;

use adapter_channels::CaptureChannels;
use axum::body::Body;
use axum::http::{Request, StatusCode};
use http_body_util::BodyExt;
use kernel::SystemClock;
use kernel::testkit::TestDb;
use kernel_api::{
    ActorId, Cause, Clock, PortError, Record, Records, RequestCtx, TenantId, Uuid, Value,
};
use serde_json::{Value as J, json};
use server::{AppState, DevAuth, Shared, app};
use tower::ServiceExt;

const CANCELLED: &str = "message.occurrence.cancelled";

struct W {
    db: TestDb,
    s: Shared,
    tenant: TenantId,
    site: Uuid,
    admin: Uuid,
    /// Two coordinators of the site (the delegation case).
    coord_a: Uuid,
    coord_b: Uuid,
    /// The manager of another agency.
    other: Uuid,
    other_tenant: TenantId,
}

fn uuid(j: &J) -> Uuid {
    Uuid::parse_str(j.as_str().unwrap_or_else(|| panic!("not a uuid: {j}"))).unwrap()
}

async fn world() -> Option<W> {
    let db = TestDb::new().await?;
    let tenant = TenantId(Uuid::new_v4());
    db.add_tenant(tenant, true).await;
    let (net, site) = (Uuid::new_v4(), Uuid::new_v4());
    db.add_org(tenant, &[(net, None), (site, Some(net))]).await;
    let (admin, coord_a, coord_b) = (Uuid::new_v4(), Uuid::new_v4(), Uuid::new_v4());
    db.bootstrap_admin(tenant, ActorId(admin), net, &[net])
        .await;
    db.bootstrap_member(tenant, ActorId(admin), net, "test_admin", &[])
        .await;
    for c in [coord_a, coord_b] {
        db.bootstrap_member(tenant, ActorId(c), site, "coordinator", &[site])
            .await;
    }
    let other_tenant = TenantId(Uuid::new_v4());
    db.add_tenant(other_tenant, true).await;
    let (other_site, other) = (Uuid::new_v4(), Uuid::new_v4());
    db.add_org(other_tenant, &[(other_site, None)]).await;
    db.bootstrap_member(other_tenant, ActorId(other), other_site, "manager", &[])
        .await;
    let test_clock = Arc::new(testkit::ControlledClock::new(Arc::new(SystemClock)));
    let clock: Arc<dyn Clock> = test_clock.clone();
    let m = manifest::tutoring();
    let s = Arc::new(AppState {
        kernel: Arc::new(db.kernel(clock.clone()).with_manifest(m)),
        channels: Arc::new(CaptureChannels::new()),
        clock,
        manifest: m,
        occurrence_blueprint: Arc::new(m.blueprint("occurrence").cloned().unwrap()),
        auth: DevAuth::generate().into(),
        edge: Default::default(),
        test_clock,
    });
    Some(W {
        db,
        s,
        tenant,
        site,
        admin,
        coord_a,
        coord_b,
        other,
        other_tenant,
    })
}

impl W {
    fn tok(&self, who: Uuid) -> String {
        let t = if who == self.other {
            self.other_tenant
        } else {
            self.tenant
        };
        self.s.auth.issue(t, ActorId(who), 3600).unwrap()
    }

    async fn call_for(
        &self,
        method: &str,
        path: &str,
        who: Uuid,
        acting_for: Option<Uuid>,
    ) -> (StatusCode, J) {
        let mut b = Request::builder()
            .method(method)
            .uri(path)
            .header("authorization", format!("Bearer {}", self.tok(who)));
        if let Some(s) = acting_for {
            b = b.header("x-acting-for", s.to_string());
        }
        let req = if method == "GET" {
            b.body(Body::empty()).unwrap()
        } else {
            b.header("content-type", "application/json")
                .body(Body::from("{}"))
                .unwrap()
        };
        let resp = app(self.s.clone()).oneshot(req).await.unwrap();
        let st = resp.status();
        let bytes = resp.into_body().collect().await.unwrap().to_bytes();
        (st, serde_json::from_slice(&bytes).unwrap_or(J::Null))
    }

    async fn call(&self, method: &str, path: &str, who: Uuid) -> (StatusCode, J) {
        self.call_for(method, path, who, None).await
    }

    /// A POST with a JSON body, as `who`.
    async fn post(&self, path: &str, who: Uuid, body: J) -> (StatusCode, J) {
        self.send("POST", path, who, body).await
    }

    async fn send(&self, method: &str, path: &str, who: Uuid, body: J) -> (StatusCode, J) {
        let req = Request::builder()
            .method(method)
            .uri(path)
            .header("authorization", format!("Bearer {}", self.tok(who)))
            .header("content-type", "application/json")
            .body(Body::from(body.to_string()))
            .unwrap();
        let resp = app(self.s.clone()).oneshot(req).await.unwrap();
        let st = resp.status();
        let bytes = resp.into_body().collect().await.unwrap().to_bytes();
        (st, serde_json::from_slice(&bytes).unwrap_or(J::Null))
    }

    /// Makes the helpers act in a second agency (its own site, network coordinator and manager); returns the first
    /// one's tenant and admin, to go back with.
    async fn second_agency(&mut self) -> (TenantId, Uuid) {
        let tenant = TenantId(Uuid::new_v4());
        self.db.add_tenant(tenant, true).await;
        let (net, site, admin) = (Uuid::new_v4(), Uuid::new_v4(), Uuid::new_v4());
        self.db
            .add_org(tenant, &[(net, None), (site, Some(net))])
            .await;
        for (role, units) in [("coordinator", vec![net]), ("test_admin", vec![])] {
            self.db
                .bootstrap_member(tenant, ActorId(admin), net, role, &units)
                .await;
        }
        let first = (self.tenant, self.admin);
        (self.tenant, self.site, self.admin) = (tenant, site, admin);
        first
    }

    /// Sets settings of the current agency, as its network's coordinator.
    async fn settings(&self, values: J) {
        let (st, j) = self
            .send(
                "PATCH",
                "/v1/settings",
                self.admin,
                json!({ "version": 0, "values": values }),
            )
            .await;
        assert_eq!(st, StatusCode::OK, "{j}");
    }

    /// A request as the admin (coordinator of the network, test admin) with a JSON body.
    async fn ok(&self, path: &str, body: Option<J>) -> J {
        let b = Request::builder()
            .method(if body.is_some() { "POST" } else { "GET" })
            .uri(path)
            .header("authorization", format!("Bearer {}", self.tok(self.admin)));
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
        let j: J = serde_json::from_slice(&bytes).unwrap_or(J::Null);
        assert!(st.is_success(), "{path}: {st} {j}");
        j
    }

    /// The ids of `who`'s inbox, newest first (`unread` keeps the unmarked ones).
    async fn inbox(&self, who: Uuid, unread: bool) -> Vec<J> {
        let path = if unread {
            "/v1/inbox?unread=true"
        } else {
            "/v1/inbox"
        };
        let (st, j) = self.call("GET", path, who).await;
        assert_eq!(st, StatusCode::OK, "{who} lists their own inbox: {j}");
        j["items"].as_array().unwrap().clone()
    }

    /// The one in-app message the dispatcher sent to `who` (each test's people get one, about `s1`).
    async fn delivery(&self, who: Uuid) -> Uuid {
        let sent: Vec<Uuid> = self
            .db
            .deliveries(self.tenant)
            .await
            .into_iter()
            .filter(|d| d.reached == Some(who) && d.channel == "in_app" && d.state == "sent")
            .map(|d| d.id)
            .collect();
        assert_eq!(sent.len(), 1, "one in-app message to {who}");
        sent[0]
    }

    /// A copy of delivery `from` under a new id, with `set` (SQL assignments over the copied columns) applied.
    async fn copy(&self, from: Uuid, set: &str) -> Uuid {
        let id = Uuid::new_v4();
        self.db
            .exec(&format!(
                "INSERT INTO deliveries (tenant_id, id, flow, step, recipient_id, channel, record_id, occurrence_key, \
                 template, params, targets, state, next_at, reached_id, sent_at) \
                 SELECT tenant_id, '{id}', flow, step, recipient_id, channel, record_id, occurrence_key || '-{id}', \
                 template, params, targets, state, next_at, reached_id, sent_at FROM deliveries WHERE id = '{from}'"
            ))
            .await;
        if !set.is_empty() {
            self.db
                .exec(&format!("UPDATE deliveries SET {set} WHERE id = '{id}'"))
                .await;
        }
        id
    }

    /// `n` copies of delivery `from` under new ids, about record `record` (an SQL expression) and sent at `sent_at`
    /// (an SQL expression over the original's `sent_at` and `g`, running 1..=n).
    async fn copies(&self, from: Uuid, n: u32, record: &str, sent_at: &str) {
        self.db
            .exec(&format!(
                "INSERT INTO deliveries (tenant_id, id, flow, step, recipient_id, channel, record_id, occurrence_key, \
                 template, params, targets, state, next_at, reached_id, sent_at) \
                 SELECT tenant_id, gen_random_uuid(), flow, step, recipient_id, channel, {record}, \
                 occurrence_key || '-copy-' || gen_random_uuid(), template, params, targets, state, next_at, \
                 reached_id, {sent_at} FROM deliveries, generate_series(1, {n}) AS g WHERE id = '{from}'"
            ))
            .await;
    }

    async fn done(self) {
        let W { db, s, .. } = self;
        drop(s);
        db.drop_db().await;
    }
}

/// Two sessions at the site, `s1` (tutor 1) and `s2` (tutor 2), both with the family's child; the staff cancel `s1`,
/// so the child and tutor 1 each get one in-app message about it. Returns (tutor1, tutor2, parent, child, s1, s2).
async fn cancelled_session(w: &W) -> (Uuid, Uuid, Uuid, Uuid, Uuid, Uuid) {
    let site = json!({ "site": w.site });
    let tutor1 = uuid(
        &w.ok("/test/scenarios/provider_ready", Some(site.clone()))
            .await["tutor"],
    );
    let tutor2 = uuid(
        &w.ok("/test/scenarios/provider_ready", Some(site.clone()))
            .await["tutor"],
    );
    let f = w.ok("/test/scenarios/family_with_child", Some(site)).await;
    let (parent, child) = (uuid(&f["parent"]), uuid(&f["child"]));
    w.ok(
        "/test/clock",
        Some(json!({ "set": "2026-12-01T10:00:00Z" })),
    )
    .await;
    let session = |tutor: Uuid, day: &str| {
        json!({ "site_id": w.site, "provider_id": tutor, "beneficiary_id": child, "title": "Maths",
                "starts_at": format!("2026-12-{day}T16:00:00Z"), "ends_at": format!("2026-12-{day}T17:00:00Z") })
    };
    let s1 = uuid(&w.ok("/v1/occurrences", Some(session(tutor1, "08"))).await["id"]);
    let s2 = uuid(&w.ok("/v1/occurrences", Some(session(tutor2, "09"))).await["id"]);
    w.ok(
        &format!("/v1/commands/occurrences/{s1}/cancel"),
        Some(json!({ "inputs": { "reason": "site_closed" } })),
    )
    .await;
    let j = w.ok("/test/timers/run", Some(json!({}))).await;
    assert_eq!(j["jobs"]["dead"], json!(0), "no dead job: {j}");
    // Without the announcements of the two sessions, each person's only message is the cancellation.
    w.db.exec("DELETE FROM deliveries WHERE template = 'message.occurrence.scheduled'")
        .await;
    (tutor1, tutor2, parent, child, s1, s2)
}

/// Each person reads their own messages and only theirs; nobody else's message, in this agency or another, reads or
/// marks differently from an unknown id. The read mark is the owner's, per message.
#[tokio::test]
async fn a_person_reads_and_marks_their_own_messages_only() {
    let Some(w) = world().await else { return };
    let (tutor1, tutor2, parent, child, s1, _) = cancelled_session(&w).await;
    let to_tutor = w.delivery(tutor1).await;
    let to_child = w.delivery(child).await;
    // Cedar decides who has an inbox: the pack lets each person have their own.
    let (st, j) = w.call("GET", "/v1/inbox", tutor1).await;
    assert_eq!(
        st,
        StatusCode::OK,
        "the pack's permit gives the tutor their own inbox: {j}"
    );

    let mine = w.inbox(tutor1, false).await;
    assert_eq!(
        mine.len(),
        1,
        "the tutor reads only their own message: {mine:?}"
    );
    assert_eq!(mine[0]["id"], json!(to_tutor));
    assert_eq!(mine[0]["template"], CANCELLED);
    assert_eq!(mine[0]["entity"], "occurrence");
    assert_eq!(mine[0]["record_id"], json!(s1));
    // k-timezone-badge part C: the session's start reads the agency's wall time and zone, as the channels send it
    assert_eq!(
        mine[0]["params"]["starts_at"], "2026-12-08 16:00 (UTC)",
        "an inbox message's instant reads the agency's wall time"
    );
    assert_eq!(mine[0]["read"], json!(false));
    // k-reader-time-zone: the child keeps their own zone on their record; their inbox gives their time too
    w.db.exec(&format!(
        "INSERT INTO individuals (tenant_id, id, site_id, first_name, last_name, kind, actor_id, time_zone) \
         VALUES ('{}', '{}', '{}', 'Kit', 'Bee', 'learner', '{child}', 'Europe/Paris')",
        w.tenant.0,
        Uuid::new_v4(),
        w.site
    ))
    .await;
    let theirs = w.inbox(child, false).await;
    assert_eq!(theirs.len(), 1, "{theirs:?}");
    assert_eq!(theirs[0]["id"], json!(to_child));
    assert_eq!(
        theirs[0]["params"]["starts_at"], "2026-12-08 16:00 (UTC), 17:00 (Europe/Paris)",
        "an inbox message's instant reads the reader's own time too"
    );
    // rev1 kmob #114 NIT 2: a reader of French reads their language's dates (the pack's `format.message_date`)
    w.db.exec(&format!(
        "UPDATE individuals SET locale = 'fr' WHERE tenant_id = '{}' AND actor_id = '{child}'",
        w.tenant.0
    ))
    .await;
    let theirs = w.inbox(child, false).await;
    assert_eq!(
        theirs[0]["params"]["starts_at"], "08/12/2026 16:00 (UTC), 17:00 (Europe/Paris)",
        "an inbox message's dates read in the reader's language"
    );
    // The parent was told by SMS at most, never in-app; staff were told nothing; another agency has nothing.
    for who in [parent, tutor2, w.admin, w.coord_a, w.other] {
        assert!(
            w.inbox(who, false).await.is_empty(),
            "{who} reads no message"
        );
    }

    // Another person's message, in this agency or from another one, answers as an unknown id.
    let unknown = Uuid::new_v4();
    for verb in ["read", "unread"] {
        let (st0, j0) = w
            .call("POST", &format!("/v1/inbox/{unknown}/{verb}"), tutor1)
            .await;
        assert_eq!(st0, StatusCode::NOT_FOUND, "{j0}");
        for who in [tutor1, parent, w.admin, w.other] {
            let (st, j) = w
                .call("POST", &format!("/v1/inbox/{to_child}/{verb}"), who)
                .await;
            assert_eq!(
                (st, &j),
                (st0, &j0),
                "{verb} of the child's message by {who}"
            );
        }
    }
    assert_eq!(
        w.inbox(child, true).await.len(),
        1,
        "the child's stays unread"
    );

    // The owner marks their own: read, then unread again; the unread list follows.
    let (st, j) = w
        .call("POST", &format!("/v1/inbox/{to_tutor}/read"), tutor1)
        .await;
    assert_eq!(st, StatusCode::OK, "{j}");
    assert_eq!(
        (j["id"].clone(), j["read"].clone()),
        (json!(to_tutor), json!(true))
    );
    assert!(
        w.inbox(tutor1, true).await.is_empty(),
        "read: not in unread"
    );
    let all = w.inbox(tutor1, false).await;
    assert_eq!(all[0]["read"], json!(true), "{all:?}");
    assert!(all[0]["read_at"].is_string(), "{all:?}");
    assert_eq!(
        w.inbox(child, true).await.len(),
        1,
        "one owner's mark is theirs alone"
    );
    let (st, j) = w
        .call("POST", &format!("/v1/inbox/{to_tutor}/unread"), tutor1)
        .await;
    assert_eq!(
        (st, j["read"].clone()),
        (StatusCode::OK, json!(false)),
        "{j}"
    );
    assert_eq!(w.inbox(tutor1, true).await.len(), 1, "unread again");

    // Bad requests: an unknown parameter or value, a malformed id.
    for path in ["/v1/inbox?unread=yes", "/v1/inbox?owner=x"] {
        let (st, j) = w.call("GET", path, tutor1).await;
        assert_eq!(st, StatusCode::UNPROCESSABLE_ENTITY, "{path}: {j}");
    }
    let (st, _) = w.call("POST", "/v1/inbox/not-an-id/read", tutor1).await;
    assert_eq!(st, StatusCode::UNPROCESSABLE_ENTITY);
    w.done().await;
}

/// Only messages sent on an inbox channel, sent, about a record the reader sees, whose step the pack still declares:
/// a copy of the tutor's message about the other tutor's session, sent by SMS, still pending, or of a step the pack
/// no longer has, is neither listed nor marked.
#[tokio::test]
async fn only_sent_inbox_messages_about_records_the_reader_sees() {
    let Some(w) = world().await else { return };
    let (tutor1, _, _, _, _, s2) = cancelled_session(&w).await;
    let to_tutor = w.delivery(tutor1).await;
    // Tutor 1 does not see tutor 2's session.
    let (st, _) = w
        .call("GET", &format!("/v1/occurrences/{s2}"), tutor1)
        .await;
    assert_eq!(st, StatusCode::NOT_FOUND, "tutor 1 does not see s2");
    let hidden = [
        (
            "a session the reader does not see",
            w.copy(to_tutor, &format!("record_id = '{s2}'")).await,
        ),
        ("an SMS", w.copy(to_tutor, "channel = 'sms'").await),
        (
            "a pending message",
            w.copy(to_tutor, "state = 'pending', sent_at = NULL").await,
        ),
        (
            "a step the pack dropped",
            w.copy(to_tutor, "flow = 'automation.gone'").await,
        ),
    ];
    let visible = w.copy(to_tutor, "").await;
    let ids: Vec<J> = w
        .inbox(tutor1, false)
        .await
        .iter()
        .map(|i| i["id"].clone())
        .collect();
    for (what, id) in &hidden {
        assert!(!ids.contains(&json!(id)), "{what} is not listed: {ids:?}");
    }
    assert_eq!(ids.len(), 2, "{ids:?}");
    assert!(
        ids.contains(&json!(to_tutor)) && ids.contains(&json!(visible)),
        "{ids:?}"
    );
    for (what, id) in hidden {
        let (st, j) = w
            .call("POST", &format!("/v1/inbox/{id}/read"), tutor1)
            .await;
        assert_eq!(st, StatusCode::NOT_FOUND, "{what}: {j}");
        let read =
            w.db.scalar(&format!(
                "SELECT count(*) FROM deliveries WHERE id = '{id}' AND read_at IS NOT NULL"
            ))
            .await;
        assert_eq!(read, 0, "{what} stays unmarked");
    }
    w.done().await;
}

/// Nobody reads or marks an inbox while acting for someone: not the subject's (owner-only), and not their own under
/// the subject's name either. Without the header, the same person reads their own.
#[tokio::test]
async fn nobody_reads_an_inbox_while_acting_for_someone() {
    let Some(w) = world().await else { return };
    let (tutor1, _, _, _, s1, _) = cancelled_session(&w).await;
    let to_tutor = w.delivery(tutor1).await;
    w.s.kernel
        .create(
            &RequestCtx::user(w.tenant, ActorId(w.admin)),
            "delegations",
            Record::from([
                ("actor_id".to_string(), Value::Uuid(w.coord_b)),
                ("subject_id".to_string(), Value::Uuid(w.coord_a)),
                ("org_unit_id".to_string(), Value::Uuid(w.site)),
                ("until".to_string(), Value::Null),
            ]),
        )
        .await
        .expect("delegation");
    // The delegation works for records: coord_b reads the session as coord_a.
    let (st, j) = w
        .call_for(
            "GET",
            &format!("/v1/occurrences/{s1}"),
            w.coord_b,
            Some(w.coord_a),
        )
        .await;
    assert_eq!(st, StatusCode::OK, "{j}");
    for (method, path) in [
        ("GET", "/v1/inbox".to_string()),
        ("POST", format!("/v1/inbox/{to_tutor}/read")),
        ("POST", "/v1/inbox/read-all".to_string()),
    ] {
        let (st, j) = w.call_for(method, &path, w.coord_b, Some(w.coord_a)).await;
        assert_eq!(
            (st, j["code"].as_str()),
            (StatusCode::FORBIDDEN, Some("access.forbidden")),
            "{method} {path} acting for coord_a: {j}"
        );
    }
    let (st, _) = w.call("GET", "/v1/inbox", w.coord_b).await;
    assert_eq!(st, StatusCode::OK, "their own, without the header");
    w.done().await;
}

/// The cap (`messaging.inbox_max`, 100) counts messages the reader may read (S1): more than a cap of newer messages
/// about a session the tutor does not see never push their readable one out, and `more` tells only of readable
/// messages beyond the cap, never of hidden ones.
#[tokio::test]
async fn the_cap_counts_only_messages_the_reader_may_read() {
    let Some(w) = world().await else { return };
    let (tutor1, _, _, _, _, s2) = cancelled_session(&w).await;
    let to_tutor = w.delivery(tutor1).await;
    let cap = 100;
    // 250 newer messages about tutor 2's session, which tutor 1 does not see: more than two pages of rows.
    w.copies(
        to_tutor,
        250,
        &format!("'{s2}'::uuid"),
        "sent_at + g * interval '1 second'",
    )
    .await;
    for unread in [false, true] {
        let (st, j) = w
            .call(
                "GET",
                if unread {
                    "/v1/inbox?unread=true"
                } else {
                    "/v1/inbox"
                },
                tutor1,
            )
            .await;
        assert_eq!(st, StatusCode::OK, "{j}");
        let ids: Vec<&J> = j["items"]
            .as_array()
            .unwrap()
            .iter()
            .map(|i| &i["id"])
            .collect();
        assert_eq!(
            ids,
            vec![&json!(to_tutor)],
            "a readable message under newer hidden ones is listed (unread: {unread})"
        );
        assert_eq!(j["more"], json!(false), "hidden messages are not more: {j}");
    }
    // More readable messages than the cap, older than the hidden ones: the newest cap of them, then more.
    w.copies(
        to_tutor,
        cap + 20,
        "record_id",
        "sent_at - g * interval '1 second'",
    )
    .await;
    let (st, j) = w.call("GET", "/v1/inbox", tutor1).await;
    assert_eq!(st, StatusCode::OK, "{j}");
    let items = j["items"].as_array().unwrap();
    assert_eq!(
        items.len(),
        cap as usize,
        "the cap counts readable messages"
    );
    assert_eq!(items[0]["id"], json!(to_tutor), "newest readable first");
    let sent: Vec<&str> = items
        .iter()
        .map(|i| i["sent_at"].as_str().unwrap())
        .collect();
    assert!(
        sent.windows(2).all(|p| p[0] > p[1]),
        "newest first: {sent:?}"
    );
    assert_eq!(
        j["more"],
        json!(true),
        "readable messages beyond the cap: more"
    );
    w.done().await;
}

/// No system cause has an inbox: the kernel refuses it before Cedar does (two walls, each backing the other up: the
/// kernel's `Cause::User` check and the pack's no-system forbid).
#[tokio::test]
async fn no_system_cause_reads_an_inbox() {
    let Some(w) = world().await else { return };
    let (tutor1, ..) = cancelled_session(&w).await;
    let to_tutor = w.delivery(tutor1).await;
    for cause in [Cause::Timer, Cause::Webhook, Cause::Flow] {
        // The system principal of the tenant, and one carrying the tutor's own id: neither reads the tutor's inbox.
        let as_tutor = RequestCtx {
            cause,
            ..RequestCtx::user(w.tenant, ActorId(tutor1))
        };
        for ctx in [RequestCtx::system(w.tenant, cause), as_tutor] {
            let r = w.s.kernel.inbox(&ctx, false).await;
            assert!(
                matches!(r, Err(PortError::Forbidden)),
                "a {cause:?} cause is refused an inbox: {r:?}"
            );
            let r = w.s.kernel.mark_inbox(&ctx, to_tutor, true).await;
            assert!(
                matches!(r, Err(PortError::Forbidden)),
                "a {cause:?} cause is refused a mark: {r:?}"
            );
        }
    }
    w.done().await;
}

/// Rows sent in one dispatch round share their sent time, so pages part inside a round (M1): 90 messages about a
/// session the tutor does not see and 60 they do, all at one instant, newer than their first one. Every readable
/// message is listed once, newest first, ties by id.
#[tokio::test]
async fn messages_sent_at_one_instant_page_by_id() {
    let Some(w) = world().await else { return };
    let (tutor1, _, _, _, _, s2) = cancelled_session(&w).await;
    let to_tutor = w.delivery(tutor1).await;
    let tied = "sent_at + interval '1 hour'";
    w.copies(to_tutor, 60, "record_id", tied).await;
    // The readable ones: the tutor's in-app messages before the hidden copies are added.
    let mut readable: Vec<String> =
        w.db.deliveries(w.tenant)
            .await
            .into_iter()
            .filter(|d| d.reached == Some(tutor1) && d.channel == "in_app" && d.state == "sent")
            .map(|d| d.id.to_string())
            .collect();
    readable.sort();
    w.copies(to_tutor, 90, &format!("'{s2}'::uuid"), tied).await;
    assert_eq!(readable.len(), 61);
    for unread in [false, true] {
        let ids: Vec<String> = w
            .inbox(tutor1, unread)
            .await
            .iter()
            .map(|i| i["id"].as_str().unwrap().to_string())
            .collect();
        let mut unique = ids.clone();
        unique.sort();
        unique.dedup();
        assert_eq!(
            unique.len(),
            ids.len(),
            "every listed id is unique: {ids:?}"
        );
        assert_eq!(
            unique, readable,
            "every readable message tied at one instant is listed (unread: {unread})"
        );
        assert_eq!(ids.last(), Some(&to_tutor.to_string()), "the oldest last");
    }
    w.done().await;
}

/// The older messages are read from the last one shown, by its time and id: 150 sent at one instant come in two reads,
/// each once; another person's reads their own alone. Half a place, or one that is none, is refused.
#[tokio::test]
async fn the_older_messages_follow_the_last_one_shown() {
    let Some(w) = world().await else { return };
    let (tutor1, tutor2, ..) = cancelled_session(&w).await;
    let to_tutor = w.delivery(tutor1).await;
    w.copies(to_tutor, 149, "record_id", "sent_at").await;
    let (_, first) = w.call("GET", "/v1/inbox", tutor1).await;
    let of = |j: &J| j["items"].as_array().unwrap().clone();
    let last = of(&first).last().unwrap().clone();
    let at = last["sent_at"].as_str().unwrap().replace('+', "%2B");
    let id = last["id"].as_str().unwrap().to_string();
    let next = format!("/v1/inbox?before={at}&before_id={id}");
    let (st, second) = w.call("GET", &next, tutor1).await;
    assert_eq!(st, StatusCode::OK, "{second}");
    let all: std::collections::BTreeSet<String> = of(&first)
        .iter()
        .chain(&of(&second))
        .map(|i| i["id"].to_string())
        .collect();
    assert_eq!(
        (of(&first).len(), of(&second).len(), all.len()),
        (100, 50, 150),
        "the OLDER ones, each once"
    );
    assert_eq!(
        (&first["more"], &second["more"]),
        (&json!(true), &json!(false))
    );
    let (_, theirs) = w.call("GET", &next, tutor2).await;
    assert!(
        of(&theirs)
            .iter()
            .all(|i| !all.contains(&i["id"].to_string())),
        "ANOTHER PERSON's messages: {theirs}"
    );
    for (q, field) in [
        (format!("before={at}"), "before_id"),
        (format!("before_id={id}"), "before"),
        (format!("before=monday&before_id={id}"), "before"),
        (format!("before={at}&before_id=7"), "before_id"),
    ] {
        let (st, j) = w.call("GET", &format!("/v1/inbox?{q}"), tutor1).await;
        let want = json!({ "field": field });
        assert_eq!(
            (st.as_u16(), &j["params"]),
            (422, &want),
            "{q} is no place: {j}"
        );
    }
    w.done().await;
}

/// The scan is bounded (M2): with more of the reader's own rows than `messaging.inbox_scan_max` (2000) about a
/// session they do not see, newer than their one readable message, the read stops at the bound and says `more`.
#[tokio::test]
async fn the_scan_stops_at_its_bound() {
    let Some(w) = world().await else { return };
    let (tutor1, _, _, _, _, s2) = cancelled_session(&w).await;
    let to_tutor = w.delivery(tutor1).await;
    w.copies(
        to_tutor,
        2100,
        &format!("'{s2}'::uuid"),
        "sent_at + g * interval '1 second'",
    )
    .await;
    let (st, j) = w.call("GET", "/v1/inbox", tutor1).await;
    assert_eq!(st, StatusCode::OK, "{j}");
    assert_eq!(
        (j["items"].as_array().map(Vec::len), &j["more"]),
        (Some(0), &json!(true)),
        "the scan stops at messaging.inbox_scan_max and says more: {j}"
    );
    // "Mark all" stops there too and says so: its caller must know that messages may be left.
    let (st, j) = w
        .send("POST", "/v1/inbox/read-all", tutor1, json!({}))
        .await;
    assert_eq!(
        (st, j),
        (StatusCode::OK, json!({ "marked": 0, "more": true })),
        "mark all stops at messaging.inbox_scan_max and says more"
    );
    w.done().await;
}

/// Ties order by id, descending, like the keyset (M1): 150 readable messages sent at one instant, more than the cap
/// of 100: the list is exactly the 100 highest ids, in descending order.
#[tokio::test]
async fn ties_list_by_id_descending() {
    let Some(w) = world().await else { return };
    let (tutor1, ..) = cancelled_session(&w).await;
    let to_tutor = w.delivery(tutor1).await;
    w.copies(to_tutor, 150, "record_id", "sent_at + interval '1 hour'")
        .await;
    let mut tied: Vec<String> =
        w.db.deliveries(w.tenant)
            .await
            .into_iter()
            .filter(|d| d.reached == Some(tutor1) && d.channel == "in_app" && d.id != to_tutor)
            .map(|d| d.id.to_string())
            .collect();
    tied.sort();
    tied.reverse();
    tied.truncate(100);
    let ids: Vec<String> = w
        .inbox(tutor1, false)
        .await
        .iter()
        .map(|i| i["id"].as_str().unwrap().to_string())
        .collect();
    assert_eq!(ids, tied, "the newest 100, ties by id descending");
    w.done().await;
}

/// "Mark all as read" marks the caller's own unread messages up to the newest one they were shown, and nothing else:
/// not one that came later, not one about a record they no longer see, not another person's.
#[tokio::test]
async fn read_all_marks_what_the_reader_was_shown() {
    let Some(w) = world().await else { return };
    let (tutor1, _, _, child, _, s2) = cancelled_session(&w).await;
    let to_tutor = w.delivery(tutor1).await;
    // More than one page of rows (`messaging.inbox_max`, 100), all older than the one shown first.
    w.copies(
        to_tutor,
        130,
        "record_id",
        "sent_at - g * interval '1 second'",
    )
    .await;
    let hidden = w
        .copy(
            to_tutor,
            &format!("record_id = '{s2}', sent_at = sent_at - interval '1 minute'"),
        )
        .await;
    let shown = w.inbox(tutor1, false).await[0].clone();
    assert_eq!(shown["id"], json!(to_tutor));
    let later = w
        .copy(to_tutor, "sent_at = sent_at + interval '1 microsecond'")
        .await;

    let all = "/v1/inbox/read-all";
    for body in [
        json!({ "until": "yesterday" }),
        json!({ "until": 3 }),
        json!({ "ids": [] }),
    ] {
        let (st, j) = w.post(all, tutor1, body.clone()).await;
        assert_eq!(st, StatusCode::UNPROCESSABLE_ENTITY, "{body}: {j}");
    }
    let (st, j) = w
        .post(all, tutor1, json!({ "until": shown["sent_at"] }))
        .await;
    let left: Vec<J> = w
        .inbox(tutor1, true)
        .await
        .iter()
        .map(|i| i["id"].clone())
        .collect();
    assert_eq!(
        left,
        vec![json!(later)],
        "a message that came after the one shown stays unread"
    );
    let marked =
        w.db.scalar(&format!(
            "SELECT count(*) FROM deliveries WHERE id = '{hidden}' AND read_at IS NOT NULL"
        ))
        .await;
    assert_eq!(
        marked, 0,
        "mark all leaves a message about a record the reader does not see"
    );
    assert_eq!(
        (st, j),
        (StatusCode::OK, json!({ "marked": 131, "more": false })),
        "every readable message up to the one shown is marked, over several pages"
    );
    assert_eq!(
        w.inbox(child, true).await.len(),
        1,
        "mark all touches no other person's message"
    );

    // Without `until`: everything left; a second call marks nothing.
    for marked in [1, 0] {
        let (st, j) = w.post(all, tutor1, json!({})).await;
        assert_eq!((st, &j["marked"]), (StatusCode::OK, &json!(marked)), "{j}");
    }
    w.done().await;
}

/// How long messages are kept and how often an open inbox reads again are each agency's own: with 10 days in one and
/// the default (90) in the other, a message sent 40 days ago is gone from the first inbox, for a list, a mark and
/// "mark all" alike, and still in the second.
#[tokio::test]
async fn each_agency_keeps_messages_for_its_own_time() {
    let Some(mut w) = world().await else { return };
    let (tutor_a, ..) = cancelled_session(&w).await;
    let old_a = w
        .copy(
            w.delivery(tutor_a).await,
            "sent_at = sent_at - interval '40 days'",
        )
        .await;
    w.settings(json!({ "messaging.inbox_keep_days": 10, "messaging.inbox_refresh_seconds": 120, "messaging.inbox_badge_max": 20 }))
        .await;
    let first = w.second_agency().await;
    let (tutor_b, ..) = cancelled_session(&w).await;
    let recent_b = w.delivery(tutor_b).await;
    let old_b = w
        .copy(recent_b, "sent_at = sent_at - interval '40 days'")
        .await;
    let too_old_b = w
        .copy(recent_b, "sent_at = sent_at - interval '91 days'")
        .await;

    let (st, j) = w.call("GET", "/v1/inbox", tutor_b).await;
    assert_eq!((st, &j["refresh_seconds"]), (StatusCode::OK, &json!(30)));
    assert_eq!(j["badge_max"], json!(99), "ANOTHER AGENCY's number");
    let ids: Vec<&J> = j["items"]
        .as_array()
        .unwrap()
        .iter()
        .map(|i| &i["id"])
        .collect();
    assert_eq!(
        ids,
        vec![&json!(recent_b), &json!(old_b)],
        "the second agency keeps messages 90 days ({too_old_b} is older)"
    );

    (w.tenant, w.admin) = first;
    let (st, j) = w.call("GET", "/v1/inbox", tutor_a).await;
    assert_eq!((st, &j["refresh_seconds"]), (StatusCode::OK, &json!(120)));
    assert_eq!(j["badge_max"], json!(20), "the agency's OWN BADGE number");
    assert_eq!(
        j["items"].as_array().map(Vec::len),
        Some(1),
        "a message past the agency's 10 days is gone from the inbox"
    );
    let (st, _) = w
        .call("POST", &format!("/v1/inbox/{old_a}/read"), tutor_a)
        .await;
    assert_eq!(st, StatusCode::NOT_FOUND, "nor can it be marked");
    let (_, j) = w.post("/v1/inbox/read-all", tutor_a, json!({})).await;
    assert_eq!(j["marked"], json!(1), "mark all leaves it too: {j}");
    w.done().await;
}
