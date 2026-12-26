//! Family codes (f-family-code, kernel `identity::family`) over HTTP on the tutoring pack: a coordinator gets a 6-digit
//! code for a learner of their site, to hand to the family. A code is answered once, never written to the trail or the
//! outbox, only for a record that names its person, and replaced by a newer one.
#![cfg(feature = "testkit")]

use std::sync::Arc;

use adapter_channels::CaptureChannels;
use axum::body::Body;
use axum::http::{Request, StatusCode};
use http_body_util::BodyExt;
use kernel::SystemClock;
use kernel::testkit::TestDb;
use kernel_api::{ActorId, Clock, TenantId, Uuid};
use serde_json::{Value as J, json};
use server::{AppState, DevAuth, Shared, app};
use tower::ServiceExt;

struct W {
    s: Shared,
    db: TestDb,
    tenant: TenantId,
    /// A parent and a tutor of site A.
    ptok: String,
    ttok: String,
    /// Coordinators of site A and of site B, and a manager of the network.
    ctok: String,
    cbtok: String,
    mtok: String,
    /// A learner of site A, linked to their person (a learner membership there), and one not linked yet.
    learner: Uuid,
    person: Uuid,
    unlinked: Uuid,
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
    let [parent, tutor, coord, coord_b, manager, person] = [(); 6].map(|()| Uuid::new_v4());
    let t = tenant.0;
    let m = |id: Uuid, who: Uuid, unit: Uuid, role: &str, scope: &str| {
        format!("('{t}', '{id}', '{who}', '{unit}', '{role}', '[{scope}]')")
    };
    let rows = [
        m(Uuid::now_v7(), parent, site_a, "parent", ""),
        m(Uuid::now_v7(), tutor, site_a, "tutor", ""),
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
        m(Uuid::now_v7(), manager, net, "manager", ""),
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
    let (ptok, ttok, ctok, cbtok, mtok) = (
        tok(parent),
        tok(tutor),
        tok(coord),
        tok(coord_b),
        tok(manager),
    );
    let mut w = W {
        s,
        db,
        tenant,
        ptok,
        ttok,
        ctok,
        cbtok,
        mtok,
        learner: Uuid::nil(),
        person,
        unlinked: Uuid::nil(),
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
    async fn one(&self, sql: &str) -> i64 {
        self.db.scalar(sql).await
    }
}

fn code_of(j: &J) -> Option<&str> {
    j["code"].as_str()
}

#[tokio::test]
async fn a_coordinator_gets_a_code_kept_nowhere_in_plain() {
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
    // A new code replaces the open one: one open code a person.
    w.code().await;
    w.code().await;
    assert_eq!(
        w.one(&format!(
            "SELECT count(*) FROM family_codes WHERE tenant_id = '{}' AND used_at IS NULL",
            w.tenant.0
        ))
        .await,
        1,
        "a newer family code closes the open one"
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
