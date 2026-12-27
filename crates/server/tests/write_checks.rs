//! Modules' write checks (`kernel_api::write_check`, kernel `write_checks`) over HTTP on a real database. A module
//! that declares `provides.write_checks` has its check judge every create and change of those entities on every
//! path: the records route (create and update), a command, an import (bulk create, run as a job) and a cascade. The
//! check reads in the write's own transaction, as the writer or a declared principal and nobody else. With no check
//! registered the write is refused. The entity here is the period, checked by the scheduling module (on by default;
//! the host registers no check of its own for it, as it does for matching's pairs): the test check refuses a period
//! named `Guarded` while it is armed.
#![cfg(feature = "testkit")]

use std::collections::BTreeMap;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use adapter_channels::CaptureChannels;
use axum::body::Body;
use axum::http::{Request, StatusCode};
use http_body_util::BodyExt;
use kernel::SystemClock;
use kernel::testkit::TestDb;
use kernel_api::write_check::{CheckFuture, WriteCheck, WriteReads, Written};
use kernel_api::{
    ActorId, Clock, ListQuery, PortError, PortResult, Reason, RecordId, RequestCtx, TenantId, Uuid,
    Value,
};
use serde_json::{Value as J, json};
use server::{AppState, DevAuth, Shared, app};
use tower::ServiceExt;

/// The refusal of the test check: a reason the pack declares.
const REFUSED: &str = "matching.incompatible";

/// Refuses, while armed, any write of a period named `Guarded`. A period named `Seen` is read back through the
/// check's reads as the writer, who must see the row as this write made or changed it; for one named `Stranger`, a
/// read as another user must be refused.
struct Gate {
    armed: AtomicBool,
}

impl WriteCheck for Gate {
    fn module(&self) -> &str {
        "scheduling"
    }
    fn check<'a>(
        &'a self,
        ctx: &'a RequestCtx,
        write: Written<'a>,
        reads: &'a dyn WriteReads,
    ) -> CheckFuture<'a, PortResult<()>> {
        Box::pin(async move {
            let name = write.after.get("name").cloned();
            if name == Some(Value::Text("Seen".into())) {
                let Some(Value::Uuid(id)) = write.after.get("id").cloned() else {
                    return Err(PortError::Internal("a period without an id".into()));
                };
                let mine = reads.get(ctx, write.entity, RecordId(id)).await?;
                if mine.get("starts_on") != write.after.get("starts_on") {
                    return Err(PortError::Internal(
                        "the write's own row is not seen".into(),
                    ));
                }
            }
            if name == Some(Value::Text("Stranger".into())) {
                let stranger = RequestCtx::user(ctx.tenant, ActorId(Uuid::new_v4()));
                let q = ListQuery::default().limit(1);
                if reads.list(&stranger, write.entity, q).await != Err(PortError::Forbidden) {
                    return Err(PortError::Internal(
                        "another user's read went through".into(),
                    ));
                }
            }
            if self.armed.load(Ordering::SeqCst) && name == Some(Value::Text("Guarded".into())) {
                return Err(PortError::Refused(Reason::new(REFUSED)));
            }
            Ok(())
        })
    }
}

struct W {
    s: Shared,
    db: TestDb,
    tenant: TenantId,
    site: Uuid,
    gate: Arc<Gate>,
    tok: BTreeMap<&'static str, String>,
}

/// The tutoring pack with `write_checks: [period]` on the scheduling module.
fn pack() -> &'static manifest::Manifest {
    let src = manifest::tutoring_sources();
    let (path, from) = ("packs/tutoring/modules/scheduling.yaml", "provides:\n");
    let files: Vec<(&str, String)> = src
        .files
        .iter()
        .map(|(p, t)| {
            let mut t = t.to_string();
            if *p == path {
                assert!(t.contains(from), "{path} has no {from:?}");
                t = t.replacen(from, &format!("{from}  write_checks: [period]\n"), 1);
            }
            (*p, t)
        })
        .collect();
    assert!(
        files
            .iter()
            .any(|(_, t)| t.contains("write_checks: [period]")),
        "{path} was not patched"
    );
    let m = manifest::Manifest::from_sources(&manifest::Sources {
        files: files.iter().map(|(p, t)| (*p, t.as_str())).collect(),
    })
    .expect("patched pack");
    Box::leak(Box::new(m))
}

