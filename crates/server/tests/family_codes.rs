//! Family codes (f-family-code, kernel `identity::family`) over HTTP on the tutoring pack: a coordinator gets a 6-digit
//! code for a learner of their site and hands it to the family; a parent uses it with their own parent membership and
//! the learner becomes their child. A code is answered once, never written to the trail or the outbox, used once,
//! replaced by a newer one and dead past its expiry; each guardian has a few tries an hour over all their guardian memberships, the refused ones
//! too.
#![cfg(feature = "testkit")]

use std::sync::Arc;

use adapter_channels::CaptureChannels;
use axum::body::Body;
use axum::http::{Request, StatusCode};
use http_body_util::BodyExt;
use kernel::SystemClock;
use kernel::testkit::TestDb;
use kernel_api::{ActorId, Clock, PortError, RequestCtx, TenantId, Uuid};
use serde_json::{Value as J, json};
use server::{AppState, DevAuth, Shared, app};
use tower::ServiceExt;

struct W {
    s: Shared,
    db: TestDb,
    tenant: TenantId,
    parent: Uuid,
    /// The parent's membership at site A; another parent's; a tutor's (no guardian authority).
    pm: Uuid,
    pm2: Uuid,
    tm: Uuid,
    /// The same parent's guardian membership at site B.
    pm3: Uuid,
    ptok: String,
    p2tok: String,
    ttok: String,
    /// Coordinators of site A and of site B, and a manager of the network.
    ctok: String,
    cbtok: String,
    mtok: String,
    /// A learner of site A, linked to their person (a learner membership there), and one not linked yet.
    learner: Uuid,
    person: Uuid,
    unlinked: Uuid,
    /// The manager, and the two sites.
    manager: Uuid,
    site_a: Uuid,
    site_b: Uuid,
}

/// The deployment's family code key in these tests (32 bytes, base64).
const KEY: &str = "AAECAwQFBgcICQoLDA0ODxAREhMUFRYXGBkaGxwdHh8=";

async fn world() -> Option<W> {
    let man = manifest::tutoring();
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
    let [parent, parent2, tutor, coord, coord_b, manager, person] =
        [(); 7].map(|()| Uuid::new_v4());
    let [pm, pm2, tm, pm3] = [(); 4].map(|()| Uuid::now_v7());
    let t = tenant.0;
    let m = |id: Uuid, who: Uuid, unit: Uuid, role: &str, scope: &str| {
        format!("('{t}', '{id}', '{who}', '{unit}', '{role}', '[{scope}]')")
    };
    let rows = [
        m(pm, parent, site_a, "parent", ""),
        m(pm2, parent2, site_a, "parent", ""),
        m(pm3, parent, site_b, "parent", ""),
        m(tm, tutor, site_a, "tutor", ""),
        m(
            Uuid::now_v7(),
            coord,
            site_a,
            "coordinator",
            &format!("\"{site_a}\""),
        ),
        m(
            Uuid::now_v7(),
            coord_b,
            site_b,
            "coordinator",
            &format!("\"{site_b}\""),
        ),
        m(
            Uuid::now_v7(),
            manager,
            net,
            "manager",
            &format!("\"{net}\""),
        ),
        m(Uuid::now_v7(), person, site_a, "learner", ""),
    ];
    db.exec(&format!(
        "INSERT INTO memberships (tenant_id, id, actor_id, org_unit_id, role, scope) VALUES {}",
        rows.join(", ")
    ))
    .await;
    let clock: Arc<dyn Clock> = Arc::new(SystemClock);
    let kernel = Arc::new(
        server::edge::widest_rates(man).into_iter().fold(
            db.kernel(clock.clone())
                .with_manifest(man)
                .with_family_code_key(KEY)
                .unwrap(),
            |k, (key, v)| k.with_platform_setting(key, v).unwrap(),
        ),
    );
    let s = Arc::new(AppState {
        kernel,
        channels: Arc::new(CaptureChannels::new()),
        clock: clock.clone(),
        manifest: man,
        occurrence_blueprint: Arc::new(man.blueprint("occurrence").cloned().unwrap()),
        auth: DevAuth::generate().into(),
        edge: Default::default(),
        test_clock: Arc::new(testkit::ControlledClock::new(clock)),
    });
    let tok = |a: Uuid| s.auth.issue(tenant, ActorId(a), 3600).unwrap();
    let (ptok, p2tok, ttok, ctok, cbtok, mtok) = (
        tok(parent),
        tok(parent2),
        tok(tutor),
        tok(coord),
        tok(coord_b),
        tok(manager),
    );
    let mut w = W {
        s,
        db,
        tenant,
        parent,
        pm,
        pm2,
        tm,
        pm3,
        ptok,
        p2tok,
        ttok,
        ctok,
        cbtok,
        mtok,
        learner: Uuid::nil(),
        person,
        unlinked: Uuid::nil(),
        manager,
        site_a,
        site_b,
    };
    for linked in [true, false] {
        let body = json!({ "site_id": site_a, "first_name": "Lea", "last_name": "Martin", "kind": "learner" });
        let (st, j) = w
            .send("POST", "/v1/records/individual", &w.mtok, body)
            .await;
        assert_eq!(st, StatusCode::CREATED, "the manager adds a learner: {j}");
        let id = j["id"].as_str().unwrap().parse().unwrap();
        if linked {
            // Linked to their person the way staff link one (fixture: the pack's own linking is not under test).
            w.db.exec(&format!(
                "UPDATE individuals SET actor_id = '{person}' WHERE tenant_id = '{t}' AND id = '{id}'"
            ))
            .await;
            w.learner = id;
        } else {
            w.unlinked = id;
        }
    }
    Some(w)
}

