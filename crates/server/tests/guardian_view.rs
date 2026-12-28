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
    world_in(remote, manifest::tutoring()).await
}

async fn world_in(remote: bool, man: &'static manifest::Manifest) -> Option<W> {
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
        kernel: Arc::new(db.kernel_on(clock.clone(), man)),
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

impl W {
    /// A PATCH with the version as the parent reads it: a summary of their child carries it, or no guardian could
    /// write.
    async fn patch(&self, id: Uuid, mut body: J) -> (StatusCode, J) {
        let (_, cur) = self.get(format!("/v1/records/individual/{id}")).await;
        body["version"] = cur["version"].clone();
        self.send_patch(id, body).await
    }
    /// A PATCH of a record they do not read at all, with its stored version: only access decides.
    async fn patch_blind(&self, id: Uuid, mut body: J) -> (StatusCode, J) {
        let v = self
            ._db
            .scalar(&format!(
                "SELECT version::bigint FROM individuals WHERE id = '{id}'"
            ))
            .await;
        body["version"] = json!(v);
        self.send_patch(id, body).await
    }
    async fn send_patch(&self, id: Uuid, body: J) -> (StatusCode, J) {
        let req = Request::builder()
            .method("PATCH")
            .uri(format!("/v1/records/individual/{id}"))
            .header("authorization", format!("Bearer {}", self.tok))
            .header("content-type", "application/json")
            .body(Body::from(body.to_string()))
            .unwrap();
        let resp = app(self.s.clone()).oneshot(req).await.unwrap();
        let st = resp.status();
        let b = resp.into_body().collect().await.unwrap().to_bytes();
        (st, serde_json::from_slice::<J>(&b).unwrap_or(J::Null))
    }
    async fn stored(&self, id: Uuid, cols: &str, want: &str) -> bool {
        // As the owner: the stored row, whatever the parent reads.
        let n = self
            ._db
            .scalar(&format!(
                "SELECT count(*) FROM individuals WHERE id = '{id}' AND concat_ws('|', {cols}) = '{want}'"
            ))
            .await;
        n == 1
    }
}

/// A parent edits their child's names and the fields they read of them (`guardian_update`), on a record they read as
/// a summary only; never the site, the status, the kind, the account or a staff-only field, and never another
/// learner's record. The answer is the record as they read it.
#[tokio::test]
async fn a_parent_edits_their_childs_names_and_contacts_and_nothing_else() {
    let Some(w) = world(false).await else { return };
    let (st, j) = w
        .patch(
            w.ci,
            json!({ "first_name": "Léa", "city": "Lille", "birth_date": "2015-03-03" }),
        )
        .await;
    assert_ne!(
        st,
        StatusCode::NOT_FOUND,
        "a guardian edit reaches their child's summary-only row: {j}"
    );
    assert_ne!(
        st,
        StatusCode::UNPROCESSABLE_ENTITY,
        "a guardian edit names the version their child's summary carries: {j}"
    );
    assert_ne!(
        st,
        StatusCode::FORBIDDEN,
        "a guardian edit keeps their child's row in their reach: {j}"
    );
    assert_eq!(
        st,
        StatusCode::OK,
        "a parent edits their child's name and contacts: {j}"
    );
    assert_eq!(
        (
            j["first_name"].as_str(),
            j["city"].as_str(),
            &j["notes"],
            &j["hours_target"]
        ),
        (Some("Léa"), Some("Lille"), &J::Null, &J::Null),
        "a guardian edit answers with the record as they read it, never the staff-only or full-view fields: {j}"
    );
    reads_no_third_person(&j);
    // Their write names the version it was computed from, as any other.
    let (_, cur) = w.get(format!("/v1/records/individual/{}", w.ci)).await;
    let stale = cur["version"].as_i64().unwrap_or_default() - 1;
    let (st, j) = w
        .send_patch(w.ci, json!({ "city": "Paris", "version": stale }))
        .await;
    assert_eq!(
        (st, j["code"].as_str()),
        (StatusCode::CONFLICT, Some("record.stale")),
        "a guardian edit from an older version: {j}"
    );
    // The flag the screens read, on their child's row; never `edit`.
    let (_, list) = w.get("/v1/records/individual".into()).await;
    let row = list["items"]
        .as_array()
        .and_then(|i| i.iter().find(|r| r["id"] == json!(w.ci)))
        .cloned()
        .unwrap_or(J::Null);
    assert_eq!(
        (&row["_can"]["guardian_update"], &row["_can"]["edit"]),
        (&json!(true), &json!(false)),
        "a parent's flag on their child's row: {list}"
    );
    assert!(
        w.stored(w.ci, "first_name, city, birth_date", "Léa|Lille|2015-03-03")
            .await,
        "stored"
    );
    let other = Uuid::new_v4();
    for (body, why) in [
        (json!({ "site_id": other }), "the site"),
        (json!({ "status": "archived" }), "the status"),
        (json!({ "kind": "tutor" }), "the kind"),
        (json!({ "actor_id": other }), "the account"),
        (json!({ "notes": "mine" }), "a staff-only field"),
        (
            json!({ "first_name": "Léo", "notes": "mine" }),
            "a staff-only field beside a name",
        ),
        (
            json!({ "hours_target": 1 }),
            "a field a guardian does not read",
        ),
    ] {
        let (st, j) = w.patch(w.ci, body).await;
        assert!(
            st == StatusCode::NOT_FOUND || st == StatusCode::FORBIDDEN,
            "NOT FOR A GUARDIAN: {why} ({st}): {j}"
        );
    }
    let kept = format!("Léa|{}|learner|staff only|20", w.site);
    assert!(
        w.stored(
            w.ci,
            "first_name, site_id::text, kind, notes, hours_target::text",
            &kept
        )
        .await,
        "nothing else changed"
    );
    let (st, j) = w.patch_blind(w.oi, json!({ "first_name": "Tim" })).await;
    assert_eq!(st, StatusCode::NOT_FOUND, "another learner's record: {j}");
    assert!(w.stored(w.oi, "first_name", "Tom").await, "untouched");
    // A child staff have archived is theirs to read, no longer to change.
    w._db
        .exec(&format!(
            "UPDATE individuals SET status = 'archived' WHERE tenant_id = '{}' AND id = '{}'",
            w.tenant.0, w.ci
        ))
        .await;
    // The version as stored: a guardian who may no longer edit the row is not shown it.
    let version = w
        ._db
        .scalar(&format!(
            "SELECT version FROM individuals WHERE id = '{}'",
            w.ci
        ))
        .await;
    let (st, j) = w
        .send_patch(w.ci, json!({ "city": "Arras", "version": version }))
        .await;
    assert_eq!(
        st,
        StatusCode::FORBIDDEN,
        "a parent changes nothing on a child staff have archived: {j}"
    );
    assert!(
        w.stored(w.ci, "city", "Lille").await,
        "the archived child's record is unchanged"
    );
}

/// The tutoring pack with two of its files edited (`path` ends with it).
/// A pack file (its path's end) and how to edit it.
type FileEdit<'a> = (&'a str, &'a dyn Fn(&str) -> String);

fn pack(edits: &[FileEdit]) -> &'static manifest::Manifest {
    let owned: Vec<(String, String)> = manifest::tutoring_sources()
        .files
        .iter()
        .map(|(p, t)| {
            let t = match edits.iter().find(|(e, _)| p.ends_with(e)) {
                Some((_, f)) => f(t),
                None => t.to_string(),
            };
            (p.to_string(), t)
        })
        .collect();
    let m = manifest::Manifest::from_sources(&manifest::Sources {
        files: owned
            .iter()
            .map(|(p, t)| (p.as_str(), t.as_str()))
            .collect(),
    })
    .unwrap_or_else(|e| panic!("{e}"));
    Box::leak(Box::new(m))
}

