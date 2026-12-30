//! File fields over HTTP (ADR 031): `/v1/files/{entity}/{id}/{field}` on a real database, with the tutoring pack's
//! partner `agreement` (a PDF, internal, staff only). Upload and delete are the record's edit, download its view:
//! managers and coordinators keep the partner and its file, a remote coordinator keeps the partner without its internal
//! file, a tutor and another agency get the answer of an unknown file. A download is an attachment, never sniffed,
//! under a sandboxing CSP. The upload's body limit is `files.max_bytes`, not `edge.body_max_bytes` (which stays for
//! JSON bodies), and a declared length over it is refused before the body is read.
#![cfg(feature = "testkit")]

use std::collections::BTreeMap;
use std::sync::Arc;

use adapter_channels::CaptureChannels;
use axum::body::Body;
use axum::http::{HeaderMap, Request, StatusCode};
use http_body_util::BodyExt;
use kernel::SystemClock;
use kernel::testkit::TestDb;
use kernel_api::{
    ActorId, Clock, FileAt, Files, PortError, Record, RecordId, Records, RequestCtx, TenantId,
    Uuid, Value, Write,
};
use serde_json::{Value as J, json};
use server::{AppState, DevAuth, Shared, app};
use tower::ServiceExt;

const PEOPLE: [&str; 5] = ["manager", "coord", "remote", "tutor", "other"];
/// The platform's limits here: a JSON body of at most 1 KiB, a file of at most 4 KiB.
const EDGE_MAX: u64 = 1024;
const FILE_MAX: u64 = 4096;

struct W {
    s: Shared,
    _db: TestDb,
    tok: BTreeMap<&'static str, String>,
    tenant: TenantId,
    other_tenant: TenantId,
    id: BTreeMap<&'static str, Uuid>,
}

async fn world() -> Option<W> {
    world_with(manifest::tutoring()).await
}