impl W {
    async fn send(&self, method: &str, uri: &str, tok: &str, body: J) -> (StatusCode, J) {
        let req = Request::builder()
            .method(method)
            .uri(uri)
            .header("authorization", format!("Bearer {tok}"))
            .header("content-type", "application/json")
            .body(Body::from(body.to_string()))
            .unwrap();
        let resp = app(self.s.clone()).oneshot(req).await.unwrap();
        let st = resp.status();
        let bytes = resp.into_body().collect().await.unwrap().to_bytes();
        (st, serde_json::from_slice(&bytes).unwrap_or(J::Null))
    }
    async fn issue(&self, tok: &str, record: Uuid) -> (StatusCode, J) {
        let uri = format!("/v1/records/individual/{record}/family-code");
        self.send("POST", &uri, tok, json!({})).await
    }
    async fn code(&self) -> String {
        let (st, j) = self.issue(&self.ctok, self.learner).await;
        assert_eq!(st, StatusCode::OK, "the coordinator gets a code: {j}");
        j["code"].as_str().unwrap().to_string()
    }
    async fn use_code(&self, tok: &str, membership: Uuid, code: &str) -> (StatusCode, J) {
        let body = json!({ "membership_id": membership, "code": code });
        self.send("POST", "/v1/family-codes/use", tok, body).await
    }
    async fn one(&self, sql: &str) -> i64 {
        self.db.scalar(sql).await
    }
    async fn listed(&self, membership: Uuid) -> i64 {
        self.one(&format!(
            "SELECT jsonb_array_length(children)::int8 FROM memberships WHERE tenant_id = '{}' AND id = '{membership}'",
            self.tenant.0
        ))
        .await
    }
}

fn code_of(j: &J) -> Option<&str> {
    j["code"].as_str()
}

