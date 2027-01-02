//! Matching (ADR 022, docs/planning-module.md step 12, acceptance test T8) over HTTP on a real database: candidates
//! only from what the caller may see, constraints and capacity in the query, explainable proposals that a person
//! agrees to or declines, a capacity ledger that two concurrent agreements cannot overbook, and group drafts that
//! write nothing until confirmed. Every refusal is asserted after the positive case on the same data (GQ1).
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
    ActorId, Cause, Clock, ListQuery, PortError, Record, RecordId, Records, RequestCtx, TenantId,
    TimeDelta, Uuid, Value,
};
use serde_json::{Value as J, json};
use server::{AppState, DevAuth, Shared, app};
use tower::ServiceExt;

const MATCHER: &str = "pairing";

struct W {
    s: Shared,
    db: TestDb,
    tenant: TenantId,
    /// The network unit above both sites.
    net: Uuid,
    site_a: Uuid,
    site_b: Uuid,
    tok: BTreeMap<&'static str, String>,
    id: BTreeMap<&'static str, Uuid>,
    st: String,
    st_group: String,
    other_tenant: TenantId,
    other_site: Uuid,
}

impl W {
    async fn call(&self, method: &str, path: &str, who: &str, body: Option<J>) -> (StatusCode, J) {
        call(&self.s, &self.tok[who], method, path, body).await
    }
    async fn create(&self, who: &str, entity: &str, body: J) -> String {
        let (st, j) = self
            .call("POST", &format!("/v1/records/{entity}"), who, Some(body))
            .await;
        assert_eq!(st, StatusCode::CREATED, "{who} creates {entity}: {j}");
        j["id"].as_str().unwrap().to_string()
    }
    async fn get(&self, who: &str, entity: &str, id: &str) -> J {
        let (st, j) = self
            .call("GET", &format!("/v1/records/{entity}/{id}"), who, None)
            .await;
        assert_eq!(st, StatusCode::OK, "{who} reads {entity} {id}: {j}");
        j
    }
    /// A provider with a ledger row and one Wednesday window at `site`, seeded through the kernel's record port
    /// as the manager (the edge's write rate limit is for clients, not for seeding).
    async fn provider(&self, site: Uuid, slots: i64, remaining: i64, from: i64, to: i64) -> Uuid {
        let p = Uuid::new_v4();
        // A pair's provider must hold the tutor role (the engagement's eligibility rule): every seeded provider is
        // a tutor member of the site.
        self.db
            .bootstrap_member(self.tenant, ActorId(p), site, "tutor", &[])
            .await;
        let ctx = RequestCtx::user(self.tenant, ActorId(self.id["manager"]));
        let rec = |pairs: Vec<(&str, Value)>| -> Record {
            pairs.into_iter().map(|(k, v)| (k.to_string(), v)).collect()
        };
        self.s
            .kernel
            .create(
                &ctx,
                "capacities",
                rec(vec![
                    ("site_id", Value::Uuid(site)),
                    ("party_id", Value::Uuid(p)),
                    ("slots", Value::Int(slots)),
                    ("remaining", Value::Int(remaining)),
                ]),
            )
            .await
            .unwrap();
        self.s
            .kernel
            .create(
                &ctx,
                "availabilities",
                rec(vec![
                    ("site_id", Value::Uuid(site)),
                    ("party_id", Value::Uuid(p)),
                    ("weekday", Value::Text("wed".into())),
                    ("start_minute", Value::Int(from)),
                    ("end_minute", Value::Int(to)),
                    ("valid_from", Value::Date("2026-09-01".parse().unwrap())),
                ]),
            )
            .await
            .unwrap();
        p
    }
    fn request(&self, site: Uuid, beneficiary: Uuid, mode: &str) -> J {
        json!({
            "site_id": site, "title": "Maths on Wednesdays", "service_type_id": self.st,
            "delivery_mode": mode, "beneficiary_id": beneficiary, "weekday": "wed",
            "start_minute": 900, "end_minute": 960, "starts_on": "2026-10-07"
        })
    }
    /// A proposal as a route form posts it: the matcher and the request's fields in one flat body.
    async fn propose(&self, who: &str, req: J) -> (StatusCode, J) {
        let mut body = req;
        body["matcher"] = json!(MATCHER);
        self.call("POST", "/v1/matching/proposals", who, Some(body))
            .await
    }
    async fn agree(&self, who: &str, proposal: &str) -> (StatusCode, J) {
        self.call(
            "POST",
            &format!("/v1/matching/proposals/{proposal}/accept"),
            who,
            Some(json!({ "matcher": MATCHER })),
        )
        .await
    }
    async fn remaining(&self, party: Uuid) -> i64 {
        self.db
            .scalar(&format!(
                "SELECT remaining FROM capacities WHERE tenant_id = '{}' AND party_id = '{party}'",
                self.tenant.0
            ))
            .await
    }
    async fn pairs_of(&self, party: Uuid) -> i64 {
        self.db
            .scalar(&format!(
                "SELECT count(*) FROM engagements WHERE tenant_id = '{}' AND provider_id = '{party}'",
                self.tenant.0
            ))
            .await
    }
}

async fn call(s: &Shared, tok: &str, method: &str, path: &str, body: Option<J>) -> (StatusCode, J) {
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
    let resp = app(s.clone()).oneshot(req).await.unwrap();
    let st = resp.status();
    let bytes = resp.into_body().collect().await.unwrap().to_bytes();
    (st, serde_json::from_slice(&bytes).unwrap_or(J::Null))
}

fn parties(j: &J, key: &str, field: &str) -> Vec<String> {
    j[key]
        .as_array()
        .unwrap_or_else(|| panic!("no {key} in {j}"))
        .iter()
        .map(|r| r[field].as_str().unwrap().to_string())
        .collect()
}

