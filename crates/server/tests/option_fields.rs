//! Fields that take their value from an agency's own option lists (ADR 035 decision 8, G-PCC-OPTION-FIELDS): why a
//! session or a participant was absent, how a pair ended, how a school gets on with the agency. A field offers its own list, the one of the absent side
//! where it has a side; a record that holds an answer of the old closed list keeps it.
#![cfg(feature = "testkit")]

use std::collections::BTreeMap;
use std::sync::Arc;

use adapter_channels::CaptureChannels;
use axum::body::Body;
use axum::http::{Request, StatusCode};
use chrono::{DateTime, TimeDelta, Utc};
use http_body_util::BodyExt;
use kernel::SystemClock;
use kernel::testkit::TestDb;
use kernel_api::{ActorId, Clock, Record, Records, RequestCtx, TenantId, Uuid, Value};
use serde_json::{Value as J, json};
use server::{AppState, DevAuth, Shared, app};
use tower::ServiceExt;

const PEOPLE: [(&str, &str); 4] = [
    ("manager", "manager"),
    ("coord", "coordinator"),
    ("tutor", "tutor"),
    ("child", "learner"),
];

struct W {
    s: Shared,
    db: TestDb,
    tenant: TenantId,
    site: Uuid,
    id: BTreeMap<&'static str, Uuid>,
    tok: BTreeMap<&'static str, String>,
    /// The values of the agency's lists, by code.
    value: BTreeMap<&'static str, String>,
    /// Sessions made so far: each one ends a day before the last.
    made: std::sync::atomic::AtomicI64,
}