/// Once staff validate the file (`self_update.until`), its answers are staff's again for a guardian as for the person: a
/// guardian edits their child's other fields still, and their flag is off on that row.
#[tokio::test]
async fn a_guardian_leaves_a_validated_files_answers_to_staff() {
    let Some(w) = world(false).await else { return };
    w._db
        .exec(&format!(
            "UPDATE individuals SET record_validated_on = '2026-12-01' WHERE id = '{}'",
            w.ci
        ))
        .await;
    let (st, j) = w.patch(w.ci, json!({ "city": "Probeville" })).await;
    assert_eq!(
        st,
        StatusCode::FORBIDDEN,
        "A GUARDIAN CHANGES AN ANSWER OF A VALIDATED FILE: {j}"
    );
    assert!(
        !w.stored(w.ci, "city", "Probeville").await,
        "A GUARDIAN CHANGES AN ANSWER OF A VALIDATED FILE"
    );
    let (_, list) = w.get("/v1/records/individual".into()).await;
    let row = (list["items"].as_array())
        .and_then(|i| i.iter().find(|r| r["id"] == json!(w.ci)))
        .cloned()
        .unwrap_or(J::Null);
    assert_eq!(
        row["_can"]["guardian_update"],
        json!(false),
        "A GUARDIAN'S FLAG IS ON FOR A VALIDATED FILE: {list}"
    );
    let (st, j) = w.patch(w.ci, json!({ "first_name": "Léa" })).await;
    assert_eq!(
        st,
        StatusCode::OK,
        "a guardian edits a validated file's other fields: {j}"
    );
}

/// The kernel's own walls of a guardian edit, under a pack that grants too much: its policies let a parent edit any
/// learner as a guardian, and a rule of the record reads a field a guardian does not read. The edit stays bound to
/// their own children, and it never sets or checks a field they do not read, whatever the pack grants.
#[tokio::test]
async fn a_guardian_edit_stays_on_their_children_and_on_what_they_read() {
    let wide: &dyn Fn(&str) -> String = &|t| {
        format!(
            "{t}\npermit (principal in Role::\"parent\", action == Action::\"view_summary\", resource is Individual) when {{ resource.tenant == principal.tenant }};\n\
             permit (principal in Role::\"parent\", action == Action::\"guardian_update\", resource is Individual) when {{ resource.tenant == principal.tenant }};\n"
        )
    };
    let rule: &dyn Fn(&str) -> String = &|t| {
        t.replacen(
            "\nrules:\n",
            "\nrules:\n  - { require: \"record.hours_target == null || record.hours_target > 0\", refused: individual.name_too_short, on_set: [last_name] }\n",
            1,
        )
    };
    let man = pack(&[
        ("access/policies.d/individual.cedar", wide),
        ("blueprints/individual.yaml", rule),
    ]);
    let Some(w) = world_in(false, man).await else {
        return;
    };
    let (st, j) = w.patch_blind(w.oi, json!({ "first_name": "Tim" })).await;
    assert_eq!(
        st,
        StatusCode::FORBIDDEN,
        "a guardian edit of a learner who is not their child, under policies that grant it: {j}"
    );
    let (st, j) = w.patch(w.ci, json!({ "last_name": "Marin" })).await;
    assert_eq!(
        (st, j["code"].as_str(), j["params"]["field"].as_str()),
        (
            StatusCode::FORBIDDEN,
            Some("field.hidden"),
            Some("hours_target")
        ),
        "a guardian edit whose rule reads a field they do not read: {j}"
    );
    let (st, j) = w.patch(w.ci, json!({ "first_name": "Léa" })).await;
    assert_eq!(st, StatusCode::OK, "the rest of the edit still works: {j}");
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