async fn world() -> Option<W> {
    let db = TestDb::new().await?;
    let tenant = TenantId(Uuid::new_v4());
    db.add_tenant(tenant, true).await;
    let (net, site_a, site_b) = (Uuid::new_v4(), Uuid::new_v4(), Uuid::new_v4());
    db.add_org_named(
        tenant,
        &[
            (net, None, "Network"),
            (site_a, Some(net), "North site"),
            (site_b, Some(net), "South site"),
        ],
    )
    .await;
    let mut id = BTreeMap::new();
    for k in [
        "manager", "coord_a", "remote", "tutor", "parent", "child", "child_2", "child_3", "other",
    ] {
        id.insert(k, Uuid::new_v4());
    }
    let members: [(&str, Uuid, &str, Vec<Uuid>); 6] = [
        ("manager", net, "manager", vec![]),
        ("coord_a", site_a, "coordinator", vec![site_a]),
        ("remote", net, "remote_coordinator", vec![]),
        ("tutor", site_a, "tutor", vec![]),
        ("parent", site_a, "parent", vec![]),
        ("child", site_a, "learner", vec![]),
    ];
    for (who, unit, role, scope) in &members {
        db.bootstrap_member(tenant, ActorId(id[who]), *unit, role, scope)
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
    test_clock.set(tenant, "2026-09-20T08:00:00Z".parse().unwrap());
    let clock: Arc<dyn Clock> = test_clock.clone();
    let man = manifest::tutoring();
    let s = Arc::new(AppState {
        // Concurrency tests here are about capacity, not the edge: its rate keys at their declared maximum.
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
    for (who, ..) in &members {
        tok.insert(*who, s.auth.issue(tenant, ActorId(id[who]), 3600).unwrap());
    }
    tok.insert(
        "other",
        s.auth
            .issue(other_tenant, ActorId(id["other"]), 3600)
            .unwrap(),
    );
    let mut w = W {
        s,
        db,
        tenant,
        net,
        site_a,
        site_b,
        tok,
        id,
        st: String::new(),
        st_group: String::new(),
        other_tenant,
        other_site,
    };
    w.st = w
        .create(
            "manager",
            "service_type",
            json!({ "name": "Homework help" }),
        )
        .await;
    w.st_group = w
        .create(
            "manager",
            "service_type",
            json!({ "name": "Small group", "allows_group": true }),
        )
        .await;
    Some(w)
}

/// T8: candidates are the caller's own view of availability and capacity, selected in SQL. A full provider and a
/// window that does not cover the slot are never proposed; a provider at a site the caller does not plan is never
/// named; every proposal says which scoring rules gave its score.
#[tokio::test]
async fn proposals_name_only_candidates_the_caller_may_see() {
    let Some(w) = world().await else { return };
    let snug = w.provider(w.site_a, 2, 2, 900, 960).await;
    let wide = w.provider(w.site_a, 3, 1, 840, 1080).await;
    let south = w.provider(w.site_b, 5, 5, 600, 1200).await;
    let full = w.provider(w.site_a, 2, 0, 600, 1200).await;
    let late = w.provider(w.site_a, 4, 4, 930, 1080).await;
    let req = w.request(w.site_a, w.id["child"], "in_person");

    // The manager plans every site: all three candidates with room and a covering window, best score first.
    let (st, j) = w.propose("manager", req.clone()).await;
    assert_eq!(st, StatusCode::CREATED, "{j}");
    let names = parties(&j, "items", "provider_id");
    for absent in [full, late] {
        assert!(
            !names.contains(&absent.to_string()),
            "a full provider or an uncovered slot proposed: {absent} in {j}"
        );
    }
    assert_eq!(
        names,
        vec![snug.to_string(), wide.to_string(), south.to_string()],
        "{j}"
    );
    // Explainable: the score is the sum of the rules that held, each kept with its weight.
    let first = &j["items"][0];
    assert_eq!(first["score"], json!(45), "{first}");
    assert_eq!(
        first["reasons"],
        json!([
            { "rule": "same_site", "weight": 30 },
            { "rule": "room_to_spare", "weight": 10 },
            { "rule": "snug_window", "weight": 5 },
        ])
    );
    assert_eq!(
        j["items"][2]["reasons"],
        json!([{ "rule": "room_to_spare", "weight": 10 }])
    );
    assert_eq!(first["status"], json!("proposed"));
    assert_eq!(
        first["engagement_id"],
        J::Null,
        "nothing assigned before an agreement"
    );
    assert_eq!(w.pairs_of(snug).await, 0);

    // A site coordinator: the south site's provider is outside their view of capacity and availability.
    let (st, j) = w.propose("coord_a", req.clone()).await;
    assert_eq!(st, StatusCode::CREATED, "{j}");
    assert!(
        !parties(&j, "items", "provider_id").contains(&south.to_string()),
        "the site coordinator was proposed a provider outside their view: {j}"
    );
    assert_eq!(
        parties(&j, "items", "provider_id"),
        vec![snug.to_string(), wide.to_string()],
        "{j}"
    );
    // A remote coordinator reads every site's ledger but saves remote proposals only.
    let mut remote_req = req.clone();
    remote_req["delivery_mode"] = json!("remote");
    let (st, j) = w.propose("remote", remote_req).await;
    assert_eq!(st, StatusCode::CREATED, "{j}");
    assert_eq!(j["items"].as_array().unwrap().len(), 3, "{j}");
    let (st, j) = w.propose("remote", req.clone()).await;
    assert_eq!(
        st,
        StatusCode::FORBIDDEN,
        "in-person proposals are not theirs: {j}"
    );
    // Families and another agency: no candidate at all, nothing saved.
    for who in ["parent", "child", "other"] {
        let (st, j) = w.propose(who, req.clone()).await;
        assert_eq!(st, StatusCode::CREATED, "{who}: {j}");
        assert_eq!(j["items"], json!([]), "{who} saw candidates: {j}");
    }
    // A tutor reads their own ledger row only (they have none here): no candidate, nothing saved.
    let (st, j) = w.propose("tutor", req.clone()).await;
    assert_eq!(
        (st, j["items"].clone()),
        (StatusCode::CREATED, json!([])),
        "{j}"
    );

    // The request is typed before any read: unknown fields (refused as the body extractor refuses them, before
    // anything runs) and wrong values are refused.
    let mut bad = req.clone();
    bad["colour"] = json!("blue");
    let (st, j) = w.propose("manager", bad).await;
    assert_eq!((st, j), (StatusCode::UNPROCESSABLE_ENTITY, J::Null));
    let mut bad = req.clone();
    bad["weekday"] = json!("someday");
    let (st, j) = w.propose("manager", bad).await;
    assert_eq!(
        (st, j["params"]["detail"].clone()),
        (StatusCode::UNPROCESSABLE_ENTITY, json!("option"))
    );
    let (st, j) = w
        .call(
            "POST",
            "/v1/matching/proposals",
            "manager",
            Some({
                let mut b = req.clone();
                b["matcher"] = json!("nope");
                b
            }),
        )
        .await;
    assert_eq!(
        (st, j["code"].clone()),
        (StatusCode::NOT_FOUND, json!("matching.unknown_matcher"))
    );
}

/// Agreeing creates the pair and takes one place in one unit of work; a decided, expired or foreign proposal is
/// refused and changes nothing; the module-only commands cannot be run through the generic edges.
#[tokio::test]
async fn agreeing_creates_the_pair_and_takes_one_place() {
    let Some(w) = world().await else { return };
    let snug = w.provider(w.site_a, 2, 2, 900, 960).await;
    let south = w.provider(w.site_b, 5, 5, 600, 1200).await;
    let (_, j) = w
        .propose("coord_a", w.request(w.site_a, w.id["child"], "in_person"))
        .await;
    let p = j["items"][0]["id"].as_str().unwrap().to_string();
    assert_eq!(j["items"][0]["provider_id"], json!(snug.to_string()));

    let (st, out) = w.agree("coord_a", &p).await;
    assert_eq!(st, StatusCode::OK, "{out}");
    let pair = out["outcome"]["id"].as_str().unwrap().to_string();
    let e = w.get("coord_a", "engagement", &pair).await;
    assert_eq!(
        (
            e["provider_id"].clone(),
            e["beneficiary_id"].clone(),
            e["site_id"].clone(),
            e["starts_on"].clone()
        ),
        (
            json!(snug.to_string()),
            json!(w.id["child"].to_string()),
            json!(w.site_a.to_string()),
            json!("2026-10-07")
        )
    );
    let prop = w.get("coord_a", "proposal", &p).await;
    assert_eq!(
        (prop["status"].clone(), prop["engagement_id"].clone()),
        (json!("agreed"), json!(pair))
    );
    assert_eq!(w.remaining(snug).await, 1);
    // The ledger's trail says which proposal the place was reserved for.
    let ledger_id =
        w.db.scalar(&format!(
            "SELECT count(*) FROM trail WHERE tenant_id = '{}' AND inputs->>'proposal_id' = '{p}'",
            w.tenant.0
        ))
        .await;
    assert_eq!(ledger_id, 1);

    // Decided once: a second agreement is refused and takes nothing.
    let (st, j) = w.agree("coord_a", &p).await;
    assert_eq!(st, StatusCode::CONFLICT, "{j}");
    assert_eq!((w.remaining(snug).await, w.pairs_of(snug).await), (1, 1));

    // Declining goes through the generic command route; agreeing and reserving places do not exist there.
    let (_, j) = w
        .propose("coord_a", w.request(w.site_a, w.id["child_2"], "in_person"))
        .await;
    let p2 = j["items"][0]["id"].as_str().unwrap().to_string();
    let (st, j) = w
        .call(
            "POST",
            &format!("/v1/commands/proposals/{p2}/agree"),
            "coord_a",
            Some(json!({})),
        )
        .await;
    assert_eq!(
        (st, j["code"].clone()),
        (StatusCode::UNPROCESSABLE_ENTITY, json!("command.unknown")),
        "a module-only command ran on the generic route"
    );
    let (st, j) = w
        .call(
            "POST",
            &format!("/v1/records/proposal/{p2}/agree"),
            "coord_a",
            Some(json!({})),
        )
        .await;
    assert_eq!(
        (st, j["code"].clone()),
        (StatusCode::UNPROCESSABLE_ENTITY, json!("command.unknown"))
    );
    let ledger =
        w.db.scalar(&format!(
            "SELECT count(*) FROM capacities WHERE tenant_id = '{}'",
            w.tenant.0
        ))
        .await;
    assert_eq!(ledger, 2);
    let (_, list) = w
        .call(
            "GET",
            &format!("/v1/records/capacity?f.party_id={snug}"),
            "coord_a",
            None,
        )
        .await;
    let cap = list["items"][0]["id"].as_str().unwrap().to_string();
    let (st, _) = w
        .call(
            "POST",
            &format!("/v1/commands/capacities/{cap}/set_places"),
            "coord_a",
            Some(json!({ "inputs": { "slots": 3 } })),
        )
        .await;
    assert_eq!(st, StatusCode::OK, "set_places runs on the generic route");
    assert_eq!(w.remaining(snug).await, 2, "set_places keeps what is taken");
    let (st, j) = w
        .call(
            "POST",
            &format!("/v1/commands/capacities/{cap}/reserve_places"),
            "coord_a",
            Some(json!({ "inputs": { "count": 1 } })),
        )
        .await;
    assert_eq!(
        (st, j["code"].clone()),
        (StatusCode::UNPROCESSABLE_ENTITY, json!("command.unknown"))
    );
    assert_eq!(w.remaining(snug).await, 2);
    // Shrinking below what is taken is refused by the ledger's rule.
    let (st, j) = w
        .call(
            "POST",
            &format!("/v1/commands/capacities/{cap}/set_places"),
            "coord_a",
            Some(json!({ "inputs": { "slots": 0 } })),
        )
        .await;
    assert_eq!(
        (st, j["code"].clone()),
        (StatusCode::CONFLICT, json!("capacity.exhausted"))
    );
    let (st, _) = w
        .call(
            "POST",
            &format!("/v1/commands/proposals/{p2}/decline"),
            "coord_a",
            Some(json!({ "inputs": { "reason": "family moved" } })),
        )
        .await;
    assert_eq!(st, StatusCode::OK);
    let (st, _) = w.agree("coord_a", &p2).await;
    assert_eq!(
        st,
        StatusCode::CONFLICT,
        "a declined proposal cannot be agreed"
    );

    // A proposal of a site the caller does not plan is not found for them, and the manager's own agreement works.
    let (_, j) = w
        .propose("manager", w.request(w.site_b, w.id["child_3"], "in_person"))
        .await;
    let south_p = j["items"]
        .as_array()
        .unwrap()
        .iter()
        .find(|r| r["provider_id"] == json!(south.to_string()))
        .unwrap()["id"]
        .as_str()
        .unwrap()
        .to_string();
    let (st, _) = w.agree("coord_a", &south_p).await;
    assert_eq!(st, StatusCode::NOT_FOUND);
    for who in ["parent", "tutor", "other"] {
        let (st, _) = w.agree(who, &south_p).await;
        assert_eq!(st, StatusCode::NOT_FOUND, "{who}");
    }
    assert_eq!(w.remaining(south).await, 5);

    // Past its expiry a proposal can no longer be agreed (the clock moves past the declared hours).
    w.s.test_clock.advance(w.tenant, TimeDelta::hours(73));
    let (st, j) = w.agree("manager", &south_p).await;
    assert_eq!(
        (st, j["code"].clone()),
        (StatusCode::CONFLICT, json!("proposal.expired"))
    );
    assert_eq!((w.remaining(south).await, w.pairs_of(south).await), (5, 0));
}

/// ADR 022: capacity never goes negative under concurrent agreements. Two proposals naming the same provider with
/// one place left are agreed at the same time, five rounds: one commits, the other is refused and writes nothing.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn concurrent_agreements_cannot_overbook() {
    let Some(w) = world().await else { return };
    for round in 0..5 {
        let p = w.provider(w.site_a, 3, 1, 900, 960).await;
        let mut ids = vec![];
        // The proposals are saved through the module, as the manager, not over HTTP: the edge's per-actor write
        // burst is not what this test is about, and five rounds of proposals plus agreements exceed it on a fast
        // runner (both agreements then answer 429 and the round proves nothing). The agreements stay on HTTP.
        let ctx = RequestCtx::user(w.tenant, ActorId(w.id["manager"]));
        for b in [Uuid::new_v4(), Uuid::new_v4()] {
            let (saved, _) =
                w.s.matching()
                    .propose(&ctx, MATCHER, &w.request(w.site_a, b, "in_person"), None)
                    .await
                    .unwrap();
            let mine = saved
                .iter()
                .find(|r| r.get("provider_id") == Some(&Value::Uuid(p)))
                .unwrap_or_else(|| panic!("round {round}: {p} not proposed: {saved:?}"));
            let Some(Value::Uuid(id)) = mine.get("id") else {
                panic!("round {round}: no id in {mine:?}")
            };
            ids.push(id.to_string());
        }
        let barrier = Arc::new(tokio::sync::Barrier::new(2));
        let mut tasks = vec![];
        for pid in ids {
            let (s, tok, barrier) = (w.s.clone(), w.tok["manager"].clone(), barrier.clone());
            tasks.push(tokio::spawn(async move {
                barrier.wait().await;
                call(
                    &s,
                    &tok,
                    "POST",
                    &format!("/v1/matching/proposals/{pid}/accept"),
                    Some(json!({ "matcher": MATCHER })),
                )
                .await
            }));
        }
        let mut codes = vec![];
        for t in tasks {
            codes.push(t.await.unwrap());
        }
        // A rate-limit refusal is not a capacity answer: it must never pass for "not overbooked".
        assert!(
            codes
                .iter()
                .all(|(s, _)| *s != StatusCode::TOO_MANY_REQUESTS),
            "round {round}: the edge refused an accept, so the round says nothing about capacity: {codes:?}"
        );
        let ok = codes.iter().filter(|(s, _)| *s == StatusCode::OK).count();
        let refused: Vec<&J> = codes
            .iter()
            .filter(|(s, _)| *s == StatusCode::CONFLICT)
            .map(|(_, j)| &j["code"])
            .collect();
        assert_eq!(ok, 1, "overbooked in round {round}: {codes:?}");
        assert_eq!(refused.len(), 1, "round {round}: {codes:?}");
        assert!(
            *refused[0] == json!("capacity.exhausted") || *refused[0] == json!("write.contended"),
            "round {round}: {codes:?}"
        );
        assert_eq!(
            (w.remaining(p).await, w.pairs_of(p).await),
            (0, 1),
            "overbooked in round {round}: one place, one pair"
        );
    }
}

/// Group drafts: the same engine for the whole group (room for every member), gated by the service type's
/// `allows_group` flag; a draft writes nothing, a confirm writes one agreed proposal and one pair per member and
/// takes the group's size.
#[tokio::test]
async fn group_drafts_are_not_saved_until_confirmed() {
    let Some(w) = world().await else { return };
    let one_left = w.provider(w.site_a, 3, 1, 900, 960).await;
    let two_left = w.provider(w.site_a, 2, 2, 900, 960).await;
    let south = w.provider(w.site_b, 5, 5, 600, 1200).await;
    let members = json!([w.id["child"], w.id["child_2"]]);
    let mut req = w.request(w.site_a, Uuid::nil(), "in_person");
    req.as_object_mut().unwrap().remove("beneficiary_id");
    req["service_type_id"] = json!(w.st_group);
    let draft = |who: &'static str, req: J, members: J| {
        let w = &w;
        async move {
            w.call(
                "POST",
                "/v1/matching/group-drafts",
                who,
                Some(json!({ "matcher": MATCHER, "request": req, "members": members })),
            )
            .await
        }
    };
    let before = w.db.count(w.tenant, "proposals").await;
    let (st, j) = draft("manager", req.clone(), members.clone()).await;
    assert_eq!(st, StatusCode::OK, "{j}");
    let c = parties(&j, "candidates", "party");
    assert_eq!(c, vec![two_left.to_string(), south.to_string()], "{j}");
    assert!(
        !c.contains(&one_left.to_string()),
        "one place is not enough for two"
    );
    let (_, j) = draft("coord_a", req.clone(), members.clone()).await;
    assert_eq!(
        parties(&j, "candidates", "party"),
        vec![two_left.to_string()],
        "{j}"
    );
    assert_eq!(
        w.db.count(w.tenant, "proposals").await,
        before,
        "a draft writes nothing"
    );
    assert_eq!(w.db.count(w.tenant, "engagements").await, 0);

    // Gate and size: a type without groups, a group of one, a member twice.
    let mut plain = req.clone();
    plain["service_type_id"] = json!(w.st);
    let (st, j) = draft("manager", plain, members.clone()).await;
    assert_eq!(
        (st, j["code"].clone()),
        (StatusCode::CONFLICT, json!("matching.group_not_allowed"))
    );
    for bad in [
        json!([w.id["child"]]),
        json!([w.id["child"], w.id["child"]]),
    ] {
        let (st, j) = draft("manager", req.clone(), bad).await;
        assert_eq!(
            (st, j["code"].clone()),
            (
                StatusCode::UNPROCESSABLE_ENTITY,
                json!("matching.group_size")
            )
        );
    }

    // Confirm: the choice is checked again under the caller's view (hidden ⇒ not a candidate), then written.
    let confirm = |who: &'static str, party: Uuid| {
        let (w, req, members) = (&w, req.clone(), members.clone());
        async move {
            w.call(
                "POST",
                "/v1/matching/group-drafts/confirm",
                who,
                Some(json!({ "matcher": MATCHER, "request": req, "members": members, "party": party })),
            )
            .await
        }
    };
    let (st, j) = confirm("coord_a", south).await;
    assert_eq!(
        (st, j["code"].clone()),
        (StatusCode::CONFLICT, json!("matching.not_a_candidate")),
        "a confirm went through for a provider the caller may not choose"
    );
    let (st, j) = confirm("coord_a", one_left).await;
    assert_eq!(
        (st, j["code"].clone()),
        (StatusCode::CONFLICT, json!("matching.not_a_candidate"))
    );
    assert_eq!(w.db.count(w.tenant, "proposals").await, before);
    let (st, j) = confirm("coord_a", two_left).await;
    assert_eq!(st, StatusCode::CREATED, "{j}");
    let mut got = parties(&j, "items", "beneficiary_id");
    got.sort();
    let mut want = vec![w.id["child"].to_string(), w.id["child_2"].to_string()];
    want.sort();
    assert_eq!(got, want);
    assert_eq!(
        (w.remaining(two_left).await, w.pairs_of(two_left).await),
        (0, 2)
    );
    let agreed = w
        .db
        .scalar(&format!(
            "SELECT count(*) FROM proposals WHERE tenant_id = '{}' AND provider_id = '{two_left}' AND status = 'agreed' AND engagement_id IS NOT NULL",
            w.tenant.0
        ))
        .await;
    assert_eq!(agreed, 2);
    // Full now: the same confirm is refused and writes nothing more.
    let (st, _) = confirm("coord_a", two_left).await;
    assert_eq!(st, StatusCode::CONFLICT);
    assert_eq!(w.pairs_of(two_left).await, 2);
}

