//! A person's own picture (k-person-picture, the tutoring pack's individual `picture`, a file field of ADR 031) over
//! HTTP: the person, and only they, sets and removes it on their own record (`self_update`, `own_only`); it is read wherever their
//! name is: by staff who read the record, by the person, and by a guardian who reads their child as a summary
//! (`access.summary`). A person who may not read the name gets the answer of an unknown file.
#![cfg(feature = "testkit")]

use std::collections::BTreeMap;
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

/// A PNG, a JPEG and a PDF as the kernel tells them apart: by their first bytes.
const PNG: &[u8] = b"\x89PNG\r\n\x1a\n-a picture";
const JPEG: &[u8] = b"\xFF\xD8\xFF-another picture";
const PDF: &[u8] = b"%PDF-1.7\n-not a picture";
const WEBP: &[u8] = b"RIFF\x10\0\0\0WEBPVP8 -a third picture";
/// The field's limit (individual.yaml `picture`, `file.max_mb: 2`), under the platform's `files.max_bytes`.
const PICTURE_MAX: usize = 2 << 20;

struct W {
    s: server::Shared,
    tok: BTreeMap<&'static str, String>,
    /// The tutor's own record, the parent's child's, and another learner's of the same site.
    tutor: Uuid,
    child: Uuid,
    other: Uuid,
    _db: TestDb,
}

struct Answer {
    status: StatusCode,
    kind: Option<String>,
    body: Vec<u8>,
}

impl Answer {
    fn json(&self) -> J {
        serde_json::from_slice(&self.body).unwrap_or(J::Null)
    }
}

impl W {
    async fn call(&self, method: &str, path: &str, who: &str, body: &[u8]) -> Answer {
        let req = Request::builder()
            .method(method)
            .uri(path)
            .header("authorization", format!("Bearer {}", self.tok[who]))
            .body(Body::from(body.to_vec()))
            .unwrap();
        let resp = app(self.s.clone()).oneshot(req).await.unwrap();
        let status = resp.status();
        let kind = (resp.headers().get("content-type")).map(|v| v.to_str().unwrap().to_string());
        let body = resp
            .into_body()
            .collect()
            .await
            .unwrap()
            .to_bytes()
            .to_vec();
        Answer { status, kind, body }
    }

    fn file(id: Uuid) -> String {
        format!("/v1/files/individual/{id}/picture")
    }

    async fn put(&self, who: &str, id: Uuid, bytes: &[u8]) -> Answer {
        let path = format!("{}?name=me.png", Self::file(id));
        self.call("PUT", &path, who, bytes).await
    }

    async fn get(&self, who: &str, id: Uuid) -> Answer {
        self.call("GET", &Self::file(id), who, b"").await
    }

    /// The record's `picture` as `who` reads it.
    async fn shown(&self, who: &str, id: Uuid) -> J {
        let a = self
            .call("GET", &format!("/v1/records/individual/{id}"), who, b"")
            .await;
        assert_eq!(
            a.status,
            StatusCode::OK,
            "{} reads record {id}: {}",
            who,
            a.json()
        );
        let j = a.json();
        j.get("record").unwrap_or(&j)["picture"].clone()
    }
}

/// A tutor of a site with their own record; a parent of one learner of that site, next to another learner; and a
/// coordinator of the site.
async fn world() -> Option<W> {
    let db = TestDb::new().await?;
    let tenant = TenantId(Uuid::new_v4());
    db.add_tenant(tenant, true).await;
    let site = Uuid::new_v4();
    db.add_org_named(tenant, &[(site, None, "North site")])
        .await;
    let users: BTreeMap<&'static str, Uuid> = ["tutor", "parent", "child", "other", "coord"]
        .into_iter()
        .map(|k| (k, Uuid::new_v4()))
        .collect();
    db.bootstrap_member(tenant, ActorId(users["tutor"]), site, "tutor", &[])
        .await;
    db.bootstrap_member(
        tenant,
        ActorId(users["coord"]),
        site,
        "coordinator",
        &[site],
    )
    .await;
    db.add_guardian(tenant, ActorId(users["parent"]), site, &[users["child"]])
        .await;
    let (t, ti, ci, oi) = (tenant.0, Uuid::new_v4(), Uuid::new_v4(), Uuid::new_v4());
    let (tu, cu, ou) = (users["tutor"], users["child"], users["other"]);
    db.exec(&format!(
        "INSERT INTO memberships (tenant_id, id, actor_id, org_unit_id, role) VALUES \
         ('{t}', '{}', '{cu}', '{site}', 'learner'), ('{t}', '{}', '{ou}', '{site}', 'learner');
         INSERT INTO individuals (tenant_id, id, site_id, first_name, last_name, kind, actor_id) VALUES \
         ('{t}', '{ti}', '{site}', 'Ana', 'Roux', 'tutor', '{tu}'), \
         ('{t}', '{ci}', '{site}', 'Lea', 'Martin', 'learner', '{cu}'), \
         ('{t}', '{oi}', '{site}', 'Tom', 'Petit', 'learner', '{ou}');",
        Uuid::now_v7(),
        Uuid::now_v7(),
    ))
    .await;
    let clock: Arc<dyn Clock> = Arc::new(SystemClock);
    let man = manifest::tutoring();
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
    let mut tok = BTreeMap::new();
    for (who, u) in &users {
        tok.insert(*who, s.auth.issue(tenant, ActorId(*u), 3600).unwrap());
    }
    Some(W {
        s,
        tok,
        tutor: ti,
        child: ci,
        other: oi,
        _db: db,
    })
}

