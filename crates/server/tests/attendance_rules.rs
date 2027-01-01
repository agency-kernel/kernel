//! The rules of an attendance row (k-attendance-remote-remark): who came to a remote tutorial is told by its call, so
//! its tutor reads it and staff correct it; the reason "other" comes with a remark, and a tutor who may not read the
//! remark is told nothing about it. Real database, real HTTP router.
#![cfg(feature = "testkit")]

use std::collections::BTreeMap;
use std::sync::Arc;

use adapter_channels::CaptureChannels;
use axum::body::Body;
use axum::http::Request;
use chrono::{TimeDelta, Utc};
use http_body_util::BodyExt;
use kernel::SystemClock;
use kernel::testkit::TestDb;
use kernel_api::{ActorId, Clock, PortError, Record, Records, RequestCtx, TenantId, Uuid, Value};
use serde_json::{Value as J, json};
use server::{AppState, DevAuth, Shared, app};
use tower::ServiceExt;

const PEOPLE: [(&str, &str); 6] = [
    // who publishes the agency's own policies: a manager (`admin.roles`) who also coordinates the network
    ("admin", "coordinator"),
    ("admin", "manager"),
    ("manager", "manager"),
    ("coord", "coordinator"),
    ("tutor", "tutor"),
    ("child", "learner"),
];

struct W {
    s: Shared,
    tenant: TenantId,
    site: Uuid,
    id: BTreeMap<&'static str, Uuid>,
    tok: BTreeMap<&'static str, String>,
    /// Sessions made so far: each one is a day before the last.
    made: std::sync::atomic::AtomicI64,
}

fn text(s: &str) -> Value {
    Value::Text(s.into())
}

async fn world() -> Option<W> {
    let db = TestDb::new().await?;
    let tenant = TenantId(Uuid::new_v4());
    db.add_tenant(tenant, true).await;
    let (net, site) = (Uuid::new_v4(), Uuid::new_v4());
    db.add_org(tenant, &[(net, None), (site, Some(net))]).await;
    let id: BTreeMap<_, _> = PEOPLE.iter().map(|(k, _)| (*k, Uuid::new_v4())).collect();
    for (who, role) in PEOPLE {
        let (unit, scope) = match who {
            "admin" | "manager" => (net, vec![net]),
            "coord" => (site, vec![site]),
            _ => (site, vec![]),
        };
        db.bootstrap_member(tenant, ActorId(id[who]), unit, role, &scope)
            .await;
    }
    let test_clock = Arc::new(testkit::ControlledClock::new(Arc::new(SystemClock)));
    let clock: Arc<dyn Clock> = test_clock.clone();
    let man = manifest::tutoring();
    let s = Arc::new(AppState {
        kernel: Arc::new(db.kernel(clock.clone())),
        channels: Arc::new(CaptureChannels::new()),
        clock,
        manifest: man,
        occurrence_blueprint: Arc::new(man.blueprint("occurrence").cloned().unwrap()),
        auth: DevAuth::generate().into(),
        test_clock,
        edge: Default::default(),
    });
    let tok = PEOPLE
        .iter()
        .map(|(w, _)| (*w, s.auth.issue(tenant, ActorId(id[w]), 3600).unwrap()))
        .collect();
    Some(W {
        s,
        tenant,
        site,
        id,
        tok,
        made: Default::default(),
    })
}

impl W {
    async fn call(&self, method: &str, path: &str, who: &str, body: Option<J>) -> (u16, J) {
        self.keyed(method, path, who, None, body).await
    }

    /// [`W::call`] with a replay key (`Idempotency-Key`).
    async fn keyed(
        &self,
        method: &str,
        path: &str,
        who: &str,
        key: Option<&str>,
        body: Option<J>,
    ) -> (u16, J) {
        let mut b = Request::builder()
            .method(method)
            .uri(path)
            .header("authorization", format!("Bearer {}", self.tok[who]))
            .header("content-type", "application/json");
        if let Some(k) = key {
            b = b.header("idempotency-key", k);
        }
        let body = body.map_or(Body::empty(), |j| Body::from(j.to_string()));
        let resp = app(self.s.clone())
            .oneshot(b.body(body).unwrap())
            .await
            .unwrap();
        let st = resp.status().as_u16();
        let bytes = resp.into_body().collect().await.unwrap().to_bytes();
        (st, serde_json::from_slice(&bytes).unwrap_or(J::Null))
    }