/// Scope probes for the two new entities on the generic records edge: each role family's positive case first, then
/// 404 outside the view on read and on every command, and deny by default on create.
#[tokio::test]
async fn matching_records_follow_the_role_families() {
    let Some(w) = world().await else { return };
    let north = w.provider(w.site_a, 2, 2, 900, 960).await;
    let south = w.provider(w.site_b, 5, 5, 600, 1200).await;
    w.create(
        "manager",
        "capacity",
        json!({ "site_id": w.site_a, "party_id": w.id["tutor"], "slots": 1, "remaining": 1 }),
    )
    .await;
    let cap_of = |p: Uuid| {
        let w = &w;
        async move {
            let (_, j) = w
                .call(
                    "GET",
                    &format!("/v1/records/capacity?f.party_id={p}"),
                    "manager",
                    None,
                )
                .await;
            j["items"][0]["id"].as_str().unwrap().to_string()
        }
    };
    let (cap_n, cap_s, cap_t) = (
        cap_of(north).await,
        cap_of(south).await,
        cap_of(w.id["tutor"]).await,
    );
    let (_, j) = w
        .propose("manager", w.request(w.site_b, w.id["child"], "in_person"))
        .await;
    let prop_s = j["items"][0]["id"].as_str().unwrap().to_string();
    let (_, j) = w
        .propose("manager", w.request(w.site_a, w.id["child"], "in_person"))
        .await;
    let prop_n = j["items"][0]["id"].as_str().unwrap().to_string();

    let list = |who: &'static str, entity: &'static str| {
        let w = &w;
        async move {
            let (st, j) = w
                .call("GET", &format!("/v1/records/{entity}?limit=200"), who, None)
                .await;
            assert_eq!(st, StatusCode::OK, "{who} lists {entity}: {j}");
            let mut v: Vec<String> = j["items"]
                .as_array()
                .unwrap()
                .iter()
                .map(|r| r["id"].as_str().unwrap().to_string())
                .collect();
            v.sort();
            v
        }
    };
    let sorted = |v: &[&String]| {
        let mut v: Vec<String> = v.iter().map(|s| s.to_string()).collect();
        v.sort();
        v
    };
    assert_eq!(
        list("manager", "capacity").await,
        sorted(&[&cap_n, &cap_s, &cap_t])
    );
    assert_eq!(list("coord_a", "capacity").await, sorted(&[&cap_n, &cap_t]));
    assert_eq!(
        list("remote", "capacity").await,
        sorted(&[&cap_n, &cap_s, &cap_t])
    );
    assert_eq!(list("tutor", "capacity").await, sorted(&[&cap_t]));
    assert_eq!(list("manager", "proposal").await.len(), 4);
    assert!(list("coord_a", "proposal").await.contains(&prop_n));
    assert!(!list("coord_a", "proposal").await.contains(&prop_s));
    for who in ["parent", "child", "tutor", "remote", "other"] {
        assert_eq!(
            list(who, "proposal").await,
            Vec::<String>::new(),
            "{who} sees proposals"
        );
    }
    for who in ["parent", "child", "other"] {
        assert_eq!(
            list(who, "capacity").await,
            Vec::<String>::new(),
            "{who} sees capacity"
        );
    }

    // Outside the view: 404 on read and on every generic command, the same as a missing record.
    let commands: [(&str, &str, J); 3] = [
        (
            "capacities",
            "set_places",
            json!({ "inputs": { "slots": 4 } }),
        ),
        ("capacities", "archive", json!({})),
        ("capacities", "reactivate", json!({})),
    ];
    for who in ["coord_a", "tutor", "parent", "other"] {
        let (st, _) = w
            .call("GET", &format!("/v1/records/capacity/{cap_s}"), who, None)
            .await;
        assert_eq!(st, StatusCode::NOT_FOUND, "{who} reads the south ledger");
        for (table, cmd, body) in &commands {
            let (st, j) = w
                .call(
                    "POST",
                    &format!("/v1/commands/{table}/{cap_s}/{cmd}"),
                    who,
                    Some(body.clone()),
                )
                .await;
            assert_eq!(
                st,
                StatusCode::NOT_FOUND,
                "{who} {cmd} on the south ledger: {j}"
            );
        }
        let (st, _) = w
            .call("GET", &format!("/v1/records/proposal/{prop_s}"), who, None)
            .await;
        assert_eq!(st, StatusCode::NOT_FOUND, "{who} reads a south proposal");
        let (st, _) = w
            .call(
                "POST",
                &format!("/v1/commands/proposals/{prop_s}/decline"),
                who,
                Some(json!({})),
            )
            .await;
        assert_eq!(st, StatusCode::NOT_FOUND, "{who} declines a south proposal");
    }
    // Visible but not permitted: a tutor reads their own ledger row and may not change it.
    let (st, _) = w
        .call(
            "GET",
            &format!("/v1/records/capacity/{cap_t}"),
            "tutor",
            None,
        )
        .await;
    assert_eq!(st, StatusCode::OK);
    let (st, _) = w
        .call(
            "POST",
            &format!("/v1/commands/capacities/{cap_t}/set_places"),
            "tutor",
            Some(json!({ "inputs": { "slots": 9 } })),
        )
        .await;
    assert_eq!(st, StatusCode::FORBIDDEN);
    // Deny by default on create: only planners open a ledger row or save a proposal.
    let (st, _) = w
        .call(
            "POST",
            "/v1/records/capacity",
            "coord_a",
            Some(json!({ "site_id": w.site_a, "party_id": Uuid::new_v4(), "slots": 1, "remaining": 1 })),
        )
        .await;
    assert_eq!(st, StatusCode::CREATED, "positive case");
    for who in ["tutor", "parent", "child", "remote"] {
        let (st, j) = w
            .call(
                "POST",
                "/v1/records/capacity",
                who,
                Some(json!({ "site_id": w.site_a, "party_id": Uuid::new_v4(), "slots": 1, "remaining": 1 })),
            )
            .await;
        assert!(
            st == StatusCode::FORBIDDEN || st == StatusCode::NOT_FOUND,
            "{who} creates a ledger row: {st} {j}"
        );
    }
    // A coordinator opens no ledger row at another site, and the rule holds on create.
    let (st, _) = w
        .call(
            "POST",
            "/v1/records/capacity",
            "coord_a",
            Some(json!({ "site_id": w.site_b, "party_id": Uuid::new_v4(), "slots": 1, "remaining": 1 })),
        )
        .await;
    assert!(
        st == StatusCode::FORBIDDEN || st == StatusCode::NOT_FOUND,
        "{st}"
    );
    let (st, j) = w
        .call(
            "POST",
            "/v1/records/capacity",
            "manager",
            Some(json!({ "site_id": w.site_a, "party_id": Uuid::new_v4(), "slots": 1, "remaining": 2 })),
        )
        .await;
    assert_eq!(
        (st, j["code"].clone()),
        (StatusCode::UNPROCESSABLE_ENTITY, json!("capacity.invalid"))
    );
}

/// Review F1 and F2: a client cannot forge a proposal on the generic records edge (only the module saves them,
/// from real candidates), and cannot choose a record's id there, not even a hidden record's (no existence oracle).
/// Each refusal follows the positive case on the same data.
#[tokio::test]
async fn the_generic_edge_forges_no_proposal_and_takes_no_client_id() {
    let Some(w) = world().await else { return };
    let snug = w.provider(w.site_a, 2, 2, 900, 960).await;
    let (st, j) = w
        .propose("manager", w.request(w.site_a, w.id["child"], "in_person"))
        .await;
    assert_eq!(
        st,
        StatusCode::CREATED,
        "positive case: the module saves proposals: {j}"
    );
    let before = w.db.count(w.tenant, "proposals").await;
    let forged = json!({
        "site_id": w.site_a, "title": "Forged", "service_type_id": w.st, "delivery_mode": "in_person",
        "provider_id": Uuid::new_v4(), "beneficiary_id": w.id["child_2"], "weekday": "wed",
        "start_minute": 900, "end_minute": 960, "starts_on": "2026-10-07", "score": 999, "reasons": [],
        "expires_at": "2036-01-01T00:00:00Z"
    });
    for path in ["/v1/records/proposal", "/v1/records/proposal?dry_run=true"] {
        let (st, j) = w.call("POST", path, "manager", Some(forged.clone())).await;
        assert_eq!(
            (st, j["code"].clone()),
            (
                StatusCode::UNPROCESSABLE_ENTITY,
                json!("record.module_only")
            ),
            "a proposal was created on the generic edge ({path}): {j}"
        );
    }
    assert_eq!(w.db.count(w.tenant, "proposals").await, before);
    assert_eq!(w.remaining(snug).await, 2);
    let (st, j) = w
        .call("GET", "/v1/records/proposal?limit=1", "manager", None)
        .await;
    assert_eq!(
        (st, j["can"]["create"].clone()),
        (StatusCode::OK, json!(false)),
        "{j}"
    );

    // A client-chosen id: refused with or without a record behind it, so a hidden record's id tells nothing.
    let pair = |id: Option<Uuid>, site: Uuid| {
        let mut b = json!({
            "site_id": site, "title": "Maths", "service_type_id": w.st, "provider_id": w.id["tutor"],
            "beneficiary_id": Uuid::new_v4(), "starts_on": "2026-10-07"
        });
        if let Some(i) = id {
            b["id"] = json!(i);
        }
        b
    };
    let hidden = w
        .create("manager", "engagement", pair(None, w.site_b))
        .await;
    let (st, _) = w
        .call(
            "GET",
            &format!("/v1/records/engagement/{hidden}"),
            "coord_a",
            None,
        )
        .await;
    assert_eq!(
        st,
        StatusCode::NOT_FOUND,
        "the south pair is hidden from the coordinator"
    );
    let (st, j) = w
        .call(
            "POST",
            "/v1/records/engagement",
            "coord_a",
            Some(pair(None, w.site_a)),
        )
        .await;
    assert_eq!(st, StatusCode::CREATED, "positive case without an id: {j}");
    for id in [Uuid::parse_str(&hidden).unwrap(), Uuid::new_v4()] {
        let (st, j) = w
            .call(
                "POST",
                "/v1/records/engagement",
                "coord_a",
                Some(pair(Some(id), w.site_a)),
            )
            .await;
        assert_eq!(
            (st, j["code"].clone(), j["params"]["field"].clone()),
            (
                StatusCode::UNPROCESSABLE_ENTITY,
                json!("field.not_creatable"),
                json!("id")
            ),
            "a client-chosen id reached the kernel: {j}"
        );
    }
}

/// The declared `input:` of a route in `crates/server/routes.yaml`.
fn declared_inputs(method: &str, path: &str) -> Vec<serde_yaml_ng::Value> {
    let reg: serde_yaml_ng::Value =
        serde_yaml_ng::from_str(include_str!("../routes.yaml")).unwrap();
    reg["routes"]
        .as_sequence()
        .unwrap()
        .iter()
        .find(|r| r["method"] == method && r["path"] == path)
        .and_then(|r| r["input"].as_sequence().cloned())
        .unwrap_or_else(|| panic!("{method} {path} declares no input"))
}

/// A route form's body: each declared input that has a value (a choice with none takes its first option, as the
/// form preselects it); nothing undeclared is ever sent.
fn form_body(inputs: &[serde_yaml_ng::Value], values: &J) -> J {
    let mut b = serde_json::Map::new();
    for i in inputs {
        let n = i["name"].as_str().unwrap();
        let v = match values.get(n) {
            Some(v) => v.clone(),
            None if i["type"] == "choice" => json!(i["options"][0].as_str().unwrap()),
            None => continue,
        };
        b.insert(n.to_string(), v);
    }
    J::Object(b)
}

/// G50: the matching page posts a proposal from a route form built from the propose route's declared inputs (one
/// named provider: a pair) and accepts it from a row action built from the accept route's; a provider the caller may
/// not plan, or one with no room, is the same refusal; a reader without the rights gets neither the proposal nor the
/// accept.
#[tokio::test]
async fn a_form_proposes_a_pair_and_a_row_action_accepts_it() {
    let Some(w) = world().await else { return };
    let snug = w.provider(w.site_a, 2, 2, 900, 960).await;
    let wide = w.provider(w.site_a, 3, 3, 840, 1080).await;
    let south = w.provider(w.site_b, 5, 5, 600, 1200).await;
    let full = w.provider(w.site_a, 2, 0, 600, 1200).await;
    let propose_in = declared_inputs("POST", "/v1/matching/proposals");
    let accept_in = declared_inputs("POST", "/v1/matching/proposals/{id}/accept");
    let form = |provider: Uuid| {
        let mut v = w.request(w.site_a, w.id["child"], "in_person");
        v["provider_id"] = json!(provider);
        form_body(&propose_in, &v)
    };
    let post = |who: &'static str, body: J| {
        let w = &w;
        async move {
            w.call("POST", "/v1/matching/proposals", who, Some(body))
                .await
        }
    };

    // The coordinator of the north site names one provider: one proposal, for that provider only.
    let (st, j) = post("coord_a", form(wide)).await;
    assert_eq!(st, StatusCode::CREATED, "{j}");
    assert_eq!(parties(&j, "items", "provider_id"), vec![wide.to_string()]);
    let pid = j["items"][0]["id"].as_str().unwrap().to_string();
    // Without a provider the same form ranks every candidate (both north providers with room).
    let mut any = form(wide);
    any.as_object_mut().unwrap().remove("provider_id");
    let (st, j) = post("coord_a", any).await;
    assert_eq!(st, StatusCode::CREATED, "{j}");
    assert_eq!(
        parties(&j, "items", "provider_id"),
        vec![snug.to_string(), wide.to_string()]
    );

    // A provider outside the coordinator's view and a provider with no room left: one answer, nothing saved.
    let saved = |p: Uuid| {
        let w = &w;
        async move {
            w.db.scalar(&format!(
                "SELECT count(*) FROM proposals WHERE tenant_id = '{}' AND provider_id = '{p}'",
                w.tenant.0
            ))
            .await
        }
    };
    let (st_hidden, hidden) = post("coord_a", form(south)).await;
    let (st_full, no_room) = post("coord_a", form(full)).await;
    assert_eq!(
        (st_hidden, hidden["code"].clone()),
        (StatusCode::CONFLICT, json!("matching.not_a_candidate")),
        "{hidden}"
    );
    assert_eq!((st_full, &no_room), (st_hidden, &hidden));
    assert_eq!((saved(south).await, saved(full).await), (0, 0));

    // A reader without the rights: no proposal (nothing saved) and no accept of the coordinator's proposal.
    for who in ["tutor", "parent", "other"] {
        let (st, j) = post(who, form(wide)).await;
        assert_eq!(
            (st, j["code"].clone()),
            (StatusCode::CONFLICT, json!("matching.not_a_candidate")),
            "{who}: {j}"
        );
        let (st, j) = w
            .call(
                "POST",
                &format!("/v1/matching/proposals/{pid}/accept"),
                who,
                Some(form_body(&accept_in, &json!({}))),
            )
            .await;
        assert_eq!(st, StatusCode::NOT_FOUND, "{who} accepted: {j}");
    }
    assert_eq!(saved(wide).await, 2, "only the coordinator's two proposals");
    assert_eq!(w.pairs_of(wide).await, 0);

    // The row action: the proposal's id in the path, the accept's declared inputs in the body.
    let (st, out) = w
        .call(
            "POST",
            &format!("/v1/matching/proposals/{pid}/accept"),
            "coord_a",
            Some(form_body(&accept_in, &json!({}))),
        )
        .await;
    assert_eq!(st, StatusCode::OK, "{out}");
    assert_eq!(out["outcome"]["provider_id"], json!(wide.to_string()));
    assert_eq!(w.pairs_of(wide).await, 1);
    assert_eq!(w.remaining(wide).await, 2);
}