/// `registered`: the host registers the gate; without it, the module declares a check nobody gave.
async fn world(registered: bool) -> Option<W> {
    let db = TestDb::new().await?;
    let tenant = TenantId(Uuid::new_v4());
    db.add_tenant(tenant, true).await;
    let site = Uuid::new_v4();
    db.add_org_named(tenant, &[(site, None, "Network")]).await;
    let (manager, tester) = (Uuid::new_v4(), Uuid::new_v4());
    db.bootstrap_member(tenant, ActorId(manager), site, "manager", &[])
        .await;
    db.bootstrap_member(tenant, ActorId(tester), site, "test_admin", &[])
        .await;
    let test_clock = Arc::new(testkit::ControlledClock::new(Arc::new(SystemClock)));
    let clock: Arc<dyn Clock> = test_clock.clone();
    let man = pack();
    let gate = Arc::new(Gate {
        armed: AtomicBool::new(false),
    });
    let kernel = db.kernel_on(clock.clone(), man);
    // As the host does: registered on the kernel it already shares.
    if registered {
        kernel.register_write_check(gate.clone());
    }
    let s = Arc::new(AppState {
        kernel: Arc::new(kernel),
        channels: Arc::new(CaptureChannels::new()),
        clock,
        manifest: man,
        occurrence_blueprint: Arc::new(man.blueprint("occurrence").cloned().unwrap()),
        auth: DevAuth::generate().into(),
        test_clock,
        edge: Default::default(),
    });
    let tok = BTreeMap::from([
        (
            "manager",
            s.auth.issue(tenant, ActorId(manager), 3600).unwrap(),
        ),
        (
            "tester",
            s.auth.issue(tenant, ActorId(tester), 3600).unwrap(),
        ),
    ]);
    Some(W {
        s,
        db,
        tenant,
        site,
        gate,
        tok,
    })
}