    async fn make(
        &self,
        who: &str,
        table: &str,
        fields: &[(&str, Value)],
    ) -> Result<Uuid, PortError> {
        let ctx = RequestCtx::user(self.tenant, ActorId(self.id[who]));
        let rec: Record = (fields.iter())
            .map(|(k, v)| (k.to_string(), v.clone()))
            .collect();
        let rec = self.s.kernel.create(&ctx, table, rec).await?;
        let Value::Uuid(id) = rec["id"] else {
            unreachable!()
        };
        Ok(id)
    }

    /// The pupil's row on a session of the tutor, `more` over a tutorial's fields.
    async fn row(&self, mode: &str, more: &[(&str, Value)], on_row: &[(&str, Value)]) -> Uuid {
        let occ = self.session(mode, more).await;
        self.on(occ, on_row).await.expect("participation")
    }

    async fn session(&self, mode: &str, more: &[(&str, Value)]) -> Uuid {
        let n = self.made.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        let ends = Utc::now() - TimeDelta::hours(2) - TimeDelta::days(n);
        let mut f = vec![
            ("site_id", Value::Uuid(self.site)),
            ("provider_id", Value::Uuid(self.id["tutor"])),
            ("beneficiary_id", Value::Uuid(self.id["child"])),
            ("title", text("Maths")),
            ("delivery_mode", text(mode)),
            ("starts_at", Value::Time(ends - TimeDelta::hours(1))),
            ("ends_at", Value::Time(ends)),
            ("time_zone", text("Europe/Paris")),
        ];
        f.extend(more.iter().cloned());
        self.make("coord", "occurrences", &f)
            .await
            .expect("session")
    }

    async fn on(&self, occ: Uuid, more: &[(&str, Value)]) -> Result<Uuid, PortError> {
        let mut f = vec![
            ("occurrence_id", Value::Uuid(occ)),
            ("site_id", Value::Uuid(self.site)),
            ("party_id", Value::Uuid(self.id["child"])),
            ("provider_id", Value::Uuid(self.id["tutor"])),
            ("role", text("beneficiary")),
        ];
        f.extend(more.iter().cloned());
        self.make("coord", "participations", &f).await
    }

    /// The row as `who` reads it on the session screen's list.
    async fn read(&self, who: &str, row: Uuid) -> J {
        let path = format!(
            "/v1/records/participation?f.party_id={}&limit=100",
            self.id["child"]
        );
        let (st, j) = self.call("GET", &path, who, None).await;
        assert_eq!(st, 200, "{j}");
        let items = j["items"].as_array().unwrap();
        let mine = items.iter().find(|r| r["id"] == json!(row));
        mine.unwrap_or_else(|| panic!("{who} does not read {row}: {j}"))
            .clone()
    }

    /// Saves `set` on the row as `who`: the status, and the refusal's code or null.
    async fn save(&self, who: &str, row: Uuid, mut set: J) -> (u16, J) {
        set["version"] = self.read("coord", row).await["version"].clone();
        let path = format!("/v1/records/participation/{row}");
        let (st, j) = self.call("PATCH", &path, who, Some(set)).await;
        (
            st,
            if st == 200 {
                J::Null
            } else {
                j["code"].clone()
            },
        )
    }

    /// The agency's own policies: `role` reads no staff remark.
    async fn hide_remarks_from(&self, role: &str) {
        let set = format!(
            "{}\n@id(\"no-remarks\")\nforbid (principal in Role::\"{role}\", action == Action::\"view_internal\", resource is Participation);\n",
            self.s.manifest.policies
        );
        let admin = RequestCtx::user(self.tenant, ActorId(self.id["admin"]));
        self.s.kernel.publish_policies(&admin, &set).await.unwrap();
    }
}

const SAVED: (u16, J) = (200, J::Null);

fn refused(st: u16, code: &str) -> (u16, J) {
    (st, json!(code))
}

fn other(attendance: &str) -> J {
    json!({ "attendance": attendance, "absence_reason": "other" })
}

