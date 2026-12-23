//! A guardian's view of their child (f-guardian-child, blueprint `access.guardian_view`) over HTTP on the tutoring
//! pack: a parent reads each child's summary plus its contacts, address, birth date and gender, never the staff
//! notes nor any other field outside the summary, and nothing of a learner who is not their child.
#![cfg(feature = "testkit")]

use std::sync::Arc;

use adapter_channels::CaptureChannels;
use axum::body::Body;
use axum::http::{Request, StatusCode};
use http_body_util::BodyExt;
use kernel::SystemClock;
use kernel::testkit::TestDb;
use kernel_api::{ActorId, Clock, TenantId, Uuid};
use serde_json::Value as J;
use server::{AppState, DevAuth, app};
use tower::ServiceExt;

struct W {
    s: server::Shared,
    tok: String,
    /// The parent's child's record, and another learner's of the same site.
    ci: Uuid,
    oi: Uuid,
    _db: TestDb,
}

impl W {
    async fn get(&self, path: String) -> (StatusCode, J) {
        let req = Request::builder()
            .uri(path)
            .header("authorization", format!("Bearer {}", self.tok))
            .body(Body::empty())
            .unwrap();
        let resp = app(self.s.clone()).oneshot(req).await.unwrap();
        let st = resp.status();
        let b = resp.into_body().collect().await.unwrap().to_bytes();
        (st, serde_json::from_slice::<J>(&b).unwrap_or(J::Null))
    }
    async fn addresses(&self) -> Vec<J> {
        let (st, j) = self
            .get("/v1/records/individual?sort=first_name".into())
            .await;
        assert_eq!(st, StatusCode::OK, "{j}");
        j["items"]
            .as_array()
            .cloned()
            .unwrap_or_default()
            .iter()
            .map(|i| i["address_line"].clone())
            .collect()
    }
}

/// The child's second contact is a third person, and why a child left stays with the staff: a guardian reads neither.
fn reads_no_third_person(r: &J) {
    for f in [
        "second_contact_name",
        "second_contact_link",
        "second_contact_email",
        "second_contact_phone",
        "exit_reason_id",
    ] {
        // Present and null: a field missing from the answer would prove nothing.
        assert_eq!(r.get(f), Some(&J::Null), "NOT FOR A GUARDIAN: {f} in {r}");
    }
}

/// A parent of one learner of a site, next to another learner; `remote`: the parent is also a remote coordinator,
/// who reads every person in full but no internal field.
async fn world(remote: bool) -> Option<W> {
    let man = manifest::tutoring();
    let db = TestDb::new().await?;
    let tenant = TenantId(Uuid::new_v4());
    db.add_tenant(tenant, true).await;
    let site = Uuid::new_v4();
    db.add_org_named(tenant, &[(site, None, "North site")])
        .await;
    let (parent, child, other) = (Uuid::new_v4(), Uuid::new_v4(), Uuid::new_v4());
    db.add_guardian(tenant, ActorId(parent), site, &[child])
        .await;
    if remote {
        db.bootstrap_member(tenant, ActorId(parent), site, "remote_coordinator", &[site])
            .await;
    }
    let t = tenant.0;
    let (ci, oi) = (Uuid::new_v4(), Uuid::new_v4());
    db.exec(&format!(
        "INSERT INTO memberships (tenant_id, id, actor_id, org_unit_id, role) VALUES \
         ('{t}', '{}', '{child}', '{site}', 'learner'), ('{t}', '{}', '{other}', '{site}', 'learner');
         INSERT INTO individuals (tenant_id, id, site_id, first_name, last_name, kind, actor_id, address_line, city, \
         birth_date, notes, hours_target) VALUES \
         ('{t}', '{ci}', '{site}', 'Lea', 'Martin', 'learner', '{child}', '1 rue Neuve', 'Lyon', '2015-03-02', \
          'staff only', 20), \
         ('{t}', '{oi}', '{site}', 'Tom', 'Petit', 'learner', '{other}', '2 rue Vieille', 'Lyon', '2014-01-01', \
          'staff only', 20);
         INSERT INTO ref_items (tenant_id, id, kind, code, label, status) VALUES \
         ('{t}', '{why}', 'exit_reason', 'moved', 'Moved away', 'active');
         UPDATE individuals SET second_contact_name = 'Kim Second', second_contact_link = 'neighbour', \
         second_contact_email = 'kim@example.test', second_contact_phone = '+33100000009', exit_reason_id = '{why}' \
         WHERE id = '{ci}';",
        Uuid::now_v7(),
        Uuid::now_v7(),
        why = Uuid::new_v4()
    ))
    .await;
    let clock: Arc<dyn Clock> = Arc::new(SystemClock);
    let s = Arc::new(AppState {
        kernel: Arc::new(db.kernel(clock.clone()).with_manifest(man)),
        channels: Arc::new(CaptureChannels::new()),
        clock: clock.clone(),
        manifest: man,
        occurrence_blueprint: Arc::new(man.blueprint("occurrence").cloned().unwrap()),
        auth: DevAuth::generate().into(),
        edge: Default::default(),
        test_clock: Arc::new(testkit::ControlledClock::new(clock)),
    });
    let tok = s.auth.issue(tenant, ActorId(parent), 3600).unwrap();
    Some(W {
        s,
        tok,
        ci,
        oi,
        _db: db,
    })
}