/// The matching status (`holds:`) reads only the caller's view and agrees with what an accept allows: live pairs
/// against places (a provider's ledger, one for a beneficiary), what is left never more than the ledger has left. A
/// same-tenant caller who reads the ledger but not the pair still sees one place gone; one who reads neither sees
/// nothing; another tenant sees no pair and no place. An ended pair frees the beneficiary.
#[tokio::test]
async fn the_matching_status_counts_what_the_caller_sees() {
    let Some(w) = world().await else { return };
    let snug = w.provider(w.site_a, 2, 2, 900, 960).await;
    let status = |who: &'static str, side: &'static str, ps: Vec<Uuid>| {
        let w = &w;
        async move {
            let (st, j) = w
                .call(
                    "POST",
                    "/v1/matching/status",
                    who,
                    Some(json!({ "matcher": MATCHER, "side": side, "parties": ps })),
                )
                .await;
            (st, j)
        }
    };
    let grade = |j: &J, i: usize| {
        let x = &j["items"][i];
        (
            x["held"].as_i64().unwrap(),
            x["places"].as_i64().unwrap(),
            x["left"].as_i64().unwrap(),
            x["status"].as_str().unwrap().to_string(),
            x["level"].as_str().unwrap().to_string(),
        )
    };
    let (st, j) = status("coord_a", "provider", vec![snug]).await;
    assert_eq!(st, StatusCode::OK, "{j}");
    assert_eq!(
        grade(&j, 0),
        (0, 2, 2, "unassigned".into(), "more_left".into())
    );

    let (_, j) = w
        .propose("coord_a", w.request(w.site_a, w.id["child"], "in_person"))
        .await;
    let p = j["items"][0]["id"].as_str().unwrap().to_string();
    let (st, out) = w.agree("coord_a", &p).await;
    assert_eq!(st, StatusCode::OK, "{out}");
    let pair = out["outcome"]["id"].as_str().unwrap().to_string();

    let (_, j) = status("coord_a", "provider", vec![snug]).await;
    assert_eq!(grade(&j, 0), (1, 2, 1, "partial".into(), "one_left".into()));
    let (_, j) = status(
        "coord_a",
        "beneficiary",
        vec![w.id["child"], w.id["child_2"]],
    )
    .await;
    assert_eq!(
        grade(&j, 0),
        (1, 1, 0, "assigned".into(), "none_left".into())
    );
    assert_eq!(
        grade(&j, 1),
        (0, 1, 1, "unassigned".into(), "one_left".into())
    );

    // Same tenant, the remote coordinator: reads the ledger but not the in-person pair. What is left follows the
    // ledger (one place, as an accept would allow), not the pairs it cannot see (rev5 MUST 1).
    let (_, j) = status("remote", "provider", vec![snug]).await;
    assert_eq!(grade(&j, 0), (0, 2, 1, "partial".into(), "one_left".into()));
    // Same tenant, the tutor: reads no ledger row of another provider and no pair: nothing to take.
    let (st, j) = status("tutor", "provider", vec![snug]).await;
    assert_eq!(st, StatusCode::OK, "{j}");
    assert_eq!(
        grade(&j, 0),
        (0, 0, 0, "unassigned".into(), "none_left".into())
    );
    // Another tenant sees no pair and no place.
    let (_, j) = status("other", "provider", vec![snug]).await;
    assert_eq!(
        grade(&j, 0),
        (0, 0, 0, "unassigned".into(), "none_left".into())
    );

    // An ended pair is no hold any more.
    let (st, j) = w
        .call(
            "POST",
            &format!("/v1/records/engagement/{pair}/end_pair"),
            "coord_a",
            Some(json!({ "inputs": { "end_kind": "completed" }, "version": 1 })),
        )
        .await;
    assert_eq!(st, StatusCode::OK, "{j}");
    let (_, j) = status("coord_a", "beneficiary", vec![w.id["child"]]).await;
    assert_eq!(
        grade(&j, 0),
        (0, 1, 1, "unassigned".into(), "one_left".into())
    );

    // Refusals, after the positive cases on the same data.
    let (st, j) = status("coord_a", "nope", vec![snug]).await;
    assert_eq!(
        (st, j["code"].clone()),
        (
            StatusCode::UNPROCESSABLE_ENTITY,
            json!("matching.unknown_side")
        )
    );
    let (st, j) = status("coord_a", "provider", vec![]).await;
    assert_eq!(
        (st, j["code"].clone()),
        (
            StatusCode::UNPROCESSABLE_ENTITY,
            json!("matching.parties_count")
        )
    );
}

/// A remote pair needs no site: the request may leave it out, and the proposal and the pair then have none. Only
/// its parties, managers and remote coordinators read it; a site coordinator reaches no site-less
/// record, and another tenant nothing. In person, a site stays required on the proposal and on the pair.
#[tokio::test]
async fn a_remote_pair_without_a_site_is_read_only_by_its_people() {
    let Some(w) = world().await else { return };
    let without_site = |mode: &str| {
        let mut r = w.request(w.site_a, w.id["child"], mode);
        r.as_object_mut().unwrap().remove("site_id");
        r
    };
    let provider = w.provider(w.site_a, 2, 2, 900, 960).await;
    let (st, j) = w.propose("remote", without_site("remote")).await;
    assert_eq!(st, StatusCode::CREATED, "{j}");
    let p = j["items"][0]["id"].as_str().unwrap().to_string();
    assert_eq!(
        (
            j["items"][0]["provider_id"].clone(),
            j["items"][0]["site_id"].clone()
        ),
        (json!(provider.to_string()), J::Null)
    );
    let (st, out) = w.agree("remote", &p).await;
    assert_eq!(st, StatusCode::OK, "{out}");
    let matched = out["outcome"]["id"].as_str().unwrap().to_string();
    assert_eq!(
        w.get("remote", "engagement", &matched).await["site_id"],
        J::Null
    );

    // A site-less remote pair the tutor delivers, created on the generic edge.
    let pair = w
        .create(
            "manager",
            "engagement",
            json!({
                "title": "Remote maths", "service_type_id": w.st, "delivery_mode": "remote",
                "provider_id": w.id["tutor"], "beneficiary_id": w.id["child"], "starts_on": "2026-10-07"
            }),
        )
        .await;
    for who in ["manager", "remote", "tutor", "child"] {
        assert_eq!(
            w.get(who, "engagement", &pair).await["site_id"],
            J::Null,
            "{who}"
        );
    }
    for (who, id, entity) in [
        ("coord_a", &pair, "engagement"),
        ("coord_a", &matched, "engagement"),
        ("coord_a", &p, "proposal"),
        ("other", &pair, "engagement"),
    ] {
        let (st, j) = w
            .call("GET", &format!("/v1/records/{entity}/{id}"), who, None)
            .await;
        assert_eq!(
            st,
            StatusCode::NOT_FOUND,
            "{who} reads the site-less {entity} {id}: {j}"
        );
    }
    let (_, j) = w
        .call("GET", "/v1/records/engagement", "coord_a", None)
        .await;
    assert!(
        !parties(&j, "items", "id")
            .iter()
            .any(|id| *id == pair || *id == matched),
        "{j}"
    );

    // In person, the site is required: on the proposal a request makes and on a pair created directly. A site
    // coordinator creates nothing without a site (no scope holds it); a manager meets the rule.
    let (st, j) = w.propose("coord_a", without_site("in_person")).await;
    assert_eq!(st, StatusCode::FORBIDDEN, "{j}");
    let (st, j) = w.propose("manager", without_site("in_person")).await;
    assert_eq!(
        (st, j["code"].clone()),
        (
            StatusCode::UNPROCESSABLE_ENTITY,
            json!("proposal.site_required")
        ),
        "an in-person proposal without a site was saved: {j}"
    );
    let (st, j) = w
        .call(
            "POST",
            "/v1/records/engagement",
            "manager",
            Some(json!({
                "title": "Maths", "service_type_id": w.st, "delivery_mode": "in_person",
                "provider_id": w.id["tutor"], "beneficiary_id": w.id["child_2"], "starts_on": "2026-10-07"
            })),
        )
        .await;
    assert_eq!(
        (st, j["code"].clone()),
        (
            StatusCode::UNPROCESSABLE_ENTITY,
            json!("engagement.site_required")
        ),
        "an in-person pair without a site was saved: {j}"
    );
}
/// The slot check lists a party's agreed slots overlapping the one asked while their pair is live, in the caller's
/// view only: a same-tenant caller who cannot see the pair (the remote coordinator, a tutor) and another tenant get
/// nothing. Touching the end or another weekday is no overlap; an ended pair frees its slot.
#[tokio::test]
async fn the_slot_check_lists_live_overlapping_slots_the_caller_sees() {
    let Some(w) = world().await else { return };
    let snug = w.provider(w.site_a, 2, 2, 900, 960).await;
    let (_, j) = w
        .propose("coord_a", w.request(w.site_a, w.id["child"], "in_person"))
        .await;
    let p = j["items"][0]["id"].as_str().unwrap().to_string();
    let (st, out) = w.agree("coord_a", &p).await;
    assert_eq!(st, StatusCode::OK, "{out}");
    let pair = out["outcome"]["id"].as_str().unwrap().to_string();
    let slots = |who: &'static str,
                 side: &'static str,
                 party: Uuid,
                 day: &'static str,
                 from: i64,
                 to: i64| {
        let w = &w;
        async move {
            let (st, j) = w
                .call(
                    "POST",
                    "/v1/matching/slot-check",
                    who,
                    Some(json!({
                        "matcher": MATCHER, "side": side, "party": party,
                        "weekday": day, "start_minute": from, "end_minute": to,
                    })),
                )
                .await;
            assert_eq!(st, StatusCode::OK, "{j}");
            j["items"]
                .as_array()
                .unwrap()
                .iter()
                .map(|t| t["outcome"]["id"].as_str().unwrap().to_string())
                .collect::<Vec<_>>()
        }
    };
    assert_eq!(
        slots("coord_a", "provider", snug, "wed", 930, 1000).await,
        vec![pair.clone()]
    );
    assert_eq!(
        slots("coord_a", "beneficiary", w.id["child"], "wed", 800, 901).await,
        vec![pair.clone()]
    );
    assert!(
        slots("coord_a", "provider", snug, "wed", 960, 1020)
            .await
            .is_empty()
    );
    assert!(
        slots("coord_a", "provider", snug, "thu", 900, 960)
            .await
            .is_empty()
    );
    for who in ["remote", "tutor", "other"] {
        assert!(
            slots(who, "provider", snug, "wed", 930, 1000)
                .await
                .is_empty(),
            "{who} sees a slot of a pair it cannot read"
        );
    }
    let (st, j) = w
        .call(
            "POST",
            &format!("/v1/records/engagement/{pair}/end_pair"),
            "coord_a",
            Some(json!({ "inputs": { "end_kind": "completed" }, "version": 1 })),
        )
        .await;
    assert_eq!(st, StatusCode::OK, "{j}");
    assert!(
        slots("coord_a", "provider", snug, "wed", 930, 1000)
            .await
            .is_empty()
    );
    let (st, j) = w
        .call(
            "POST",
            "/v1/matching/slot-check",
            "coord_a",
            Some(json!({ "matcher": MATCHER, "side": "provider", "party": snug, "weekday": "wed", "start_minute": 900 })),
        )
        .await;
    assert_eq!(
        (st, j["code"].clone()),
        (
            StatusCode::UNPROCESSABLE_ENTITY,
            json!("matching.request_invalid")
        )
    );
}

/// The flow principal views every pair of its own agency (the matching module's tenant-wide hold count) and does
/// nothing else with a pair: no create, no edit, no other agency's. A person gains no view from it: a coordinator
/// still reads only the pairs of their sites.
#[tokio::test]
async fn the_flow_principal_views_pairs_and_no_person_gains_from_it() {
    let Some(w) = world().await else { return };
    let south = w.provider(w.site_b, 2, 2, 900, 960).await;
    let pair = w
        .create(
            "manager",
            "engagement",
            json!({
                "site_id": w.site_b, "title": "South maths", "service_type_id": w.st, "delivery_mode": "in_person",
                "provider_id": south, "beneficiary_id": w.id["child"], "starts_on": "2026-10-07"
            }),
        )
        .await;
    let rid = RecordId(Uuid::parse_str(&pair).unwrap());
    let flow = RequestCtx::system(w.tenant, Cause::Flow);
    let seen = w.s.kernel.get(&flow, "engagements", rid).await;
    assert!(
        seen.is_ok(),
        "the flow principal reads a pair of its agency: {seen:?}"
    );
    let listed =
        w.s.kernel
            .list(&flow, "engagements", ListQuery::default())
            .await
            .unwrap();
    assert_eq!(
        listed.len(),
        1,
        "the flow principal lists the agency's pairs"
    );

    let version = w.get("manager", "engagement", &pair).await["version"].clone();
    let edit: Record = [
        ("title".to_string(), Value::Text("Changed".into())),
        ("version".to_string(), Value::Int(version.as_i64().unwrap())),
    ]
    .into_iter()
    .collect();
    let r = w.s.kernel.update(&flow, "engagements", rid, edit).await;
    assert!(
        matches!(r, Err(PortError::Forbidden | PortError::NotFound)),
        "the flow principal edited a pair: {r:?}"
    );
    let new: Record = [
        ("site_id", Value::Uuid(w.site_b)),
        ("title", Value::Text("Forged".into())),
        (
            "service_type_id",
            Value::Uuid(Uuid::parse_str(&w.st).unwrap()),
        ),
        ("delivery_mode", Value::Text("in_person".into())),
        ("provider_id", Value::Uuid(south)),
        ("beneficiary_id", Value::Uuid(w.id["child_2"])),
        ("starts_on", Value::Date("2026-10-07".parse().unwrap())),
    ]
    .into_iter()
    .map(|(k, v)| (k.to_string(), v))
    .collect();
    let r = w.s.kernel.create(&flow, "engagements", new).await;
    assert!(
        matches!(r, Err(PortError::Forbidden | PortError::NotFound)),
        "the flow principal created a pair: {r:?}"
    );
    let elsewhere = RequestCtx::system(TenantId(Uuid::new_v4()), Cause::Flow);
    assert!(
        w.s.kernel
            .get(&elsewhere, "engagements", rid)
            .await
            .is_err(),
        "another agency's flow principal reads the pair"
    );

    // No person gains from it: the site coordinator of the other site neither reads nor lists the pair.
    let (st, j) = w
        .call(
            "GET",
            &format!("/v1/records/engagement/{pair}"),
            "coord_a",
            None,
        )
        .await;
    assert_eq!(
        st,
        StatusCode::NOT_FOUND,
        "a coordinator reads a pair of another site: {j}"
    );
    let (_, j) = w
        .call("GET", "/v1/records/engagement", "coord_a", None)
        .await;
    assert!(!parties(&j, "items", "id").contains(&pair), "{j}");
}
/// Both perspectives of the matching page, writing nothing: the candidates a proposal would name, and the people of
/// one side whose window fits a slot (pupils for a provider's slot, providers for a pupil's), each with its status,
/// split into unmatched (a place left) and matched. Only the caller's view: a tutor and another tenant see nobody.
#[tokio::test]
async fn both_perspectives_split_matched_and_unmatched() {
    let Some(w) = world().await else { return };
    let snug = w.provider(w.site_a, 2, 2, 900, 960).await;
    let full = w.provider(w.site_a, 1, 0, 840, 1020).await;
    let proposals = || async { w.db.count(w.tenant, "proposals").await };
    let mut body = w.request(w.site_a, w.id["child"], "in_person");
    body["matcher"] = json!(MATCHER);
    let (st, j) = w
        .call("POST", "/v1/matching/candidates", "coord_a", Some(body))
        .await;
    assert_eq!(st, StatusCode::OK, "{j}");
    assert_eq!(parties(&j, "candidates", "party"), vec![snug.to_string()]);
    assert_eq!(proposals().await, 0, "reading candidates wrote a proposal");

    // Two pupils with a person record and a Wednesday window covering the slot.
    w.db.bootstrap_member(w.tenant, ActorId(w.id["child_2"]), w.site_a, "learner", &[])
        .await;
    // The pupils' person records are seeded in SQL: staff do not see a family's memberships, which the record's
    // link rule reads (the people tests cover that rule).
    let ctx = RequestCtx::user(w.tenant, ActorId(w.id["manager"]));
    for (k, name) in [("child", "Ada"), ("child_2", "Bea")] {
        w.db.exec(&format!(
            "INSERT INTO individuals (tenant_id, id, site_id, first_name, last_name, kind, actor_id, status) \
             VALUES ('{}', '{}', '{}', '{name}', 'Pupil', 'learner', '{}', 'active')",
            w.tenant.0,
            Uuid::now_v7(),
            w.site_a,
            w.id[k]
        ))
        .await;
        let win: Record = [
            ("site_id", Value::Uuid(w.site_a)),
            ("party_id", Value::Uuid(w.id[k])),
            ("weekday", Value::Text("wed".into())),
            ("start_minute", Value::Int(840)),
            ("end_minute", Value::Int(1020)),
            ("valid_from", Value::Date("2026-09-01".parse().unwrap())),
        ]
        .into_iter()
        .map(|(a, b)| (a.to_string(), b))
        .collect();
        w.s.kernel
            .create(&ctx, "availabilities", win)
            .await
            .unwrap();
    }
    let find = |who: &'static str, side: &'static str| {
        let w = &w;
        async move {
            let (st, j) = w
                .call(
                    "POST",
                    "/v1/matching/counterparts",
                    who,
                    Some(json!({
                        "matcher": MATCHER, "side": side, "weekday": "wed",
                        "start_minute": 900, "end_minute": 960, "starts_on": "2026-10-07",
                    })),
                )
                .await;
            assert_eq!(st, StatusCode::OK, "{j}");
            let mut u = parties(&j, "unmatched", "party");
            let mut m = parties(&j, "matched", "party");
            u.sort();
            m.sort();
            (u, m)
        }
    };
    let sorted = |mut v: Vec<String>| {
        v.sort();
        v
    };
    let (u, m) = find("coord_a", "beneficiary").await;
    assert_eq!(
        u,
        sorted(vec![w.id["child"].to_string(), w.id["child_2"].to_string()])
    );
    assert!(m.is_empty());
    let (u, m) = find("coord_a", "provider").await;
    assert_eq!((u, m), (vec![snug.to_string()], vec![full.to_string()]));

    let (_, j) = w
        .propose("coord_a", w.request(w.site_a, w.id["child"], "in_person"))
        .await;
    let p = j["items"][0]["id"].as_str().unwrap().to_string();
    let (st, out) = w.agree("coord_a", &p).await;
    assert_eq!(st, StatusCode::OK, "{out}");
    let (u, m) = find("coord_a", "beneficiary").await;
    assert_eq!(
        (u, m),
        (
            vec![w.id["child_2"].to_string()],
            vec![w.id["child"].to_string()]
        )
    );

    // Same tenant without the view, and another tenant: nobody.
    for who in ["tutor", "other"] {
        assert_eq!(find(who, "beneficiary").await, (vec![], vec![]), "{who}");
        assert_eq!(find(who, "provider").await, (vec![], vec![]), "{who}");
    }
    assert_eq!(proposals().await, 1, "only the one proposal made above");
}