#[tokio::test]
async fn a_coordinator_hands_a_code_and_a_parent_uses_it_once() {
    let Some(w) = world().await else {
        return;
    };
    let (st, j) = w.issue(&w.ctok, w.learner).await;
    assert_eq!(
        st,
        StatusCode::OK,
        "a coordinator of the learner's site gets a code: {j}"
    );
    let code = code_of(&j).unwrap().to_string();
    assert!(
        code.len() == 6 && code.bytes().all(|b| b.is_ascii_digit()),
        "six digits: {code}"
    );
    assert_eq!(
        j["person"].as_str(),
        Some(w.person.to_string().as_str()),
        "the code is for the learner's person"
    );
    let t = w.tenant.0;
    // The code itself is kept nowhere: not in its row, not in the trail, not in the outbox (`deliveries`).
    for (table, col) in [
        ("family_codes", "code_hash"),
        ("trail", "inputs::text"),
        ("deliveries", "params::text"),
    ] {
        assert_eq!(
            w.one(&format!(
                "SELECT count(*) FROM {table} WHERE tenant_id = '{t}' AND {col} LIKE '%{code}%'"
            ))
            .await,
            0,
            "the plain code is not in {table}"
        );
    }
    // Nor its plain hash: the kept form is keyed (`AP_FAMILY_CODE_KEY`), so a dump does not give the code back.
    assert_eq!(
        w.one(&format!(
            "SELECT count(*) FROM family_codes WHERE tenant_id = '{t}' AND code_hash IN (\
             encode(sha256(convert_to('family_code', 'UTF8') || decode('00', 'hex') || convert_to('{code}', 'UTF8') || decode('00', 'hex')), 'hex'), \
             encode(sha256(convert_to('{code}', 'UTF8')), 'hex'))"
        ))
        .await,
        0,
        "the kept form of a family code is keyed, not a plain hash"
    );
    // And keyed with the deployment's key: the kept form is the HMAC of the code under KEY, nothing else.
    let kept = {
        use base64::Engine as _;
        use hmac::{Hmac, Mac};
        let key = base64::engine::general_purpose::STANDARD
            .decode(KEY)
            .unwrap();
        let mut mac = <Hmac<sha2::Sha256> as Mac>::new_from_slice(&key).unwrap();
        mac.update(b"family_code\0");
        mac.update(code.as_bytes());
        mac.finalize()
            .into_bytes()
            .iter()
            .map(|b| format!("{b:02x}"))
            .collect::<String>()
    };
    assert_eq!(
        w.one(&format!(
            "SELECT count(*) FROM family_codes WHERE tenant_id = '{t}' AND code_hash = '{kept}'"
        ))
        .await,
        1,
        "the kept form of a family code is the HMAC under the deployment's key"
    );
    // One key per process: the same key again is taken, another is refused (codes kept under the first would no
    // longer be found).
    let clock: Arc<dyn Clock> = Arc::new(SystemClock);
    assert!(w.db.kernel(clock.clone()).with_family_code_key(KEY).is_ok());
    let other =
        w.db.kernel(clock)
            .with_family_code_key("HyAhIiMkJSYnKCkqKywtLi8wMTIzNDU2Nzg5Ojs8PT4=")
            .map(|_| ())
            .unwrap_err();
    assert!(
        format!("{other:?}").contains("another key is already set"),
        "a second, other key is refused: {other:?}"
    );
    // The parent uses it: the learner is their child, and they read them.
    let (st, j) = w.use_code(&w.ptok, w.pm, &code).await;
    assert_eq!(st, StatusCode::OK, "the parent uses the code: {j}");
    assert_eq!(j["child"].as_str(), Some(w.person.to_string().as_str()));
    assert_eq!(
        w.listed(w.pm).await,
        1,
        "the parent's membership lists the child"
    );
    let (st, j) = w
        .send(
            "GET",
            &format!("/v1/records/individual/{}", w.learner),
            &w.ptok,
            J::Null,
        )
        .await;
    assert_eq!(st, StatusCode::OK, "the parent reads their child: {j}");
    let trail = w.db.trail(w.tenant, w.pm).await;
    assert!(
        trail.iter().any(|e| e.0 == "update" && e.1 == w.parent),
        "the link is trailed as the parent's: {trail:?}"
    );
    // Used once: another parent with the same code gets nothing.
    let (st, j) = w.use_code(&w.p2tok, w.pm2, &code).await;
    assert_eq!(
        (st, j["code"].as_str()),
        (
            StatusCode::UNPROCESSABLE_ENTITY,
            Some("identity.code_invalid")
        ),
        "a used family code links no one else: {j}"
    );
    assert_eq!(w.listed(w.pm2).await, 0);
}