#[tokio::test]
async fn a_tutor_reads_the_attendance_of_a_remote_tutorial_and_staff_correct_it() {
    let Some(w) = world().await else { return };
    let remote = w.row("remote", &[], &[]).await;
    let on_site = w.row("in_person", &[], &[]).await;
    let meeting = [
        ("kind", text("meeting")),
        ("meeting_type", text("information")),
    ];
    let meeting = w.row("remote", &meeting, &[]).await;
    // Each row says how its session is held and where it stands, and the list filters on the first.
    for (row, mode) in [(remote, "remote"), (on_site, "in_person")] {
        let r = w.read("tutor", row).await;
        assert_eq!(
            (&r["occurrence_mode"], &r["occurrence_status"]),
            (&json!(mode), &json!("planned")),
            "a row does not say its session's mode and state: {r}"
        );
    }
    let (st, j) = w
        .call(
            "GET",
            "/v1/records/participation?f.occurrence_mode=in_person",
            "tutor",
            None,
        )
        .await;
    let ids: Vec<&J> = j["items"]
        .as_array()
        .unwrap()
        .iter()
        .map(|r| &r["id"])
        .collect();
    assert_eq!(
        (st, ids),
        (200, vec![&json!(on_site)]),
        "filtered by mode: {j}"
    );
    // Staff first: the row then holds an absence each field of which could change.
    let set = json!({ "attendance": "absent_excused", "absence_reason": "illness" });
    assert_eq!(
        w.save("coord", remote, set).await,
        SAVED,
        "staff correct a remote attendance"
    );
    for set in [
        json!({ "attendance": "absent_unexcused" }),
        json!({ "absence_reason": "family" }),
        json!({ "attendance_note": "Called the family" }),
        json!({ "attendance": "present", "absence_reason": null }),
    ] {
        assert_eq!(
            w.save("tutor", remote, set.clone()).await,
            refused(409, "participation.remote_attendance"),
            "A TUTOR WRITES A REMOTE ATTENDANCE: {set}"
        );
    }
    let rows = [
        ("REMOTE", remote, false),
        ("ON SITE", on_site, true),
        ("MEETING", meeting, true),
    ];
    for (what, row, may) in rows {
        let r = w.read("tutor", row).await;
        assert_eq!(
            r["_can"]["edit"],
            json!(may),
            "THE EDIT FLAG OF A TUTOR {what}: {r}"
        );
    }
    let came = || json!({ "attendance": "present" });
    assert_eq!(
        w.save("tutor", on_site, came()).await,
        SAVED,
        "on site the tutor says who came"
    );
    assert_eq!(
        w.save("tutor", meeting, came()).await,
        SAVED,
        "a remote meeting's too"
    );
    // No call records who came to the other kinds: whoever gives them does, held remotely or not.
    for kind in ["joint", "field_event"] {
        let row = w.row("remote", &[("kind", text(kind))], &[]).await;
        assert_eq!(
            w.save("tutor", row, came()).await,
            SAVED,
            "A REMOTE SESSION NO CALL RECORDS: {kind}"
        );
    }
    // Staff correct a remote attendance, but not of the session they gave.
    let given = [("provider_id", Value::Uuid(w.id["coord"]))];
    let given = w.row("remote", &given, &given).await;
    assert_eq!(
        w.save("coord", given, came()).await,
        refused(409, "participation.remote_attendance"),
        "STAFF WRITE THE ATTENDANCE OF THE SESSION THEY GAVE"
    );
    assert_eq!(
        w.save("admin", given, came()).await,
        SAVED,
        "another member of staff corrects it"
    );
}