/// The tutoring pack with the partner's agreement written once (`file.once`).
fn agreement_once() -> &'static manifest::Manifest {
    let owned: Vec<(String, String)> = manifest::tutoring_sources()
        .files
        .iter()
        .map(|(p, t)| {
            let t = match *p {
                "packs/tutoring/blueprints/partner.yaml" => {
                    let from = "file: { max_mb: 10, types: [pdf] }";
                    assert!(t.contains(from), "the partner's agreement changed");
                    t.replacen(from, "file: { max_mb: 10, types: [pdf], once: true }", 1)
                }
                _ => t.to_string(),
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

async fn world_with(man: &'static manifest::Manifest) -> Option<W> {
    let db = TestDb::new().await?;
    let tenant = TenantId(Uuid::new_v4());
    db.add_tenant(tenant, true).await;
    let (net, site) = (Uuid::new_v4(), Uuid::new_v4());
    db.add_org_named(
        tenant,
        &[(net, None, "Network"), (site, Some(net), "North site")],
    )
    .await;
    let id: BTreeMap<&'static str, Uuid> = PEOPLE.iter().map(|k| (*k, Uuid::new_v4())).collect();
    for (who, unit, role, scope) in [
        ("manager", net, "manager", vec![]),
        ("coord", site, "coordinator", vec![site]),
        ("remote", site, "remote_coordinator", vec![site]),
        ("tutor", site, "tutor", vec![]),
    ] {
        db.bootstrap_member(tenant, ActorId(id[who]), unit, role, &scope)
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
    let clock: Arc<dyn Clock> = test_clock.clone();
    let kernel = db
        .kernel_on(clock.clone(), man)
        .with_platform_setting("edge.body_max_bytes", json!(EDGE_MAX))
        .unwrap()
        .with_platform_setting("files.max_bytes", json!(FILE_MAX))
        .unwrap();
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
    let mut tok = BTreeMap::new();
    for who in PEOPLE {
        let t = if who == "other" { other_tenant } else { tenant };
        tok.insert(who, s.auth.issue(t, ActorId(id[who]), 3600).unwrap());
    }
    Some(W {
        s,
        _db: db,
        tok,
        tenant,
        other_tenant,
        id,
    })
}

struct Answer {
    status: StatusCode,
    headers: HeaderMap,
    body: Vec<u8>,
}

impl Answer {
    fn json(&self) -> J {
        serde_json::from_slice(&self.body).unwrap_or(J::Null)
    }
}

impl W {
    async fn send(&self, req: Request<Body>) -> Answer {
        let resp = app(self.s.clone()).oneshot(req).await.unwrap();
        let (status, headers) = (resp.status(), resp.headers().clone());
        let body = resp
            .into_body()
            .collect()
            .await
            .unwrap()
            .to_bytes()
            .to_vec();
        Answer {
            status,
            headers,
            body,
        }
    }

    fn req(&self, method: &str, path: &str, who: &str) -> axum::http::request::Builder {
        let b = Request::builder().method(method).uri(path);
        match who {
            "" => b,
            _ => b.header("authorization", format!("Bearer {}", self.tok[who])),
        }
    }

    async fn call(&self, method: &str, path: &str, who: &str, body: Vec<u8>) -> Answer {
        self.send(self.req(method, path, who).body(Body::from(body)).unwrap())
            .await
    }

    async fn partner(&self) -> String {
        let body = json!({ "kind": "partner", "name": "North club" }).to_string();
        let req = self
            .req("POST", "/v1/records/partner", "manager")
            .header("content-type", "application/json")
            .body(Body::from(body))
            .unwrap();
        let a = self.send(req).await;
        assert_eq!(a.status, StatusCode::CREATED, "{}", a.json());
        a.json()["id"].as_str().expect("id").to_string()
    }
}

/// A PDF of `n` bytes.
fn pdf(n: usize) -> Vec<u8> {
    let mut b = b"%PDF-1.7\n".to_vec();
    b.resize(n, b' ');
    b
}

#[tokio::test]
async fn a_file_goes_up_and_down_through_its_records_access() {
    let Some(w) = world().await else {
        return;
    };
    let id = w.partner().await;
    let path = format!("/v1/files/partner/{id}/agreement");
    let up = format!("{path}?name=signed%20agreement.pdf");

    // Only who edits the record and reads the file uploads; a remote coordinator (the file is hidden from them), a tutor
    // and another agency change nothing.
    for who in ["remote", "tutor", "other"] {
        let a = w.call("PUT", &up, who, pdf(2000)).await;
        assert!(!a.status.is_success(), "{who} uploads: {}", a.status);
    }
    let a = w.call("PUT", &up, "coord", pdf(2000)).await;
    assert_eq!(a.status, StatusCode::OK, "{}", a.json());
    let meta = a.json();
    assert_eq!(meta["type"], "pdf");
    assert_eq!(meta["size"], 2000);
    assert_eq!(meta["name"], "signed agreement.pdf");

    // They download it, as an attachment that is never sniffed or run.
    let a = w.call("GET", &path, "coord", vec![]).await;
    assert_eq!(a.status, StatusCode::OK);
    assert_eq!(a.body, pdf(2000));
    let h = |k: &str| a.headers.get(k).and_then(|v| v.to_str().ok()).unwrap_or("");
    assert_eq!(h("content-type"), "application/pdf");
    assert!(
        h("content-disposition").starts_with("attachment;"),
        "ADR 031: a download was not an attachment: {}",
        h("content-disposition")
    );
    assert_eq!(
        h("x-content-type-options"),
        "nosniff",
        "ADR 031: a download may be sniffed"
    );
    assert_eq!(
        h("cache-control"),
        "private, no-store",
        "ADR 031: a download may be kept by a cache"
    );
    assert!(
        h("content-security-policy").contains("sandbox")
            && h("content-security-policy").contains("default-src 'none'"),
        "ADR 031: a download had no sandboxing CSP: {}",
        h("content-security-policy")
    );

    // Hidden from a tutor and another agency, and from no one signed in: the answer of an unknown file.
    for who in ["tutor", "other"] {
        let a = w.call("GET", &path, who, vec![]).await;
        assert_eq!(a.status, StatusCode::NOT_FOUND, "{who} downloads");
    }
    let unknown = format!("/v1/files/partner/{}/agreement", Uuid::new_v4());
    let a = w.call("GET", &unknown, "manager", vec![]).await;
    assert_eq!(a.status, StatusCode::NOT_FOUND, "an unknown record");
    let a = w.call("GET", &path, "", vec![]).await;
    assert_eq!(a.status, StatusCode::UNAUTHORIZED, "no one signed in");

    // Who does not read the file cannot delete it; the manager can, and the file is gone.
    let a = w.call("DELETE", &path, "remote", vec![]).await;
    assert!(!a.status.is_success(), "deleted unseen: {}", a.status);
    let a = w.call("DELETE", &path, "manager", vec![]).await;
    assert_eq!(a.status, StatusCode::NO_CONTENT);
    let a = w.call("GET", &path, "manager", vec![]).await;
    assert_eq!(a.status, StatusCode::NOT_FOUND, "a deleted file");
}

#[tokio::test]
async fn an_upload_takes_the_files_limit_not_the_json_one() {
    let Some(w) = world().await else {
        return;
    };
    let id = w.partner().await;
    let path = format!("/v1/files/partner/{id}/agreement");

    // Over the JSON limit, under the files one: stored.
    let a = w.call("PUT", &path, "manager", pdf(3000)).await;
    assert_eq!(
        a.status,
        StatusCode::OK,
        "ADR 031: an upload under files.max_bytes was held to edge.body_max_bytes: {}",
        a.json()
    );
    // The JSON limit still holds everywhere else.
    let patch = json!({ "notes": "x".repeat(2000) }).to_string();
    let req = w
        .req("PATCH", &format!("/v1/records/partner/{id}"), "manager")
        .header("content-type", "application/json")
        .body(Body::from(patch))
        .unwrap();
    assert_eq!(w.send(req).await.status, StatusCode::PAYLOAD_TOO_LARGE);

    // Over the files limit: refused, and a declared length over it before a byte of the body is read.
    let a = w.call("PUT", &path, "manager", pdf(5000)).await;
    assert_eq!(a.status, StatusCode::PAYLOAD_TOO_LARGE, "{}", a.json());
    // A body that never comes: answered at once only if the declared length was refused unread.
    let (_held, body) = http_body_util::Channel::<axum::body::Bytes, std::io::Error>::new(1);
    let req = w
        .req("PUT", &path, "manager")
        .header("content-length", "5000")
        .body(Body::new(body))
        .unwrap();
    let a = tokio::time::timeout(std::time::Duration::from_secs(10), w.send(req))
        .await
        .expect("ADR 031: a declared length over files.max_bytes was read");
    assert_eq!(a.status, StatusCode::PAYLOAD_TOO_LARGE);
    assert_eq!(a.json()["params"]["max"], FILE_MAX, "{}", a.json());
}

/// A field written once (`file.once`, a signed copy): its first upload stays. A second upload and a delete are refused
/// `file.written_once`, by the manager as by anyone, and the first bytes still download; of two first uploads at
/// once, one is kept and the other refused.
#[tokio::test]
async fn a_file_written_once_is_never_replaced_or_deleted() {
    let Some(w) = world_with(agreement_once()).await else {
        return;
    };
    let id = w.partner().await;
    let path = format!("/v1/files/partner/{id}/agreement");
    let up = format!("{path}?name=signed.pdf");
    let a = w.call("PUT", &up, "manager", pdf(2000)).await;
    assert_eq!(a.status, StatusCode::OK, "the first upload: {}", a.json());
    let a = w.call("PUT", &up, "manager", pdf(1500)).await;
    assert_eq!(
        (a.status, a.json()["code"].clone()),
        (StatusCode::CONFLICT, json!("file.written_once")),
        "a second upload replaces the first"
    );
    let a = w.call("DELETE", &path, "manager", vec![]).await;
    assert_eq!(
        (a.status, a.json()["code"].clone()),
        (StatusCode::CONFLICT, json!("file.written_once")),
        "a delete removes a file written once"
    );
    let a = w.call("GET", &path, "manager", vec![]).await;
    assert_eq!(
        (a.status, a.body.len()),
        (StatusCode::OK, 2000),
        "the first upload is still there, unchanged"
    );
    assert_eq!(a.body, pdf(2000), "the first upload's bytes");
    // Who may not see or edit the record learns nothing of its file: the same answer with a file or without one.
    let bare = w.partner().await;
    let bare_up = format!("/v1/files/partner/{bare}/agreement?name=signed.pdf");
    for who in ["remote", "tutor", "other"] {
        let held = w.call("PUT", &up, who, pdf(1500)).await.status;
        let none = w.call("PUT", &bare_up, who, pdf(1500)).await.status;
        assert_eq!(
            held, none,
            "a held file tells {who} the record exists and holds one"
        );
        assert_ne!(held, StatusCode::OK, "{who} replaced the file");
    }

    // Two first uploads at once: one is kept, the other refused, and the kept one is whole.
    let id = w.partner().await;
    let path = format!("/v1/files/partner/{id}/agreement");
    let up = format!("{path}?name=signed.pdf");
    let (x, y) = tokio::join!(
        w.call("PUT", &up, "manager", pdf(1000)),
        w.call("PUT", &up, "manager", pdf(3000))
    );
    let ok: Vec<usize> = [(&x, 1000), (&y, 3000)]
        .iter()
        .filter(|(a, _)| a.status == StatusCode::OK)
        .map(|(_, n)| *n)
        .collect();
    assert_eq!(
        ok.len(),
        1,
        "two first uploads both kept: {} {}",
        x.status,
        y.status
    );
    for a in [&x, &y] {
        assert!(
            a.status == StatusCode::OK || a.status == StatusCode::CONFLICT,
            "the other upload: {} {}",
            a.status,
            a.json()
        );
    }
    let a = w.call("GET", &path, "manager", vec![]).await;
    assert_eq!(a.body, pdf(ok[0]), "the kept upload's bytes");
}

/// A file in a batch (`Write::File`): it commits with the batch's other writes or not at all, under every check of an
/// upload, the field written once included. The batch names a record it creates first by the id it gives the create.
#[tokio::test]
async fn a_file_in_a_batch_commits_with_its_records_or_not_at_all() {
    let Some(w) = world_with(agreement_once()).await else {
        return;
    };
    let k = &*w.s.kernel;
    let as_ = |who: &str| {
        let t = if who == "other" {
            w.other_tenant
        } else {
            w.tenant
        };
        RequestCtx::user(t, ActorId(w.id[who]))
    };
    let manager = as_("manager");
    let at = |id: Uuid| FileAt {
        entity: "partners".into(),
        id: RecordId(id),
        field: "agreement".into(),
    };
    let partner = |id: Uuid| Write::Create {
        entity: "partners".into(),
        fields: Record::from([
            ("id".to_string(), Value::Uuid(id)),
            ("kind".to_string(), Value::Text("partner".into())),
            ("name".to_string(), Value::Text("North club".into())),
        ]),
    };
    let file = |id: Uuid, bytes: Vec<u8>| Write::File {
        at: at(id),
        name: "signed.pdf".into(),
        bytes,
    };

    // The record and its file in one unit of work: both are there, and the answer is the file's metadata.
    let one = Uuid::now_v7();
    let out = k
        .batch(&manager, vec![partner(one), file(one, pdf(2000))])
        .await
        .expect("BATCH FILE: a partner and its signed copy in one unit");
    assert_eq!(out[1].get("type"), Some(&Value::Text("pdf".into())));
    let held = k.get_file(&manager, &at(one)).await.expect("the copy");
    assert_eq!(held.bytes, pdf(2000), "the batch's bytes");

    // A refused file undoes the record before it; a refused write after a file takes the file with it.
    let two = Uuid::now_v7();
    let r = k
        .batch(
            &manager,
            vec![partner(two), file(two, b"not a pdf".to_vec())],
        )
        .await;
    assert!(r.is_err(), "a text file taken as a PDF");
    let left = Records::get(k, &manager, "partners", RecordId(two)).await;
    assert!(
        matches!(left, Err(PortError::NotFound)),
        "BATCH FILE: a refused file left its record: {left:?}"
    );
    let three = Uuid::now_v7();
    let bad = Write::Create {
        entity: "partners".into(),
        fields: Record::from([("kind".to_string(), Value::Text("no such kind".into()))]),
    };
    let r = k
        .batch(&manager, vec![partner(three), file(three, pdf(1000)), bad])
        .await;
    assert!(r.is_err(), "a partner of no kind");
    let left = Records::get(k, &manager, "partners", RecordId(three)).await;
    assert!(
        matches!(left, Err(PortError::NotFound)),
        "BATCH FILE: a refused write kept the file's record: {left:?}"
    );

    // Every check of an upload: the field written once keeps its first file, and the size limit holds.
    let again = k.batch(&manager, vec![file(one, pdf(1500))]).await;
    assert!(
        matches!(&again, Err(PortError::Refused(r)) if r.code == "file.written_once"),
        "BATCH FILE: a batch replaced a file written once: {again:?}"
    );
    let held = k.get_file(&manager, &at(one)).await.expect("the copy");
    assert_eq!(held.bytes, pdf(2000), "the first copy, unchanged");
    let four = Uuid::now_v7();
    let big = pdf(usize::try_from(FILE_MAX).unwrap() + 1);
    let r = k
        .batch(&manager, vec![partner(four), file(four, big)])
        .await;
    assert!(
        matches!(&r, Err(PortError::Invalid(x)) if x.clone().each().iter().any(|x| x.code == "file.too_large")),
        "BATCH FILE: a file over files.max_bytes was stored: {r:?}"
    );

    // The record's access: who edits the partner but does not read its file writes none, nor does who may not edit it,
    // and another agency learns nothing.
    for who in ["remote", "tutor", "other"] {
        let id: Uuid = w.partner().await.parse().unwrap();
        let r = k.batch(&as_(who), vec![file(id, pdf(1000))]).await;
        assert!(r.is_err(), "BATCH FILE: {who} wrote a partner's file");
        if who == "other" {
            assert!(matches!(r, Err(PortError::NotFound)), "{r:?}");
        }
        let none = k.get_file(&manager, &at(id)).await;
        assert!(matches!(none, Err(PortError::NotFound)), "{who}: {none:?}");
    }

    // The tenant's total holds over a batch: with 1 MiB in all, two partners and a 600 kB copy each in one batch are
    // refused whole, and one of them alone passes after.
    let clock: Arc<dyn Clock> = Arc::new(SystemClock);
    let k = w
        ._db
        .kernel_on(clock, agreement_once())
        .with_platform_setting("files.max_bytes", json!(1 << 20))
        .unwrap()
        .with_platform_setting("files.tenant_max_bytes", json!(1 << 20))
        .unwrap();
    let (five, six) = (Uuid::now_v7(), Uuid::now_v7());
    let both = vec![
        partner(five),
        file(five, pdf(600_000)),
        partner(six),
        file(six, pdf(600_000)),
    ];
    let r = k.batch(&manager, both).await;
    assert!(
        matches!(&r, Err(PortError::Refused(x)) if x.clone().each().iter().any(|x| x.code == "file.tenant_full")),
        "BATCH FILE: a batch went past the tenant's total: {r:?}"
    );
    for id in [five, six] {
        let left = Records::get(&k, &manager, "partners", RecordId(id)).await;
        assert!(matches!(left, Err(PortError::NotFound)), "{left:?}");
    }
    k.batch(&manager, vec![partner(five), file(five, pdf(600_000))])
        .await
        .expect("one copy fits the tenant's total");
}