/// Sets the tenant's candidate cap as a tenant-wide admin (a coordinator of the whole network).
async fn set_cap(w: &W, n: i64) {
    let admin = Uuid::new_v4();
    w.db.bootstrap_admin(w.tenant, ActorId(admin), w.net, &[w.net])
        .await;
    w.s.kernel
        .set_tenant_setting(
            &RequestCtx::user(w.tenant, ActorId(admin)),
            "matching.candidates_max",
            json!(n),
        )
        .await
        .unwrap();
}

/// Every party `coord_a` gets on `side` for the Wednesday slot (unmatched then matched) and the `truncated` flag.
async fn counterparts_of(w: &W, side: &str) -> (Vec<String>, J) {
    let (st, j) = w
        .call(
            "POST",
            "/v1/matching/counterparts",
            "coord_a",
            Some(json!({
                "matcher": MATCHER, "side": side, "weekday": "wed",
                "start_minute": 900, "end_minute": 960, "starts_on": "2026-10-07",
            })),
        )
        .await;
    assert_eq!(st, StatusCode::OK, "{j}");
    let mut all = parties(&j, "unmatched", "party");
    all.extend(parties(&j, "matched", "party"));
    (all, j["truncated"].clone())
}

/// Counterparts are bounded by `matching.candidates_max` and say so: a full page of windows answers `truncated`,
/// even when the parties it holds are fewer than the cap (one provider with two windows fills a page of two).
#[tokio::test]
async fn counterparts_are_bounded_and_say_so() {
    let Some(w) = world().await else { return };
    let first = w.provider(w.site_a, 2, 2, 900, 960).await;
    let manager = RequestCtx::user(w.tenant, ActorId(w.id["manager"]));
    let second_window: Record = [
        ("site_id", Value::Uuid(w.site_a)),
        ("party_id", Value::Uuid(first)),
        ("weekday", Value::Text("wed".into())),
        ("start_minute", Value::Int(840)),
        ("end_minute", Value::Int(1020)),
        ("valid_from", Value::Date("2026-09-01".parse().unwrap())),
    ]
    .into_iter()
    .map(|(a, b)| (a.to_string(), b))
    .collect();
    w.s.kernel
        .create(&manager, "availabilities", second_window)
        .await
        .unwrap();
    for _ in 0..2 {
        w.provider(w.site_a, 2, 2, 900, 960).await;
    }
    set_cap(&w, 5).await;
    let (all, truncated) = counterparts_of(&w, "provider").await;
    assert_eq!(
        (all.len(), truncated),
        (3, json!(false)),
        "four windows under a page of five"
    );
    set_cap(&w, 2).await;
    let (all, truncated) = counterparts_of(&w, "provider").await;
    assert_eq!(
        (all, truncated),
        (vec![first.to_string()], json!(true)),
        "counterparts past the candidate cap are not reported as truncated"
    );
}

/// A person may have several records, so a full page of the pool may leave a party out: it answers `truncated`.
#[tokio::test]
async fn a_full_pool_page_says_it_is_cut() {
    let Some(w) = world().await else { return };
    let manager = RequestCtx::user(w.tenant, ActorId(w.id["manager"]));
    // Two pupils fit; the first has three person records with the lower ids, so a pool page of three holds only hers.
    w.db.bootstrap_member(w.tenant, ActorId(w.id["child_2"]), w.site_a, "learner", &[])
        .await;
    for (k, rows) in [("child", 3), ("child_2", 1)] {
        for _ in 0..rows {
            w.db.exec(&format!(
                "INSERT INTO individuals (tenant_id, id, site_id, first_name, last_name, kind, actor_id, status) \
                 VALUES ('{}', '{}', '{}', 'Ada', 'Pupil', 'learner', '{}', 'active')",
                w.tenant.0,
                Uuid::now_v7(),
                w.site_a,
                w.id[k]
            ))
            .await;
        }
        let win: Record = [
            ("site_id", Value::Uuid(w.site_a)),
            ("party_id", Value::Uuid(w.id[k])),
            ("weekday", Value::Text("wed".into())),
            ("start_minute", Value::Int(840)),
            ("end_minute", Value::Int(1020)),
            ("valid_from", Value::Date("2026-09-01".parse().unwrap())),
        ]
        .into_iter()
        .map(|(a, b)| (a.to_string(), b))
        .collect();
        w.s.kernel
            .create(&manager, "availabilities", win)
            .await
            .unwrap();
    }
    set_cap(&w, 3).await;
    let (all, truncated) = counterparts_of(&w, "beneficiary").await;
    assert_eq!(
        all,
        vec![w.id["child"].to_string()],
        "the pool page holds the first pupil only"
    );
    assert_eq!(
        truncated,
        json!(true),
        "a pool page cut a pupil out without saying so"
    );
    set_cap(&w, 5).await;
    let (mut all, truncated) = counterparts_of(&w, "beneficiary").await;
    all.sort();
    let mut both = vec![w.id["child"].to_string(), w.id["child_2"].to_string()];
    both.sort();
    assert_eq!((all, truncated), (both, json!(false)));
}

/// A beneficiary holds one pair (`holds:`, places 1): an accept or a group confirm naming one who already has a live
/// pair is refused (`matching.already_held`) and writes nothing; once that pair ends, the same accept goes through.
#[tokio::test]
async fn a_matched_beneficiary_is_not_matched_twice() {
    let Some(w) = world().await else { return };
    let first = w.provider(w.site_a, 2, 2, 900, 960).await;
    let (_, j) = w
        .propose("coord_a", w.request(w.site_a, w.id["child"], "in_person"))
        .await;
    let p1 = j["items"][0]["id"].as_str().unwrap().to_string();
    // A second proposal for the same child, saved while the child was still free.
    let (_, j) = w
        .propose("coord_a", w.request(w.site_a, w.id["child"], "in_person"))
        .await;
    let p2 = j["items"][0]["id"].as_str().unwrap().to_string();
    let (st, out) = w.agree("coord_a", &p1).await;
    assert_eq!(st, StatusCode::OK, "{out}");
    let pair = out["outcome"]["id"].as_str().unwrap().to_string();

    let (st, j) = w.agree("coord_a", &p2).await;
    assert_eq!(
        (st, j["code"].clone(), j["params"]["side"].clone()),
        (
            StatusCode::CONFLICT,
            json!("matching.already_held"),
            json!("beneficiary")
        ),
        "{j}"
    );
    assert_eq!((w.remaining(first).await, w.pairs_of(first).await), (1, 1));
    assert_eq!(
        w.get("coord_a", "proposal", &p2).await["status"],
        json!("proposed")
    );

    // A group naming the matched child is refused too, and writes nothing.
    let group = w.provider(w.site_a, 4, 4, 900, 960).await;
    let mut req = w.request(w.site_a, Uuid::nil(), "in_person");
    req.as_object_mut().unwrap().remove("beneficiary_id");
    req["service_type_id"] = json!(w.st_group);
    let before = w.db.count(w.tenant, "proposals").await;
    let (st, j) = w
        .call(
            "POST",
            "/v1/matching/group-drafts/confirm",
            "manager",
            Some(json!({
                "matcher": MATCHER, "request": req, "party": group,
                "members": [w.id["child_2"], w.id["child"]],
            })),
        )
        .await;
    assert_eq!(
        (st, j["code"].clone()),
        (StatusCode::CONFLICT, json!("matching.already_held")),
        "{j}"
    );
    assert_eq!(w.db.count(w.tenant, "proposals").await, before);
    assert_eq!(w.remaining(group).await, 4);

    // Once the pair ends the child is free: the second proposal is accepted.
    let (st, j) = w
        .call(
            "POST",
            &format!("/v1/records/engagement/{pair}/end_pair"),
            "coord_a",
            Some(json!({ "inputs": { "end_kind": "completed" }, "version": 1 })),
        )
        .await;
    assert_eq!(st, StatusCode::OK, "{j}");
    let (st, j) = w.agree("coord_a", &p2).await;
    assert_eq!(st, StatusCode::OK, "{j}");
}

/// A pupil is matched once across the agency, whoever can see the first pair (review rev1 on kmod/bundle-1): the
/// remote coordinator, who cannot read coord_a's in-person pair, is refused a second, remote pair for the same pupil.
/// The refusal names only the side (no pair, provider or site), and nothing is written.
#[tokio::test]
async fn a_pupil_matched_out_of_sight_is_not_matched_again() {
    let Some(w) = world().await else { return };
    let north = w.provider(w.site_a, 2, 2, 900, 960).await;
    let (_, j) = w
        .propose("coord_a", w.request(w.site_a, w.id["child"], "in_person"))
        .await;
    let p1 = j["items"][0]["id"].as_str().unwrap().to_string();
    let (st, out) = w.agree("coord_a", &p1).await;
    assert_eq!(st, StatusCode::OK, "{out}");
    let pair = out["outcome"]["id"].as_str().unwrap().to_string();
    let (st, _) = w
        .call(
            "GET",
            &format!("/v1/records/engagement/{pair}"),
            "remote",
            None,
        )
        .await;
    assert_eq!(
        st,
        StatusCode::NOT_FOUND,
        "the remote coordinator reads the in-person pair"
    );

    let (st, j) = w
        .propose("remote", w.request(w.site_a, w.id["child"], "remote"))
        .await;
    assert_eq!(st, StatusCode::CREATED, "{j}");
    let p2 = j["items"][0]["id"].as_str().unwrap().to_string();
    let provider: Uuid = j["items"][0]["provider_id"]
        .as_str()
        .unwrap()
        .parse()
        .unwrap();
    let pairs = || async {
        w.db.scalar(&format!(
            "SELECT count(*) FROM engagements WHERE tenant_id = '{}' AND beneficiary_id = '{}'",
            w.tenant.0, w.id["child"]
        ))
        .await
    };
    let left = w.remaining(provider).await;
    let (st, j) = w.agree("remote", &p2).await;
    assert_eq!(
        (st, j["code"].clone(), j["params"].clone()),
        (
            StatusCode::CONFLICT,
            json!("matching.already_held"),
            json!({ "side": "beneficiary" })
        ),
        "a pupil matched out of the caller's sight was matched again: {j}"
    );
    assert_eq!((pairs().await, w.remaining(provider).await), (1, left));
    assert_eq!(w.remaining(north).await, 1);
}

/// A module acts as a declared principal only (`Manifest::principal_ctx`): the context the manifest builds is the
/// kernel's own for that principal (same actor, so the same `system_<id>` role and Cedar rights), and an id the pack
/// does not declare gets none.
#[test]
fn a_module_acts_only_as_a_declared_principal() {
    let m = manifest::tutoring();
    let tenant = kernel_api::TenantId(uuid::Uuid::from_u128(7));
    assert!(
        !m.automations.principals.is_empty(),
        "the pack declares principals"
    );
    for p in &m.automations.principals {
        let ctx = m
            .principal_ctx(tenant, &p.id)
            .expect("a declared principal");
        assert_eq!(
            ctx,
            kernel::automations::principal_ctx(tenant, &p.id),
            "the manifest's context for {} is the kernel's",
            p.id
        );
    }
    for undeclared in ["", "flow", "system_flow", "matching_x", "timer"] {
        assert_eq!(
            m.principal_ctx(tenant, undeclared),
            None,
            "an undeclared principal {undeclared:?} gets a context"
        );
    }
}