#[tokio::test]
async fn a_parent_reads_their_childs_contacts_and_nothing_staff_only() {
    let Some(w) = world(false).await else {
        return;
    };
    let (ci, oi) = (w.ci, w.oi);
    let (st, j) = w.get(format!("/v1/records/individual/{ci}")).await;
    assert_eq!(st, StatusCode::OK, "{j}");
    let r = j.get("record").unwrap_or(&j);
    assert_eq!(
        (
            r["first_name"].as_str(),
            r["address_line"].as_str(),
            r["city"].as_str(),
            r["birth_date"].as_str()
        ),
        (
            Some("Lea"),
            Some("1 rue Neuve"),
            Some("Lyon"),
            Some("2015-03-02")
        ),
        "a guardian reads their child's guardian_view fields: {r}"
    );
    assert_eq!(
        (&r["notes"], &r["hours_target"]),
        (&J::Null, &J::Null),
        "staff notes and fields outside the summary stay hidden from a guardian: {r}"
    );
    assert_eq!(
        (&r["months_since_entry"], &r["sessions_attended"]),
        (&J::Null, &J::Null),
        "a guardian reads no count of their child outside the summary, guardian fields or not: {r}"
    );
    reads_no_third_person(r);
    // Another learner of the same site: not theirs, nothing to read.
    let (st, _) = w.get(format!("/v1/records/individual/{oi}")).await;
    assert_eq!(
        st,
        StatusCode::NOT_FOUND,
        "a learner who is not their child"
    );
    // The list shows the child's address too, never the other learner's.
    assert_eq!(
        w.addresses().await,
        vec![J::from("1 rue Neuve")],
        "a guardian's list holds their child, with its address"
    );
}

/// A guardian who also reads the whole record (a remote coordinator: `view`, no `view_internal`) reads their child's
/// guardian fields through the guardian mask, and still no other person's.
#[tokio::test]
async fn a_guardian_who_reads_records_in_full_reads_only_their_childs_contacts() {
    let Some(w) = world(true).await else { return };
    let (st, j) = w.get(format!("/v1/records/individual/{}", w.ci)).await;
    assert_eq!(st, StatusCode::OK, "{j}");
    let r = j.get("record").unwrap_or(&j);
    assert_eq!(
        (
            r["address_line"].as_str(),
            r["hours_target"].as_i64(),
            &r["notes"]
        ),
        (Some("1 rue Neuve"), Some(20), &J::Null),
        "a guardian reading in full sees their child's contacts, never the notes: {r}"
    );
    reads_no_third_person(r);
    assert_eq!(
        w.addresses().await,
        vec![J::from("1 rue Neuve"), J::Null],
        "another learner's contacts stay hidden from a remote coordinator who is a parent"
    );
}