impl W {
    async fn call(&self, method: &str, path: &str, who: &str, body: Option<J>) -> (StatusCode, J) {
        let b = Request::builder()
            .method(method)
            .uri(path)
            .header("authorization", format!("Bearer {}", self.tok[who]));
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
    fn term(&self, name: &str, year: Option<&str>) -> J {
        json!({ "org_unit_id": self.site, "kind": "term", "name": name, "starts_on": "2026-09-01",
                "ends_on": "2026-12-18", "time_zone": "Europe/Paris", "school_year_id": year })
    }
    async fn create(&self, body: J) -> (StatusCode, J) {
        self.call("POST", "/v1/records/period", "manager", Some(body))
            .await
    }
    async fn made(&self, body: J) -> String {
        let (st, j) = self.create(body).await;
        assert_eq!(st, StatusCode::CREATED, "{j}");
        j["id"].as_str().unwrap().to_string()
    }
    async fn periods(&self) -> i64 {
        self.db.count(self.tenant, "periods").await
    }
    fn arm(&self, on: bool) {
        self.gate.armed.store(on, Ordering::SeqCst);
    }
}

/// The refusal a path answered: its status and reason code.
fn refused(st: StatusCode, j: &J) -> (StatusCode, Option<&str>) {
    (st, j["code"].as_str())
}

/// Every write path is judged by the check: the create and the update of the records route, a command, an import
/// and a cascade. Each refusal is the check's, and the write left nothing.
#[tokio::test]
async fn a_write_check_judges_every_write_path() {
    let Some(w) = world(true).await else { return };
    w.arm(true);
    let want = (StatusCode::CONFLICT, Some(REFUSED));

    // The route's create.
    let before = w.periods().await;
    let (st, j) = w.create(w.term("Guarded", None)).await;
    assert_eq!(
        refused(st, &j),
        want,
        "the route's create was not checked: {j}"
    );
    assert_eq!(w.periods().await, before, "a refused create left a period");

    // The route's update.
    let plain = w.made(w.term("Plain", None)).await;
    let path = format!("/v1/records/period/{plain}");
    let (_, cur) = w.call("GET", &path, "manager", None).await;
    let body = json!({ "name": "Guarded", "version": cur["version"] });
    let (st, j) = w.call("PATCH", &path, "manager", Some(body)).await;
    assert_eq!(
        refused(st, &j),
        want,
        "the route's update was not checked: {j}"
    );

    // A command, on a period made while the gate was open.
    w.arm(false);
    let guarded = w.made(w.term("Guarded", None)).await;
    w.arm(true);
    let (st, j) = w
        .call(
            "POST",
            &format!("/v1/commands/periods/{guarded}/archive"),
            "manager",
            Some(json!({})),
        )
        .await;
    assert_eq!(refused(st, &j), want, "a command was not checked: {j}");

    // A cascade: archiving a year archives its terms, one of them guarded, so nothing is archived.
    w.arm(false);
    let year = w
        .made(json!({ "org_unit_id": w.site, "kind": "school_year", "name": "2026", "code": "2026",
                      "starts_on": "2026-09-01", "ends_on": "2027-07-04", "time_zone": "Europe/Paris" }))
        .await;
    w.made(w.term("Guarded", Some(&year))).await;
    w.arm(true);
    let (st, j) = w
        .call(
            "POST",
            &format!("/v1/commands/periods/{year}/archive"),
            "manager",
            Some(json!({})),
        )
        .await;
    assert_eq!(refused(st, &j), want, "a cascade was not checked: {j}");
    let (_, y) = w
        .call(
            "GET",
            &format!("/v1/records/period/{year}"),
            "manager",
            None,
        )
        .await;
    assert_ne!(y["status"], json!("archived"), "the year was archived: {y}");

    // An import: a bulk create, run as a job.
    let before = w.periods().await;
    let rows = json!({ "items": [{ "fields": w.term("Guarded", None) }] });
    let (st, job) = w
        .call("POST", "/v1/bulk/period/create", "manager", Some(rows))
        .await;
    assert_eq!(st, StatusCode::ACCEPTED, "{job}");
    let (st, ran) = w.call("POST", "/test/timers/run", "tester", None).await;
    assert!(st.is_success(), "{ran}");
    let status = format!("/v1/bulk/period/jobs/{}", job["id"].as_str().unwrap());
    let (_, job) = w.call("GET", &status, "manager", None).await;
    assert_eq!(
        (
            &job["results"][0]["outcome"],
            job.to_string().contains(REFUSED)
        ),
        (&json!("refused"), true),
        "an import was not checked: {job}"
    );
    assert_eq!(
        w.periods().await,
        before,
        "a refused import row left a period"
    );

    // The positive case on the same paths: a period the check lets through is made, changed and archived.
    let fine = w.made(w.term("Fine", None)).await;
    let (st, j) = w
        .call(
            "POST",
            &format!("/v1/commands/periods/{fine}/archive"),
            "manager",
            Some(json!({})),
        )
        .await;
    assert_eq!(st, StatusCode::OK, "{j}");
}

/// The check reads in the write's own transaction: as the writer, it sees the row being created or changed; a
/// read as anyone else is refused, since in that session it would be judged as the writer.
#[tokio::test]
async fn a_write_check_reads_inside_the_write() {
    let Some(w) = world(true).await else { return };
    let (st, j) = w.create(w.term("Seen", None)).await;
    assert_eq!(
        st,
        StatusCode::CREATED,
        "the check's reads on a create: {j}"
    );
    let id = j["id"].as_str().unwrap();
    let path = format!("/v1/records/period/{id}");
    let (_, cur) = w.call("GET", &path, "manager", None).await;
    let body = json!({ "starts_on": "2026-09-02", "version": cur["version"] });
    let (st, j) = w.call("PATCH", &path, "manager", Some(body)).await;
    assert_eq!(st, StatusCode::OK, "the check's reads on an update: {j}");
    let (st, j) = w.create(w.term("Stranger", None)).await;
    assert_eq!(
        st,
        StatusCode::CREATED,
        "the check read as another user: {j}"
    );
}

/// A module that declares a write check the host did not register refuses the write: it never goes through.
#[tokio::test]
async fn a_missing_write_check_refuses_the_write() {
    let Some(w) = world(false).await else { return };
    let before = w.periods().await;
    let (st, j) = w.create(w.term("Plain", None)).await;
    assert_eq!(
        st,
        StatusCode::INTERNAL_SERVER_ERROR,
        "a write with no check registered: {j}"
    );
    assert_eq!(
        w.periods().await,
        before,
        "an unchecked write left a period"
    );
}
