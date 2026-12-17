//! A decimal field (x-decimal-field) on the records edge: exact both ways (written as text or an integer, read as its
//! canonical text with the field's scale), refused rather than rounded, its range checked on the digits, and
//! filtered and sorted as a number. The tutoring pack's `engagement.weekly_hours` (`scale: 1`, 0 to 40).
#![cfg(feature = "testkit")]

use std::sync::Arc;

use adapter_channels::CaptureChannels;
use axum::body::Body;
use axum::http::{Request, StatusCode};
use http_body_util::BodyExt;
use kernel::SystemClock;
use kernel::testkit::TestDb;
use kernel_api::{
    ActorId, Clock, PortError, Record, RecordId, Records, RequestCtx, TenantId, Uuid, Value,
};
use serde_json::{Value as J, json};
use server::{AppState, DevAuth, Shared, app};
use tower::ServiceExt;

struct W {
    db: TestDb,
    s: Shared,
    tenant: TenantId,
    net: Uuid,
    site: Uuid,
    admin: String,
}

async fn world() -> Option<W> {
    let db = TestDb::new().await?;
    let tenant = TenantId(Uuid::new_v4());
    db.add_tenant(tenant, true).await;
    let (net, site) = (Uuid::new_v4(), Uuid::new_v4());
    db.add_org(tenant, &[(net, None), (site, Some(net))]).await;
    let admin = Uuid::new_v4();
    db.bootstrap_member(tenant, ActorId(admin), net, "coordinator", &[net])
        .await;
    db.bootstrap_member(tenant, ActorId(admin), net, "test_admin", &[])
        .await;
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
    let admin_tok = s.auth.issue(tenant, ActorId(admin), 3600).unwrap();
    Some(W {
        db,
        s,
        tenant,
        net,
        site,
        admin: admin_tok,
    })
}