/// An agency with a list for each side of an absence and one for the end of a pair, two values each.
async fn world() -> Option<W> {
    let db = TestDb::new().await?;
    let tenant = TenantId(Uuid::new_v4());
    db.add_tenant(tenant, true).await;
    let (net, site) = (Uuid::new_v4(), Uuid::new_v4());
    let units = [(net, None, "Network"), (site, Some(net), "North site")];
    db.add_org_named(tenant, &units).await;
    let id: BTreeMap<_, _> = PEOPLE.iter().map(|(k, _)| (*k, Uuid::new_v4())).collect();
    for (who, role) in PEOPLE {
        let (unit, scope) = match who {
            "manager" => (net, vec![net]),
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
    let mut w = W {
        s,
        db,
        tenant,
        site,
        id,
        tok,
        value: BTreeMap::new(),
        made: Default::default(),
    };
    for (list, codes) in [
        ("absence_beneficiary", ["exam", "strike"]),
        ("absence_provider", ["training", "leave"]),
        ("absence_both", ["storm", "outage"]),
        ("participant_absence", ["concert", "clinic"]),
        ("cancel_remote", ["connection", "other"]),
        ("cancel_in_person", ["room", "snow"]),
        ("pair_end", ["moved", "goal_met"]),
        ("site_relationship", ["close", "distant"]),
        ("contact_function", ["head", "deputy"]),
        ("priority_network", ["rep", "rep_plus"]),
        ("school_sector", ["public", "private"]),
    ] {
        // Through the kernel: the edge limits how many one person writes in a second.
        let text = |s: &str| Value::Text(s.into());
        let on = [("code", text(list)), ("label", text(list))];
        let on: Uuid = w
            .make("manager", "option_lists", &on)
            .await
            .parse()
            .unwrap();
        for code in codes {
            let label = text(&code.to_uppercase());
            let v = [
                ("list_id", Value::Uuid(on)),
                ("code", text(code)),
                ("label", label),
            ];
            let v = w.make("manager", "option_values", &v).await;
            w.value.insert(code, v);
        }
    }
    Some(w)
}

/// `field` equals `value`, as the `filter` query parameter.
fn fq(field: &str, value: &str) -> String {
    format!("filter=%7B%22field%22:%22{field}%22,%22op%22:%22eq%22,%22value%22:%22{value}%22%7D")
}

impl W {
    async fn call(&self, method: &str, path: &str, who: &str, body: Option<J>) -> (u16, J) {
        let b = Request::builder()
            .method(method)
            .uri(path)
            .header("authorization", format!("Bearer {}", self.tok[who]))
            .header("content-type", "application/json");
        let body = body.map_or(Body::empty(), |j| Body::from(j.to_string()));
        let resp = app(self.s.clone())
            .oneshot(b.body(body).unwrap())
            .await
            .unwrap();
        let st = resp.status().as_u16();
        let bytes = resp.into_body().collect().await.unwrap().to_bytes();
        (st, serde_json::from_slice(&bytes).unwrap_or(J::Null))
    }

    async fn create(&self, who: &str, entity: &str, body: J) -> String {
        let path = format!("/v1/records/{entity}");
        let (st, j) = self.call("POST", &path, who, Some(body)).await;
        assert_eq!(st, StatusCode::CREATED.as_u16(), "{entity}: {j}");
        j["id"].as_str().expect("id").to_string()
    }

    /// Runs `command` as the coordinator: 200 and the record, or the status and the refusal's code.
    async fn run(&self, entity: &str, id: &str, command: &str, inputs: J) -> (u16, J) {
        let path = format!("/v1/records/{entity}/{id}/{command}");
        let body = json!({ "inputs": inputs });
        let (st, j) = self.call("POST", &path, "coord", Some(body)).await;
        let (_, now) = self
            .call("GET", &format!("/v1/records/{entity}/{id}"), "coord", None)
            .await;
        (st, if st == 200 { now } else { j["code"].clone() })
    }

    async fn kernel_create(&self, table: &str, fields: &[(&str, Value)]) -> String {
        self.make("coord", table, fields).await
    }

    async fn make(&self, who: &str, table: &str, fields: &[(&str, Value)]) -> String {
        let ctx = RequestCtx::user(self.tenant, ActorId(self.id[who]));
        let rec: Record = (fields.iter())
            .map(|(k, v)| (k.to_string(), v.clone()))
            .collect();
        let rec = self.s.kernel.create(&ctx, table, rec).await.expect(table);
        let Value::Uuid(id) = rec["id"] else {
            unreachable!()
        };
        id.to_string()
    }

    /// A remote tutorial that has ended, with nobody there.
    async fn session(&self) -> String {
        let n = self.made.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        let ends = Utc::now() - TimeDelta::hours(2) - TimeDelta::days(n);
        let id = self
            .kernel_create(
                "occurrences",
                &[
                    ("site_id", Value::Uuid(self.site)),
                    ("provider_id", Value::Uuid(self.id["tutor"])),
                    ("beneficiary_id", Value::Uuid(self.id["child"])),
                    ("title", Value::Text("Maths".into())),
                    ("delivery_mode", Value::Text("remote".into())),
                    ("starts_at", Value::Time(ends - TimeDelta::hours(1))),
                    ("ends_at", Value::Time(ends)),
                    ("time_zone", Value::Text("Europe/Paris".into())),
                ],
            )
            .await;
        self.db
            .exec(&format!(
                "UPDATE occurrences SET status = 'missed' WHERE id = '{id}'"
            ))
            .await;
        id
    }

    async fn pair(&self) -> String {
        let kind = json!({ "name": "Homework help" });
        let st = self.create("manager", "service_type", kind).await;
        let pair = json!({ "site_id": self.site, "title": "Maths", "service_type_id": st, "provider_id": self.id["tutor"],
            "beneficiary_id": self.id["child"], "starts_on": "2026-09-01" });
        self.create("coord", "engagement", pair).await
    }

    /// The pupil on the list of a session that has ended.
    async fn participant(&self) -> String {
        let occ = self.session().await;
        let fields = [
            ("occurrence_id", Value::Uuid(occ.parse().unwrap())),
            ("site_id", Value::Uuid(self.site)),
            ("party_id", Value::Uuid(self.id["child"])),
            ("role", Value::Text("beneficiary".into())),
        ];
        self.kernel_create("participations", &fields).await
    }

    /// The agency says that a value needs a detail.
    async fn ask_detail(&self, code: &str) {
        let path = format!("/v1/records/option_value/{}", self.value[code]);
        let body = json!({ "needs_detail": true, "version": 1 });
        let (st, j) = self.call("PATCH", &path, "manager", Some(body)).await;
        assert_eq!(st, 200, "{j}");
    }

    /// The agency retires a value of its list.
    async fn retire(&self, code: &str) {
        let path = format!("/v1/commands/option_values/{}/archive", self.value[code]);
        let (st, j) = self
            .call("POST", &path, "manager", Some(json!({ "inputs": {} })))
            .await;
        assert_eq!(st, 200, "{code}: {j}");
    }

    /// A session of tomorrow, in this mode.
    async fn planned(&self, mode: &str) -> String {
        let n = self.made.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        let starts = Utc::now() + TimeDelta::days(n + 1);
        self.planned_as(mode, starts, &[]).await
    }

    /// A session at `starts`, with these fields besides.
    async fn planned_as(
        &self,
        mode: &str,
        starts: DateTime<Utc>,
        more: &[(&str, Value)],
    ) -> String {
        let mut fields = vec![
            ("site_id", Value::Uuid(self.site)),
            ("provider_id", Value::Uuid(self.id["tutor"])),
            ("beneficiary_id", Value::Uuid(self.id["child"])),
            ("title", Value::Text("Maths".into())),
            ("delivery_mode", Value::Text(mode.into())),
            ("starts_at", Value::Time(starts)),
            ("ends_at", Value::Time(starts + TimeDelta::hours(1))),
            ("time_zone", Value::Text("Europe/Paris".into())),
        ];
        fields.extend(more.iter().cloned());
        self.kernel_create("occurrences", &fields).await
    }

    async fn meta(&self, entity: &str) -> J {
        let (st, j) = self
            .call("GET", &format!("/v1/meta/{entity}"), "coord", None)
            .await;
        assert_eq!(st, 200, "{j}");
        j
    }
}

/// The `depends` a command's input `name` is served with.
fn asked(meta: &J, command: &str, name: &str) -> J {
    let inputs = meta["commands"][command]["inputs"]
        .as_array()
        .expect("inputs");
    let i = inputs.iter().find(|i| i["name"] == name).expect(name);
    assert_eq!(i["ref"], "option_value", "{i}");
    i["source"]["depends"].clone()
}

/// The absent side's list, and no other: what the form is told.
#[tokio::test]
async fn a_form_is_told_the_list_of_the_absent_side() {
    let Some(w) = world().await else { return };
    let meta = w.meta("occurrence").await;
    for (command, lists) in [
        ("absent_beneficiary", json!(["absence_beneficiary"])),
        ("absent_provider", json!(["absence_provider"])),
        ("absent_both", json!(["absence_both"])),
    ] {
        let want = json!([{ "match": "list_code", "values": lists, "or_empty": false }]);
        assert_eq!(
            asked(&meta, command, "reason_id"),
            want,
            "{command} is told its side"
        );
    }
}

/// ... and what the server takes.
#[tokio::test]
async fn an_absent_session_takes_a_reason_of_the_absent_side() {
    let Some(w) = world().await else { return };
    for (command, takes, refuses) in [
        (
            "absent_beneficiary",
            vec!["exam"],
            vec!["training", "moved"],
        ),
        ("absent_provider", vec!["training"], vec!["exam", "moved"]),
        ("absent_both", vec!["storm"], vec!["exam", "training"]),
    ] {
        for code in takes {
            let inputs = json!({ "reason_id": w.value[code] });
            let (st, r) = w
                .run("occurrence", &w.session().await, command, inputs)
                .await;
            assert_eq!(st, 200, "{command} {code}: {r}");
            assert_eq!(
                (
                    &r["absence_reason_code"],
                    &r["absence_reason_label"],
                    &r["absence_reason"]
                ),
                (&json!(code), &json!(code.to_uppercase()), &J::Null)
            );
        }
        for code in refuses {
            let inputs = json!({ "reason_id": w.value[code] });
            let out = w
                .run("occurrence", &w.session().await, command, inputs)
                .await;
            assert_eq!(
                out,
                (404, json!("field.ref_not_found")),
                "{command} takes {code} of another list"
            );
        }
    }
}

/// An answer is one of the two: the old closed list still answers, a new answer replaces it whole, none is refused.
#[tokio::test]
async fn an_old_reason_stays_until_a_new_answer_replaces_it() {
    let Some(w) = world().await else { return };
    let id = w.session().await;
    let none = w.run("occurrence", &id, "absent_provider", json!({})).await;
    assert_eq!(none, (422, json!("command.input_required")));
    let old = json!({ "reason": "technical" });
    let (st, r) = w.run("occurrence", &id, "absent_provider", old).await;
    assert_eq!((st, &r["absence_reason"]), (200, &json!("technical")));
    let new = json!({ "reason_id": w.value["leave"], "reason": "technical" });
    let (st, r) = w.run("occurrence", &id, "absent_provider", new).await;
    assert_eq!(
        (st, &r["absence_reason_code"], &r["absence_reason"]),
        (200, &json!("leave"), &J::Null),
        "an answer holds two reasons: {r}"
    );
    let old = json!({ "reason": "illness" });
    let (st, r) = w.run("occurrence", &id, "absent_beneficiary", old).await;
    assert_eq!(
        (st, &r["absence_reason"], &r["absence_reason_id"]),
        (200, &json!("illness"), &J::Null),
        "the first reason is left behind: {r}"
    );
    let (st, r) = w.run("occurrence", &id, "confirm_held", json!({})).await;
    assert_eq!(st, 200, "{r}");
    assert_eq!(
        (&r["absence_reason"], &r["absence_reason_id"]),
        (&J::Null, &J::Null)
    );
}

/// Whatever the command, an answer from the list leaves the closed one empty, even when both are sent; a session
/// held after all keeps neither.
#[tokio::test]
async fn an_answer_from_the_list_stands_alone() {
    let Some(w) = world().await else { return };
    for (command, code) in [("absent_beneficiary", "exam"), ("absent_both", "storm")] {
        let id = w.session().await;
        let both = json!({ "reason_id": w.value[code], "reason": "technical" });
        let (st, r) = w.run("occurrence", &id, command, both).await;
        assert_eq!(
            (st, &r["absence_reason_code"], &r["absence_reason"]),
            (200, &json!(code), &J::Null),
            "{command} holds two reasons: {r}"
        );
        let (st, r) = w.run("occurrence", &id, "confirm_held", json!({})).await;
        assert_eq!(
            (st, &r["absence_reason_id"]),
            (200, &J::Null),
            "a session held keeps its reason: {r}"
        );
    }
    let id = w.pair().await;
    let both = json!({ "end_reason_id": w.value["moved"], "end_kind": "completed" });
    let (st, r) = w.run("engagement", &id, "end_pair", both).await;
    assert_eq!(
        (st, &r["end_reason_code"], &r["end_kind"]),
        (200, &json!("moved"), &J::Null),
        "a pair holds two reasons: {r}"
    );
}

/// A value the agency retired is taken by none of the fields.
#[tokio::test]
async fn a_retired_value_is_taken_no_more() {
    let Some(w) = world().await else { return };
    for code in ["exam", "moved", "concert"] {
        w.retire(code).await;
    }
    let gone = (404, json!("field.ref_not_found"));
    let sent = json!({ "reason_id": w.value["exam"] });
    let id = w.session().await;
    let out = w.run("occurrence", &id, "absent_beneficiary", sent).await;
    assert_eq!(out, gone, "a session takes a retired reason");
    let sent = json!({ "end_reason_id": w.value["moved"] });
    let out = w.run("engagement", &w.pair().await, "end_pair", sent).await;
    assert_eq!(out, gone, "a pair takes a retired reason");
    let id = w.participant().await;
    let sent = json!({ "attendance": "absent_excused", "absence_reason_id": w.value["concert"], "version": 1 });
    let path = format!("/v1/records/participation/{id}");
    let (st, j) = w.call("PATCH", &path, "coord", Some(sent)).await;
    let out = (st, j["code"].clone());
    assert_eq!(out, gone, "a participant takes a retired reason");
}

/// How a pair ended, from the agency's list or the old one.
#[tokio::test]
async fn a_pair_ends_with_a_reason_of_the_agency() {
    let Some(w) = world().await else { return };
    let id = w.pair().await;
    let end = |j: J| w.run("engagement", &id, "end_pair", j);
    assert_eq!(end(json!({})).await, (422, json!("command.input_required")));
    let wrong = end(json!({ "end_reason_id": w.value["exam"] })).await;
    let want = (404, json!("field.ref_not_found"));
    assert_eq!(wrong, want, "a pair takes exam of another list");
    let (st, r) = end(json!({ "end_reason_id": w.value["goal_met"] })).await;
    assert_eq!(st, 200, "{r}");
    assert_eq!(
        (&r["status"], &r["end_reason_label"], &r["end_kind"]),
        (&json!("ended"), &json!("GOAL_MET"), &J::Null)
    );
    // A reason that asks for a detail ends no pair without one, and the detail is on no pair.
    w.ask_detail("moved").await;
    let other = w.pair().await;
    let end = |j: J| w.run("engagement", &other, "end_pair", j);
    let mut moved = json!({ "end_reason_id": w.value["moved"] });
    let want = (422, json!("engagement.end_detail_required"));
    assert_eq!(end(moved.clone()).await, want, "ended without a detail");
    moved["detail"] = json!("  ");
    assert_eq!(end(moved.clone()).await, want, "ended with a blank detail");
    moved["detail"] = json!("A private matter");
    let (st, r) = end(moved).await;
    assert_eq!((st, &r["end_explained"]), (200, &json!(true)), "{r}");
    assert!(!r.to_string().contains("private matter"), "{r}");
    // Its list filters by the reason.
    let q = fq("end_reason_id", &w.value["goal_met"]);
    let (_, j) = w
        .call("GET", &format!("/v1/records/engagement?{q}"), "coord", None)
        .await;
    assert_eq!(j["items"].as_array().map(Vec::len), Some(1), "{j}");
}

/// A participant's absence takes a reason of the participants' list in place of the old one; a reason still needs one.
#[tokio::test]
async fn a_participant_is_absent_for_a_reason_of_their_list() {
    let Some(w) = world().await else { return };
    let id = w.participant().await;
    let path = format!("/v1/records/participation/{id}");
    let mut version = 1;
    for (body, want) in [
        (
            json!({ "attendance": "absent_excused" }),
            Some("participation.absence_reason_required"),
        ),
        (
            json!({ "attendance": "absent_excused", "absence_reason_id": w.value["exam"] }),
            Some("field.ref_not_found"),
        ),
        (
            json!({ "attendance": "present", "absence_reason_id": w.value["concert"] }),
            Some("participation.reason_without_absence"),
        ),
        (
            json!({ "attendance": "absent_excused", "absence_reason_id": w.value["concert"] }),
            None,
        ),
        (
            json!({ "attendance": "absent_excused", "absence_reason_id": null, "absence_reason": "illness" }),
            None,
        ),
    ] {
        let mut sent = body.clone();
        sent["version"] = json!(version);
        let (st, j) = w.call("PATCH", &path, "coord", Some(sent)).await;
        match want {
            Some(code) => assert_eq!(j["code"], code, "a participant's {body}: {st} {j}"),
            None => {
                assert_eq!(st, 200, "{body}: {j}");
                version += 1;
            }
        }
    }
}

/// A value names its list by code, written by the kernel and nobody else, so a field can ask for it.
#[tokio::test]
async fn a_value_carries_its_lists_code() {
    let Some(w) = world().await else { return };
    let path = format!("/v1/records/option_value/{}", w.value["exam"]);
    let (_, v) = w.call("GET", &path, "tutor", None).await;
    assert_eq!(v["list_code"], "absence_beneficiary", "{v}");
    let body =
        json!({ "list_id": v["list_id"], "code": "x", "label": "X", "list_code": "pair_end" });
    let (st, j) = w
        .call("POST", "/v1/records/option_value", "manager", Some(body))
        .await;
    let want = (422, &json!("field.not_creatable"));
    assert_eq!((st, &j["code"]), want, "a caller names the list code");
    let q = fq("list_code", "pair_end");
    let (_, j) = w
        .call(
            "GET",
            &format!("/v1/records/option_value?{q}"),
            "tutor",
            None,
        )
        .await;
    assert_eq!(j["items"].as_array().map(Vec::len), Some(2), "{j}");
}

/// The relationship with a school, beside the old closed field, which stays as it was.
#[tokio::test]
async fn a_school_takes_a_relationship_of_the_agency() {
    let Some(w) = world().await else { return };
    let body = json!({ "org_unit_id": w.site, "relationship_quality": "good" });
    let id = w.create("manager", "site_profile", body).await;
    let path = format!("/v1/records/site_profile/{id}");
    w.retire("distant").await;
    for (code, want) in [
        ("moved", "field.ref_not_found"),
        ("distant", "field.ref_not_found"),
        ("close", ""),
    ] {
        let body = json!({ "relationship_id": w.value[code], "version": 1 });
        let (_, j) = w.call("PATCH", &path, "manager", Some(body)).await;
        assert_eq!(
            j["code"].as_str().unwrap_or(""),
            want,
            "a school takes {code}: {j}"
        );
    }
    let (_, r) = w.call("GET", &path, "manager", None).await;
    assert_eq!(
        (&r["relationship_code"], &r["relationship_quality"]),
        (&json!("close"), &json!("good")),
        "{r}"
    );
}

/// A site contact's function comes from the agency's list, or is told in words, never both; who keeps the list sees how
/// many contacts have each, and two live values never share a label (k-school-core).
#[tokio::test]
async fn a_contact_takes_a_function_of_the_agency() {
    let Some(w) = world().await else { return };
    let contact = |name: &str, more: J| {
        let mut body = json!({ "org_unit_id": w.site, "name": name });
        for (k, v) in more.as_object().unwrap() {
            body[k] = v.clone();
        }
        body
    };
    let list = "/v1/records/site_contact";
    w.retire("deputy").await;
    for (more, want, wall) in [
        (
            json!({ "function_id": w.value["moved"] }),
            "field.ref_not_found",
            "FUNCTION: a value of another list accepted",
        ),
        (
            json!({ "function_id": w.value["deputy"] }),
            "field.ref_not_found",
            "FUNCTION: a retired value accepted",
        ),
        (
            json!({ "function_id": w.value["head"], "job_title": "Nurse" }),
            "field.other_with_choice",
            "FUNCTION: a choice and words accepted together",
        ),
    ] {
        let body = contact("Ada Fall", more);
        let (_, j) = w.call("POST", list, "manager", Some(body)).await;
        assert_eq!(j["code"], want, "{wall}: {j}");
    }
    let head = json!({ "function_id": w.value["head"] });
    let id = w
        .create("manager", "site_contact", contact("Ada Fall", head.clone()))
        .await;
    w.create("manager", "site_contact", contact("Bo Lind", head))
        .await;
    let words = json!({ "job_title": "Nurse" });
    w.create("manager", "site_contact", contact("Cy Moe", words))
        .await;
    let (_, r) = w
        .call("GET", &format!("{list}/{id}"), "manager", None)
        .await;
    assert_eq!(
        (&r["function_label"], &r["function_code"]),
        (&json!("HEAD"), &json!("head")),
        "{r}"
    );
    let q = format!("{list}?{}", fq("function_id", &w.value["head"]));
    let (_, j) = w.call("GET", &q, "manager", None).await;
    assert_eq!(j["items"].as_array().map(Vec::len), Some(2), "{j}");
    let q = format!(
        "/v1/records/option_value?{}&sort=-contact_count",
        fq("list_code", "contact_function")
    );
    let counts = |j: &J| -> Vec<(String, i64)> {
        (j["items"].as_array().unwrap().iter())
            .map(|v| {
                let n = v["contact_count"].as_i64().unwrap();
                (v["code"].as_str().unwrap().to_string(), n)
            })
            .collect()
    };
    let (_, j) = w.call("GET", &q, "manager", None).await;
    let want = vec![("head".to_string(), 2), ("deputy".to_string(), 0)];
    assert_eq!(counts(&j), want, "how many contacts have each function");
    let (_, j) = w.call("GET", &q, "tutor", None).await;
    let mut none = counts(&j);
    none.sort();
    let want = [("deputy".to_string(), 0), ("head".to_string(), 0)];
    assert_eq!(none, want, "a tutor counts contacts they cannot read");
}

/// Two values of one list never share a label; a retired one leaves its label free, and another list has its own.
#[tokio::test]
async fn a_list_has_each_label_once() {
    let Some(w) = world().await else { return };
    let values = "/v1/records/option_value";
    let (_, head) = w
        .call(
            "GET",
            &format!("{values}/{}", w.value["head"]),
            "manager",
            None,
        )
        .await;
    let new = |code: &str, label: &str| json!({ "list_id": head["list_id"], "code": code, "label": label });
    let (st, j) = w
        .call("POST", values, "manager", Some(new("head_2", "HEAD")))
        .await;
    let want = (409, &json!("option_value.label_taken"));
    assert_eq!((st, &j["code"]), want, "LABEL: a second HEAD accepted");
    w.create("manager", "option_value", new("moved_2", "MOVED"))
        .await;
    let rename = json!({ "label": "HEAD", "version": 1 });
    let path = format!("{values}/{}", w.value["deputy"]);
    let (st, j) = w.call("PATCH", &path, "manager", Some(rename)).await;
    assert_eq!((st, &j["code"]), want, "LABEL: renamed to a taken one");
    w.retire("head").await;
    w.create("manager", "option_value", new("head_3", "HEAD"))
        .await;
    let path = format!("/v1/commands/option_values/{}/reactivate", w.value["head"]);
    let none = Some(json!({ "inputs": {} }));
    let (st, j) = w.call("POST", &path, "manager", none).await;
    assert_eq!((st, &j["code"]), want, "LABEL: a retired HEAD comes back");
    // Two from before the rule: one is retired.
    w.db.exec("UPDATE option_values SET label = 'TWIN' WHERE code IN ('rep', 'rep_plus')")
        .await;
    w.retire("rep").await;
}

/// A school's priority network and sector are the agency's own lists, each its own, and filter the schools.
#[tokio::test]
async fn a_school_takes_its_network_and_sector_from_the_agency() {
    let Some(w) = world().await else { return };
    let body = json!({ "org_unit_id": w.site });
    let id = w.create("manager", "site_profile", body).await;
    let path = format!("/v1/records/site_profile/{id}");
    for (field, code) in [("priority_network_id", "public"), ("sector_id", "rep")] {
        let body = json!({ field: w.value[code], "version": 1 });
        let (_, j) = w.call("PATCH", &path, "manager", Some(body)).await;
        let want = "field.ref_not_found";
        assert_eq!(j["code"], want, "{field} takes {code} of another list");
    }
    let body = json!({ "priority_network_id": w.value["rep_plus"], "sector_id": w.value["private"], "version": 1 });
    let (st, j) = w.call("PATCH", &path, "manager", Some(body)).await;
    assert_eq!(st, 200, "{j}");
    let (_, r) = w.call("GET", &path, "manager", None).await;
    assert_eq!(
        (&r["priority_network_code"], &r["sector_label"]),
        (&json!("rep_plus"), &json!("PRIVATE")),
        "{r}"
    );
    for (field, code, n) in [
        ("priority_network_id", "rep_plus", 1),
        ("priority_network_id", "rep", 0),
        ("sector_id", "private", 1),
        ("sector_id", "public", 0),
    ] {
        let q = format!("/v1/records/site_profile?{}", fq(field, &w.value[code]));
        let (_, j) = w.call("GET", &q, "manager", None).await;
        let got = j["items"].as_array().map(Vec::len);
        assert_eq!(got, Some(n), "{field} {code}: {j}");
    }
}

/// Why a session is cancelled comes from the list of its mode and stays on the session; one that asks for a
/// detail needs it, and it is told to nobody who only reads the session. The closed answer works as before.
#[tokio::test]
async fn a_session_is_cancelled_for_a_reason_of_its_mode() {
    let Some(w) = world().await else { return };
    for (mode, takes, refuses) in [
        ("remote", "connection", "room"),
        ("in_person", "room", "connection"),
    ] {
        let id = w.planned(mode).await;
        let cancel = |j: J| w.run("occurrence", &id, "cancel", j);
        let none = cancel(json!({})).await;
        assert_eq!(none, (422, json!("command.input_required")));
        let wrong = cancel(json!({ "reason_id": w.value[refuses] })).await;
        let want = (404, json!("field.ref_not_found"));
        assert_eq!(wrong, want, "{mode} takes {refuses} of the other mode");
        let (st, r) = cancel(json!({ "reason_id": w.value[takes] })).await;
        assert_eq!(st, 200, "{mode}: {r}");
        assert_eq!(
            (
                &r["status"],
                &r["cancel_reason_code"],
                &r["cancel_reason_label"]
            ),
            (
                &json!("cancelled"),
                &json!(takes),
                &json!(takes.to_uppercase())
            )
        );
    }
    w.retire("snow").await;
    let snow = json!({ "reason_id": w.value["snow"] });
    let id = w.planned("in_person").await;
    let out = w.run("occurrence", &id, "cancel", snow).await;
    let gone = (404, json!("field.ref_not_found"));
    assert_eq!(out, gone, "a cancellation takes a retired reason");

    let id = w.planned("remote").await;
    let cancel = |j: J| w.run("occurrence", &id, "cancel", j);
    w.ask_detail("connection").await;
    let vague = json!({ "reason_id": w.value["connection"] });
    let bare = cancel(vague.clone()).await;
    let want = (422, json!("occurrence.cancel_detail_required"));
    assert_eq!(bare, want, "a reason that asks for a detail, without one");
    let mut told = vague;
    for blank in ["", "   "] {
        told["detail"] = json!(blank);
        assert_eq!(cancel(told.clone()).await, want, "a blank detail passes");
    }
    told["detail"] = json!("A private matter");
    let (st, r) = cancel(told).await;
    assert_eq!(
        (st, &r["cancel_reason_code"]),
        (200, &json!("connection")),
        "{r}"
    );
    // The value's flag asks, never its code.
    let id = w.planned("remote").await;
    let other = json!({ "reason_id": w.value["other"] });
    let (st, plain) = w.run("occurrence", &id, "cancel", other).await;
    assert_eq!(st, 200, "the code other asks for a detail: {plain}");
    assert!(
        !r.to_string().contains("private matter"),
        "the detail is on the session: {r}"
    );

    let id = w.planned("in_person").await;
    let old = json!({ "reason": "site_closed" });
    let (st, r) = w.run("occurrence", &id, "cancel", old).await;
    assert_eq!((st, &r["cancel_reason_id"]), (200, &J::Null), "{r}");
}

/// A cancelled group cancels its open children with its own reason, whatever their mode; the reason itself is checked on
/// the group.
#[tokio::test]
async fn a_group_hands_its_reason_to_children_of_the_other_mode() {
    let Some(w) = world().await else { return };
    for (days, mode, other_mode, takes, refuses) in [
        (100, "in_person", "remote", "room", "connection"),
        (200, "remote", "in_person", "connection", "room"),
    ] {
        let starts = Utc::now() + TimeDelta::days(days);
        let joint = [("kind", Value::Text("joint".into()))];
        let group = w.planned_as(mode, starts, &joint).await;
        let of_group = [("parent_id", Value::Uuid(group.parse().unwrap()))];
        let child = w.planned_as(other_mode, starts, &of_group).await;
        let cancel = |j: J| w.run("occurrence", &group, "cancel", j);

        let wrong = cancel(json!({ "reason_id": w.value[refuses] })).await;
        let gone = (404, json!("field.ref_not_found"));
        assert_eq!(wrong, gone, "the {mode} group takes a reason of its child");

        let (st, r) = cancel(json!({ "reason_id": w.value[takes] })).await;
        assert_eq!(st, 200, "a {mode} group with a {other_mode} child: {r}");
        let path = format!("/v1/records/occurrence/{child}");
        let (_, c) = w.call("GET", &path, "coord", None).await;
        assert_eq!(
            (&c["status"], &c["cancel_reason_code"]),
            (&json!("cancelled"), &json!(takes)),
            "{c}"
        );
    }
}
