//! Planning step 8 (occurrence parent/child) over HTTP on a real database, on data seeded through real routes: a
//! joint session (kind `joint`) per slot with one child occurrence per provider. T4: cancelling the joint session
//! cancels its open children in the same unit of work (or nothing at all), and a replay changes nothing; moving one
//! child detaches it and touches no sibling; the joint session's slot follows to its attached children; its status
//! is derived from its children. Scope: a child seen by its provider never reveals a sibling they may not see.
//! Every refusal or "nothing happens" is asserted after the positive case on the same data (GQ1).
#![cfg(feature = "testkit")]

use std::sync::Arc;

use adapter_channels::CaptureChannels;
use axum::body::Body;
use axum::http::{Request, StatusCode};
use chrono::{DateTime, Utc};
use http_body_util::BodyExt;
use kernel::SystemClock;
use kernel::testkit::TestDb;
use kernel_api::{ActorId, Clock, TenantId, Uuid};
use serde_json::{Value as J, json};
use server::{AppState, DevAuth, Shared, app};
use tower::ServiceExt;

const START: &str = "2026-12-08T16:00:00Z";
const END: &str = "2026-12-08T17:00:00Z";
/// A later slot the same day, for sessions that must not overlap the joint one (step 4 refuses double booking).
const LATER: (&str, &str) = ("2026-12-08T19:00:00Z", "2026-12-08T20:00:00Z");

struct W {
    db: TestDb,
    s: Shared,
    tenant: TenantId,
    site: Uuid,
    other_site: Uuid,
    admin: String,
    /// A coordinator of `site` only.
    coord: String,
}

/// A joint session and its two children (one per tutor), with the tutors' ids and tokens.
struct Joint {
    parent: Uuid,
    a: Uuid,
    b: Uuid,
    room: Uuid,
    /// Child B's pupil (child A shares the joint session's pupil, `tutor_a.0`).
    pupil_b: Uuid,
    tutor_a: (Uuid, String),
    tutor_b: (Uuid, String),
}

fn uuid(j: &J) -> Uuid {
    Uuid::parse_str(j.as_str().unwrap_or_else(|| panic!("not a uuid: {j}"))).unwrap()
}

fn at(s: &str) -> DateTime<Utc> {
    DateTime::parse_from_rfc3339(s).unwrap().with_timezone(&Utc)
}

async fn world() -> Option<W> {
    let db = TestDb::new().await?;
    let tenant = TenantId(Uuid::new_v4());
    db.add_tenant(tenant, true).await;
    let (net, site, other_site) = (Uuid::new_v4(), Uuid::new_v4(), Uuid::new_v4());
    db.add_org(
        tenant,
        &[(net, None), (site, Some(net)), (other_site, Some(net))],
    )
    .await;
    let (admin, coord) = (Uuid::new_v4(), Uuid::new_v4());
    db.bootstrap_admin(tenant, ActorId(admin), net, &[net])
        .await;
    db.bootstrap_member(tenant, ActorId(admin), net, "test_admin", &[])
        .await;
    db.bootstrap_member(tenant, ActorId(coord), site, "coordinator", &[site])
        .await;
    let test_clock = Arc::new(testkit::ControlledClock::new(Arc::new(SystemClock)));
    let clock: Arc<dyn Clock> = test_clock.clone();
    let m = manifest::tutoring();
    let s = Arc::new(AppState {
        // These tests are about cascades, not the edge: its rate keys at their declared maximum.
        kernel: Arc::new(
            server::edge::widest_rates(m)
                .into_iter()
                .fold(db.kernel(clock.clone()).with_manifest(m), |k, (key, v)| {
                    k.with_platform_setting(key, v).unwrap()
                }),
        ),
        channels: Arc::new(CaptureChannels::new()),
        clock,
        manifest: m,
        occurrence_blueprint: Arc::new(m.blueprint("occurrence").cloned().unwrap()),
        auth: DevAuth::generate().into(),
        edge: Default::default(),
        test_clock,
    });
    let admin = s.auth.issue(tenant, ActorId(admin), 3600).unwrap();
    let coord = s.auth.issue(tenant, ActorId(coord), 3600).unwrap();
    Some(W {
        db,
        s,
        tenant,
        site,
        other_site,
        admin,
        coord,
    })
}