impl W {
    /// A person record of `actor` (in the other tenant when `other`), linked as seed data: a party's person
    /// record need not be a member here (the other tenant's is not).
    async fn person(
        &self,
        other: bool,
        actor: Uuid,
        kind: &str,
        gender: J,
        level: J,
        levels: J,
    ) -> String {
        let (who, site, t) = if other {
            ("other", self.other_site, self.other_tenant)
        } else {
            ("manager", self.site_a, self.tenant)
        };
        let body = json!({ "site_id": site, "first_name": "Probe", "last_name": "Person", "kind": kind,
            "gender": gender, "level_id": level, "level_ids": levels });
        let id = self.create(who, "individual", body).await;
        self.db
            .exec(&format!(
                "UPDATE individuals SET actor_id = '{actor}' WHERE tenant_id = '{}' AND id = '{id}'",
                t.0
            ))
            .await;
        id
    }
    async fn proposed(&self, who: &str, beneficiary: Uuid) -> Vec<String> {
        self.proposed_in(who, beneficiary, "in_person").await
    }
    async fn proposed_in(&self, who: &str, beneficiary: Uuid, mode: &str) -> Vec<String> {
        let (st, j) = self
            .propose(who, self.request(self.site_a, beneficiary, mode))
            .await;
        assert_eq!(st, StatusCode::CREATED, "{j}");
        let text = j.to_string();
        for leak in ["gender", "\"male\"", "level_id", "incompatible"] {
            assert!(!text.contains(leak), "a proposal answer names {leak}: {j}");
        }
        parties(&j, "items", "provider_id")
    }
}

/// The people of the active and profile rules: three providers (complete and active, complete and suspended,
/// active with no programme) and two beneficiaries (active, archived).
async fn active_and_profile_people(w: &W) -> [Uuid; 9] {
    let level = w
        .create(
            "manager",
            "ref_item",
            json!({ "kind": "level", "code": "L1", "label": "Level 1" }),
        )
        .await;
    let subject = w
        .create(
            "manager",
            "ref_item",
            json!({ "kind": "subject", "code": "maths", "label": "Maths" }),
        )
        .await;
    let programme = w
        .create("manager", "programme", json!({ "label": "Saturday club" }))
        .await;
    // One person record for an actor: complete or not, then its status.
    let person = async |actor: Uuid, kind: &str, complete: bool, status: &str| {
        let mut body = json!({ "site_id": w.site_a, "first_name": "Probe", "last_name": "Person", "kind": kind,
                               "gender": "female", "subject_ids": [subject] });
        if kind == "tutor" {
            if complete {
                body["programme_ids"] = json!([programme]);
            }
            body["level_ids"] = json!([level]);
        } else {
            body["level_id"] = json!(level);
        }
        let id = w.create("manager", "individual", body).await;
        w.db.exec(&format!(
            "UPDATE individuals SET actor_id = '{actor}', status = '{status}' WHERE tenant_id = '{}' AND id = '{id}'",
            w.tenant.0
        ))
        .await;
    };
    let (full, suspended, partial, again, parent_out, parent_in) = (
        w.provider(w.site_a, 3, 3, 840, 1080).await,
        w.provider(w.site_a, 3, 3, 840, 1080).await,
        w.provider(w.site_a, 3, 3, 840, 1080).await,
        w.provider(w.site_a, 3, 3, 840, 1080).await,
        w.provider(w.site_a, 3, 3, 840, 1080).await,
        w.provider(w.site_a, 3, 3, 840, 1080).await,
    );
    person(full, "tutor", true, "active").await;
    person(suspended, "tutor", true, "suspended").await;
    person(partial, "tutor", false, "active").await;
    // An actor with an archived record and an active one (a tutor who came back): active.
    person(again, "tutor", true, "archived").await;
    person(again, "tutor", true, "active").await;
    // A tutor who is also a parent (ADR 022): an active guardian record beside a suspended tutor record, and beside a
    // complete active one.
    person(parent_out, "tutor", true, "suspended").await;
    person(parent_out, "guardian", false, "active").await;
    person(parent_in, "tutor", true, "active").await;
    person(parent_in, "guardian", false, "active").await;
    let (pupil, away, carer) = (w.id["child"], w.id["child_2"], w.id["child_3"]);
    person(pupil, "learner", true, "active").await;
    person(away, "learner", true, "archived").await;
    // An archived pupil whose actor is an active guardian.
    person(carer, "learner", true, "archived").await;
    person(carer, "guardian", false, "active").await;
    [
        full, suspended, partial, pupil, away, again, parent_out, parent_in, carer,
    ]
}

/// RULE-CORE2-004 and RULE-CORE2-005: with the active rule on, a person who is not active is never paired; with the
/// profile rule on, a provider needs names, gender, a programme, a subject and a level. Each is a setting.
#[tokio::test]
async fn pairs_follow_the_active_and_profile_rules() {
    let Some(w) = world().await else { return };
    let [
        full,
        suspended,
        partial,
        pupil,
        away,
        again,
        parent_out,
        parent_in,
        carer,
    ] = active_and_profile_people(&w).await;
    let sorted = |mut v: Vec<String>| {
        v.sort();
        v
    };
    let ids = |v: &[Uuid]| sorted(v.iter().map(Uuid::to_string).collect());
    // The agency's admin (boui/admin-manager): a plain coordinator may not change agency settings (rev8 #783).
    let admin = Uuid::new_v4();
    w.db.bootstrap_admin(w.tenant, ActorId(admin), w.net, &[w.net])
        .await;
    let set = |key: &'static str, on: bool| {
        let w = &w;
        async move {
            w.s.kernel
                .set_tenant_setting(&RequestCtx::user(w.tenant, ActorId(admin)), key, json!(on))
                .await
                .unwrap();
        }
    };
    // Six providers can fit at once, one more than the default list holds.
    w.s.kernel
        .set_tenant_setting(
            &RequestCtx::user(w.tenant, ActorId(admin)),
            "matching.proposals_max",
            json!(10),
        )
        .await
        .unwrap();
    set("matching.rule.active", true).await;
    // The active rule is of `any`: one active record is enough (an archived one beside it vetoes nothing).
    let offered = w.proposed("manager", pupil).await;
    assert!(
        offered.contains(&again.to_string()),
        "AN ARCHIVED RECORD KEEPS AN ACTIVE PERSON OUT: {offered:?}"
    );
    assert!(
        !offered.contains(&suspended.to_string()),
        "THE ACTIVE RULE KEPT NO ONE OUT: a suspended provider offered: {offered:?}"
    );
    assert!(
        !offered.contains(&parent_out.to_string()),
        "A SUSPENDED PROVIDER WHO IS ALSO A PARENT IS OFFERED: {offered:?}"
    );
    assert_eq!(
        sorted(offered),
        ids(&[full, partial, again, parent_in]),
        "the active rule on"
    );
    assert_eq!(
        w.proposed("manager", away).await,
        Vec::<String>::new(),
        "an archived beneficiary was offered providers"
    );
    assert_eq!(
        w.proposed("manager", carer).await,
        Vec::<String>::new(),
        "AN ARCHIVED PUPIL WHO IS ALSO A GUARDIAN IS OFFERED PROVIDERS"
    );
    set("matching.rule.profile", true).await;
    let offered = sorted(w.proposed("manager", pupil).await);
    assert!(
        offered.contains(&parent_in.to_string()),
        "A COMPLETE PROVIDER WHO IS ALSO A PARENT IS KEPT OUT: {offered:?}"
    );
    assert_eq!(
        offered,
        ids(&[full, again, parent_in]),
        "THE PROFILE RULE KEPT NO ONE OUT: a provider with no programme offered"
    );
    set("matching.rule.active", false).await;
    assert_eq!(
        sorted(w.proposed("manager", pupil).await),
        ids(&[full, suspended, again, parent_out, parent_in]),
        "the active rule off"
    );
    set("matching.rule.profile", false).await;
    assert_eq!(
        sorted(w.proposed("manager", pupil).await),
        ids(&[full, suspended, partial, again, parent_out, parent_in]),
        "both rules off"
    );
}

/// RULE-CORE2-004 and RULE-CORE2-005, the defaults: the active rule on (no agency has to turn it on), the profile
/// rule off (older records lack a complete profile).
#[tokio::test]
async fn the_active_rule_is_on_by_default_and_the_profile_rule_off() {
    let Some(w) = world().await else { return };
    let [
        full,
        suspended,
        partial,
        pupil,
        _away,
        again,
        parent_out,
        parent_in,
        _carer,
    ] = active_and_profile_people(&w).await;
    let sorted = |mut v: Vec<String>| {
        v.sort();
        v
    };
    let ids = |v: &[Uuid]| sorted(v.iter().map(Uuid::to_string).collect());
    // Six candidates against the default of 5 proposals: which one is left out would change from run to run
    // (rev8 #777). Only the number of proposals is raised; the two rules keep their defaults.
    let admin = Uuid::new_v4();
    w.db.bootstrap_admin(w.tenant, ActorId(admin), w.net, &[w.net])
        .await;
    w.s.kernel
        .set_tenant_setting(
            &RequestCtx::user(w.tenant, ActorId(admin)),
            "matching.proposals_max",
            json!(10),
        )
        .await
        .unwrap();
    let offered = sorted(w.proposed("manager", pupil).await);
    assert!(
        !offered.contains(&suspended.to_string()),
        "BY DEFAULT A SUSPENDED PROVIDER IS OFFERED: {offered:?}"
    );
    assert!(
        offered.contains(&partial.to_string()),
        "BY DEFAULT A PROVIDER WITH AN INCOMPLETE PROFILE IS KEPT OUT: {offered:?}"
    );
    assert!(
        !offered.contains(&parent_out.to_string()),
        "BY DEFAULT A SUSPENDED PROVIDER WHO IS ALSO A PARENT IS OFFERED: {offered:?}"
    );
    assert_eq!(
        offered,
        ids(&[full, partial, again, parent_in]),
        "by default"
    );
}

/// k-match-compatibility: a male provider only for a male beneficiary (no recorded gender counts as not male), and
/// a provider who lists levels only for a beneficiary at one of them (one with no level only to a provider who lists
/// none). The persons are read as the matching principal, so a caller who cannot see gender gets the same list as
/// a manager; another tenant's person with the same actor is never read; each rule is a setting; an accept checks
/// the pair again.
#[tokio::test]
async fn pairs_follow_the_gender_and_level_rules() {
    let Some(w) = world().await else { return };
    let (l1, l2) = (
        w.create(
            "manager",
            "ref_item",
            json!({ "kind": "level", "code": "L1", "label": "Level 1" }),
        )
        .await,
        w.create(
            "manager",
            "ref_item",
            json!({ "kind": "level", "code": "L2", "label": "Level 2" }),
        )
        .await,
    );
    let (male, female, unknown, leveled) = (
        w.provider(w.site_a, 3, 3, 840, 1080).await,
        w.provider(w.site_a, 3, 3, 840, 1080).await,
        w.provider(w.site_a, 3, 3, 840, 1080).await,
        w.provider(w.site_a, 3, 3, 840, 1080).await,
    );
    // `unknown` has no person record at all: it reads as one record of nulls, so it fits every rule here.
    let (girl, boy, blank) = (w.id["child"], w.id["child_2"], w.id["child_3"]);
    let n = J::Null;
    for (other, actor, kind, gender, level, levels) in [
        (false, male, "tutor", json!("male"), n.clone(), n.clone()),
        (
            false,
            female,
            "tutor",
            json!("female"),
            n.clone(),
            n.clone(),
        ),
        (
            false,
            leveled,
            "tutor",
            json!("female"),
            n.clone(),
            json!([l1]),
        ),
        (
            false,
            girl,
            "learner",
            json!("female"),
            json!(l2),
            n.clone(),
        ),
        (false, boy, "learner", json!("male"), json!(l1), n.clone()),
        (false, blank, "learner", n.clone(), n.clone(), n.clone()),
        // Another tenant's person with the male provider's actor, recorded female: never read here.
        (true, male, "tutor", json!("female"), n.clone(), n.clone()),
    ] {
        w.person(other, actor, kind, gender, level, levels).await;
    }
    let sorted = |mut v: Vec<String>| {
        v.sort();
        v
    };
    let ids = |v: &[Uuid]| sorted(v.iter().map(Uuid::to_string).collect());
    let girl_fits = ids(&[female, unknown]);
    let for_girl = sorted(w.proposed("manager", girl).await);
    // The persons are read (as the principal): a provider who lists only another level is kept out.
    assert!(
        !for_girl.contains(&leveled.to_string()),
        "the persons were not read: a provider of another level offered"
    );
    assert_eq!(for_girl, girl_fits, "a girl at level 2");
    assert_eq!(
        sorted(w.proposed("manager", boy).await),
        ids(&[male, female, unknown, leveled]),
        "a boy at level 1"
    );
    assert_eq!(
        sorted(w.proposed("manager", blank).await),
        ids(&[female, unknown]),
        "no gender, no level"
    );
    // A caller who may not read gender (a remote coordinator: no view_internal on persons) gets the manager's list.
    let remote = sorted(w.proposed_in("remote", girl, "remote").await);
    let manager = sorted(w.proposed_in("manager", girl, "remote").await);
    assert_eq!(
        (&remote, &remote),
        (&manager, &girl_fits),
        "a caller without view_internal"
    );

    // Each rule is a setting: off, it keeps no one out.
    let admin = Uuid::new_v4();
    w.db.bootstrap_admin(w.tenant, ActorId(admin), w.net, &[w.net])
        .await;
    let set = |key: &'static str, on: bool| {
        let w = &w;
        async move {
            w.s.kernel
                .set_tenant_setting(&RequestCtx::user(w.tenant, ActorId(admin)), key, json!(on))
                .await
                .unwrap();
        }
    };
    set("matching.rule.gender", false).await;
    assert_eq!(
        sorted(w.proposed("manager", girl).await),
        ids(&[male, female, unknown]),
        "the gender rule off"
    );
    set("matching.rule.level", false).await;
    assert_eq!(
        sorted(w.proposed("manager", girl).await),
        ids(&[male, female, unknown, leveled]),
        "both rules off"
    );

    // An accept checks the pair again: a proposal made while the rule was off is refused once it is on.
    let (st, j) = w
        .propose("manager", w.request(w.site_a, girl, "in_person"))
        .await;
    assert_eq!(st, StatusCode::CREATED, "{j}");
    let offer = j["items"]
        .as_array()
        .unwrap()
        .iter()
        .find(|p| p["provider_id"] == json!(male.to_string()))
        .map(|p| p["id"].as_str().unwrap().to_string())
        .expect("the male provider proposed with the rule off");
    set("matching.rule.gender", true).await;
    let (st, j) = w.agree("manager", &offer).await;
    assert_eq!(
        (st, &j["code"]),
        (StatusCode::CONFLICT, &json!("matching.incompatible")),
        "an accept that breaks the gender rule: {j}"
    );
    assert!(
        !j.to_string().contains("gender"),
        "the refusal names the rule: {j}"
    );
    assert_eq!(
        (w.pairs_of(male).await, w.remaining(male).await),
        (0, 3),
        "a refused accept wrote something"
    );
    // The same accept of a pair that fits goes through.
    let fine = j_offer(&w, girl, female).await;
    let (st, j) = w.agree("manager", &fine).await;
    assert_eq!(st, StatusCode::OK, "{j}");

    // A party with two person records (one actor, two persons): every record must fit, whatever the row order.
    // The second record sorts last by id, so a read that judged only the first one found would keep her.
    let second = w
        .person(false, female, "tutor", json!("male"), n.clone(), n.clone())
        .await;
    w.db.exec(&format!(
        "UPDATE individuals SET id = 'ffffffff-ffff-4fff-bfff-ffffffffffff' WHERE id = '{second}'"
    ))
    .await;
    assert_eq!(
        sorted(w.proposed("manager", girl).await),
        ids(&[unknown, leveled]),
        "a party with two person records, one of them unfit"
    );
}

