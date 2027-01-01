//! Inviting someone from their record (`POST /v1/people/{id}/invite`, kernel `identity::invite`): the role, the user id,
//! the invitation and its message in one unit of work, by whoever could make each of them, and nothing left behind by
//! a refusal. Real database, real HTTP router, captured channels.
#![cfg(feature = "testkit")]

use std::collections::BTreeMap;
use std::sync::{Arc, Mutex};

use adapter_channels::CaptureChannels;
use axum::body::Body;
use axum::http::Request;
use http_body_util::BodyExt;
use kernel::SystemClock;
use kernel::testkit::TestDb;
use kernel_api::{ActorId, Clock, TenantId, Uuid};
use serde_json::{Value as J, json};
use server::{AppState, DevAuth, Shared, app};
use tower::ServiceExt;

/// An agency with two sites, a coordinator of each and a tutor of the first; another agency's manager.
struct W {
    db: TestDb,
    s: Shared,
    tenant: TenantId,
    net: Uuid,
    manager: String,
    site_a: Uuid,
    site_b: Uuid,
    coord_a: String,
    coord_b: String,
    tutor: String,
    other: String,
    /// The address on each record as made: what a page shows, and `invite` sends back.
    seen: Mutex<BTreeMap<Uuid, String>>,
}

async fn world() -> Option<W> {
    let m = manifest::tutoring();
    let db = TestDb::new().await?;
    let test_clock = Arc::new(testkit::ControlledClock::new(Arc::new(SystemClock)));
    let clock: Arc<dyn Clock> = test_clock.clone();
    let s: Shared = Arc::new(AppState {
        kernel: Arc::new(
            server::edge::widest_rates(m)
                .into_iter()
                .chain([
                    ("messaging.quiet_hours_channels", json!([])),
                    ("messaging.app_url", json!("https://app.example.test")),
                ])
                .fold(db.kernel_on(clock.clone(), m), |k, (key, v)| {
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
    let (tenant, away) = (TenantId(Uuid::new_v4()), TenantId(Uuid::new_v4()));
    let [net, site_a, site_b, far] = [(); 4].map(|_| Uuid::new_v4());
    db.add_tenant(tenant, true).await;
    db.add_tenant(away, true).await;
    db.add_org(
        tenant,
        &[(net, None), (site_a, Some(net)), (site_b, Some(net))],
    )
    .await;
    db.add_org(away, &[(far, None)]).await;
    let mut tokens = vec![];
    for (t, unit, role) in [
        (tenant, site_a, "coordinator"),
        (tenant, site_b, "coordinator"),
        (tenant, site_a, "tutor"),
        (away, far, "manager"),
        (tenant, net, "manager"),
    ] {
        let who = ActorId(Uuid::new_v4());
        db.bootstrap_member(t, who, unit, role, &[unit]).await;
        tokens.push(s.auth.issue(t, who, 3600).unwrap());
    }
    let [coord_a, coord_b, tutor, other, manager] = tokens.try_into().unwrap();
    Some(W {
        db,
        s,
        tenant,
        net,
        manager,
        site_a,
        site_b,
        coord_a,
        coord_b,
        tutor,
        other,
        seen: Mutex::default(),
    })
}

impl W {
    /// A tutor's record at the first site, with this email address, naming `actor` (or nobody yet).
    async fn record(&self, email: Option<&str>, actor: Option<Uuid>) -> Uuid {
        let id = Uuid::now_v7();
        let quoted = |v: Option<String>| v.map_or("NULL".to_string(), |v| format!("'{v}'"));
        self.db
            .exec(&format!(
                "INSERT INTO individuals (tenant_id, id, site_id, first_name, last_name, kind, email, actor_id) \
                 VALUES ('{}', '{id}', '{}', 'Tim', 'Test', 'tutor', {}, {})",
                self.tenant.0,
                self.site_a,
                quoted(email.map(String::from)),
                quoted(actor.map(|a| a.to_string()))
            ))
            .await;
        if let Some(e) = email {
            self.seen.lock().unwrap().insert(id, e.into());
        }
        id
    }

    /// Someone new with this role at `unit`.
    async fn member(&self, unit: Uuid, role: &str) -> Uuid {
        let who = Uuid::new_v4();
        self.db
            .bootstrap_member(self.tenant, ActorId(who), unit, role, &[])
            .await;
        who
    }

    /// How many rows of `memberships` say this of the person.
    async fn roles(&self, actor: Uuid, that: &str) -> i64 {
        let sql = format!("SELECT count(*) FROM memberships WHERE actor_id = '{actor}' AND {that}");
        self.db.scalar(&sql).await
    }

    /// Invites the person at the address shown for them, unless the body says another.
    async fn invite(&self, tok: &str, person: Uuid, mut body: J) -> (u16, J) {
        if body.get("email").is_none() {
            let shown = self.seen.lock().unwrap().get(&person).cloned();
            body["email"] = json!(shown.unwrap_or("none@example.test".into()));
        }
        let path = format!("/v1/people/{person}/invite");
        self.send("POST", &path, tok, body).await
    }

    async fn send(&self, method: &str, path: &str, tok: &str, body: J) -> (u16, J) {
        let req = Request::builder()
            .method(method)
            .uri(path)
            .header("authorization", format!("Bearer {tok}"))
            .header("content-type", "application/json")
            .body(Body::from(body.to_string()))
            .unwrap();
        let resp = app(self.s.clone()).oneshot(req).await.unwrap();
        let st = resp.status().as_u16();
        let bytes = resp.into_body().collect().await.unwrap().to_bytes();
        (st, serde_json::from_slice(&bytes).unwrap_or(J::Null))
    }

    /// As a tutor of `site`, for three days.
    fn tutor_at(&self, site: Uuid) -> J {
        json!({ "org_unit_id": site, "membership": { "role": "tutor" }, "kind": "online", "valid_hours": 72 })
    }

    /// Memberships, invitations, records that name a user, and messages of the agency.
    async fn counts(&self) -> [i64; 4] {
        let mut n = [0; 4];
        for (i, of) in [
            "memberships WHERE",
            "invitations WHERE",
            "individuals WHERE actor_id IS NOT NULL AND",
            "deliveries WHERE",
        ]
        .into_iter()
        .enumerate()
        {
            let sql = format!("SELECT count(*) FROM {of} tenant_id = '{}'", self.tenant.0);
            n[i] = self.db.scalar(&sql).await;
        }
        n
    }

    async fn settle(&self) {
        self.s.drain_jobs(self.tenant).await.unwrap();
        self.s.dispatch_tenant(self.tenant).await.unwrap();
    }

    /// The person of this invitation signs in with the address it went to.
    async fn accept(&self, invitation: &J, email: &str) -> Uuid {
        let id = uuid(&invitation["id"]);
        let who = self
            .s
            .kernel
            .accept_invitation(
                self.tenant,
                id,
                "https://id.example.test",
                email,
                Some(email),
            )
            .await;
        who.unwrap().0
    }

    async fn done(self) {
        let W { db, s, .. } = self;
        drop(s);
        db.drop_db().await;
    }
}

fn uuid(j: &J) -> Uuid {
    Uuid::parse_str(j.as_str().unwrap_or_else(|| panic!("not a uuid: {j}"))).unwrap()
}

fn code((st, j): (u16, J)) -> (u16, String) {
    (st, j["code"].as_str().unwrap_or_default().to_string())
}

/// Someone with a record and nothing else gets a user id, the role, an open invitation and its message at the address
/// on the record, and signs in with it; inviting them again is refused, first as open, then as already signed in.
#[tokio::test]
async fn a_person_with_a_record_alone_is_invited_in_one_step() {
    let Some(w) = world().await else { return };
    let person = w.record(Some("tim@example.test"), None).await;
    let before = w.counts().await;
    let (st, j) = w.invite(&w.coord_a, person, w.tutor_at(w.site_a)).await;
    assert_eq!(st, 200, "{j}");
    let sent = &j["record"];
    assert_eq!(
        (&sent["status"], &sent["email"], &sent["kind"]),
        (&json!("open"), &json!("tim@example.test"), &json!("online"))
    );
    let actor = uuid(&sent["actor_id"]);
    let named =
        format!("SELECT count(*) FROM individuals WHERE id = '{person}' AND actor_id = '{actor}'");
    assert_eq!(w.db.scalar(&named).await, 1, "the record names its person");
    let role = format!(
        "SELECT count(*) FROM memberships WHERE actor_id = '{actor}' AND role = 'tutor' AND org_unit_id = '{}'",
        w.site_a
    );
    assert_eq!(w.db.scalar(&role).await, 1, "the role is given");
    w.settle().await;
    let mail = w.s.channels.captured(w.tenant);
    let to: Vec<_> = mail.iter().map(|m| (m.to, m.address.as_deref())).collect();
    assert_eq!(to, [(actor, Some("tim@example.test"))], "one message");
    let after = w.counts().await;
    assert_eq!(
        after,
        [before[0] + 1, before[1] + 1, before[2] + 1, before[3] + 1]
    );

    let again = w.invite(&w.coord_a, person, w.tutor_at(w.site_a)).await;
    let open = (409, "identity.invitation_open".to_string());
    assert_eq!(
        code(again),
        open,
        "an open invitation is sent again, not doubled"
    );
    assert_eq!(w.accept(sent, "tim@example.test").await, actor);
    let linked = w.invite(&w.coord_a, person, w.tutor_at(w.site_a)).await;
    let linked = code(linked);
    assert_eq!(
        linked,
        (409, "identity.already_linked".into()),
        "someone who signs in is invited"
    );
    assert_eq!(w.counts().await, after, "a refusal left something behind");
    w.done().await;
}

/// Each kind of invitation writes its own email, and one only.
#[tokio::test]
async fn each_kind_of_invitation_has_its_own_email() {
    let Some(w) = world().await else { return };
    let kinds = ["online", "on_site", "family", "volunteer", "staff"];
    let mut want = std::collections::BTreeMap::new();
    for kind in kinds {
        let person = w.record(Some(&format!("{kind}@example.test")), None).await;
        let mut body = w.tutor_at(w.site_a);
        body["kind"] = json!(kind);
        let (st, j) = w.invite(&w.coord_a, person, body).await;
        assert_eq!(st, 200, "{kind}: {j}");
        let to = uuid(&j["record"]["actor_id"]);
        want.insert(to, vec![format!("message.invitation.{kind}")]);
    }
    w.settle().await;
    let mut sent = std::collections::BTreeMap::new();
    for m in w.s.channels.captured(w.tenant) {
        assert_eq!(m.channel, "email");
        let to: &mut Vec<String> = sent.entry(m.to).or_default();
        to.push(m.template.clone());
    }
    assert_eq!(sent, want, "A KIND WITHOUT ITS EMAIL");
    w.done().await;
}

/// Whoever may not invite a person gets one answer, whether that person signs in, was invited or was never asked; for
/// another unit's or another agency's staff it is the answer for nobody at all.
#[tokio::test]
async fn who_may_not_invite_a_person_learns_nothing_of_them() {
    let Some(w) = world().await else { return };
    let mut people = vec![];
    for email in ["signs-in@example.test", "asked@example.test"] {
        let p = w.record(Some(email), None).await;
        let (st, j) = w.invite(&w.coord_a, p, w.tutor_at(w.site_a)).await;
        assert_eq!(st, 200, "{j}");
        if people.is_empty() {
            w.accept(&j["record"], email).await;
        }
        people.push(p);
    }
    people.push(w.record(Some("new@example.test"), None).await);
    people.push(w.record(None, None).await);
    let nobody = Uuid::now_v7();
    // One who sees remote people, and invites nobody.
    w.db.exec(&format!(
        "UPDATE individuals SET modes = '[\"remote\"]' WHERE tenant_id = '{}'",
        w.tenant.0
    ))
    .await;
    let remote = ActorId(Uuid::new_v4());
    w.db.bootstrap_member(
        w.tenant,
        remote,
        w.site_a,
        "remote_coordinator",
        &[w.site_a],
    )
    .await;
    let remote = w.s.auth.issue(w.tenant, remote, 3600).unwrap();
    let before = w.counts().await;
    for (who, tok, site, answer) in [
        ("another unit's coordinator", &w.coord_b, w.site_b, 404),
        ("the same, for the person's unit", &w.coord_b, w.site_a, 404),
        ("another agency's manager", &w.other, w.site_a, 404),
        ("a tutor", &w.tutor, w.site_a, 403),
        ("one who sees them", &remote, w.site_a, 403),
    ] {
        let unknown = code(w.invite(tok, nobody, w.tutor_at(site)).await);
        assert_eq!(unknown.0, answer, "{who}: the answer for nobody at all");
        for p in &people {
            let got = code(w.invite(tok, *p, w.tutor_at(site)).await);
            assert_eq!(got, unknown, "{who} learns something of a person");
        }
    }
    assert_eq!(w.counts().await, before, "a refusal left something behind");
    w.done().await;
}

/// A coordinator who sees a person, invites others, and may not invite this one (they also run the agency): the same
/// answer whether that person signs in, was invited or was never asked.
#[tokio::test]
async fn who_may_not_invite_this_person_gets_one_answer_whatever_their_state() {
    let Some(w) = world().await else { return };
    let mut answers = vec![];
    for state in ["never", "invited", "signs-in"] {
        let actor = w.member(w.site_a, "tutor").await;
        let email = format!("{state}@example.test");
        let person = w.record(Some(&email), Some(actor)).await;
        if state != "never" {
            let (st, j) = w.invite(&w.coord_a, person, w.tutor_at(w.site_a)).await;
            assert_eq!(st, 200, "{j}");
            if state == "signs-in" {
                w.accept(&j["record"], &email).await;
            }
        }
        w.db.bootstrap_member(w.tenant, ActorId(actor), w.net, "manager", &[w.net])
            .await;
        let before = w.counts().await;
        let got = code(w.invite(&w.coord_a, person, w.tutor_at(w.site_a)).await);
        assert_eq!(
            w.counts().await,
            before,
            "{state}: something is left behind"
        );
        answers.push(got);
    }
    let one = (403, "identity.invitee_out_of_scope".to_string());
    assert_eq!(
        answers,
        [one.clone(), one.clone(), one],
        "the answer tells the person's state"
    );
    w.done().await;
}

/// The role is one the caller may grant, in a unit they manage; the address is the record's own; any refusal undoes
/// what came before it.
#[tokio::test]
async fn an_invitation_gives_no_more_than_the_caller_may() {
    let Some(w) = world().await else { return };
    let person = w.record(Some("tim@example.test"), None).await;
    let mute = w.record(None, None).await;
    let empty = w.record(Some(""), None).await;
    let before = w.counts().await;
    let with = |edit: &dyn Fn(&mut J)| {
        let mut b = w.tutor_at(w.site_a);
        edit(&mut b);
        b
    };
    for (what, p, body) in [
        (
            "a role above the caller's",
            person,
            with(&|b| b["membership"]["role"] = json!("manager")),
        ),
        ("another unit", person, w.tutor_at(w.site_b)),
        (
            "a role the record's kind does not have",
            person,
            with(&|b| b["membership"]["role"] = json!("learner")),
        ),
        (
            "no role at all",
            person,
            with(&|b| b["membership"] = J::Null),
        ),
        (
            "longer than an invitation lasts",
            person,
            with(&|b| b["valid_hours"] = json!(10_000)),
        ),
        (
            "an address of the caller's",
            person,
            with(&|b| b["email"] = json!("me@example.test")),
        ),
        (
            "no address confirmed",
            person,
            with(&|b| b["email"] = J::Null),
        ),
        (
            "an empty address",
            person,
            with(&|b| b["email"] = json!("")),
        ),
        (
            "a user id of the caller's",
            person,
            with(&|b| b["actor_id"] = json!(Uuid::now_v7())),
        ),
        (
            "a user id in the role",
            person,
            with(&|b| b["membership"]["actor_id"] = json!(Uuid::now_v7())),
        ),
        ("a record without an address", mute, w.tutor_at(w.site_a)),
        (
            "a record with an empty address",
            empty,
            w.tutor_at(w.site_a),
        ),
    ] {
        let (st, j) = w.invite(&w.coord_a, p, body).await;
        assert!((400..500).contains(&st), "{what} is accepted: {st} {j}");
        assert_eq!(w.counts().await, before, "{what}: something is left behind");
    }
    for p in [mute, empty] {
        let got = w.invite(&w.coord_a, p, w.tutor_at(w.site_a)).await;
        assert_eq!(code(got), (409, "identity.invitee_no_email".into()));
    }
    w.done().await;
}

/// Someone who has a user id and a role already keeps both: the same call only sends the invitation.
#[tokio::test]
async fn a_person_with_a_role_keeps_it() {
    let Some(w) = world().await else { return };
    let mut before = w.counts().await;
    for (email, asks_role) in [("one@example.test", true), ("two@example.test", false)] {
        let actor = Uuid::new_v4();
        w.db.bootstrap_member(w.tenant, ActorId(actor), w.site_a, "tutor", &[])
            .await;
        let person = w.record(Some(email), Some(actor)).await;
        let mut body = w.tutor_at(w.site_a);
        if !asks_role {
            body.as_object_mut().unwrap().remove("membership");
        }
        let (st, j) = w.invite(&w.coord_a, person, body).await;
        assert_eq!(st, 200, "{j}");
        assert_eq!(uuid(&j["record"]["actor_id"]), actor, "another user id");
        let untouched =
            format!("SELECT count(*) FROM individuals WHERE id = '{person}' AND version = 1");
        assert_eq!(
            w.db.scalar(&untouched).await,
            1,
            "a record that names them is written"
        );
        w.settle().await;
        let after = w.counts().await;
        let want = [before[0] + 1, before[1] + 1, before[2] + 1, before[3] + 1];
        assert_eq!(after, want, "a role they hold is given twice");
        before = after;
    }
    w.done().await;
}

/// A role counts as held when it is that role, at that unit, and not ended; one that a suspended or archived record
/// leaves without effect is held all the same. A role they do not hold is given beside the others, with its scope.
#[tokio::test]
async fn a_role_is_given_unless_that_very_role_is_held() {
    let Some(w) = world().await else { return };
    let give = |role: &str, scope: &[Uuid]| {
        let mut b = w.tutor_at(w.site_a);
        b["membership"] = json!({ "role": role, "scope": scope });
        b
    };
    // The same role at another unit, and another role at this one.
    let elsewhere = w.member(w.site_b, "tutor").await;
    let other_role = w.member(w.site_a, "coordinator").await;
    let ended = w.member(w.site_a, "tutor").await;
    w.db.exec(&format!(
        "UPDATE memberships SET ends_at = now() - interval '1 day' WHERE actor_id = '{ended}'"
    ))
    .await;
    for (what, actor) in [
        ("held at another unit", elsewhere),
        ("another role held here", other_role),
        ("an ended role", ended),
    ] {
        let p = w.record(Some("p@example.test"), Some(actor)).await;
        let (st, j) = w.invite(&w.manager, p, give("tutor", &[])).await;
        assert_eq!(st, 200, "{what}: the invitation is refused: {j}");
        assert_eq!(
            w.roles(actor, "true").await,
            2,
            "{what}: the role is not given"
        );
    }
    // The scope sent with a role is the role's.
    let p = w
        .record(
            Some("p@example.test"),
            Some(w.member(w.site_a, "tutor").await),
        )
        .await;
    let (st, j) = w
        .invite(&w.manager, p, give("coordinator", &[w.site_a]))
        .await;
    assert_eq!(st, 200, "{j}");
    let scoped = format!("role = 'coordinator' AND scope @> '[\"{}\"]'", w.site_a);
    assert_eq!(
        w.roles(uuid(&j["record"]["actor_id"]), &scoped).await,
        1,
        "the scope is lost"
    );
    for status in ["suspended", "archived"] {
        let actor = w.member(w.site_a, "tutor").await;
        let p = w.record(Some("p@example.test"), Some(actor)).await;
        w.db.exec(&format!(
            "UPDATE individuals SET status = '{status}' WHERE id = '{p}'"
        ))
        .await;
        let (st, j) = w.invite(&w.coord_a, p, w.tutor_at(w.site_a)).await;
        assert_eq!(st, 200, "{j}");
        assert_eq!(
            w.roles(actor, "true").await,
            1,
            "{status}: a role they have is doubled"
        );
    }
    w.done().await;
}

/// Two at once for one person: one invitation, one role.
#[tokio::test]
async fn two_invitations_at_once_make_one() {
    let Some(w) = world().await else { return };
    // A record that names nobody yet: the others wait for the user id the first one makes.
    let new = w.record(Some("new@example.test"), None).await;
    // Two records of one person.
    let actor = w.member(w.site_a, "tutor").await;
    let one = w.record(Some("one@example.test"), Some(actor)).await;
    let two = w.record(Some("two@example.test"), Some(actor)).await;
    for (what, [a, b, c, d]) in [
        ("one record that names nobody yet", [new; 4]),
        ("two records of one person", [one, two, one, two]),
    ] {
        let before = w.counts().await;
        let call = |p| w.invite(&w.coord_a, p, w.tutor_at(w.site_a));
        let (a, b, c, d) = tokio::join!(call(a), call(b), call(c), call(d));
        let mut all = [a, b, c, d].map(code);
        all.sort();
        let open = (409, "identity.invitation_open".to_string());
        let want = [(200, String::new()), open.clone(), open.clone(), open];
        assert_eq!(all, want, "{what}: at once");
        assert_eq!(w.counts().await[1], before[1] + 1, "{what}: one invitation");
    }
    w.done().await;
}

/// A site's coordinator edits the record of an agency manager they may not invite; another manager, who was shown the
/// address before, invites that person: refused, and nothing is left, so the coordinator's address gets no access.
#[tokio::test]
async fn an_address_changed_after_the_inviter_saw_it_gets_nothing() {
    let Some(w) = world().await else { return };
    let boss = w.member(w.net, "manager").await;
    let person = w.record(Some("boss@example.test"), Some(boss)).await;
    let as_is = json!({ "org_unit_id": w.net, "valid_hours": 72 });
    let out = (403, "identity.invitee_out_of_scope".to_string());
    let theirs = json!({ "org_unit_id": w.site_a, "valid_hours": 72 });
    let got = w.invite(&w.coord_a, person, theirs.clone()).await;
    assert_eq!(code(got), out, "the coordinator may not invite them");

    let edit = json!({ "email": "evil@example.test", "version": 1 });
    let path = format!("/v1/records/individual/{person}");
    let (st, j) = w.send("PATCH", &path, &w.coord_a, edit).await;
    assert_eq!(st, 200, "the coordinator may edit the record: {j}");
    let got = w.invite(&w.coord_a, person, theirs).await;
    assert_eq!(code(got), out, "the address is said before the rights");
    let before = w.counts().await;
    let got = w.invite(&w.manager, person, as_is.clone()).await;
    assert_eq!(
        code(got),
        (409, "identity.invitee_email_changed".into()),
        "an address nobody confirmed is invited"
    );
    assert_eq!(w.counts().await, before, "a refusal left something behind");
    w.settle().await;
    assert!(w.s.channels.captured(w.tenant).is_empty(), "a message left");

    // Shown the new address, and sure of it, they may; its letter case is no difference.
    let mut sure = as_is;
    sure["email"] = json!("Evil@Example.test");
    let (st, j) = w.invite(&w.manager, person, sure).await;
    assert_eq!(
        (st, &j["record"]["email"]),
        (200, &json!("evil@example.test")),
        "{j}"
    );
    w.done().await;
}