#[tokio::test]
async fn a_family_code_comes_only_from_who_may_edit_the_person() {
    let Some(w) = world().await else {
        return;
    };
    for (who, tok) in [
        ("a coordinator of another site", &w.cbtok),
        ("a tutor", &w.ttok),
        ("a parent", &w.ptok),
    ] {
        let (st, j) = w.issue(tok, w.learner).await;
        assert_eq!(
            st,
            StatusCode::NOT_FOUND,
            "{who} who may not edit the learner gets no family code: {j}"
        );
    }
    // Only for a person: staff link the record first, under the pack's rules.
    let (st, j) = w.issue(&w.ctok, w.unlinked).await;
    assert_eq!(
        (st, j["code"].as_str()),
        (StatusCode::CONFLICT, Some("identity.family_code_no_person")),
        "no family code for a record that names no person: {j}"
    );
    // Only for a table guardians read.
    let (st, j) = w
        .send(
            "POST",
            &format!("/v1/records/site_profile/{}/family-code", Uuid::new_v4()),
            &w.mtok,
            json!({}),
        )
        .await;
    assert_eq!(
        (st, j["code"].as_str()),
        (
            StatusCode::UNPROCESSABLE_ENTITY,
            Some("identity.family_code_entity")
        ),
        "no family code for a table guardians do not read: {j}"
    );
    assert_eq!(
        w.one(&format!(
            "SELECT count(*) FROM family_codes WHERE tenant_id = '{}'",
            w.tenant.0
        ))
        .await,
        0,
        "no refused issue leaves a code"
    );
    // A new code replaces the open one.
    let first = w.code().await;
    let second = w.code().await;
    if first != second {
        let (st, j) = w.use_code(&w.ptok, w.pm, &first).await;
        assert_eq!(
            (st, j["code"].as_str()),
            (
                StatusCode::UNPROCESSABLE_ENTITY,
                Some("identity.code_invalid")
            ),
            "a newer family code closes the open one: {j}"
        );
    }
    let (st, j) = w.use_code(&w.ptok, w.pm, &second).await;
    assert_eq!(st, StatusCode::OK, "the newest code works: {j}");
}

#[tokio::test]
async fn a_family_code_is_used_only_by_a_guardian_for_themself_and_in_time() {
    let Some(w) = world().await else {
        return;
    };
    let code = w.code().await;
    for (who, tok, m, reason) in [
        (
            "a tutor's membership",
            &w.ttok,
            w.tm,
            "identity.not_guardian",
        ),
        (
            "another parent's guardian membership",
            &w.ptok,
            w.pm2,
            "identity.not_guardian",
        ),
    ] {
        let (st, j) = w.use_code(tok, m, &code).await;
        assert_eq!(
            (st, j["code"].as_str()),
            (StatusCode::FORBIDDEN, Some(reason)),
            "{who} links no child: {j}"
        );
    }
    // Acting for someone: no child in their name.
    let e =
        w.s.kernel
            .use_family_code(
                &RequestCtx::on_behalf(w.tenant, ActorId(w.parent), ActorId(Uuid::new_v4())),
                w.pm,
                &code,
            )
            .await
            .unwrap_err();
    assert_eq!(
        PortError::from(e).reason().code,
        "identity.not_guardian",
        "a guardian acting for someone links no child"
    );
    assert_eq!(w.listed(w.pm).await, 0, "no refusal links anyone");
    // Past its expiry, a code is dead.
    w.db.exec(&format!(
        "UPDATE family_codes SET expires_at = now() - interval '1 second' WHERE tenant_id = '{}'",
        w.tenant.0
    ))
    .await;
    let (st, j) = w.use_code(&w.ptok, w.pm, &code).await;
    assert_eq!(
        (st, j["code"].as_str()),
        (
            StatusCode::UNPROCESSABLE_ENTITY,
            Some("identity.code_invalid")
        ),
        "an expired family code links no one: {j}"
    );
    // A code of the guardian's own record links no one to themself (the manager issues it: the parent is at both
    // sites, beyond site A's coordinator).
    w.db.exec(&format!(
        "UPDATE individuals SET actor_id = '{}' WHERE tenant_id = '{}' AND id = '{}'",
        w.parent, w.tenant.0, w.learner
    ))
    .await;
    let (st, j) = w.issue(&w.mtok, w.learner).await;
    assert_eq!(st, StatusCode::OK, "the manager gets a code: {j}");
    let own = j["code"].as_str().unwrap().to_string();
    let (st, j) = w.use_code(&w.ptok, w.pm, &own).await;
    assert_eq!(
        (st, j["code"].as_str()),
        (
            StatusCode::UNPROCESSABLE_ENTITY,
            Some("identity.code_invalid")
        ),
        "a family code of the guardian themself links no one: {j}"
    );
    assert_eq!(w.listed(w.pm).await, 0);
}