impl W {
    async fn req(&self, method: &str, path: &str, tok: &str, body: Option<J>) -> (StatusCode, J) {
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
}

fn fq(j: &J) -> String {
    let mut out = String::from("filter=");
    for b in j.to_string().bytes() {
        if b.is_ascii_alphanumeric() || b"-_.~".contains(&b) {
            out.push(b as char);
        } else {
            out.push_str(&format!("%{b:02X}"));
        }
    }
    out
}

#[tokio::test]
async fn a_decimal_is_exact_refused_not_rounded_and_filtered_as_a_number() {
    let Some(w) = world().await else {
        return;
    };
    let manager = Uuid::new_v4();
    w.db.bootstrap_member(w.tenant, ActorId(manager), w.net, "manager", &[w.net])
        .await;
    let m = w.s.auth.issue(w.tenant, ActorId(manager), 3600).unwrap();
    let (st, svc) = w
        .req(
            "POST",
            "/v1/records/service_type",
            &m,
            Some(json!({ "name": "Tutoring" })),
        )
        .await;
    assert!(st.is_success(), "{st} {svc}");
    let site = json!({ "site": w.site });
    let pair = |title: &'static str, hours: J| {
        let (w, site, svc) = (&w, &site, &svc);
        async move {
            let (_, t) = w
                .req(
                    "POST",
                    "/test/scenarios/provider_ready",
                    &w.admin,
                    Some(site.clone()),
                )
                .await;
            let (_, f) = w
                .req(
                    "POST",
                    "/test/scenarios/family_with_child",
                    &w.admin,
                    Some(site.clone()),
                )
                .await;
            json!({ "site_id": w.site, "title": title, "service_type_id": svc["id"], "provider_id": t["tutor"],
                    "beneficiary_id": f["child"], "starts_on": "2099-09-01", "weekly_hours": hours })
        }
    };
    // Written as text or as an integer, read as the canonical text of one decimal.
    let mut ids = vec![];
    for (title, hours, want) in [
        ("Ab", json!("1.5"), "1.5"),
        ("Cd", json!(2), "2.0"),
        ("Ef", json!("12.50"), "12.5"),
    ] {
        let (st, j) = w
            .req(
                "POST",
                "/v1/records/engagement",
                &m,
                Some(pair(title, hours.clone()).await),
            )
            .await;
        assert!(st.is_success(), "{title}: {st} {j}");
        assert_eq!(
            j["weekly_hours"],
            json!(want),
            "{hours} reads as {want}: {j}"
        );
        ids.push(Uuid::parse_str(j["id"].as_str().unwrap()).unwrap());
        let (_, read) = w
            .req(
                "GET",
                &format!("/v1/records/engagement/{}", ids[ids.len() - 1]),
                &m,
                None,
            )
            .await;
        assert_eq!(read["weekly_hours"], json!(want), "stored exactly: {read}");
    }
    // Refused, not rounded or clamped: each with its own reason, and the stored value unchanged.
    let path = format!("/v1/records/engagement/{}", ids[0]);
    let patch = |hours: J| {
        let (w, m, path) = (&w, &m, &path);
        async move {
            let (_, cur) = w.req("GET", path, m, None).await;
            w.req(
                "PATCH",
                path,
                m,
                Some(json!({ "weekly_hours": hours, "version": cur["version"] })),
            )
            .await
        }
    };
    for (hours, code, why) in [
        (json!("1.25"), "field.decimal_scale", "never rounded"),
        (json!("1e1"), "field.decimal_invalid", "an exponent"),
        (json!("abc"), "field.decimal_invalid", "letters"),
        (json!(1.5), "field.wrong_type", "a JSON float is refused"),
        (json!("40.1"), "field.too_large", "over max refused"),
        (json!("-0.1"), "field.too_small", "under min refused"),
    ] {
        let (st, j) = patch(hours.clone()).await;
        assert_eq!(
            (st, j["code"].clone()),
            (StatusCode::UNPROCESSABLE_ENTITY, json!(code)),
            "{why}: {hours} gave {j}"
        );
    }
    // The kernel's own boundary, a module's Records port, refuses the same: Postgres would round 1.55 into the column.
    let ctx = RequestCtx::user(w.tenant, ActorId(manager));
    for (hours, code) in [
        ("1.55", "field.decimal_scale"),
        ("abc", "field.decimal_invalid"),
    ] {
        let (_, cur) = w.req("GET", &path, &m, None).await;
        let fields = Record::from([
            ("weekly_hours".to_string(), Value::Decimal(hours.into())),
            (
                "version".to_string(),
                Value::Int(cur["version"].as_i64().unwrap()),
            ),
        ]);
        match Records::update(
            w.s.kernel.as_ref(),
            &ctx,
            "engagements",
            RecordId(ids[0]),
            fields,
        )
        .await
        {
            Err(PortError::Invalid(r)) => assert_eq!(r.code, code, "{hours}"),
            other => panic!("{hours} through the Records port: {other:?}, want {code}"),
        }
    }
    let (_, read) = w.req("GET", &path, &m, None).await;
    assert_eq!(
        read["weekly_hours"],
        json!("1.5"),
        "a refused write changes nothing: {read}"
    );
    // The bounds themselves are accepted, exactly.
    for (hours, want) in [(json!("40.0"), "40.0"), (json!("0"), "0.0")] {
        let (st, j) = patch(hours.clone()).await;
        assert!(st.is_success(), "{hours}: {st} {j}");
        assert_eq!(j["weekly_hours"], json!(want), "{j}");
    }
    // Filtered and sorted as a number (12.5 after 2.0, which text order would put first).
    let titles = |j: &J| -> Vec<String> {
        j["items"]
            .as_array()
            .unwrap_or_else(|| panic!("no items: {j}"))
            .iter()
            .map(|x| x["title"].as_str().unwrap().to_string())
            .collect()
    };
    let filter = json!({ "field": "weekly_hours", "op": "range", "from": "1.5" });
    let (st, j) = w
        .req(
            "GET",
            &format!("/v1/records/engagement?{}&sort=weekly_hours", fq(&filter)),
            &m,
            None,
        )
        .await;
    assert_eq!(st, StatusCode::OK, "{j}");
    assert_eq!(
        titles(&j),
        ["Cd", "Ef"],
        "from 1.5 (0.0 left out), in number order: {j}"
    );
    let filter = json!({ "field": "weekly_hours", "op": "eq", "value": "2" });
    let (_, j) = w
        .req(
            "GET",
            &format!("/v1/records/engagement?{}", fq(&filter)),
            &m,
            None,
        )
        .await;
    assert_eq!(
        titles(&j),
        ["Cd"],
        "eq compares the number, not the text \"2\" with \"2.0\": {j}"
    );
    drop(w.s);
    w.db.drop_db().await;
}