impl W {
    async fn call(&self, method: &str, path: &str, tok: &str, body: Option<J>) -> (StatusCode, J) {
        let b = Request::builder()
            .method(method)
            .uri(path)
            .header("authorization", format!("Bearer {tok}"));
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

    async fn ok(&self, method: &str, path: &str, body: Option<J>) -> J {
        let (st, j) = self.call(method, path, &self.admin.clone(), body).await;
        assert!(st.is_success(), "{method} {path}: {st} {j}");
        j
    }

    async fn run_timers(&self) {
        // Twice: a derivation job planned by another job's write (a child's change re-derives its joint session)
        // is due at once and runs in the next pass.
        for _ in 0..2 {
            let j = self.ok("POST", "/test/timers/run", None).await;
            assert_eq!(
                (&j["jobs"]["dead"], &j["jobs"]["retried"]),
                (&json!(0), &json!(0)),
                "job failures: {j}"
            );
        }
    }

    async fn clock(&self, t: &str) {
        self.ok("POST", "/test/clock", Some(json!({ "set": at(t) })))
            .await;
    }

    async fn tutor(&self, site: Uuid) -> (Uuid, String) {
        let j = self
            .ok(
                "POST",
                "/test/scenarios/provider_ready",
                Some(json!({ "site": site })),
            )
            .await;
        (uuid(&j["tutor"]), j["token"].as_str().unwrap().to_string())
    }

    async fn occurrence(&self, body: J) -> Uuid {
        uuid(&self.ok("POST", "/v1/occurrences", Some(body)).await["id"])
    }

    /// A child of a joint session: it shares the session's room, slot and people (one group), so it is no conflict.
    async fn child(&self, body: J) -> Uuid {
        let (st, j) = self
            .call("POST", "/v1/occurrences", &self.admin.clone(), Some(body))
            .await;
        assert!(
            st.is_success(),
            "a joint child shares its group's slot: {st} {j}"
        );
        uuid(&j["id"])
    }

    async fn get(&self, id: Uuid) -> J {
        self.ok("GET", &format!("/v1/occurrences/{id}"), None).await
    }

    async fn status(&self, id: Uuid) -> String {
        self.get(id).await["status"].as_str().unwrap().to_string()
    }

    /// Trail actions of a record, in order.
    async fn actions(&self, id: Uuid) -> Vec<String> {
        self.db
            .trail(self.tenant, id)
            .await
            .into_iter()
            .map(|t| t.0)
            .collect()
    }

    /// A room at `site`, a joint session there led by the first tutor, and one child per tutor; the second tutor
    /// and their child are at `b_site`.
    async fn joint(&self, b_site: Uuid) -> Joint {
        let room = self
            .ok(
                "POST",
                "/v1/records/classroom",
                Some(json!({ "site_id": self.site, "name": "Room 1" })),
            )
            .await;
        let (tutor_a, tutor_b) = (self.tutor(self.site).await, self.tutor(b_site).await);
        let base = |site: Uuid, tutor: Uuid| {
            json!({ "site_id": site, "provider_id": tutor, "beneficiary_id": tutor_a.0, "title": "Science day",
                    "starts_at": START, "ends_at": END, "classroom_id": room["id"] })
        };
        let mut p = base(self.site, tutor_a.0);
        p["kind"] = json!("joint");
        let parent = self.occurrence(p).await;
        let mut a = base(self.site, tutor_a.0);
        a["parent_id"] = json!(parent);
        let pupil_b = Uuid::new_v4();
        // A person is only told of a session they may view: child B's pupil has their own account.
        self.db
            .bootstrap_member(self.tenant, ActorId(pupil_b), b_site, "learner", &[])
            .await;
        let mut b = base(b_site, tutor_b.0);
        b["parent_id"] = json!(parent);
        b["beneficiary_id"] = json!(pupil_b);
        Joint {
            parent,
            a: self.child(a).await,
            b: self.child(b).await,
            room: uuid(&room["id"]),
            pupil_b,
            tutor_a,
            tutor_b,
        }
    }

    /// (id, nested children) of each row `tok` lists with `nested=true`.
    async fn nested(&self, tok: &str) -> Vec<(Uuid, Vec<Uuid>)> {
        let (st, body) = self
            .call("GET", "/v1/occurrences?nested=true&limit=100", tok, None)
            .await;
        assert_eq!(st, StatusCode::OK, "{body}");
        body["items"]
            .as_array()
            .unwrap()
            .iter()
            .map(|o| {
                let kids = o["children"].as_array().unwrap().iter();
                (uuid(&o["id"]), kids.map(|c| uuid(&c["id"])).collect())
            })
            .collect()
    }

    async fn done(self) {
        let W { db, s, .. } = self;
        drop(s);
        db.drop_db().await;
    }
}

fn cancel() -> J {
    json!({ "inputs": { "reason": "site_closed" } })
}

fn mv(start: &str, end: &str) -> J {
    json!({ "inputs": { "starts_at": start, "ends_at": end, "reason": "schedule_change" } })
}

/// T4: cancelling a joint session cancels both children in its unit of work (each with the session's reason in
/// its own trail), leaves an unrelated occurrence alone, and leaves nothing booked in the room for that slot. A
/// caller who may not change one child is refused as a whole (`cascade.refused`, naming no child) and nothing is
/// written; a replay of the cancel is refused and changes nothing.
#[tokio::test]
async fn t4_cancelling_a_joint_session_cancels_its_children_atomically() {
    let Some(w) = world().await else {
        return;
    };
    w.clock("2026-12-01T10:00:00Z").await;
    let j = w.joint(w.other_site).await;
    let unrelated = w
        .occurrence(
            json!({ "site_id": w.site, "provider_id": j.tutor_a.0, "beneficiary_id": j.tutor_a.0,
                            "title": "Maths", "starts_at": LATER.0, "ends_at": LATER.1 }),
        )
        .await;
    let path = format!("/v1/commands/occurrences/{}/cancel", j.parent);
    // A child belongs to a joint session only (the seeding above is the accepted case).
    let (st, body) = w
        .call(
            "POST",
            "/v1/occurrences",
            &w.admin.clone(),
            Some(json!({ "site_id": w.site, "provider_id": j.tutor_a.0, "beneficiary_id": j.tutor_a.0,
                         "title": "Nested", "starts_at": "2026-12-08T21:00:00Z", "ends_at": "2026-12-08T22:00:00Z", "parent_id": j.a })),
        )
        .await;
    assert_eq!(
        (st.as_u16(), body["code"].clone()),
        (422, json!("occurrence.not_in_joint"))
    );

    // The joint session and its children share the room, the slot and people (one group); anyone else booking
    // the room for that slot is refused while the session is live.
    let (third, _) = w.tutor(w.site).await;
    let stranger = json!({ "site_id": w.site, "provider_id": third, "beneficiary_id": third, "title": "Other",
                           "starts_at": START, "ends_at": END, "classroom_id": j.room });
    let (st, body) = w
        .call(
            "POST",
            "/v1/occurrences",
            &w.admin.clone(),
            Some(stranger.clone()),
        )
        .await;
    assert_eq!(
        (st.as_u16(), body["code"].clone()),
        (409, json!("occurrence.conflict")),
        "a stranger in the joint session's room: {body}"
    );

    // The site coordinator sees the session and child A, not child B (another site): refused as a whole.
    let (st, body) = w
        .call("POST", &path, &w.coord.clone(), Some(cancel()))
        .await;
    assert_eq!(
        (st.as_u16(), body["code"].clone()),
        (409, json!("cascade.refused")),
        "{body}"
    );
    assert!(
        !body.to_string().contains(&j.b.to_string()),
        "the refusal names no child: {body}"
    );
    for id in [j.parent, j.a, j.b] {
        assert_eq!(w.status(id).await, "planned", "nothing was written");
    }

    // Someone who may change every child: all three cancelled at once, the unrelated session kept.
    let (st, body) = w
        .call("POST", &path, &w.admin.clone(), Some(cancel()))
        .await;
    assert_eq!(st, StatusCode::OK, "{body}");
    for id in [j.parent, j.a, j.b] {
        assert_eq!(w.status(id).await, "cancelled");
    }
    assert_eq!(w.status(unrelated).await, "planned");
    assert_eq!(w.actions(j.b).await, vec!["create", "cancel"]);
    // The cancel messages go out for each child, never a second time for the joint session itself.
    w.run_timers().await;
    let sent = w.ok("GET", "/test/messages", None).await;
    let cancelled: Vec<&J> = sent["items"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|m| m["template"] == "message.occurrence.cancelled")
        .collect();
    let about = |id: Uuid| {
        cancelled
            .iter()
            .filter(|m| m["record"] == json!(id))
            .count()
    };
    assert!(
        about(j.a) > 0 && about(j.b) > 0,
        "each child's people are told: {sent}"
    );
    assert_eq!(
        about(j.parent),
        0,
        "the joint session itself sends no cancel message: {sent}"
    );
    let room_open: Vec<J> = w.ok("GET", "/v1/occurrences?limit=100", None).await["items"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|o| !o["classroom_id"].is_null() && o["status"] != "cancelled")
        .cloned()
        .collect();
    assert_eq!(room_open, Vec::<J>::new(), "the room is free for the slot");
    // ... and the room can be booked again for that slot.
    let (st, body) = w
        .call("POST", "/v1/occurrences", &w.admin.clone(), Some(stranger))
        .await;
    assert_eq!(
        st,
        StatusCode::CREATED,
        "the freed room is bookable: {body}"
    );

    // A replay: refused, and no child is written again.
    let versions = [
        w.get(j.a).await["version"].clone(),
        w.get(j.b).await["version"].clone(),
    ];
    let (st, body) = w
        .call("POST", &path, &w.admin.clone(), Some(cancel()))
        .await;
    assert_eq!(
        (st.as_u16(), body["code"].clone()),
        (409, json!("lifecycle.transition_not_allowed"))
    );
    assert_eq!(
        [
            w.get(j.a).await["version"].clone(),
            w.get(j.b).await["version"].clone()
        ],
        versions
    );
    // The replay wrote nothing: the child's trail is its cancel and the cancel messages' runs, as before.
    assert_eq!(
        w.actions(j.b).await,
        vec![
            "create",
            "cancel",
            "automation.session_cancelled@v5",
            "automation.session_cancelled_volunteers@v1",
            "automation.session_cancelled_site_email@v1",
            "automation.session_cancelled_volunteers_email@v1"
        ]
    );

    w.done().await;
}

/// T4: the joint session's new slot goes to its attached children (the positive case: the cascade does write
/// siblings when it should); moving one child detaches it and writes neither the session nor its sibling (same
/// rows, same versions), so nothing a sibling holds goes stale, and the sibling is then moved on its own.
#[tokio::test]
async fn t4_moving_one_child_detaches_it_and_never_touches_its_sibling() {
    let Some(w) = world().await else {
        return;
    };
    w.clock("2026-12-01T10:00:00Z").await;
    let j = w.joint(w.site).await;
    let cmd = |id: Uuid| format!("/v1/commands/occurrences/{id}/move");

    // The session moves: both children follow and stay attached.
    w.ok(
        "POST",
        &cmd(j.parent),
        Some(mv("2026-12-09T16:00:00Z", "2026-12-09T17:00:00Z")),
    )
    .await;
    for id in [j.a, j.b] {
        let o = w.get(id).await;
        assert_eq!(
            (o["starts_at"].clone(), o["parent_id"].clone()),
            (json!("2026-12-09T16:00:00Z"), json!(j.parent))
        );
    }

    // Child A moves on its own: it leaves the session; the session and child B are not written.
    let (parent_before, b_before) = (w.get(j.parent).await, w.get(j.b).await);
    w.ok(
        "POST",
        &cmd(j.a),
        Some(mv("2026-12-10T16:00:00Z", "2026-12-10T17:00:00Z")),
    )
    .await;
    let a = w.get(j.a).await;
    assert_eq!(
        (a["starts_at"].clone(), a["parent_id"].clone()),
        (json!("2026-12-10T16:00:00Z"), J::Null)
    );
    assert_eq!(w.get(j.parent).await, parent_before);
    assert_eq!(w.get(j.b).await, b_before);
    // The session moves again: only the child still attached follows.
    w.ok(
        "POST",
        &cmd(j.parent),
        Some(mv("2026-12-11T16:00:00Z", "2026-12-11T17:00:00Z")),
    )
    .await;
    assert_eq!(w.get(j.b).await["starts_at"], json!("2026-12-11T16:00:00Z"));
    assert_eq!(w.get(j.a).await["starts_at"], json!("2026-12-10T16:00:00Z"));
    // Child B is then moved on its own too, with no conflict from its former sibling.
    w.ok(
        "POST",
        &cmd(j.b),
        Some(mv("2026-12-12T16:00:00Z", "2026-12-12T17:00:00Z")),
    )
    .await;
    assert_eq!(w.get(j.b).await["parent_id"], J::Null);

    w.done().await;
}

/// The joint session's status is derived from its children: under way with them, missed when none was held, and
/// cancelled once every child is (after one cancelled child it is still planned).
#[tokio::test]
async fn joint_status_follows_its_children() {
    let Some(w) = world().await else {
        return;
    };
    w.clock("2026-12-01T10:00:00Z").await;
    let held = w.joint(w.site).await;
    let called_off = w.joint(w.site).await;
    let cancel_path = |id: Uuid| format!("/v1/commands/occurrences/{id}/cancel");

    w.ok("POST", &cancel_path(called_off.a), Some(cancel()))
        .await;
    w.run_timers().await;
    assert_eq!(
        w.status(called_off.parent).await,
        "planned",
        "one child left"
    );
    w.ok("POST", &cancel_path(called_off.b), Some(cancel()))
        .await;
    w.run_timers().await;
    assert_eq!(w.status(called_off.parent).await, "cancelled");

    w.clock("2026-12-08T16:05:00Z").await;
    w.run_timers().await;
    assert_eq!(w.status(held.a).await, "in_progress");
    assert_eq!(w.status(held.parent).await, "in_progress");
    w.clock("2026-12-08T18:00:00Z").await;
    w.run_timers().await;
    assert_eq!(
        (w.status(held.a).await, w.status(held.b).await),
        ("missed".to_string(), "missed".to_string())
    );
    assert_eq!(w.status(held.parent).await, "missed");

    w.done().await;
}

/// A joint session is archived before its children, which it leaves as they are: until then its state is read from
/// theirs, and an archived child would no longer tell whether it was held.
#[tokio::test]
async fn a_joint_session_is_archived_before_its_children() {
    let Some(w) = world().await else { return };
    w.clock("2026-12-01T10:00:00Z").await;
    let j = w.joint(w.site).await;
    w.clock("2026-12-08T18:00:00Z").await;
    w.run_timers().await;
    // Held by A alone.
    w.db.exec(&format!(
        "UPDATE occurrences SET status = 'done' WHERE id IN ('{}', '{}');
         UPDATE occurrences SET status = 'missed' WHERE id = '{}'",
        j.a, j.parent, j.b
    ))
    .await;
    let archive = async |id: Uuid| {
        let path = format!("/v1/commands/occurrences/{id}/archive");
        let r = w.call("POST", &path, &w.admin, Some(json!({ "inputs": {} })));
        let r = r.await;
        w.run_timers().await;
        r
    };
    let all = async || {
        (
            w.status(j.parent).await,
            w.status(j.a).await,
            w.status(j.b).await,
        )
    };
    let is = |a: &str, b: &str, c: &str| (a.to_string(), b.to_string(), c.to_string());
    let (st, b) = archive(j.a).await;
    assert_eq!(
        (st, &b["code"]),
        (
            StatusCode::CONFLICT,
            &json!("occurrence.joint_not_archived")
        ),
        "A CHILD BEFORE ITS JOINT SESSION: {b}"
    );
    assert_eq!(all().await, is("done", "done", "missed"));
    let (st, b) = archive(j.parent).await;
    assert!(st.is_success(), "{b}");
    assert_eq!(all().await, is("archived", "done", "missed"));
    let trail = w.actions(j.parent).await;
    for id in [j.a, j.b] {
        let (st, b) = archive(id).await;
        assert!(st.is_success(), "{b}");
    }
    assert_eq!(all().await, is("archived", "archived", "archived"));
    assert_eq!(
        w.actions(j.parent).await,
        trail,
        "nothing more is written on it"
    );
    w.done().await;
}

/// Scope: each tutor lists and opens their own child; the lead tutor (who sees the session) gets it with only
/// their own child nested; the other tutor sees their child alone, and neither can open the other's.
#[tokio::test]
async fn a_child_seen_by_its_provider_never_reveals_a_sibling() {
    let Some(w) = world().await else {
        return;
    };
    w.clock("2026-12-01T10:00:00Z").await;
    let j = w.joint(w.site).await;
    // Staff see the session with both children nested.
    let mut both = vec![j.a, j.b];
    both.sort();
    let staff = w.nested(&w.admin).await;
    assert_eq!(staff.len(), 1);
    let mut nested = staff[0].1.clone();
    nested.sort();
    assert_eq!((staff[0].0, nested), (j.parent, both));
    // Each tutor: their own child only.
    assert_eq!(w.nested(&j.tutor_a.1).await, vec![(j.parent, vec![j.a])]);
    assert_eq!(w.nested(&j.tutor_b.1).await, vec![(j.b, vec![])]);
    for (tok, own, sibling) in [
        (j.tutor_a.1.clone(), j.a, j.b),
        (j.tutor_b.1.clone(), j.b, j.a),
    ] {
        let (st, _) = w
            .call("GET", &format!("/v1/occurrences/{own}"), &tok, None)
            .await;
        assert_eq!(st, StatusCode::OK);
        let (st, _) = w
            .call("GET", &format!("/v1/occurrences/{sibling}"), &tok, None)
            .await;
        assert_eq!(st, StatusCode::NOT_FOUND);
    }

    w.done().await;
}

/// Review of #83 (F2): a joint move runs `move` on each planned child, so each child's people are told once, and
/// the joint session's own people once, by the move messages (no pack-specific automation for it).
#[tokio::test]
async fn a_joint_move_tells_each_childs_people_once() {
    let Some(w) = world().await else {
        return;
    };
    w.clock("2026-12-01T10:00:00Z").await;
    let j = w.joint(w.other_site).await;
    w.ok(
        "POST",
        &format!("/v1/commands/occurrences/{}/move", j.parent),
        Some(mv("2026-12-09T16:00:00Z", "2026-12-09T17:00:00Z")),
    )
    .await;
    for id in [j.a, j.b] {
        let o = w.get(id).await;
        assert_eq!(
            (o["starts_at"].clone(), o["parent_id"].clone()),
            (json!("2026-12-09T16:00:00Z"), json!(j.parent)),
            "the child follows and stays in its group"
        );
        assert_eq!(w.actions(id).await, vec!["create", "move"]);
    }
    w.run_timers().await;
    let sent = w.ok("GET", "/test/messages", None).await;
    let told = |record: Uuid, to: Uuid| {
        sent["items"]
            .as_array()
            .unwrap()
            .iter()
            .filter(|m| {
                m["template"] == "message.occurrence.moved"
                    && m["channel"] == "in_app"
                    && m["record"] == json!(record)
                    && m["to"] == json!(to.to_string())
            })
            .count()
    };
    // Child B: its tutor and its pupil, once each.
    assert_eq!(told(j.b, j.tutor_b.0), 1, "tutor B is told once: {sent}");
    assert_eq!(
        told(j.b, j.pupil_b),
        1,
        "child B's pupil is told once: {sent}"
    );
    // The joint session's people (the lead tutor, the pupil), once each for the session itself.
    assert_eq!(
        told(j.parent, j.tutor_a.0),
        2,
        "the session's tutor and pupil: {sent}"
    );
    assert_eq!(
        told(j.a, j.tutor_a.0),
        2,
        "child A's tutor and pupil: {sent}"
    );
    w.done().await;
}

/// Review of #83 (F3): a cancel cascade skips a child already cancelled (the run command's `from` states), a joint
/// move leaves a child that is not planned where it is (the field cascade's `in` states), and a cancelled joint
/// session takes no new child (`occurrence.parent_not_planned`).
#[tokio::test]
async fn cascades_leave_children_out_of_their_states_alone() {
    let Some(w) = world().await else {
        return;
    };
    w.clock("2026-12-01T10:00:00Z").await;
    let j = w.joint(w.site).await;
    let path = |id: Uuid, c: &str| format!("/v1/commands/occurrences/{id}/{c}");
    w.ok("POST", &path(j.a, "cancel"), Some(cancel())).await;
    let a_before = w.get(j.a).await;
    // The joint session moves: B follows, the cancelled A stays where it is, unwritten.
    let (st, body) = w
        .call(
            "POST",
            &path(j.parent, "move"),
            &w.admin.clone(),
            Some(mv("2026-12-09T16:00:00Z", "2026-12-09T17:00:00Z")),
        )
        .await;
    assert!(
        st.is_success(),
        "a cancelled child does not refuse the move: {st} {body}"
    );
    assert_eq!(w.get(j.b).await["starts_at"], json!("2026-12-09T16:00:00Z"));
    assert_eq!(
        w.get(j.a).await,
        a_before,
        "a cascade wrote a child that is not planned"
    );
    // The joint session is cancelled: B with it, A (already cancelled) left as it is.
    let (st, body) = w
        .call(
            "POST",
            &path(j.parent, "cancel"),
            &w.admin.clone(),
            Some(cancel()),
        )
        .await;
    assert_eq!(
        st,
        StatusCode::OK,
        "a cancelled child does not refuse the cascade: {body}"
    );
    assert_eq!(w.status(j.b).await, "cancelled");
    assert_eq!(w.actions(j.a).await, vec!["create", "cancel"]);
    // A cancelled joint session takes no new child.
    let (third, _) = w.tutor(w.site).await;
    let (st, body) = w
        .call(
            "POST",
            "/v1/occurrences",
            &w.admin.clone(),
            Some(json!({ "site_id": w.site, "provider_id": third, "beneficiary_id": third, "title": "Late",
                         "starts_at": "2026-12-09T16:00:00Z", "ends_at": "2026-12-09T17:00:00Z",
                         "parent_id": j.parent })),
        )
        .await;
    assert_eq!(
        (st.as_u16(), body["code"].clone()),
        (422, json!("occurrence.parent_not_planned")),
        "{body}"
    );
    w.done().await;
}

/// Review of #83 (F3): a child that leaves its joint session re-derives the session it left, by the old key: with
/// child B cancelled and child A moved away, the session has no open child left and is derived cancelled.
#[tokio::test]
async fn the_former_joint_session_rederives_after_a_child_leaves() {
    let Some(w) = world().await else {
        return;
    };
    w.clock("2026-12-01T10:00:00Z").await;
    let j = w.joint(w.site).await;
    let path = |id: Uuid, c: &str| format!("/v1/commands/occurrences/{id}/{c}");
    w.ok("POST", &path(j.b, "cancel"), Some(cancel())).await;
    w.run_timers().await;
    assert_eq!(w.status(j.parent).await, "planned", "child A is still open");
    w.ok(
        "POST",
        &path(j.a, "move"),
        Some(mv("2026-12-10T16:00:00Z", "2026-12-10T17:00:00Z")),
    )
    .await;
    assert_eq!(w.get(j.a).await["parent_id"], J::Null);
    w.run_timers().await;
    assert_eq!(
        w.status(j.parent).await,
        "cancelled",
        "the session a child left was not derived again"
    );
    w.done().await;
}

/// Review of #83 (round 3): two children of one joint session share the room, never a person: a third child with
/// child A's pupil, or with child B's tutor, is refused at the slot (`occurrence.conflict`); one with other people
/// in the same room is accepted. Attaching to a joint session changes it, so a writer who may only see it (here a
/// coordinator of another site who is also the pupil's parent) is refused as for a session it cannot see.
#[tokio::test]
async fn children_share_the_room_never_a_person_and_attaching_needs_edit() {
    let Some(w) = world().await else {
        return;
    };
    w.clock("2026-12-01T10:00:00Z").await;
    let j = w.joint(w.site).await;
    let child = |provider: Uuid, beneficiary: Uuid| {
        json!({ "site_id": w.site, "provider_id": provider, "beneficiary_id": beneficiary, "title": "Third",
                "starts_at": START, "ends_at": END, "classroom_id": j.room, "parent_id": j.parent })
    };
    let (third, _) = w.tutor(w.site).await;
    for (body, what) in [
        (child(third, j.tutor_a.0), "child A's pupil"),
        (child(j.tutor_b.0, Uuid::new_v4()), "child B's tutor"),
    ] {
        let (st, out) = w
            .call("POST", "/v1/occurrences", &w.admin.clone(), Some(body))
            .await;
        assert_eq!(
            (st.as_u16(), out["code"].clone()),
            (409, json!("occurrence.conflict")),
            "a sibling with {what} is accepted: {out}"
        );
    }
    let (st, out) = w
        .call(
            "POST",
            "/v1/occurrences",
            &w.admin.clone(),
            Some(child(third, Uuid::new_v4())),
        )
        .await;
    assert_eq!(st, StatusCode::CREATED, "other people, same room: {out}");

    // A coordinator of the other site who is also the joint session's pupil's parent: sees it, cannot change it.
    let viewer = Uuid::new_v4();
    w.db.bootstrap_member(
        w.tenant,
        ActorId(viewer),
        w.other_site,
        "coordinator",
        &[w.other_site],
    )
    .await;
    w.db.bootstrap_member(w.tenant, ActorId(viewer), w.site, "parent", &[])
        .await;
    w.db.exec(&format!(
        "UPDATE memberships SET children = '[\"{}\"]' WHERE tenant_id = '{}' AND actor_id = '{}' AND role = 'parent'",
        j.tutor_a.0, w.tenant.0, viewer
    ))
    .await;
    let tok = w.s.auth.issue(w.tenant, ActorId(viewer), 3600).unwrap();
    let (st, _) = w
        .call("GET", &format!("/v1/occurrences/{}", j.parent), &tok, None)
        .await;
    assert_eq!(st, StatusCode::OK, "the parent sees the joint session");
    let (other, _) = w.tutor(w.other_site).await;
    let attach = json!({ "site_id": w.other_site, "provider_id": other, "beneficiary_id": Uuid::new_v4(),
                         "title": "Sneaky", "starts_at": START, "ends_at": END, "parent_id": j.parent });
    let (st, out) = w.call("POST", "/v1/occurrences", &tok, Some(attach)).await;
    assert_eq!(
        (
            st.as_u16(),
            out["code"].clone(),
            out["params"]["field"].clone()
        ),
        (404, json!("field.ref_not_found"), json!("parent_id")),
        "an attach without edit on the joint session is accepted, or refused on another field: {out}"
    );
    w.done().await;
}

/// f-video-extend part B (kvl-8): time added to a joint session under way is added to each child by the same
/// command, so the group keeps one slot and none of them is settled at the old end; a lead tutor who may not edit
/// a sibling's child is refused as a whole (the cascade's rule).
#[tokio::test]
async fn time_added_to_a_joint_session_is_added_to_its_children() {
    let Some(w) = world().await else {
        return;
    };
    w.clock("2026-12-01T10:00:00Z").await;
    let j = w.joint(w.other_site).await;
    let k = w.joint(w.other_site).await;
    w.clock("2026-12-08T16:55:00Z").await;
    w.run_timers().await;
    let path = format!("/v1/commands/occurrences/{}/add_time", j.parent);
    w.ok("POST", &path, Some(json!({}))).await;
    for id in [j.parent, j.a, j.b] {
        assert_eq!(
            at(w.get(id).await["ends_at"].as_str().unwrap()),
            at("2026-12-08T17:15:00Z"),
            "JOINT SESSION SPLIT FROM ITS CHILDREN"
        );
    }
    // A lead tutor who may not edit a sibling's child is refused as a whole, and nothing moves.
    let path = format!("/v1/commands/occurrences/{}/add_time", k.parent);
    let (st, body) = w.call("POST", &path, &k.tutor_a.1, Some(json!({}))).await;
    assert_eq!(
        (st.as_u16(), body["code"].clone()),
        (409, json!("cascade.refused")),
        "{body}"
    );
    assert_eq!(
        w.get(k.b).await["ends_at"],
        json!(END),
        "a refusal changes nothing"
    );
    w.clock("2026-12-08T17:16:00Z").await;
    w.run_timers().await;
    for id in [j.parent, j.a, j.b] {
        assert_eq!(w.status(id).await, "in_progress", "settled at the old end");
    }
    w.done().await;
}