/// A proposal of `beneficiary` with `provider`, made by the manager (the provider named in the form).
async fn j_offer(w: &W, beneficiary: Uuid, provider: Uuid) -> String {
    let mut body = w.request(w.site_a, beneficiary, "in_person");
    body["matcher"] = json!(MATCHER);
    body["provider_id"] = json!(provider);
    let (st, j) = w
        .call("POST", "/v1/matching/proposals", "manager", Some(body))
        .await;
    assert_eq!(st, StatusCode::CREATED, "{j}");
    j["items"][0]["id"].as_str().unwrap().to_string()
}

/// The candidates for `beneficiary` as `who` reads them (`/v1/matching/candidates`, which writes nothing), sorted.
async fn candidates_for(w: &W, who: &str, beneficiary: Uuid) -> Vec<String> {
    let mut body = w.request(w.site_a, beneficiary, "in_person");
    body["matcher"] = json!(MATCHER);
    let (st, j) = w
        .call("POST", "/v1/matching/candidates", who, Some(body))
        .await;
    assert_eq!(st, StatusCode::OK, "{j}");
    let mut c = parties(&j, "candidates", "party");
    c.sort();
    c
}

/// A pupil the caller cannot see is judged as one with no person record: the rules never tell its gender or level
/// to a caller who gets 404 on the record (review of k-match-compatibility 1b, MUST 1).
#[tokio::test]
async fn the_rules_tell_nothing_of_a_pupil_the_caller_cannot_see() {
    let Some(w) = world().await else { return };
    let l1 = w
        .create(
            "manager",
            "ref_item",
            json!({ "kind": "level", "code": "L1", "label": "Level 1" }),
        )
        .await;
    let (male, female, leveled) = (
        w.provider(w.site_a, 3, 3, 840, 1080).await,
        w.provider(w.site_a, 3, 3, 840, 1080).await,
        w.provider(w.site_a, 3, 3, 840, 1080).await,
    );
    let n = J::Null;
    w.person(false, male, "tutor", json!("male"), n.clone(), n.clone())
        .await;
    w.person(
        false,
        female,
        "tutor",
        json!("female"),
        n.clone(),
        n.clone(),
    )
    .await;
    w.person(
        false,
        leveled,
        "tutor",
        json!("female"),
        n.clone(),
        json!([l1]),
    )
    .await;
    // Two pupils of site B, which site A's coordinator does not see.
    let (girl, boy) = (Uuid::new_v4(), Uuid::new_v4());
    for (actor, gender) in [(girl, "female"), (boy, "male")] {
        let body = json!({ "site_id": w.site_b, "first_name": "Probe", "last_name": "Pupil", "kind": "learner",
            "gender": gender, "level_id": l1 });
        let id = w.create("manager", "individual", body).await;
        w.db.exec(&format!(
            "UPDATE individuals SET actor_id = '{actor}' WHERE tenant_id = '{}' AND id = '{id}'",
            w.tenant.0
        ))
        .await;
        let (st, _) = w
            .call(
                "GET",
                &format!("/v1/records/individual/{id}"),
                "coord_a",
                None,
            )
            .await;
        assert_eq!(
            st,
            StatusCode::NOT_FOUND,
            "the coordinator sees a site B pupil"
        );
    }
    let ids = |v: &[Uuid]| {
        let mut v: Vec<String> = v.iter().map(Uuid::to_string).collect();
        v.sort();
        v
    };
    assert_eq!(
        (
            candidates_for(&w, "manager", girl).await,
            candidates_for(&w, "manager", boy).await
        ),
        (ids(&[female, leveled]), ids(&[male, female, leveled])),
        "the manager, who sees both pupils"
    );
    assert_eq!(
        (
            candidates_for(&w, "coord_a", girl).await,
            candidates_for(&w, "coord_a", boy).await
        ),
        (ids(&[female]), ids(&[female])),
        "a pupil the caller cannot see is judged as unknown"
    );
}

/// A group is checked for every member, whatever their order, in the draft and in the confirm (review of
/// k-match-compatibility 1b, MUST 2).
#[tokio::test]
async fn a_group_follows_the_rules_for_every_member() {
    let Some(w) = world().await else { return };
    let (male, female) = (
        w.provider(w.site_a, 3, 3, 840, 1080).await,
        w.provider(w.site_a, 3, 3, 840, 1080).await,
    );
    let (girl, boy) = (w.id["child"], w.id["child_2"]);
    let n = J::Null;
    for (actor, kind, gender) in [
        (male, "tutor", "male"),
        (female, "tutor", "female"),
        (girl, "learner", "female"),
        (boy, "learner", "male"),
    ] {
        w.person(false, actor, kind, json!(gender), n.clone(), n.clone())
            .await;
    }
    let mut req = w.request(w.site_a, Uuid::nil(), "in_person");
    req.as_object_mut().unwrap().remove("beneficiary_id");
    req["service_type_id"] = json!(w.st_group);
    let call = |path: &'static str, members: [Uuid; 2], party: Option<Uuid>| {
        let (w, req) = (&w, req.clone());
        async move {
            let mut body = json!({ "matcher": MATCHER, "request": req, "members": members });
            if let Some(p) = party {
                body["party"] = json!(p);
            }
            w.call("POST", path, "manager", Some(body)).await
        }
    };
    for members in [[girl, boy], [boy, girl]] {
        let (st, j) = call("/v1/matching/group-drafts", members, None).await;
        assert_eq!(st, StatusCode::OK, "{j}");
        assert_eq!(
            parties(&j, "candidates", "party"),
            vec![female.to_string()],
            "a group draft, members in either order: {members:?}"
        );
        let (st, j) = call("/v1/matching/group-drafts/confirm", members, Some(male)).await;
        assert_eq!(
            (st, &j["code"]),
            (StatusCode::CONFLICT, &json!("matching.not_a_candidate")),
            "a group confirm that pairs a member against the rule: {members:?} {j}"
        );
    }
    assert_eq!(
        w.pairs_of(male).await,
        0,
        "a refused group confirm wrote a pair"
    );
    let (st, j) = call(
        "/v1/matching/group-drafts/confirm",
        [boy, girl],
        Some(female),
    )
    .await;
    assert_eq!(st, StatusCode::CREATED, "a group that fits: {j}");
}

/// The other direction (k-match-compatibility): pupils for a provider's slot, `of` that provider, follow the same
/// rules as providers for a pupil. A male provider gets only the boy; a female one both; a provider the caller cannot
/// see is judged as one with no person record, so the answer tells nothing of them; with the rule off, nobody is kept
/// out; without `of` the search pairs nobody and keeps everyone.
#[tokio::test]
async fn pupils_for_a_providers_slot_follow_the_rules() {
    let Some(w) = world().await else { return };
    let n = J::Null;
    let (male, female) = (
        w.provider(w.site_a, 3, 3, 840, 1080).await,
        w.provider(w.site_a, 3, 3, 840, 1080).await,
    );
    // A male provider of site B, whom site A's coordinator does not see.
    let hidden = w.provider(w.site_b, 3, 3, 840, 1080).await;
    for (actor, gender) in [(male, "male"), (female, "female")] {
        w.person(false, actor, "tutor", json!(gender), n.clone(), n.clone())
            .await;
    }
    let body = json!({ "site_id": w.site_b, "first_name": "Probe", "last_name": "Tutor", "kind": "tutor",
        "gender": "male" });
    let id = w.create("manager", "individual", body).await;
    w.db.exec(&format!(
        "UPDATE individuals SET actor_id = '{hidden}' WHERE tenant_id = '{}' AND id = '{id}'",
        w.tenant.0
    ))
    .await;
    let (girl, boy) = (w.id["child"], w.id["child_2"]);
    let ctx = RequestCtx::user(w.tenant, ActorId(w.id["manager"]));
    for (actor, gender) in [(girl, "female"), (boy, "male")] {
        w.person(false, actor, "learner", json!(gender), n.clone(), n.clone())
            .await;
        let win: Record = [
            ("site_id", Value::Uuid(w.site_a)),
            ("party_id", Value::Uuid(actor)),
            ("weekday", Value::Text("wed".into())),
            ("start_minute", Value::Int(840)),
            ("end_minute", Value::Int(1020)),
            ("valid_from", Value::Date("2026-09-01".parse().unwrap())),
        ]
        .into_iter()
        .map(|(a, b)| (a.to_string(), b))
        .collect();
        w.s.kernel
            .create(&ctx, "availabilities", win)
            .await
            .unwrap();
    }
    let pupils = |who: &'static str, of: Option<Uuid>| {
        let w = &w;
        async move {
            let mut body = json!({
                "matcher": MATCHER, "side": "beneficiary", "weekday": "wed",
                "start_minute": 900, "end_minute": 960, "starts_on": "2026-10-07",
            });
            if let Some(of) = of {
                body["of"] = json!(of);
            }
            let (st, j) = w
                .call("POST", "/v1/matching/counterparts", who, Some(body))
                .await;
            assert_eq!(st, StatusCode::OK, "{j}");
            for leak in ["gender", "\"male\"", "incompatible"] {
                assert!(
                    !j.to_string().contains(leak),
                    "counterparts name {leak}: {j}"
                );
            }
            let mut all = parties(&j, "unmatched", "party");
            all.extend(parties(&j, "matched", "party"));
            all.sort();
            all
        }
    };
    let ids = |v: &[Uuid]| {
        let mut v: Vec<String> = v.iter().map(Uuid::to_string).collect();
        v.sort();
        v
    };
    assert_eq!(
        pupils("coord_a", None).await,
        ids(&[girl, boy]),
        "without `of`, nobody is paired"
    );
    assert_eq!(
        pupils("coord_a", Some(female)).await,
        ids(&[girl, boy]),
        "pupils for a female provider"
    );
    assert_eq!(
        pupils("coord_a", Some(male)).await,
        ids(&[boy]),
        "pupils for a male provider"
    );
    assert_eq!(
        pupils("manager", Some(hidden)).await,
        ids(&[boy]),
        "the manager sees the site B provider"
    );
    assert_eq!(
        pupils("coord_a", Some(hidden)).await,
        ids(&[girl, boy]),
        "a provider the caller cannot see is judged as unknown"
    );
    let admin = Uuid::new_v4();
    w.db.bootstrap_admin(w.tenant, ActorId(admin), w.net, &[w.net])
        .await;
    w.s.kernel
        .set_tenant_setting(
            &RequestCtx::user(w.tenant, ActorId(admin)),
            "matching.rule.gender",
            json!(false),
        )
        .await
        .unwrap();
    assert_eq!(
        pupils("coord_a", Some(male)).await,
        ids(&[girl, boy]),
        "the gender rule off"
    );
    let (st, j) = w
        .call(
            "POST",
            "/v1/matching/counterparts",
            "coord_a",
            Some(json!({
                "matcher": MATCHER, "side": "beneficiary", "of": 7, "weekday": "wed",
                "start_minute": 900, "end_minute": 960, "starts_on": "2026-10-07",
            })),
        )
        .await;
    assert_eq!(
        st,
        StatusCode::UNPROCESSABLE_ENTITY,
        "an `of` that is not a uuid: {j}"
    );
}