#[tokio::test]
async fn the_reason_other_comes_with_a_remark() {
    let Some(w) = world().await else { return };
    let list = [
        ("code", text("participant_absence")),
        ("label", text("Why")),
    ];
    let list = w.make("manager", "option_lists", &list).await.unwrap();
    let mut item = BTreeMap::new();
    for code in ["other", "concert"] {
        let v = [
            ("list_id", Value::Uuid(list)),
            ("code", text(code)),
            ("label", text(code)),
        ];
        item.insert(code, w.make("manager", "option_values", &v).await.unwrap());
    }
    let missing = refused(422, "participation.absence_note_required");
    let theirs =
        |code: &str| json!({ "attendance": "absent_excused", "absence_reason_id": item[code] });
    for who in ["coord", "tutor"] {
        let row = w.row("in_person", &[], &[]).await;
        for (whose, set) in [
            ("PLATFORM", other("absent_excused")),
            ("AGENCY", theirs("other")),
        ] {
            assert_eq!(
                w.save(who, row, set.clone()).await,
                missing,
                "NO REMARK FOR THE REASON OF THE {whose}: {who} {set}"
            );
            let mut set = set.clone();
            for blank in ["", " \t "] {
                set["attendance_note"] = json!(blank);
                assert_eq!(
                    w.save(who, row, set.clone()).await,
                    missing,
                    "A BLANK REMARK: {who} {set}"
                );
            }
        }
        let ill = json!({ "attendance": "absent_excused", "absence_reason": "illness" });
        assert_eq!(
            w.save(who, row, ill).await,
            SAVED,
            "another reason needs none"
        );
        let mut set = other("absent_excused");
        set["attendance_note"] = json!("Moved house");
        assert_eq!(w.save(who, row, set).await, SAVED, "with its remark");
        let clear = json!({ "attendance_note": null });
        assert_eq!(
            w.save(who, row, clear).await,
            missing,
            "THE REMARK IS TAKEN BACK"
        );
        let mut set = theirs("concert");
        set["absence_reason"] = J::Null;
        set["attendance_note"] = J::Null;
        assert_eq!(
            w.save(who, row, set).await,
            SAVED,
            "the agency's other reasons need none"
        );
    }
    // Every writer: a row created with the reason too.
    let occ = w.session("in_person", &[]).await;
    let absent = [
        ("attendance", text("absent_excused")),
        ("absence_reason", text("other")),
    ];
    match w.on(occ, &absent).await {
        Err(PortError::Invalid(r)) => assert_eq!(r.code, "participation.absence_note_required"),
        r => panic!("CREATED WITHOUT A REMARK: {r:?}"),
    }
}

/// An agency whose tutors may not read the staff remark: they save every other reason, and a row staff already remarked;
/// where the answer would depend on the remark it is the same with one and without.
#[tokio::test]
async fn a_tutor_who_may_not_read_the_remark_still_saves_and_learns_nothing() {
    let Some(w) = world().await else { return };
    w.hide_remarks_from("tutor").await;
    let bare = w.row("in_person", &[], &[]).await;
    let noted = w
        .row("in_person", &[], &[("attendance_note", text("Private"))])
        .await;
    for row in [bare, noted] {
        let r = w.read("tutor", row).await;
        assert_eq!(
            r["attendance_note"],
            J::Null,
            "the tutor reads the remark: {r}"
        );
        let came = json!({ "attendance": "present" });
        assert_eq!(
            w.save("tutor", row, came).await,
            SAVED,
            "a tutor who reads no remark saves nothing"
        );
        let ill = json!({ "attendance": "absent_excused", "absence_reason": "illness" });
        assert_eq!(w.save("tutor", row, ill).await, SAVED, "another reason");
        assert_eq!(
            w.save("tutor", row, other("absent_excused")).await,
            refused(403, "field.hidden"),
            "THE ANSWER TELLS WHETHER THERE IS A REMARK"
        );
    }
    let mut set = other("absent_excused");
    set["attendance_note"] = json!("Moved house");
    assert_eq!(w.save("coord", noted, set).await, SAVED);
    assert_eq!(
        w.save("tutor", noted, other("absent_unexcused")).await,
        SAVED,
        "a row staff already remarked"
    );
    let r = w.read("coord", noted).await;
    assert_eq!(
        (&r["attendance"], &r["attendance_note"]),
        (&json!("absent_unexcused"), &json!("Moved house")),
        "{r}"
    );
}