/// The row's DONE text: a person sets their picture, it shows, they remove it. Staff who read the record read it too.
#[tokio::test]
async fn a_person_sets_shows_and_removes_their_own_picture() {
    let Some(w) = world().await else {
        return;
    };
    let me = w.tutor;
    let a = w.put("tutor", me, PNG).await;
    assert_eq!(
        (a.status, a.json()["type"].as_str()),
        (StatusCode::OK, Some("png")),
        "A PERSON SETS THEIR OWN PICTURE: {}",
        a.json()
    );
    let a = w.get("tutor", me).await;
    assert_eq!(
        (a.status, a.kind.as_deref(), a.body.as_slice()),
        (StatusCode::OK, Some("image/png"), PNG),
        "a person reads back their own picture"
    );
    assert_eq!(
        w.shown("tutor", me).await["type"],
        "png",
        "their record shows it"
    );
    let a = w.get("coord", me).await;
    assert_eq!(
        (a.status, a.body.as_slice()),
        (StatusCode::OK, PNG),
        "staff who read the tutor's name read their picture"
    );
    // A second picture replaces the first, in each image type the field takes; a file that is no picture, or one
    // over the field's limit, is refused and the picture stays.
    let a = w.put("tutor", me, WEBP).await;
    assert_eq!(
        (a.status, a.json()["type"].as_str()),
        (StatusCode::OK, Some("webp")),
        "A PICTURE MAY BE A WEBP: {}",
        a.json()
    );
    assert_eq!(w.put("tutor", me, JPEG).await.status, StatusCode::OK);
    let mut big = PNG.to_vec();
    big.resize(PICTURE_MAX + 1, b'x');
    let a = w.put("tutor", me, &big).await;
    assert_eq!(
        (a.status, a.json()["code"].as_str()),
        (StatusCode::PAYLOAD_TOO_LARGE, Some("file.too_large")),
        "A PICTURE OVER 2 MB IS REFUSED: {}",
        a.json()
    );
    big.truncate(PICTURE_MAX);
    assert_eq!(
        w.put("tutor", me, &big).await.status,
        StatusCode::OK,
        "2 MB exactly is taken"
    );
    assert_eq!(w.put("tutor", me, JPEG).await.status, StatusCode::OK);
    let a = w.put("tutor", me, PDF).await;
    assert_eq!(
        (a.status, a.json()["code"].as_str()),
        (StatusCode::UNPROCESSABLE_ENTITY, Some("file.type_refused")),
        "a picture is an image: {}",
        a.json()
    );
    assert_eq!(
        w.get("tutor", me).await.body,
        JPEG,
        "the refused file left the picture as it was"
    );
    let a = w.call("DELETE", &W::file(me), "tutor", b"").await;
    assert!(
        a.status.is_success(),
        "a person removes their own picture: {}",
        a.json()
    );
    assert_eq!(
        w.get("tutor", me).await.status,
        StatusCode::NOT_FOUND,
        "a removed picture is gone"
    );
    assert_eq!(
        w.shown("tutor", me).await,
        J::Null,
        "and their record shows none"
    );
}

/// A guardian reads their child's picture, as they read the child's name (the summary); a learner who is not their
/// child is unknown to them, picture included. Nobody sets another person's picture as themself, staff included.
#[tokio::test]
async fn a_picture_is_read_by_whoever_reads_the_name_and_no_one_else() {
    let Some(w) = world().await else {
        return;
    };
    let a = w.put("child", w.child, PNG).await;
    assert_eq!(
        a.status,
        StatusCode::OK,
        "a learner sets their own picture: {}",
        a.json()
    );
    let a = w.put("other", w.other, JPEG).await;
    assert_eq!(
        a.status,
        StatusCode::OK,
        "another learner sets theirs: {}",
        a.json()
    );
    let a = w.get("parent", w.child).await;
    assert_eq!(
        (a.status, a.body.as_slice()),
        (StatusCode::OK, PNG),
        "A GUARDIAN WHO READS THEIR CHILD'S NAME READS THEIR PICTURE: {}",
        a.json()
    );
    assert_eq!(
        w.shown("parent", w.child).await["type"],
        "png",
        "the child's summary shows it"
    );
    // The other learner: no name, so no picture, the answer of a file that does not exist.
    let name = w
        .call(
            "GET",
            &format!("/v1/records/individual/{}", w.other),
            "parent",
            b"",
        )
        .await;
    assert_eq!(
        name.status,
        StatusCode::NOT_FOUND,
        "the parent reads no other learner's name"
    );
    let a = w.get("parent", w.other).await;
    assert_eq!(
        (a.status, a.body.len() < 200),
        (StatusCode::NOT_FOUND, true),
        "A PERSON WHO MAY NOT READ THE NAME IS REFUSED THE PICTURE: {} {:?}",
        a.status,
        String::from_utf8_lossy(&a.body)
    );
    for (who, id) in [("tutor", w.child), ("child", w.tutor), ("parent", w.child)] {
        let a = w.put(who, id, PNG).await;
        assert!(
            !a.status.is_success(),
            "{who} set someone else's picture as themself: {}",
            a.json()
        );
    }
    // Staff who edit the record and read the picture still neither replace nor remove it (`own_only`).
    assert_eq!(
        w.get("coord", w.child).await.body,
        PNG,
        "staff read the child's picture"
    );
    let put = w.put("coord", w.child, JPEG).await;
    let del = w.call("DELETE", &W::file(w.child), "coord", b"").await;
    assert_eq!(
        (put.status.is_success(), del.status.is_success()),
        (false, false),
        "A PERSON'S PICTURE IS THEIRS, NOT STAFF'S TO SET OR REMOVE: {} {}",
        put.json(),
        del.json()
    );
    assert_eq!(
        w.get("parent", w.child).await.body,
        PNG,
        "the child's picture is still their own"
    );
}
