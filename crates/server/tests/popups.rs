//! Popups (ADR 036) over HTTP on a real database: who gets which popup at a moment, under what they may read, and
//! their own marks on it (shown, closed, snoozed, done), which nobody else's request reads or sets.
#![cfg(feature = "testkit")]

use std::sync::{Arc, OnceLock};

use adapter_channels::CaptureChannels;
use axum::body::Body;
use axum::http::{Request, StatusCode};
use http_body_util::BodyExt;
use kernel::testkit::TestDb;
use kernel::{PopupAsk, PopupMark, SystemClock};
use kernel_api::{ActorId, Cause, Clock, Record, Records, RequestCtx, TenantId, Uuid, Value};
use manifest::popups::Moment;
use manifest::{Manifest, Sources};
use serde_json::{Value as J, json};
use server::{AppState, DevAuth, Shared, app};
use tower::ServiceExt;

/// One popup per rule under test, each at its own moment (a page or a command), so each test reads its own only.
const POPUPS: &str = r#"format: popups/1
person: individual
popups:
  - { id: once, as: dialog, on: [{ page: route.sessions }], for: [{ audience: tutor }], show: once, title: popup.t, actions: [{ close: true }] }
  - { id: low, as: sheet, priority: 10, on: [{ page: route.sessions }], for: [{ audience: tutor }], show: every_time, title: popup.t }
  - { id: open, as: dialog, on: [sign_in], for: [{ audience: tutor }, { audience: parent }, { audience: coordinator }], counts: { n: { entity: occurrence, filter: { field: status, op: eq, value: planned } } }, when: "counts.n > 0", show: until_done, title: popup.count }
  - { id: people, as: dialog, on: [{ after: occurrence.cancel }], for: [{ audience: tutor }, { audience: coordinator }], counts: { n: { entity: partner } }, show: once, title: popup.count }
  - { id: named, as: dialog, on: [{ page: page.named }], for: [{ audience: tutor }], when: "person.status == 'active' && person.email != ''", show: every_time, title: popup.name }
  - { id: noted, as: dialog, on: [{ page: page.noted }], for: [{ audience: tutor }], when: "person.locale == null", show: every_time, title: popup.t }
  - { id: rules, revision: 2, as: screen, blocking: true, priority: 0, on: [{ page: page.rules }, { page: route.reports }], for: [{ audience: tutor }], show: until_done, title: popup.t, actions: [{ acknowledge: true, label: popup.t }, { route: route.reports, label: popup.t }] }
  - { id: over, as: dialog, priority: 100, on: [{ page: page.rules }], for: [{ audience: tutor }], show: every_time, title: popup.t }
  - { id: daily, as: dialog, on: [{ page: page.daily }], for: [{ audience: tutor }], from: 2026-12-01, until: 2026-12-03, show: daily, title: popup.t }
  - { id: later, as: dialog, on: [{ page: page.later }], for: [{ audience: tutor }], show: until_done, snooze: { hours: 24, max: 1 }, title: popup.t, actions: [{ acknowledge: true, label: popup.t }] }
  - { id: pinned, locked: true, as: dialog, on: [{ page: page.pinned }], for: [{ audience: tutor }], show: every_time, title: popup.t }
  - { id: bar_a, as: banner, on: [{ page: page.bars }], for: [{ audience: tutor }], show: once, title: popup.t }
  - { id: bar_b, as: banner, priority: 90, on: [{ page: page.bars }], for: [{ audience: tutor, platform: web }], show: once, title: popup.t }
  - { id: bar_c, as: banner, priority: 60, on: [{ page: page.bars }], for: [{ audience: tutor }], show: once, title: popup.t }
"#;

fn pack() -> &'static Manifest {
    static M: OnceLock<Manifest> = OnceLock::new();
    M.get_or_init(|| {
        const EN: &str = "packs/tutoring/i18n/en.yaml";
        const FR: &str = "packs/tutoring/i18n/fr.yaml";
        let mut files = manifest::tutoring_sources().files;
        let en = files.iter().find(|(p, _)| *p == EN).unwrap().1;
        let en = format!(
            "{}\npopup.t: A text\npopup.count: \"{{n}} open\"\npopup.name: \"Hello {{first_name}}\"\n",
            en.trim_end()
        );
        let fr = files.iter().find(|(p, _)| *p == FR).unwrap().1;
        let fr = format!("{}\npopup.t: Un texte\n", fr.trim_end());
        files.retain(|(p, _)| *p != EN && *p != FR && !p.ends_with("/popups.yaml"));
        files.push((EN, &en));
        files.push((FR, &fr));
        files.push(("packs/tutoring/popups.yaml", POPUPS));
        let mut m = Manifest::from_sources(&Sources { files }).unwrap();
        // The loader refuses a field the person does not read: the server's own check stands without it.
        let noted = m.popups.popups.iter_mut().find(|p| p.id == "noted");
        noted.unwrap().when = Some("person.notes == null || person.notes != 'x'".into());
        m
    })
}