#[tokio::test]
async fn each_guardian_has_a_few_tries_an_hour_the_refused_ones_too() {
    let Some(w) = world().await else {
        return;
    };
    let code = w.code().await;
    let wrong = if code == "000000" { "000001" } else { "000000" };
    for i in 0..5 {
        let (st, j) = w.use_code(&w.ptok, w.pm, wrong).await;
        assert_eq!(
            (st, j["code"].as_str()),
            (
                StatusCode::UNPROCESSABLE_ENTITY,
                Some("identity.code_invalid")
            ),
            "wrong try {i}: {j}"
        );
    }
    assert_eq!(
        w.one(&format!(
            "SELECT count(*) FROM family_code_tries WHERE tenant_id = '{}' AND membership_id = '{}'",
            w.tenant.0, w.pm
        ))
        .await,
        5,
        "every refused family code try is counted"
    );
    let (st, j) = w.use_code(&w.ptok, w.pm, &code).await;
    assert_eq!(
        (st, j["code"].as_str()),
        (StatusCode::TOO_MANY_REQUESTS, Some("identity.code_limit")),
        "past their tries a guardian is refused, the right code too: {j}"
    );
    assert_eq!(w.listed(w.pm).await, 0);
    // The tries are the parent's: their other guardian membership has none left either.
    let (st, j) = w.use_code(&w.ptok, w.pm3, &code).await;
    assert_eq!(
        (st, j["code"].as_str()),
        (StatusCode::TOO_MANY_REQUESTS, Some("identity.code_limit")),
        "a parent's tries are counted over all their guardian memberships: {j}"
    );
    assert_eq!(w.listed(w.pm3).await, 0);
    // Another parent has their own tries.
    let (st, j) = w.use_code(&w.p2tok, w.pm2, &code).await;
    assert_eq!(
        st,
        StatusCode::OK,
        "another parent's tries are their own: {j}"
    );
}

/// Two issues for one person at once, from two of their records (`individuals.actor_id` is not unique), never leave
/// two open codes: the issues come one after the other (`PERSON_LOCK`), each answers a code, and one stays open. The
/// database holds the same rule (index `family_codes_open`), whatever a later caller does.
#[tokio::test]
async fn one_person_keeps_one_open_family_code() {
    let Some(w) = world().await else {
        return;
    };
    let (t, person) = (w.tenant.0, w.person);
    let unique: i64 = w
        .one(
            "SELECT count(*) FROM pg_index i JOIN pg_class c ON c.oid = i.indexrelid \
             WHERE c.relname = 'family_codes_open' AND i.indisunique \
             AND pg_get_expr(i.indpred, i.indrelid) LIKE '%used_at IS NULL%'",
        )
        .await;
    assert!(
        unique >= 1,
        "one open code per person is the database's rule too"
    );
    // The second record of the same person, as staff may keep one per site.
    w.db.exec(&format!(
        "UPDATE individuals SET actor_id = '{person}' WHERE tenant_id = '{t}' AND id = '{}'",
        w.unlinked
    ))
    .await;
    for round in 0..30 {
        let (a, b) = tokio::join!(w.issue(&w.ctok, w.learner), w.issue(&w.ctok, w.unlinked));
        assert_eq!(
            (a.0, b.0),
            (StatusCode::OK, StatusCode::OK),
            "both issues at once answer a code (round {round}): {} / {}",
            a.1,
            b.1
        );
        let open = w
            .one(&format!(
                "SELECT count(*) FROM family_codes WHERE tenant_id = '{t}' AND actor_id = '{person}' \
                 AND used_at IS NULL"
            ))
            .await;
        assert_eq!(
            open, 1,
            "one person keeps one open family code (round {round})"
        );
    }
}