/// A new row holds what its writer gave: one who reads no remark is told that theirs is missing, not that it is hidden.
#[tokio::test]
async fn a_row_created_without_its_remark_is_told_so() {
    let Some(w) = world().await else { return };
    w.hide_remarks_from("coordinator").await;
    let occ = w.session("in_person", &[]).await;
    let absent = [
        ("attendance", text("absent_excused")),
        ("absence_reason", text("other")),
    ];
    let r = w.on(occ, &absent).await;
    assert!(
        matches!(&r, Err(PortError::Invalid(r)) if r.code == "participation.absence_note_required"),
        "A CREATE IS TOLD WHAT IT LACKS: {r:?}"
    );
}

/// Nobody comes to a cancelled session: neither its tutor nor staff record who came, nor a phone that sends it late.
#[tokio::test]
async fn a_cancelled_session_takes_no_attendance() {
    let Some(w) = world().await else { return };
    let starts = Utc::now() + TimeDelta::days(3);
    let ahead = [
        ("starts_at", Value::Time(starts)),
        ("ends_at", Value::Time(starts + TimeDelta::hours(1))),
    ];
    let occ = w.session("in_person", &ahead).await;
    let row = w.on(occ, &[]).await.expect("participation");
    let ill = || json!({ "attendance": "absent_excused", "absence_reason": "illness" });
    assert_eq!(w.save("coord", row, ill()).await, SAVED, "while planned");
    let path = format!("/v1/commands/occurrences/{occ}/cancel");
    let why = json!({ "inputs": { "reason": "site_closed" } });
    let (st, j) = w.call("POST", &path, "coord", Some(why)).await;
    assert_eq!(st, 200, "{j}");
    for who in ["tutor", "coord"] {
        for set in [
            json!({ "attendance": "present", "absence_reason": null }),
            json!({ "absence_reason": "family" }),
            json!({ "attendance_note": "Called the family" }),
        ] {
            assert_eq!(
                w.save(who, row, set.clone()).await,
                refused(409, "participation.session_cancelled"),
                "A CANCELLED SESSION TAKES AN ATTENDANCE: {who} {set}"
            );
        }
        let r = w.read(who, row).await;
        assert_eq!(
            r["_can"]["edit"],
            json!(false),
            "{who} is offered the edit: {r}"
        );
    }
}

/// k-offline-queue: a phone that sends a waiting attendance again, after an answer it never got, writes it once. With
/// its replay key the same update answers its first record; without it the resend is stale; the same key with another
/// body is refused; keys are per person.
#[tokio::test]
async fn an_attendance_sent_again_with_its_key_is_written_once() {
    let Some(w) = world().await else { return };
    let row = w.row("in_person", &[], &[]).await;
    let path = format!("/v1/records/participation/{row}");
    let mut set = json!({ "attendance": "present" });
    set["version"] = w.read("coord", row).await["version"].clone();
    let (st, first) = w
        .keyed("PATCH", &path, "tutor", Some("att-1"), Some(set.clone()))
        .await;
    assert_eq!(st, 200, "{first}");
    let (st, again) = w
        .keyed("PATCH", &path, "tutor", Some("att-1"), Some(set.clone()))
        .await;
    assert_eq!(
        (st, &again),
        (200, &first),
        "OFFLINE: A RESENT UPDATE IS WRITTEN AGAIN"
    );
    assert_eq!(
        w.read("coord", row).await["version"],
        first["version"],
        "OFFLINE: A REPLAY WRITES NOTHING"
    );
    let (st, j) = w.call("PATCH", &path, "tutor", Some(set.clone())).await;
    assert_eq!((st, &j["code"]), (409, &json!("record.stale")), "{j}");
    let mut other = json!({ "attendance": "absent", "absence_reason": "other" });
    other["version"] = set["version"].clone();
    let (st, j) = w
        .keyed("PATCH", &path, "tutor", Some("att-1"), Some(other))
        .await;
    assert_eq!(
        (st, &j["code"]),
        (422, &json!("command.replay_mismatch")),
        "OFFLINE: ONE KEY FOR TWO UPDATES: {j}"
    );
    // Another person's key of the same name is theirs: it is not answered the tutor's record.
    let (st, j) = w
        .keyed("PATCH", &path, "coord", Some("att-1"), Some(set))
        .await;
    assert_eq!(
        (st, &j["code"]),
        (409, &json!("record.stale")),
        "OFFLINE: ANOTHER PERSON IS ANSWERED THE TUTOR'S UPDATE: {j}"
    );
}
