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
use kernel_api::{ActorId, Clock, RequestCtx, TenantId, Uuid};
use serde_json::{Value as J, json};
use server::{AppState, DevAuth, app};
use tower::ServiceExt;

struct W {
    s: server::Shared,
    tok: String,
    /// The parent's child's record, and another learner's of the same site.
    ci: Uuid,
    oi: Uuid,
    /// The child's own user id (the record `ci`'s actor).
    child: Uuid,
    tenant: TenantId,
    site: Uuid,
    /// The parent's own user id.
    parent: Uuid,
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
        "exit_reason_label",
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
        child,
        tenant,
        site,
        parent,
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

impl W {
    async fn post(&self, path: &str, body: J) -> (StatusCode, J) {
        let req = Request::builder()
            .method("POST")
            .uri(path)
            .header("authorization", format!("Bearer {}", self.tok))
            .header("content-type", "application/json")
            .body(Body::from(body.to_string()))
            .unwrap();
        let resp = app(self.s.clone()).oneshot(req).await.unwrap();
        let st = resp.status();
        let b = resp.into_body().collect().await.unwrap().to_bytes();
        (st, serde_json::from_slice::<J>(&b).unwrap_or(J::Null))
    }
}

/// A parent creates the record of a child of theirs and writes its `guardian_view` fields, as they read them; a
/// staff-only internal field is refused, and so is a record whose person is not their child.
#[tokio::test]
async fn a_parent_writes_their_childs_guardian_fields_and_nothing_staff_only() {
    let Some(w) = world(false).await else { return };
    let (t, site) = (w.tenant.0, w.site);
    let (kid, stranger) = (Uuid::new_v4(), Uuid::new_v4());
    w._db
        .exec(&format!(
            "INSERT INTO memberships (tenant_id, id, actor_id, org_unit_id, role) VALUES \
             ('{t}', '{}', '{kid}', '{site}', 'learner'), ('{t}', '{}', '{stranger}', '{site}', 'learner');
             UPDATE memberships SET children = children || '[\"{kid}\"]'::jsonb \
             WHERE tenant_id = '{t}' AND role = 'parent'",
            Uuid::now_v7(),
            Uuid::now_v7()
        ))
        .await;
    let rec = |actor: Uuid, extra: J| {
        let mut r = json!({
            "site_id": site, "first_name": "Noa", "last_name": "Martin", "kind": "learner", "actor_id": actor,
            "birth_date": "2016-05-04", "address_line": "1 rue Neuve", "city": "Lyon"
        });
        r.as_object_mut()
            .unwrap()
            .extend(extra.as_object().unwrap().clone());
        r
    };
    let (st, j) = w
        .post("/v1/records/individual", rec(kid, json!({ "notes": "x" })))
        .await;
    assert_eq!(
        (st, j["code"].as_str()),
        (StatusCode::FORBIDDEN, Some("field.hidden")),
        "a parent never writes a staff-only field: {j}"
    );
    // Nor one a record rule reads (the exit reason's comment, k-person-rules): naming it still counts.
    let (st, j) = w
        .post(
            "/v1/records/individual",
            rec(kid, json!({ "exit_reason": "moved" })),
        )
        .await;
    assert_eq!(
        (st, j["code"].as_str()),
        (StatusCode::FORBIDDEN, Some("field.hidden")),
        "a parent never names a field a person rule reads: {j}"
    );
    // A person who is not their child is not theirs to add: refused by the policy and, since a create writes every
    // field, by the kernel binding guardian fields to the caller's own children.
    let plain = json!({
        "site_id": site, "first_name": "Ana", "last_name": "Roy", "kind": "learner", "actor_id": stranger
    });
    let (st, j) = w.post("/v1/records/individual", plain).await;
    assert_eq!(st, StatusCode::FORBIDDEN, "nobody else's record: {j}");
    let (st, j) = w.post("/v1/records/individual", rec(kid, json!({}))).await;
    assert_eq!(
        st,
        StatusCode::CREATED,
        "a parent writes their child's guardian fields: {j}"
    );
    assert_eq!(
        (j["birth_date"].as_str(), j["city"].as_str()),
        (Some("2016-05-04"), Some("Lyon")),
        "the answer shows them as a read does: {j}"
    );
}

/// A parent never reopens their child's access by adding a record (k-access-end): staff suspend the child's learner
/// record, and the parent's create of another learner record for that child is refused `identity.kind_held`, as is a
/// create for a child who already has one; and no create by a parent starts suspended or archived.
#[tokio::test]
async fn a_parent_adds_no_second_record_of_a_kind_and_none_closed() {
    let Some(w) = world(false).await else { return };
    let child = w.child;
    let rec = |status: &str| {
        json!({
            "site_id": w.site, "first_name": "Lea", "last_name": "Martin", "kind": "learner",
            "actor_id": child, "status": status
        })
    };
    let (st, j) = w.post("/v1/records/individual", rec("active")).await;
    assert_eq!(
        (st, j["code"].as_str()),
        (StatusCode::CONFLICT, Some("identity.kind_held")),
        "a second learner record for a child who has one: {j}"
    );
    w._db
        .exec(&format!(
            "UPDATE individuals SET status = 'suspended' WHERE id = '{}'",
            w.ci
        ))
        .await;
    let (st, j) = w.post("/v1/records/individual", rec("active")).await;
    assert_eq!(
        (st, j["code"].as_str()),
        (StatusCode::CONFLICT, Some("identity.kind_held")),
        "a parent reopens nothing staff closed: {j}"
    );
    let n = w
        ._db
        .scalar(&format!(
            "SELECT count(*) FROM individuals WHERE actor_id = '{child}'"
        ))
        .await;
    assert_eq!(n, 1, "nothing kept");
    // A new child of theirs, created closed: not theirs to decide.
    let (t, site, kid) = (w.tenant.0, w.site, Uuid::new_v4());
    w._db
        .exec(&format!(
            "INSERT INTO memberships (tenant_id, id, actor_id, org_unit_id, role) VALUES \
             ('{t}', '{}', '{kid}', '{site}', 'learner');
             UPDATE memberships SET children = children || '[\"{kid}\"]'::jsonb \
             WHERE tenant_id = '{t}' AND role = 'parent'",
            Uuid::now_v7()
        ))
        .await;
    for status in ["suspended", "archived"] {
        let mut r = rec(status);
        r["actor_id"] = json!(kid);
        let (st, j) = w.post("/v1/records/individual", r).await;
        assert_eq!(
            st,
            StatusCode::FORBIDDEN,
            "a parent creates a {status} record: {j}"
        );
    }
}

/// A parent adds their child's record on the pack's own list of who creates a pupil (`people.create_pupil_roles`),
/// and is refused once the agency's list leaves the parent out (k-create-roles): the list is the agency's.
#[tokio::test]
async fn a_parent_adds_a_child_only_while_the_agency_lists_parents() {
    let Some(w) = world(false).await else { return };
    let (t, site) = (w.tenant.0, w.site);
    let (kid, sib, admin) = (Uuid::new_v4(), Uuid::new_v4(), Uuid::new_v4());
    w._db
        .bootstrap_member(w.tenant, ActorId(admin), site, "coordinator", &[site])
        .await;
    w._db
        .exec(&format!(
            "INSERT INTO memberships (tenant_id, id, actor_id, org_unit_id, role) VALUES \
             ('{t}', '{}', '{kid}', '{site}', 'learner'), ('{t}', '{}', '{sib}', '{site}', 'learner');
             UPDATE memberships SET children = children || '[\"{kid}\", \"{sib}\"]'::jsonb \
             WHERE tenant_id = '{t}' AND role = 'parent'",
            Uuid::now_v7(),
            Uuid::now_v7()
        ))
        .await;
    let rec = |actor: Uuid| {
        json!({
            "site_id": site, "first_name": "Noa", "last_name": "Martin", "kind": "learner", "actor_id": actor
        })
    };
    let (st, j) = w.post("/v1/records/individual", rec(kid)).await;
    assert_eq!(st, StatusCode::CREATED, "the pack lists parents: {j}");
    w.s.kernel
        .set_tenant_setting(
            &RequestCtx::user(w.tenant, ActorId(admin)),
            "people.create_pupil_roles",
            json!(["manager"]),
        )
        .await
        .unwrap();
    let (st, j) = w.post("/v1/records/individual", rec(sib)).await;
    assert_eq!(
        (st, j["code"].as_str()),
        (StatusCode::FORBIDDEN, Some("access.forbidden")),
        "an agency that lists no parent: {j}"
    );
}

/// A parent adding their child never opens the record to readers beyond the site (k-parent-adds-child-fields): a
/// department, a programme or a follower (`managed_by`) is what lets other sites' coordinators read a person
/// (read_scopes.cedar), and none is the parent's to set. A follower is refused with an account and without one: on a
/// create, `manager` holds for any follower named. The same child without them is added.
#[tokio::test]
async fn a_parent_adds_a_child_the_site_alone_reads() {
    let Some(w) = world(false).await else { return };
    let (t, site, kid) = (w.tenant.0, w.site, Uuid::new_v4());
    let (programme, staff, staff_bare, staff_actor) = (
        Uuid::now_v7(),
        Uuid::new_v4(),
        Uuid::new_v4(),
        Uuid::new_v4(),
    );
    // The parent is also a coordinator at another site, so they see that site's staff and may name one.
    let site_b = Uuid::new_v4();
    w._db
        .add_org_named(w.tenant, &[(site_b, None, "South site")])
        .await;
    w._db
        .bootstrap_member(
            w.tenant,
            ActorId(w.parent),
            site_b,
            "coordinator",
            &[site_b],
        )
        .await;
    w._db
        .exec(&format!(
            "INSERT INTO memberships (tenant_id, id, actor_id, org_unit_id, role) VALUES \
             ('{t}', '{}', '{kid}', '{site}', 'learner');
             UPDATE memberships SET children = children || '[\"{kid}\"]'::jsonb \
             WHERE tenant_id = '{t}' AND role = 'parent';
             INSERT INTO programmes (tenant_id, id, label, status) VALUES ('{t}', '{programme}', 'Reading', 'active');
             INSERT INTO individuals (tenant_id, id, site_id, first_name, last_name, kind, actor_id) VALUES \
             ('{t}', '{staff}', '{site_b}', 'Ada', 'Staff', 'staff', '{staff_actor}'), \
             ('{t}', '{staff_bare}', '{site_b}', 'Bo', 'Staff', 'staff', NULL);",
            Uuid::now_v7()
        ))
        .await;
    let rec = || {
        json!({
            "site_id": site, "first_name": "Noa", "last_name": "Martin", "kind": "learner", "actor_id": kid
        })
    };
    for (field, value, by) in [
        ("department", json!("North"), "a department"),
        ("programme_id", json!(programme), "a programme"),
        ("managed_by", json!(staff), "a follower with an account"),
        ("managed_by", json!(staff_bare), "a follower without one"),
    ] {
        let mut body = rec();
        body[field] = value;
        let (st, j) = w.post("/v1/records/individual", body).await;
        assert_eq!(
            (st, j["code"].as_str()),
            (StatusCode::FORBIDDEN, Some("access.forbidden")),
            "a parent opens their child beyond the site by {by}: {j}"
        );
    }
    let (st, j) = w.post("/v1/records/individual", rec()).await;
    assert_eq!(
        st,
        StatusCode::CREATED,
        "the child the site alone reads: {j}"
    );
}