/// A code holds only the link it was issued for (rev8 #330): issued by who reaches the person wholly, never used by
/// who issued it, and void once its record names someone else or the person is no member any more.
#[tokio::test]
async fn a_family_code_holds_only_the_link_it_was_issued_for() {
    let invalid = (
        StatusCode::UNPROCESSABLE_ENTITY,
        Some("identity.code_invalid"),
    );
    // Reach: once the person is also a member at site B, site A's coordinator hands out no authority over them.
    let Some(w) = world().await else {
        return;
    };
    let t = w.tenant.0;
    w.db.exec(&format!(
        "INSERT INTO memberships (tenant_id, id, actor_id, org_unit_id, role) VALUES ('{t}', '{}', '{}', '{}', 'learner')",
        Uuid::now_v7(),
        w.person,
        w.site_b
    ))
    .await;
    let (st, j) = w.issue(&w.ctok, w.learner).await;
    assert_eq!(
        (st, j["code"].as_str()),
        (StatusCode::FORBIDDEN, Some("membership.beyond_reach")),
        "who does not reach the person wholly gets no family code: {j}"
    );
    let (st, j) = w.issue(&w.mtok, w.learner).await;
    assert_eq!(st, StatusCode::OK, "the manager reaches both sites: {j}");
    // Self-grant: staff who also hold a guardian membership do not use their own code.
    let mm = Uuid::now_v7();
    w.db.exec(&format!(
        "INSERT INTO memberships (tenant_id, id, actor_id, org_unit_id, role) VALUES ('{t}', '{mm}', '{}', '{}', 'parent')",
        w.manager, w.site_a
    ))
    .await;
    let code = j["code"].as_str().unwrap().to_string();
    let (st, j) = w.use_code(&w.mtok, mm, &code).await;
    assert_eq!(
        (st, j["code"].as_str()),
        invalid,
        "who issued a family code does not use it: {j}"
    );
    assert_eq!(w.listed(mm).await, 0, "no child is self-granted");
    // The code is still good for a parent.
    let (st, j) = w.use_code(&w.ptok, w.pm, &code).await;
    assert_eq!(st, StatusCode::OK, "a parent uses the manager's code: {j}");

    // Reach is the issuer's at use too: the person now also at site B, site A's coordinator's code is void.
    let Some(w) = world().await else {
        return;
    };
    let code = w.code().await;
    w.db.exec(&format!(
        "INSERT INTO memberships (tenant_id, id, actor_id, org_unit_id, role) VALUES ('{}', '{}', '{}', '{}', 'learner')",
        w.tenant.0,
        Uuid::now_v7(),
        w.person,
        w.site_b
    ))
    .await;
    let (st, j) = w.use_code(&w.ptok, w.pm, &code).await;
    assert_eq!(
        (st, j["code"].as_str()),
        invalid,
        "a family code whose issuer no longer reaches the person links no one: {j}"
    );
    assert_eq!(w.listed(w.pm).await, 0);

    // A corrected link: the record now names someone else, so the code for the first person is void.
    let Some(w) = world().await else {
        return;
    };
    let code = w.code().await;
    w.db.exec(&format!(
        "UPDATE individuals SET actor_id = '{}' WHERE tenant_id = '{}' AND id = '{}'",
        Uuid::new_v4(),
        w.tenant.0,
        w.learner
    ))
    .await;
    let (st, j) = w.use_code(&w.ptok, w.pm, &code).await;
    assert_eq!(
        (st, j["code"].as_str()),
        invalid,
        "a family code whose record names someone else links no one: {j}"
    );
    assert_eq!(w.listed(w.pm).await, 0);

    // An ended person: no live membership left, so the code is void.
    let Some(w) = world().await else {
        return;
    };
    let code = w.code().await;
    w.db.exec(&format!(
        "UPDATE memberships SET ends_at = now() - interval '1 second' WHERE tenant_id = '{}' AND actor_id = '{}'",
        w.tenant.0, w.person
    ))
    .await;
    let (st, j) = w.use_code(&w.ptok, w.pm, &code).await;
    assert_eq!(
        (st, j["code"].as_str()),
        invalid,
        "a family code of a person who is no member any more links no one: {j}"
    );
    assert_eq!(w.listed(w.pm).await, 0);
}