struct W {
    db: TestDb,
    s: Shared,
    tenant: TenantId,
    net: Uuid,
    site: Uuid,
    other: Uuid,
    admin: Uuid,
}

async fn world() -> Option<W> {
    let db = TestDb::new().await?;
    let tenant = TenantId(Uuid::new_v4());
    db.add_tenant(tenant, true).await;
    let [net, site, other, admin] = std::array::from_fn(|_| Uuid::new_v4());
    let units = [(net, None), (site, Some(net)), (other, Some(net))];
    db.add_org(tenant, &units).await;
    for role in ["coordinator", "manager", "test_admin"] {
        db.bootstrap_member(tenant, ActorId(admin), net, role, &[net])
            .await;
    }
    let test_clock = Arc::new(testkit::ControlledClock::new(Arc::new(SystemClock)));
    let clock: Arc<dyn Clock> = test_clock.clone();
    let m = pack();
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
    let w = W {
        db,
        s,
        tenant,
        net,
        site,
        other,
        admin,
    };
    w.clock("2026-12-02T10:00:00Z").await;
    Some(w)
}

impl W {
    async fn send(
        &self,
        method: &str,
        path: &str,
        who: Uuid,
        acting_for: Option<Uuid>,
        body: Option<J>,
    ) -> (StatusCode, J) {
        let tok = self
            .s
            .auth
            .issue(self.tenant, ActorId(who), 3600 * 24 * 365)
            .unwrap();
        let mut b = Request::builder()
            .method(method)
            .uri(path)
            .header("authorization", format!("Bearer {tok}"));
        if let Some(x) = acting_for {
            b = b.header("x-acting-for", x.to_string());
        }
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

    async fn ok(&self, path: &str, body: J) -> J {
        let (st, j) = self.send("POST", path, self.admin, None, Some(body)).await;
        assert!(st.is_success(), "{path}: {st} {j}");
        j
    }

    async fn clock(&self, at: &str) {
        self.ok("/test/clock", json!({ "set": at })).await;
    }

    async fn tutor(&self) -> Uuid {
        let j = self
            .ok(
                "/test/scenarios/provider_ready",
                json!({ "site": self.site }),
            )
            .await;
        Uuid::parse_str(j["tutor"].as_str().unwrap()).unwrap()
    }

    async fn person(&self, who: Uuid, name: &str) {
        self.ok(
            "/v1/records/individual",
            json!({ "site_id": self.site, "first_name": name, "last_name": "Tutor", "kind": "tutor", "actor_id": who,
                "email": format!("{}@example.test", name.to_lowercase()), "notes": "private" }),
        )
        .await;
    }

    async fn now(&self, who: Uuid, q: &str) -> J {
        let (st, j) = self
            .send("GET", &format!("/v1/popups/now?at={q}"), who, None, None)
            .await;
        assert_eq!(st, StatusCode::OK, "{q}: {j}");
        j
    }

    /// The id of the popup `who` gets at `q`, or null.
    async fn id(&self, who: Uuid, q: &str) -> J {
        self.now(who, q).await["popup"]["id"].clone()
    }

    async fn mark(&self, who: Uuid, id: &str, verb: &str, revision: u32) -> (StatusCode, J) {
        let (st, j) = self
            .send(
                "POST",
                &format!("/v1/popups/{id}/{verb}"),
                who,
                None,
                Some(json!({ "revision": revision })),
            )
            .await;
        (st, j["code"].clone())
    }

    async fn marks(&self) -> i64 {
        self.db.count(self.tenant, "popup_marks").await
    }

    async fn done(self) {
        let W { db, s, .. } = self;
        drop(s);
        db.drop_db().await;
    }
}

const OK: (StatusCode, J) = (StatusCode::OK, J::Null);

fn no(st: u16, code: &str) -> (StatusCode, J) {
    (StatusCode::from_u16(st).unwrap(), json!(code))
}

/// A popup is for the roles it names, at its moment, one at a time by priority; the read writes nothing.
#[tokio::test]
async fn a_popup_is_for_its_roles_at_its_moment() {
    let Some(w) = world().await else { return };
    let a = w.tutor().await;
    let at = "page:route.sessions";
    assert_eq!(
        w.id(w.admin, at).await,
        J::Null,
        "POPUP AUDIENCE: another role gets nothing"
    );
    let j = w.now(a, at).await;
    assert_eq!(
        j,
        json!({ "popup": { "id": "once", "revision": 1, "as": "dialog", "blocking": false, "title": "A text",
            "text": null, "params": {}, "actions": [{ "close": true }], "snooze": false }, "banners": [] }),
        "one popup, the higher priority first, and nothing about who it is for"
    );
    assert_eq!(
        w.id(a, "page:route.learners").await,
        J::Null,
        "another moment"
    );
    let j = w.now(a, &format!("{at}&locale=fr")).await;
    assert_eq!(
        j["popup"]["title"],
        json!("Un texte"),
        "in the reader's language"
    );
    assert_eq!(w.marks().await, 0, "the read writes nothing");
    for q in ["sign_in&who=x", "idle", "page:"] {
        let (st, _) = w
            .send("GET", &format!("/v1/popups/now?at={q}"), a, None, None)
            .await;
        assert_eq!(st, StatusCode::UNPROCESSABLE_ENTITY, "{q}");
    }
    w.done().await;
}

/// Closing a popup is the caller's own mark, on the server, and nobody else's popup changes.
#[tokio::test]
async fn a_popup_closes_for_one_person() {
    let Some(w) = world().await else { return };
    let (a, b) = (w.tutor().await, w.tutor().await);
    let at = "page:route.sessions";
    assert_eq!(w.id(a, at).await, json!("once"));
    assert_eq!(w.mark(a, "once", "close", 1).await, OK);
    assert_eq!(
        w.id(a, at).await,
        json!("low"),
        "POPUP ONCE: closed, so the next one"
    );
    assert_eq!(
        w.id(b, at).await,
        json!("once"),
        "POPUP OWN MARK: another person still gets it"
    );
    // Not for this caller, unknown, or outside its dates: one answer, and no row.
    let rows = w.marks().await;
    for (who, id) in [(w.admin, "once"), (a, "nothing")] {
        for verb in ["shown", "close", "snooze", "done"] {
            assert_eq!(
                w.mark(who, id, verb, 1).await,
                no(404, "record.not_found"),
                "POPUP NOT YOURS: {id} {verb}"
            );
        }
    }
    w.clock("2026-12-04T10:00:00Z").await;
    assert_eq!(
        w.mark(a, "daily", "close", 1).await,
        no(404, "record.not_found")
    );
    assert_eq!(
        w.mark(a, "low", "burn", 1).await,
        no(404, "record.not_found"),
        "no such mark"
    );
    assert_eq!(w.marks().await, rows, "a refused mark leaves no row");
    w.done().await;
}

/// Which popup comes first and which are left out, before anyone has marked one: a blocking popup, what the client
/// says it closed, the dates, the platform and the most banners.
#[tokio::test]
async fn what_comes_first_and_what_is_left_out() {
    let Some(w) = world().await else { return };
    let a = w.tutor().await;
    let rules = "page:page.rules";
    assert_eq!(
        w.id(a, rules).await,
        json!("rules"),
        "POPUP BLOCKING FIRST: before a higher priority"
    );
    assert_eq!(
        w.id(a, &format!("{rules}&seen=rules")).await,
        json!("rules"),
        "POPUP BLOCKING SEEN: not skipped by the client's word"
    );
    assert_eq!(
        w.id(a, "page:route.reports").await,
        J::Null,
        "POPUP BLOCKING PAGE: not on the page that resolves it"
    );
    let at = "page:route.sessions";
    for (seen, want) in [("once", json!("low")), ("once,low", J::Null)] {
        assert_eq!(
            w.id(a, &format!("{at}&seen={seen}")).await,
            want,
            "POPUP SEEN: {seen} closed at this moment"
        );
    }
    // Its first and its last day are in; the day before and the day after are not.
    for (day, want) in [
        ("2026-11-30", J::Null),
        ("2026-12-01", json!("daily")),
        ("2026-12-03", json!("daily")),
        ("2026-12-04", J::Null),
    ] {
        w.clock(&format!("{day}T10:00:00Z")).await;
        assert_eq!(w.id(a, "page:page.daily").await, want, "POPUP DATES: {day}");
    }
    let bars = async |platform: &str| -> Vec<J> {
        let j = w
            .now(a, &format!("page:page.bars&platform={platform}"))
            .await;
        let b = j["banners"].as_array().unwrap();
        b.iter().map(|x| x["id"].clone()).collect()
    };
    assert_eq!(
        bars("web").await,
        [json!("bar_b"), json!("bar_c")],
        "POPUP BANNERS: at most two, by priority"
    );
    assert_eq!(
        bars("mobile").await,
        [json!("bar_c"), json!("bar_a")],
        "POPUP PLATFORM: a web banner is not for mobile"
    );
    w.done().await;
}

/// A count runs under the reader's own view, and an entity they may not view gives no popup; a person's field shows
/// only where they may read it.
#[tokio::test]
async fn a_popup_tells_nothing_its_reader_may_not_read() {
    let Some(w) = world().await else { return };
    let (a, b) = (w.tutor().await, w.tutor().await);
    let site = json!({ "site": w.site });
    let f = w.ok("/test/scenarios/family_with_child", site).await;
    for (who, day) in [(a, "08"), (b, "09"), (b, "10")] {
        w.ok(
            "/v1/occurrences",
            json!({ "site_id": w.site, "provider_id": who, "beneficiary_id": f["child"], "title": "Maths",
                "starts_at": format!("2026-12-{day}T16:00:00Z"), "ends_at": format!("2026-12-{day}T17:00:00Z") }),
        )
        .await;
    }
    for (who, n) in [(a, 1), (b, 2), (w.admin, 3)] {
        let j = w.now(who, "sign_in").await;
        assert_eq!(
            j["popup"]["params"],
            json!({ "n": n }),
            "POPUP COUNT: under the reader's own view: {j}"
        );
    }
    let after = "after:occurrence.cancel";
    assert_eq!(w.id(w.admin, after).await, json!("people"));
    assert_eq!(
        w.id(a, after).await,
        J::Null,
        "POPUP COUNT VIEW: an entity the reader may not view gives no popup, not a zero"
    );
    // No person record, then one: the texts and the condition read the caller's own.
    assert_eq!(w.id(a, "page:page.named").await, J::Null, "nobody's record");
    for (who, name) in [(a, "Ana"), (b, "Ben")] {
        w.person(who, name).await;
    }
    for (who, name) in [(a, "Ana"), (b, "Ben")] {
        let j = w.now(who, "page:page.named").await;
        assert_eq!(j["popup"]["params"], json!({ "first_name": name }), "{j}");
    }
    assert_eq!(
        w.id(a, "page:page.noted").await,
        J::Null,
        "POPUP MASK: a condition on a field hidden from the person gives no popup"
    );
    w.done().await;
}

/// A blocking popup has no close, and says once in the trail who was asked and who agreed, to the revision they saw.
#[tokio::test]
async fn a_blocking_popup_ends_only_by_its_action() {
    let Some(w) = world().await else { return };
    let a = w.tutor().await;
    let at = "page:page.rules";
    assert_eq!(
        w.mark(a, "rules", "close", 2).await,
        no(409, "popup.blocking"),
        "POPUP BLOCKING: it has no close"
    );
    assert_eq!(
        w.mark(a, "rules", "done", 1).await,
        no(409, "record.stale"),
        "POPUP REVISION: nobody agrees to a text they did not see"
    );
    for verb in ["shown", "shown", "done", "done"] {
        assert_eq!(w.mark(a, "rules", verb, 2).await, OK);
    }
    assert_eq!(w.id(a, at).await, json!("over"), "agreed: the next one");
    for action in ["popup.shown", "popup.done"] {
        let n = w
            .db
            .scalar(&format!(
                "SELECT count(*) FROM trail WHERE entity = 'popup_marks' AND action = '{action}' AND actor_id = '{a}' \
                 AND inputs = '{{\"popup\": \"rules\", \"revision\": 2}}'"
            ))
            .await;
        assert_eq!(n, 1, "POPUP TRAIL: {action} said once");
    }
    assert_eq!(
        w.mark(a, "once", "done", 1).await,
        no(409, "popup.no_acknowledge")
    );
    w.done().await;
}

/// `daily` and a snooze follow the tenant's clock, and a snooze is counted.
#[tokio::test]
async fn a_popup_comes_back_when_it_should() {
    let Some(w) = world().await else { return };
    let a = w.tutor().await;
    let (daily, later) = ("page:page.daily", "page:page.later");
    assert_eq!(w.id(a, daily).await, json!("daily"));
    assert_eq!(w.mark(a, "daily", "close", 1).await, OK);
    assert_eq!(w.id(a, daily).await, J::Null, "POPUP DAILY: closed today");
    assert_eq!(w.now(a, later).await["popup"]["snooze"], json!(true));
    assert_eq!(w.mark(a, "later", "snooze", 1).await, OK);
    assert_eq!(w.id(a, later).await, J::Null, "POPUP SNOOZE: put off");
    w.clock("2026-12-03T10:00:01Z").await;
    assert_eq!(w.id(a, daily).await, json!("daily"), "the next day");
    let j = w.now(a, later).await;
    assert_eq!(
        (&j["popup"]["id"], &j["popup"]["snooze"]),
        (&json!("later"), &json!(false)),
        "back after its hours, with no snooze left"
    );
    assert_eq!(
        w.mark(a, "later", "snooze", 1).await,
        no(409, "popup.snooze_not_allowed"),
        "POPUP SNOOZE MAX"
    );
    assert_eq!(w.mark(a, "later", "close", 1).await, OK);
    assert_eq!(w.id(a, later).await, json!("later"), "closed is not done");
    assert_eq!(w.mark(a, "later", "done", 1).await, OK);
    assert_eq!(w.id(a, later).await, J::Null, "POPUP UNTIL DONE: done");
    w.done().await;
}

/// Someone acting for another person, and every cause but a person's own, gets no popup and sets no mark; the kill
/// switch turns all of them off.
#[tokio::test]
async fn nobody_has_popups_for_someone_else() {
    let Some(w) = world().await else { return };
    let (a, b) = (w.tutor().await, w.tutor().await);
    w.s.kernel
        .create(
            &RequestCtx::user(w.tenant, ActorId(w.admin)),
            "delegations",
            Record::from([
                ("actor_id".to_string(), Value::Uuid(b)),
                ("subject_id".to_string(), Value::Uuid(a)),
                ("org_unit_id".to_string(), Value::Uuid(w.site)),
                ("until".to_string(), Value::Null),
            ]),
        )
        .await
        .expect("delegation");
    let path = "/v1/popups/now?at=page:route.sessions";
    let (st, j) = w.send("GET", path, b, Some(a), None).await;
    assert_eq!(
        (st, &j["popup"]),
        (StatusCode::OK, &J::Null),
        "POPUP ACTING FOR: {j}"
    );
    let (st, _) = w
        .send(
            "POST",
            "/v1/popups/once/close",
            b,
            Some(a),
            Some(json!({ "revision": 1 })),
        )
        .await;
    assert_eq!(st, StatusCode::FORBIDDEN);
    let ask = PopupAsk {
        at: Moment::Page("route.sessions".into()),
        platform: None,
        seen: Default::default(),
    };
    let mut ctx = RequestCtx::user(w.tenant, ActorId(a));
    assert!(
        w.s.kernel
            .popups_now(&ctx, pack(), &ask)
            .await
            .unwrap()
            .popup
            .is_some()
    );
    let off =
        w.db.kernel(w.s.clock.clone())
            .with_manifest(pack())
            .with_platform_setting("popups.enabled", json!(false))
            .unwrap();
    let j = off.popups_now(&ctx, pack(), &ask).await.unwrap();
    assert!(j.popup.is_none(), "POPUP SWITCH: off for everyone");
    ctx.cause = Cause::Timer;
    let r = w.s.kernel.popups_now(&ctx, pack(), &ask).await;
    assert!(
        !r.is_ok_and(|j| j.popup.is_some()),
        "POPUP CAUSE: no popup for a system cause"
    );
    assert_eq!(w.marks().await, 0);
    w.done().await;
}

const DOC_AT: &str = "page:page.own";

/// A tenant's document: one popup for tutors, with `more` merged over it.
fn own_doc(more: J) -> J {
    let mut p = json!({ "id": "news", "as": "dialog", "on": [{ "page": "page.own" }], "for": [{ "audience": "tutor" }],
        "show": "every_time", "title": "news.t", "actions": [{ "acknowledge": true, "label": "news.ok" }] });
    for (k, v) in more.as_object().unwrap() {
        p[k] = v.clone();
    }
    json!({ "format": "popups/1", "popups": [p],
        "texts": { "fr": { "news.t": "Bonjour {first_name}", "news.ok": "Lu" } } })
}

impl W {
    /// Saves and publishes `doc` as `who`; the answer of the first that is refused, else of the publish.
    async fn publish(&self, who: Uuid, doc: J) -> (StatusCode, J) {
        let (_, cur) = self.send("GET", "/v1/popups", self.admin, None, None).await;
        let v = cur["version"].as_i64().unwrap();
        let body = json!({ "version": v, "draft": doc });
        let (st, j) = self
            .send("PUT", "/v1/popups/draft", who, None, Some(body))
            .await;
        if st != StatusCode::OK {
            return (st, j);
        }
        let body = json!({ "version": v + 1, "reason": "asked by the office" });
        self.send("POST", "/v1/popups/publish", who, None, Some(body))
            .await
    }