/// k-match-compatibility, subjects (#75): a side's kinds are all its subjects' kinds together, and the beneficiary's
/// must all be among the provider's (both needs both; scientific takes scientific or both; literary, literary or
/// both). A subject with no kind on either side needs the same subject or a parent of one in the other. A
/// beneficiary with no subject fits nobody; a provider with none follows `provider_without_subject`. Off, the rule
/// keeps no one out; the subjects are read as the matching principal.
#[tokio::test]
async fn subjects_follow_the_kind_table() {
    let Some(w) = world().await else { return };
    let subject = async |code: &str, kinds: J, parent: J| {
        let body = json!({ "kind": "subject", "code": code, "label": code, "kinds": kinds, "parent_id": parent });
        w.create("manager", "ref_item", body).await
    };
    let maths = subject("maths", json!(["scientific"]), J::Null).await;
    let french = subject("french", json!(["literary"]), J::Null).await;
    let general = subject("general", json!(["scientific", "literary"]), J::Null).await;
    let algebra = subject("algebra", J::Null, json!(maths)).await;
    let poetry = subject("poetry", J::Null, J::Null).await;
    // No kind ticked: unknown, as no value.
    let drawing = subject("drawing", json!([]), J::Null).await;
    // Both with no kind, one under the other.
    let art = subject("art", J::Null, J::Null).await;
    let sculpture = subject("sculpture", J::Null, json!(art)).await;
    let with_subjects = async |actor: Uuid, kind: &str, subjects: J| {
        let body = json!({ "site_id": w.site_a, "first_name": "Probe", "last_name": "Person", "kind": kind,
                           "subject_ids": subjects });
        let id = w.create("manager", "individual", body).await;
        w.db.exec(&format!(
            "UPDATE individuals SET actor_id = '{actor}' WHERE tenant_id = '{}' AND id = '{id}'",
            w.tenant.0
        ))
        .await;
    };
    let mut p = BTreeMap::new();
    for (name, subjects) in [
        ("sci", json!([maths])),
        ("lit", json!([french])),
        ("both", json!([maths, french])),
        ("general", json!([general])),
        ("algebra", json!([algebra])),
        ("poetry", json!([poetry])),
        ("drawing", json!([drawing])),
        ("art", json!([art])),
        ("none", J::Null),
    ] {
        let id = w.provider(w.site_a, 3, 3, 840, 1080).await;
        with_subjects(id, "tutor", subjects).await;
        p.insert(name, id);
    }
    let (sci_pupil, both_pupil, no_subject) = (w.id["child"], w.id["child_2"], w.id["child_3"]);
    with_subjects(sci_pupil, "learner", json!([maths])).await;
    with_subjects(both_pupil, "learner", json!([maths, french])).await;
    with_subjects(no_subject, "learner", J::Null).await;
    let names = |ids: Vec<String>| -> Vec<&str> {
        let mut v: Vec<&str> = p
            .iter()
            .filter(|(_, id)| ids.contains(&id.to_string()))
            .map(|(n, _)| *n)
            .collect();
        v.sort();
        v
    };
    let admin = Uuid::new_v4();
    w.db.bootstrap_admin(w.tenant, ActorId(admin), w.net, &[w.net])
        .await;
    let set = async |key: &'static str, v: J| {
        let ctx = RequestCtx::user(w.tenant, ActorId(admin));
        w.s.kernel.set_tenant_setting(&ctx, key, v).await.unwrap();
    };
    set("matching.proposals_max", json!(10)).await;
    let all = vec![
        "algebra", "art", "both", "drawing", "general", "lit", "none", "poetry", "sci",
    ];
    assert_eq!(
        names(w.proposed("manager", sci_pupil).await),
        all,
        "the rule off by default"
    );
    set("matching.rule.subject", json!(true)).await;
    // The third pupil takes each subject in turn: one with no kind under a scientific one (its parent), one with no
    // kind and no parent, one with no kind ticked.
    let retake = async |subjects: J| {
        w.db.exec(&format!(
            "UPDATE individuals SET subject_ids = '{subjects}' WHERE tenant_id = '{}' AND actor_id = '{no_subject}'",
            w.tenant.0
        ))
        .await;
    };
    for (pupil, subjects, fits) in [
        ("sculpture", json!([sculpture]), vec!["art", "none"]),
        (
            "algebra",
            json!([algebra]),
            vec!["algebra", "both", "none", "sci"],
        ),
        ("poetry", json!([poetry]), vec!["none", "poetry"]),
        ("drawing", json!([drawing]), vec!["drawing", "none"]),
    ] {
        retake(subjects).await;
        let got = names(w.proposed("manager", no_subject).await);
        for name in p.keys() {
            assert_eq!(
                got.contains(name),
                fits.contains(name),
                "a pupil on {pupil} with the {name} provider: {got:?}"
            );
        }
    }
    retake(J::Null).await;
    // Each pupil against each provider, both kinds first: every cell names its own failure.
    for (pupil, id, fits) in [
        (
            "scientific and literary",
            both_pupil,
            vec!["algebra", "both", "general", "none"],
        ),
        (
            "scientific",
            sci_pupil,
            vec!["algebra", "both", "general", "none", "sci"],
        ),
        ("no-subject", no_subject, vec![]),
    ] {
        let got = names(w.proposed("manager", id).await);
        for name in p.keys() {
            assert_eq!(
                got.contains(name),
                fits.contains(name),
                "a {pupil} pupil with the {name} provider: {got:?}"
            );
        }
    }
    // The other way: pupils for a provider's slot (`of`), by the same table.
    let ctx = RequestCtx::user(w.tenant, ActorId(w.id["manager"]));
    for actor in [sci_pupil, both_pupil] {
        let win: Record = [
            ("site_id", Value::Uuid(w.site_a)),
            ("party_id", Value::Uuid(actor)),
            ("weekday", Value::Text("wed".into())),
            ("start_minute", Value::Int(840)),
            ("end_minute", Value::Int(1020)),
            ("valid_from", Value::Date("2026-09-01".parse().unwrap())),
        ]
        .into_iter()
        .map(|(a, b)| (a.to_string(), b))
        .collect();
        w.s.kernel
            .create(&ctx, "availabilities", win)
            .await
            .unwrap();
    }
    let pupils_of = async |provider: Uuid| {
        let body = json!({
            "matcher": MATCHER, "side": "beneficiary", "weekday": "wed",
            "start_minute": 900, "end_minute": 960, "starts_on": "2026-10-07", "of": provider,
        });
        let (st, j) = w
            .call("POST", "/v1/matching/counterparts", "manager", Some(body))
            .await;
        assert_eq!(st, StatusCode::OK, "{j}");
        let mut all = parties(&j, "unmatched", "party");
        all.extend(parties(&j, "matched", "party"));
        all
    };
    let of_both = pupils_of(p["both"]).await;
    let of_lit = pupils_of(p["lit"]).await;
    for (pupil, id) in [
        ("scientific", sci_pupil),
        ("scientific and literary", both_pupil),
    ] {
        assert!(
            of_both.contains(&id.to_string()),
            "the other way, a {pupil} pupil for the both provider: {of_both:?}"
        );
        assert!(
            !of_lit.contains(&id.to_string()),
            "the other way, a {pupil} pupil for the lit provider: {of_lit:?}"
        );
    }
    // A caller with less reach (a remote coordinator) gets the manager's list.
    assert_eq!(
        names(w.proposed_in("remote", sci_pupil, "remote").await),
        names(w.proposed_in("manager", sci_pupil, "remote").await),
        "a caller with less reach"
    );
    set("matching.provider_without_subject", json!("excluded")).await;
    assert_eq!(
        names(w.proposed("manager", sci_pupil).await),
        vec!["algebra", "both", "general", "sci"],
        "a provider with no subject, excluded"
    );
}

/// k-match-compatibility, items (review of #75 round 1): the candidates' subjects are read with them whenever a rule
/// is on (gender and level are by default), in parts of the filter's value cap (`records.filter_max_values`, 100), so
/// an agency whose providers name more subjects between them than one filter takes, or than one list returns, still
/// gets its proposals, with the subject rule off and on.
#[tokio::test]
async fn many_subjects_are_read_in_parts() {
    let Some(w) = world().await else { return };
    let admin = Uuid::new_v4();
    w.db.bootstrap_admin(w.tenant, ActorId(admin), w.net, &[w.net])
        .await;
    let set = async |key: &'static str, v: J| {
        let ctx = RequestCtx::user(w.tenant, ActorId(admin));
        w.s.kernel.set_tenant_setting(&ctx, key, v).await.unwrap();
    };
    set("matching.proposals_max", json!(20)).await;
    // 13 providers of 20 subjects each, 260 in all: more than one filter takes, and more than half a list.
    let (mut scientific, mut literary) = (vec![], vec![]);
    let mut first = None;
    for n in 0..13 {
        let kind = if n % 2 == 0 { "scientific" } else { "literary" };
        let mut subjects = vec![];
        for m in 0..20 {
            let code = format!("s{n}-{m}");
            let body = json!({ "kind": "subject", "code": code, "label": code, "kinds": [kind] });
            subjects.push(w.create("manager", "ref_item", body).await);
        }
        first.get_or_insert(subjects[0].clone());
        let id = w.provider(w.site_a, 3, 3, 840, 1080).await;
        let body = json!({ "site_id": w.site_a, "first_name": "Probe", "last_name": "Person", "kind": "tutor",
                           "subject_ids": subjects });
        let person = w.create("manager", "individual", body).await;
        w.db.exec(&format!(
            "UPDATE individuals SET actor_id = '{id}' WHERE tenant_id = '{}' AND id = '{person}'",
            w.tenant.0
        ))
        .await;
        if n % 2 == 0 {
            scientific.push(id)
        } else {
            literary.push(id)
        }
    }
    let pupil = w.id["child"];
    let body = json!({ "site_id": w.site_a, "first_name": "Probe", "last_name": "Pupil", "kind": "learner",
                       "subject_ids": [first.unwrap()] });
    let person = w.create("manager", "individual", body).await;
    w.db.exec(&format!(
        "UPDATE individuals SET actor_id = '{pupil}' WHERE tenant_id = '{}' AND id = '{person}'",
        w.tenant.0
    ))
    .await;
    let mine = |got: Vec<String>, of: &[Uuid]| -> usize {
        of.iter().filter(|id| got.contains(&id.to_string())).count()
    };
    let got = w.proposed("manager", pupil).await;
    assert_eq!(
        (mine(got.clone(), &scientific), mine(got, &literary)),
        (7, 6),
        "the rule off, every provider"
    );
    set("matching.rule.subject", json!(true)).await;
    let got = w.proposed("manager", pupil).await;
    assert_eq!(
        (mine(got.clone(), &scientific), mine(got, &literary)),
        (7, 0),
        "the rule on, the scientific ones only"
    );
}

/// k-match-compatibility, a pair made by hand (#172 b): an engagement written on the records edge follows the
/// same rules as a proposal, with the same refusal that names nobody. A pair already stored is not judged again
/// until a party changes (here the parties are not updatable; the change rule is a unit test of the module): it
/// stays readable and editable.
#[tokio::test]
async fn a_pair_made_by_hand_follows_the_rules() {
    let Some(w) = world().await else { return };
    let (male, female) = (
        w.provider(w.site_a, 3, 3, 840, 1080).await,
        w.provider(w.site_a, 3, 3, 840, 1080).await,
    );
    let girl = w.id["child"];
    let n = J::Null;
    for (actor, kind, gender) in [
        (male, "tutor", "male"),
        (female, "tutor", "female"),
        (girl, "learner", "female"),
    ] {
        w.person(false, actor, kind, json!(gender), n.clone(), n.clone())
            .await;
    }
    let pair = |provider: Uuid| {
        json!({ "site_id": w.site_a, "title": "Maths", "service_type_id": w.st, "delivery_mode": "in_person",
                "provider_id": provider, "beneficiary_id": girl, "starts_on": "2026-10-07" })
    };
    let refused = |st: StatusCode, j: &J, what: &str| {
        assert_eq!(
            (st, &j["code"], &j["params"]),
            (
                StatusCode::CONFLICT,
                &json!("matching.incompatible"),
                &json!({})
            ),
            "{what}: {j}"
        );
        assert!(
            !j.to_string().contains("gender"),
            "the refusal names the rule: {j}"
        );
    };
    let before = w.db.count(w.tenant, "engagements").await;
    let (st, j) = w
        .call(
            "POST",
            "/v1/records/engagement",
            "manager",
            Some(pair(male)),
        )
        .await;
    assert_ne!(st, StatusCode::CREATED, "an unchecked pair was made: {j}");
    refused(st, &j, "a pair made by hand that breaks the gender rule");
    assert_eq!(
        w.db.count(w.tenant, "engagements").await,
        before,
        "a refused pair was kept"
    );
    let fits = w.create("manager", "engagement", pair(female)).await;

    let patch = async |id: &str, fields: J| {
        let path = format!("/v1/records/engagement/{id}");
        let mut body = fields;
        body["version"] = w.get("manager", "engagement", id).await["version"].clone();
        w.call("PATCH", &path, "manager", Some(body)).await
    };
    assert_eq!(
        w.get("manager", "engagement", &fits).await["id"],
        json!(fits)
    );

    // Made while the rule was off: kept, readable and editable once it is on, until a party changes.
    let admin = Uuid::new_v4();
    w.db.bootstrap_admin(w.tenant, ActorId(admin), w.net, &[w.net])
        .await;
    let set = async |on: bool| {
        let ctx = RequestCtx::user(w.tenant, ActorId(admin));
        w.s.kernel
            .set_tenant_setting(&ctx, "matching.rule.gender", json!(on))
            .await
            .unwrap();
    };
    set(false).await;
    let old = w.create("manager", "engagement", pair(male)).await;
    set(true).await;
    assert_eq!(w.get("manager", "engagement", &old).await["id"], json!(old));
    let (st, j) = patch(&old, json!({ "title": "Maths, Tuesdays" })).await;
    assert_eq!(st, StatusCode::OK, "an existing pair's other fields: {j}");
}

/// A pair made by hand with a provider the writer does not see (another site's) gets one answer whatever that
/// person's gender, a tutor or a pupil: the rules judge them as unknown, and the kernel's own refusals answer first.
/// Judged as the matching principal before the record rules, a man answered 409 and a woman 403; a boy 409 and a
/// girl 422.
#[tokio::test]
async fn a_hidden_provider_by_hand_tells_nothing() {
    let Some(w) = world().await else { return };
    let n = J::Null;
    let girl = w.id["child"];
    w.person(
        false,
        girl,
        "learner",
        json!("female"),
        n.clone(),
        n.clone(),
    )
    .await;
    let pair = |provider: Uuid| {
        json!({ "site_id": w.site_a, "title": "Maths", "service_type_id": w.st, "delivery_mode": "in_person",
                "provider_id": provider, "beneficiary_id": girl, "starts_on": "2026-10-07" })
    };
    for kind in ["tutor", "learner"] {
        let mut out = vec![];
        for gender in ["male", "female"] {
            let hidden = w.provider(w.site_b, 3, 3, 840, 1080).await;
            let body = json!({ "site_id": w.site_b, "first_name": "Hidden", "last_name": "Person", "kind": kind,
                               "gender": gender });
            let id = w.create("manager", "individual", body).await;
            w.db.exec(&format!(
                "UPDATE individuals SET actor_id = '{hidden}' WHERE tenant_id = '{}' AND id = '{id}'",
                w.tenant.0
            ))
            .await;
            let (st, _) = w
                .call(
                    "GET",
                    &format!("/v1/records/individual/{id}"),
                    "coord_a",
                    None,
                )
                .await;
            assert_eq!(
                st,
                StatusCode::NOT_FOUND,
                "coord_a does not see the {gender} {kind}"
            );
            let (st, j) = w
                .call(
                    "POST",
                    "/v1/records/engagement",
                    "coord_a",
                    Some(pair(hidden)),
                )
                .await;
            out.push((st, j["code"].clone()));
        }
        assert_eq!(
            out[0], out[1],
            "a hidden {kind}'s gender shows in the answer"
        );
        assert_ne!(
            out[0].1,
            json!("matching.incompatible"),
            "a hidden {kind} judged as seen: {out:?}"
        );
    }
    // A boy the writer sees, sent as the provider: the kernel's own refusal answers before the rules do.
    let boy = Uuid::new_v4();
    w.person(false, boy, "learner", json!("male"), n.clone(), n.clone())
        .await;
    let (st, j) = w
        .call("POST", "/v1/records/engagement", "coord_a", Some(pair(boy)))
        .await;
    assert_eq!(
        (st, j["code"].clone()),
        (
            StatusCode::UNPROCESSABLE_ENTITY,
            json!("engagement.provider_not_eligible")
        ),
        "the write check answered before the record rules: {j}"
    );
}