/// The walls at once and on rows this change did not write (pre-review): tries from two memberships of one parent at
/// once pass the limit together never; one code used by two parents at once links one; a code held twice, or kept
/// before codes named their record, links no one; a child listed twice is listed once.
#[tokio::test]
async fn family_codes_hold_at_once_and_on_old_rows() {
    let Some(w) = world().await else {
        return;
    };
    let t = w.tenant.0;
    let wipe = format!("DELETE FROM family_code_tries WHERE tenant_id = '{t}'");
    let reset = || w.db.exec(&wipe);
    // Tries at once, from both of the parent's guardian memberships: at most the limit (5) are kept or answered.
    let code = w.code().await;
    let wrong = if code == "000000" { "000001" } else { "000000" };
    for round in 0..10 {
        reset().await;
        let (a, b, c, d, e, f, g, h) = tokio::join!(
            w.use_code(&w.ptok, w.pm, wrong),
            w.use_code(&w.ptok, w.pm3, wrong),
            w.use_code(&w.ptok, w.pm, wrong),
            w.use_code(&w.ptok, w.pm3, wrong),
            w.use_code(&w.ptok, w.pm, wrong),
            w.use_code(&w.ptok, w.pm3, wrong),
            w.use_code(&w.ptok, w.pm, wrong),
            w.use_code(&w.ptok, w.pm3, wrong),
        );
        let answered = [a, b, c, d, e, f, g, h]
            .iter()
            .filter(|(st, _)| *st == StatusCode::UNPROCESSABLE_ENTITY)
            .count();
        let kept = w
            .one(&format!(
                "SELECT count(*) FROM family_code_tries WHERE tenant_id = '{t}'"
            ))
            .await;
        assert!(
            answered == 5 && kept == 5,
            "tries at once from two memberships pass the limit together never: round {round}, answered {answered}, kept {kept}"
        );
    }
    // One code, two parents at once: one links, the other is refused.
    for round in 0..10 {
        reset().await;
        let code = w.code().await;
        let ((s1, _), (s2, _)) = tokio::join!(
            w.use_code(&w.ptok, w.pm, &code),
            w.use_code(&w.p2tok, w.pm2, &code)
        );
        let ok = [s1, s2].iter().filter(|st| **st == StatusCode::OK).count();
        assert_eq!(
            ok, 1,
            "one family code used at once by two parents links one: round {round}"
        );
        w.db.exec(&format!(
            "UPDATE memberships SET children = '[]' WHERE tenant_id = '{t}' AND id IN ('{}', '{}')",
            w.pm, w.pm2
        ))
        .await;
    }
    let invalid = (
        StatusCode::UNPROCESSABLE_ENTITY,
        Some("identity.code_invalid"),
    );
    // Held twice: two open codes with the same kept form find no one (two issues may draw the same code). The second
    // is a good code of its own: another learner of site A, with their record and membership.
    reset().await;
    let code = w.code().await;
    let body = json!({ "site_id": w.site_a, "first_name": "Tom", "last_name": "Petit", "kind": "learner" });
    let (st, j) = w
        .send("POST", "/v1/records/individual", &w.mtok, body)
        .await;
    assert_eq!(st, StatusCode::CREATED, "{j}");
    let (other, other_person) = (j["id"].as_str().unwrap().to_string(), Uuid::new_v4());
    w.db.exec(&format!(
        "UPDATE individuals SET actor_id = '{other_person}' WHERE tenant_id = '{t}' AND id = '{other}'; \
         INSERT INTO memberships (tenant_id, id, actor_id, org_unit_id, role) VALUES ('{t}', '{}', '{other_person}', \
         '{}', 'learner'); \
         INSERT INTO family_codes (tenant_id, id, actor_id, code_hash, issued_by, issued_at, expires_at, entity, \
         record_id) SELECT tenant_id, gen_random_uuid(), '{other_person}', code_hash, issued_by, issued_at, \
         expires_at, entity, '{other}' FROM family_codes WHERE tenant_id = '{t}' AND used_at IS NULL",
        Uuid::now_v7(),
        w.site_a
    ))
    .await;
    let (st, j) = w.use_code(&w.ptok, w.pm, &code).await;
    assert_eq!(
        (st, j["code"].as_str()),
        invalid,
        "a family code held twice links no one: {j}"
    );
    // Kept before codes named their record: refused (fail closed).
    w.db.exec(&format!("DELETE FROM family_codes WHERE tenant_id = '{t}'"))
        .await;
    let code = w.code().await;
    w.db.exec(&format!(
        "UPDATE family_codes SET entity = NULL, record_id = NULL WHERE tenant_id = '{t}'"
    ))
    .await;
    let (st, j) = w.use_code(&w.ptok, w.pm, &code).await;
    assert_eq!(
        (st, j["code"].as_str()),
        invalid,
        "a family code kept without its record links no one: {j}"
    );
    assert_eq!(w.listed(w.pm).await, 0);
    // Two codes for one child on one membership: listed once.
    reset().await;
    for _ in 0..2 {
        let code = w.code().await;
        let (st, j) = w.use_code(&w.ptok, w.pm, &code).await;
        assert_eq!(st, StatusCode::OK, "{j}");
    }
    assert_eq!(
        w.listed(w.pm).await,
        1,
        "a child linked twice is listed once"
    );
}