    /// Publishes `doc`; each person then gets it, and may mark it, or neither.
    async fn reaches(&self, doc: J, people: [(Uuid, bool); 2], why: &str) {
        self.live(doc).await;
        for (who, sees) in people {
            assert_eq!(self.id(who, DOC_AT).await != J::Null, sees, "{why}");
            let mark = self.mark(who, "tenant.news", "shown", 1).await;
            assert_eq!(mark == OK, sees, "{why}: the mark, {mark:?}");
        }
    }

    async fn live(&self, doc: J) {
        let (st, j) = self.publish(self.admin, doc).await;
        assert_eq!(st, StatusCode::OK, "{j}");
    }
}

/// A tenant's popup is shown once published, in the tenant's words and under an id of its own; only a tenant-wide
/// admin writes it, on the version they read.
#[tokio::test]
async fn a_tenant_publishes_its_own_popup() {
    let Some(w) = world().await else { return };
    let a = w.tutor().await;
    w.person(a, "Ana").await;
    for (method, path, body) in [
        ("GET", "/v1/popups", None),
        (
            "PUT",
            "/v1/popups/draft",
            Some(json!({ "version": 0, "draft": own_doc(json!({})) })),
        ),
        (
            "POST",
            "/v1/popups/publish",
            Some(json!({ "version": 0, "reason": "x" })),
        ),
    ] {
        // refused by the policy itself, before the question of how far an admin reaches (`access.not_admin`)
        let (st, j) = w.send(method, path, a, None, body).await;
        assert_eq!(
            (st, j["code"].as_str()),
            (StatusCode::FORBIDDEN, Some("access.forbidden")),
            "POPUP TENANT ACCESS: {path}"
        );
    }
    let site_admin = Uuid::new_v4();
    // The admin role (`admin.roles`) is the manager: a site's admin holds it beside the coordinator role.
    w.db.bootstrap_admin(w.tenant, ActorId(site_admin), w.site, &[w.site])
        .await;
    let (st, j) = w.publish(site_admin, own_doc(json!({}))).await;
    assert_eq!(
        (st, j["code"].as_str()),
        (StatusCode::FORBIDDEN, Some("access.not_admin")),
        "POPUP TENANT WIDE: a coordinator of one site writes for all"
    );
    let (st, j) = w.send("GET", "/v1/popups", site_admin, None, None).await;
    assert_eq!(
        (st, j["code"].as_str()),
        (StatusCode::FORBIDDEN, Some("access.not_admin")),
        "POPUP TENANT READ: whom the other sites' popups are for"
    );
    let draft = json!({ "version": 0, "draft": own_doc(json!({})) });
    let save = |b: J| w.send("PUT", "/v1/popups/draft", w.admin, None, Some(b));
    assert_eq!(save(draft.clone()).await.0, StatusCode::OK);
    assert_eq!(
        w.id(a, DOC_AT).await,
        J::Null,
        "POPUP DRAFT: a draft is shown to nobody"
    );
    let (st, j) = save(draft).await;
    assert_eq!(
        (st, &j["code"]),
        (StatusCode::CONFLICT, &json!("record.stale")),
        "POPUP TENANT STALE"
    );
    w.live(own_doc(json!({}))).await;
    let p = w.now(a, &format!("{DOC_AT}&locale=en")).await["popup"].clone();
    assert_eq!(
        (&p["id"], &p["title"]),
        (&json!("tenant.news"), &json!("Bonjour {first_name}"))
    );
    assert!(p["params"]["first_name"].is_string(), "{p}");
    assert!(p.get("units").is_none() && p.get("people").is_none() && p.get("for").is_none());
    assert_eq!(w.mark(a, "tenant.news", "done", 1).await, OK);
    assert_eq!(
        w.mark(a, "news", "done", 1).await,
        no(404, "record.not_found")
    );
    let said =
        w.db.scalar(
            "SELECT count(*) FROM trail WHERE entity = 'popups' AND action = 'popups.publish' \
             AND inputs->'document'->'popups'->0->>'id' = 'news'",
        )
        .await;
    assert_eq!(said, 1, "POPUP TENANT TRAIL: the published words are kept");
    // Every `popups.publish` row, beside the ones that say what they must and hold no document.
    let logged = "SELECT count(*) FROM audit_log WHERE action = 'popups.publish'";
    let right = "AND object = 'popup' AND NOT by_operator AND NOT reason_generated \
         AND from_value = jsonb_build_object('version', (to_value->>'version')::int - 1) \
         AND to_value - 'version' = '{}'";
    let rows = (
        w.db.scalar(logged).await,
        w.db.scalar(&format!("{logged} {right}")).await,
    );
    assert_eq!(rows, (1, 1), "POPUP TENANT AUDIT: a publish is in the log");
    w.done().await;
}

/// Units and people narrow a tenant's popup, for the read and for the marks; another tenant's document is never read.
#[tokio::test]
async fn a_tenant_popup_is_for_its_units_and_people() {
    let Some(w) = world().await else { return };
    let (a, b) = (w.tutor().await, w.tutor().await);
    w.person(a, "Ana").await;
    w.person(b, "Ben").await;
    let elsewhere = w.other;
    for (more, a_sees, b_sees, why) in [
        (json!({ "people": [a] }), true, false, "POPUP PEOPLE"),
        (
            json!({ "units": [w.site] }),
            true,
            true,
            "POPUP UNITS: the unit itself",
        ),
        (
            json!({ "units": [w.net] }),
            true,
            true,
            "POPUP UNITS: a unit above",
        ),
        (
            json!({ "units": [elsewhere] }),
            false,
            false,
            "POPUP UNITS: another unit",
        ),
        (
            json!({ "units": [elsewhere], "people": [a] }),
            false,
            false,
            "POPUP UNITS: both must hold",
        ),
        (
            json!({ "people": [w.admin] }),
            false,
            false,
            "POPUP PEOPLE: the role still counts",
        ),
    ] {
        w.reaches(own_doc(more), [(a, a_sees), (b, b_sees)], why)
            .await;
    }
    let unknown = Uuid::new_v4();
    let (st, j) = w
        .publish(
            w.admin,
            own_doc(json!({ "people": [unknown], "units": [unknown] })),
        )
        .await;
    assert_eq!(
        st,
        StatusCode::UNPROCESSABLE_ENTITY,
        "POPUP UNKNOWN IDS: {j}"
    );
    assert_eq!(j["errors"].as_array().map(Vec::len), Some(2), "{j}");
    w.done().await;
}

/// A unit counts for the role held there: who teaches in one and coordinates another is no coordinator of the first.
#[tokio::test]
async fn a_popup_for_a_units_role_is_for_who_holds_it_there() {
    let Some(w) = world().await else { return };
    let (a, b) = (w.tutor().await, w.tutor().await);
    w.person(a, "Ana").await;
    w.person(b, "Ben").await;
    let elsewhere = w.other;
    // Ana teaches in the site and now coordinates the other one.
    w.db.bootstrap_member(w.tenant, ActorId(a), elsewhere, "coordinator", &[elsewhere])
        .await;
    for (more, a_sees, b_sees, why) in [
        (
            json!({ "units": [w.site], "for": [{ "audience": "coordinator" }] }),
            false,
            false,
            "POPUP UNITS ROLE: a unit counts for the role held there",
        ),
        (
            json!({ "units": [elsewhere], "for": [{ "audience": "coordinator" }] }),
            true,
            false,
            "POPUP UNITS ROLE: held there",
        ),
    ] {
        w.reaches(own_doc(more), [(a, a_sees), (b, b_sees)], why)
            .await;
    }
    w.done().await;
}

/// What an agency publishes never keeps a popup the pack locks from being shown, nor traps anyone.
#[tokio::test]
async fn a_locked_pack_popup_comes_before_a_tenants() {
    let Some(w) = world().await else { return };
    let a = w.tutor().await;
    w.person(a, "Ana").await;
    let at = "page:page.pinned";
    let loud = |more: J| {
        let mut d = own_doc(
            json!({ "on": [{ "page": "page.pinned" }], "blocking": true, "priority": 100, "show": "until_done" }),
        );
        for (k, v) in more.as_object().unwrap() {
            d["popups"][0][k] = v.clone();
        }
        d
    };
    let away = json!({ "when": "person.status == 'active'", "actions": [{ "route": "route.reports", "label": "news.ok" }] });
    for (more, why) in [
        (json!({ "show": "every_time" }), "comes back at once"),
        (away, "ends by no action"),
    ] {
        let (st, j) = w.publish(w.admin, loud(more)).await;
        assert_eq!(
            (st, &j["code"]),
            (StatusCode::UNPROCESSABLE_ENTITY, &json!("popup.invalid")),
            "POPUP TRAP: {why}"
        );
    }
    w.live(loud(json!({}))).await;
    assert_eq!(w.id(a, at).await, "pinned", "POPUP LOCKED FIRST");
    let seen = format!("{at}&seen=pinned");
    assert_eq!(w.id(a, &seen).await, "tenant.news", "then the agency's");
    assert_eq!(w.mark(a, "tenant.news", "done", 1).await, OK);
    assert_eq!(w.id(a, &seen).await, J::Null, "POPUP TRAP: it came back");
    w.done().await;
}

/// A popup published against one pack is gone, for the read and for the marks, once an upgrade no longer has what it
/// names; it is back with a pack that does.
#[tokio::test]
async fn a_tenant_popup_the_pack_no_longer_fits_is_absent() {
    let Some(w) = world().await else { return };
    let a = w.tutor().await;
    let away = json!([{ "route": "route.reports", "label": "news.ok" }]);
    let mut doc = own_doc(json!({ "actions": away }));
    doc["texts"]["fr"]["news.t"] = json!("Bonjour");
    w.live(doc).await;
    let ask = PopupAsk {
        at: Moment::Page("page.own".into()),
        platform: None,
        seen: Default::default(),
    };
    let ctx = RequestCtx::user(w.tenant, ActorId(a));
    let mut later = pack().clone();
    later.ui.routes.remove("route.reports").expect("a route");
    for (m, there) in [(pack(), true), (&later, false)] {
        let now = w.s.kernel.popups_now(&ctx, m, &ask).await.unwrap();
        assert_eq!(now.popup.is_some(), there, "POPUP FIT: the read");
        let mark = (w.s.kernel)
            .mark_popup(&ctx, m, "tenant.news", 1, PopupMark::Shown)
            .await;
        assert_eq!(mark.is_ok(), there, "POPUP FIT MARK: {mark:?}");
    }
    w.done().await;
}

/// A tenant's popups are its own: another one of the same database neither shows, marks nor reads them, and a person
/// or a unit of another tenant is as unknown as a random id.
#[tokio::test]
async fn another_tenant_never_gets_a_tenants_popup() {
    let Some(mut w) = world().await else { return };
    let a = w.tutor().await;
    w.person(a, "Ana").await;
    w.live(own_doc(json!({}))).await;
    assert_eq!(w.id(a, DOC_AT).await, "tenant.news");
    let (ours, theirs) = (w.site, TenantId(Uuid::new_v4()));
    w.db.add_tenant(theirs, true).await;
    let [net, site, other, admin] = std::array::from_fn(|_| Uuid::new_v4());
    let units = [(net, None), (site, Some(net)), (other, Some(net))];
    w.db.add_org(theirs, &units).await;
    for role in ["coordinator", "manager", "test_admin"] {
        (w.db)
            .bootstrap_member(theirs, ActorId(admin), net, role, &[net])
            .await;
    }
    (w.tenant, w.net, w.site, w.other, w.admin) = (theirs, net, site, other, admin);
    let b = w.tutor().await;
    w.person(b, "Ben").await;
    assert_eq!(w.id(b, DOC_AT).await, J::Null, "POPUP TENANT WALL: shown");
    assert_eq!(
        w.mark(b, "tenant.news", "done", 1).await,
        no(404, "record.not_found"),
        "POPUP TENANT WALL: marked"
    );
    let (st, j) = w.send("GET", "/v1/popups", w.admin, None, None).await;
    assert_eq!((st, &j["version"]), (StatusCode::OK, &json!(0)), "{j}");
    let (st, j) = w
        .publish(w.admin, own_doc(json!({ "people": [a], "units": [ours] })))
        .await;
    let codes: Vec<_> = j["errors"].as_array().into_iter().flatten().collect();
    assert_eq!(st, StatusCode::UNPROCESSABLE_ENTITY, "{j}");
    assert!(
        codes.len() == 2 && codes.iter().all(|e| e["code"] == "popup.unknown_id"),
        "POPUP TENANT WALL: {j}"
    );
    w.done().await;
}

/// A tenant switches a pack popup off, never one the pack locks; a refused publish leaves the live document as it was.
#[tokio::test]
async fn a_tenant_switches_a_pack_popup_off() {
    let Some(w) = world().await else { return };
    let a = w.tutor().await;
    let at = "page:route.sessions";
    assert_eq!(w.id(a, at).await, "once");
    let off = |id: &str| json!({ "format": "popups/1", "off": [id] });
    w.live(off("once")).await;
    assert_eq!(w.id(a, at).await, "low", "POPUP OFF");
    assert_eq!(
        w.mark(a, "once", "close", 1).await,
        no(404, "record.not_found")
    );
    let (st, j) = w.publish(w.admin, off("pinned")).await;
    assert_eq!(
        (st, &j["code"]),
        (StatusCode::UNPROCESSABLE_ENTITY, &json!("popup.locked")),
        "POPUP LOCKED"
    );
    assert_eq!(w.id(a, at).await, "low");
    let bad = own_doc(
        json!({ "counts": { "n": { "entity": "occurrence", "filter": { "field": "status", "op": "nope", "value": "x" } } } }),
    );
    let (st, j) = w.publish(w.admin, bad).await;
    assert_eq!(
        (st, &j["code"]),
        (StatusCode::UNPROCESSABLE_ENTITY, &json!("popup.invalid")),
        "POPUP TENANT COUNT"
    );
    w.done().await;
}
