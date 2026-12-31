//! ADR 031 at the database: a file's metadata is written only by the files port, through the record update path
//! (`s_update_as`), so it passes every check a written field does: the record's `edit`, the field among its update
//! fields, its read-only states. A plain record write naming it is refused.
use std::sync::Arc;

use kernel_api::{
    ActorId, FileAt, Files, PortError, Record, RecordId, Records, RequestCtx, StoredFile, Value,
};
use uuid::Uuid;

use super::fixtures::*;
use super::harness::TestDb;
use crate::{Kernel, KernelError, PrincipalInfo, StaticDirectory};

/// `k` where coordinators read partners and do not change them (the pack lets them, access/grants.d/partner.yaml).
fn coordinators_only_read(mut k: Kernel) -> Kernel {
    let set = format!(
        "{}\n@id(\"probe-coordinators-only-read-partners\")\nforbid (principal in Role::\"coordinator\", \
         action == Action::\"edit\", resource is Partner);\n",
        manifest::tutoring().policies
    );
    k.access = Arc::new(k.access.with_policies(&set).expect("policies"));
    k
}

#[tokio::test]
async fn a_file_field_is_written_only_by_a_port_through_the_record_update() {
    let Some(db) = TestDb::new().await else {
        return;
    };
    let admin = db.admin().await;
    let a = seed_tenant(&admin, "public").await;
    let b = seed_tenant(&admin, "public").await;
    for t in [a.id, b.id] {
        add_tenant(&admin, t.0, "shared", None, None).await;
    }
    let dir = Arc::new(StaticDirectory::default());
    let person = |tenant, role: &str| {
        let id = Uuid::new_v4();
        let units = if tenant == a.id {
            vec![a.org.net]
        } else {
            vec![b.org.net]
        };
        dir.insert(
            tenant,
            ActorId(id),
            PrincipalInfo::single(role, units, vec![]),
        );
        ctx(tenant, id)
    };
    let manager = person(a.id, "manager");
    let coordinator = person(a.id, "coordinator");
    let other_agency = person(b.id, "manager");
    let k = coordinators_only_read(db.kernel(dir.clone(), NOW, 4, &[]));
    let partner = Record::from([
        ("kind".to_string(), Value::Text("partner".into())),
        ("name".to_string(), Value::Text("A club".into())),
    ]);
    let p = k
        .create(&manager, "partners", partner)
        .await
        .expect("partner");
    let Some(Value::Uuid(id)) = p.get("id").cloned() else {
        panic!("no id");
    };
    let meta = serde_json::json!({ "name": "a.pdf", "type": "pdf", "size": 9, "sha256": "00" });
    let file = Record::from([("agreement".to_string(), Value::Json(meta.clone()))]);
    let at = |v: i64| at_version(Record::new(), v);
    let (kr, ad) = (&k, &admin);
    let write = |who: RequestCtx, port: Record| {
        let (k, admin) = (kr, ad);
        async move {
            let v = version_of(admin, "partners", id).await;
            k.k_update_as(&who, "partners", RecordId(id), at(v), port)
                .await
        }
    };

    // A plain update naming the field is refused, even though it is an update field.
    let v = version_of(&admin, "partners", id).await;
    match k
        .update(
            &manager,
            "partners",
            RecordId(id),
            at_version(file.clone(), v),
        )
        .await
    {
        Err(PortError::Invalid(r)) => assert_eq!(r.code, "field.kernel_owned"),
        other => panic!("ADR 031: a record update wrote a file field: {other:?}"),
    }
    // The port's write needs the record's edit: coordinators here read partners and do not change them.
    assert!(
        write(coordinator, file.clone()).await.is_err(),
        "ADR 031: a file written without edit"
    );
    assert!(matches!(
        write(other_agency, file.clone()).await,
        Err(KernelError::NotFound)
    ));
    // A port value of a field that is not an update field is refused like a written one.
    let status = Record::from([("status".to_string(), Value::Text("archived".into()))]);
    match write(manager, status).await {
        Err(KernelError::Invalid(r)) => assert_eq!(
            r.code, "field.not_updatable",
            "ADR 031: a port wrote a field outside the update fields"
        ),
        other => panic!("ADR 031: a port wrote a field outside the update fields: {other:?}"),
    }
    // A writer with edit but not view_internal (a remote coordinator keeps partners): the internal file field is
    // refused as hidden, as a written internal field is, and the row stays as it was.
    let remote = person(a.id, "remote_coordinator");
    let before = version_of(&admin, "partners", id).await;
    let wall = "ADR 031: a file field written by a writer it is masked for";
    match write(remote, file.clone()).await {
        Err(KernelError::Refused(r)) => assert_eq!(r.code, "field.hidden", "{wall}"),
        other => panic!("{wall}: {other:?}"),
    }
    assert_eq!(version_of(&admin, "partners", id).await, before, "{wall}");
    let rec = write(manager, file.clone())
        .await
        .expect("the manager's port write");
    assert_eq!(rec.get("agreement"), Some(&Value::Json(meta)));

    // An archived partner keeps its fields: no port write either (409).
    let v = version_of(&admin, "partners", id).await;
    k.command(
        &manager,
        "partners",
        RecordId(id),
        "archive",
        Record::new(),
        at(v),
    )
    .await
    .expect("archive");
    match write(manager, file).await {
        Err(KernelError::Refused(r)) => assert_eq!(r.code, "lifecycle.read_only"),
        other => panic!("ADR 031: a port wrote a read-only record: {other:?}"),
    }
    db.drop_all(&[]).await;
}

const PDF: &[u8] = b"%PDF-1.7\n1 0 obj\n";
const PNG: &[u8] = b"\x89PNG\r\n\x1a\n\0\0\0\rIHDR";

/// The files port's put: the type is the content's, the size the field's, and the write is an update of the
/// field (the record's edit, its read-only states); a replaced file leaves no old bytes.
#[tokio::test]
async fn a_file_is_put_through_its_records_access() {
    let Some(db) = TestDb::new().await else {
        return;
    };
    let admin = db.admin().await;
    let a = seed_tenant(&admin, "public").await;
    let b = seed_tenant(&admin, "public").await;
    for t in [a.id, b.id] {
        add_tenant(&admin, t.0, "shared", None, None).await;
    }
    let dir = Arc::new(StaticDirectory::default());
    let person = |tenant, role: &str| {
        let id = Uuid::new_v4();
        let units = if tenant == a.id {
            vec![a.org.net]
        } else {
            vec![b.org.net]
        };
        dir.insert(
            tenant,
            ActorId(id),
            PrincipalInfo::single(role, units, vec![]),
        );
        ctx(tenant, id)
    };
    let manager = person(a.id, "manager");
    let coordinator = person(a.id, "coordinator");
    let other_agency = person(b.id, "manager");
    let platform = |bytes: i64| {
        let k = coordinators_only_read(db.kernel(dir.clone(), NOW, 4, &[]));
        k.with_platform_setting("files.max_bytes", serde_json::json!(bytes))
            .expect("files.max_bytes")
    };
    let k = platform(20 << 20);
    let partner = Record::from([
        ("kind".to_string(), Value::Text("partner".into())),
        ("name".to_string(), Value::Text("A club".into())),
    ]);
    let p = k
        .create(&manager, "partners", partner)
        .await
        .expect("partner");
    let Some(Value::Uuid(id)) = p.get("id").cloned() else {
        panic!("no id");
    };
    let at = FileAt {
        entity: "partners".into(),
        id: RecordId(id),
        field: "agreement".into(),
    };
    let rows = || async {
        let q = "SELECT count(*) FROM files WHERE record_id = $1";
        let n: i64 = admin.query_one(q, &[&id]).await.expect("count").get(0);
        n
    };
    let refusal = |r: Result<kernel_api::FileMeta, PortError>, wall: &str| match r {
        Err(PortError::Invalid(r)) => r.code,
        other => panic!("{wall}: {other:?}"),
    };
    // The type is the content's: a PNG named as a PDF is refused, and so is a file over the field's 10 MB.
    let png = k.put_file(&manager, &at, "a.pdf", PNG.to_vec()).await;
    let wall = "ADR 031: a file of a type the field does not take was stored";
    assert_eq!(refusal(png, wall), "file.type_refused");
    // The lower limit holds: the platform's 1 MB under the field's 10, then the field's 10 MB under the platform's 20.
    let over = |mb: usize| [PDF, &vec![b' '; mb << 20]].concat();
    let small = platform(1 << 20)
        .put_file(&manager, &at, "a.pdf", over(1))
        .await;
    let wall = "ADR 031: a file over its size limit was stored";
    assert_eq!(refusal(small, wall), "file.too_large");
    let big = k.put_file(&manager, &at, "a.pdf", over(10)).await;
    let wall = "ADR 031: a file over its field's max_mb was stored";
    assert_eq!(refusal(big, wall), "file.too_large");
    // A put is an update: coordinators here read partners and do not change them; another agency sees none.
    let by_coordinator = k.put_file(&coordinator, &at, "b.pdf", PDF.to_vec()).await;
    assert!(
        by_coordinator.is_err(),
        "ADR 031: a file written without edit"
    );
    let elsewhere = k.put_file(&other_agency, &at, "b.pdf", PDF.to_vec()).await;
    assert!(
        matches!(elsewhere, Err(PortError::NotFound)),
        "{elsewhere:?}"
    );
    assert_eq!(rows().await, 0, "a refused file leaves nothing");

    let meta = k
        .put_file(&manager, &at, "../signed/agreement.pdf", PDF.to_vec())
        .await
        .expect("a manager uploads");
    assert_eq!(
        (meta.name.as_str(), meta.kind.as_str()),
        ("agreement.pdf", "pdf")
    );
    // The record holds the metadata, never the bytes.
    let rec = Records::get(&k, &manager, "partners", RecordId(id))
        .await
        .expect("partner");
    let Some(Value::Json(stored)) = rec.get("agreement") else {
        panic!("no metadata: {rec:?}");
    };
    assert_eq!(stored["sha256"], serde_json::json!(meta.sha256));
    assert!(stored.get("bytes").is_none());
    // A replaced file leaves no old bytes.
    let second = k
        .put_file(&manager, &at, "b.pdf", [PDF, b"2"].concat())
        .await;
    assert_ne!(second.expect("replace").sha256, meta.sha256);
    assert_eq!(
        rows().await,
        1,
        "ADR 031: a replaced file kept its old bytes"
    );

    // An archived partner keeps its fields: no upload (409, as any update in a read-only state).
    let v = version_of(&admin, "partners", id).await;
    let archive = at_version(Record::new(), v);
    k.command(
        &manager,
        "partners",
        RecordId(id),
        "archive",
        Record::new(),
        archive,
    )
    .await
    .expect("archive");
    match k.put_file(&manager, &at, "c.pdf", PDF.to_vec()).await {
        Err(PortError::Refused(r)) => assert_eq!(r.code, "lifecycle.read_only"),
        other => panic!("ADR 031: a file written to a read-only record: {other:?}"),
    }
    db.drop_all(&[]).await;
}

/// The files port's get and delete: a get is a read of the field (the record's view, `view_internal` for an
/// internal field), a delete an update of it to null; neither tells a reader who may not see the file that it exists.
#[tokio::test]
async fn a_file_is_read_and_deleted_through_its_records_access() {
    let Some(db) = TestDb::new().await else {
        return;
    };
    let admin = db.admin().await;
    let a = seed_tenant(&admin, "public").await;
    let b = seed_tenant(&admin, "public").await;
    for t in [a.id, b.id] {
        add_tenant(&admin, t.0, "shared", None, None).await;
    }
    let dir = Arc::new(StaticDirectory::default());
    let person = |tenant, role: &str| {
        let id = Uuid::new_v4();
        let unit = if tenant == a.id { a.org.net } else { b.org.net };
        dir.insert(
            tenant,
            ActorId(id),
            PrincipalInfo::single(role, vec![unit], vec![]),
        );
        ctx(tenant, id)
    };
    let manager = person(a.id, "manager");
    let coordinator = person(a.id, "coordinator");
    let remote = person(a.id, "remote_coordinator");
    let tutor = person(a.id, "tutor");
    let other_agency = person(b.id, "manager");
    let k = coordinators_only_read(db.kernel(dir.clone(), NOW, 4, &[]));
    let partner = Record::from([
        ("kind".to_string(), Value::Text("partner".into())),
        ("name".to_string(), Value::Text("A club".into())),
    ]);
    let p = k
        .create(&manager, "partners", partner)
        .await
        .expect("partner");
    let Some(Value::Uuid(id)) = p.get("id").cloned() else {
        panic!("no id");
    };
    let at = FileAt {
        entity: "partners".into(),
        id: RecordId(id),
        field: "agreement".into(),
    };
    let not_found = |r: Result<StoredFile, PortError>| matches!(r, Err(PortError::NotFound));
    assert!(not_found(k.get_file(&manager, &at).await), "no file yet");
    assert!(matches!(
        k.delete_file(&manager, &at).await,
        Err(PortError::NotFound)
    ));
    let meta = k
        .put_file(&manager, &at, "agreement.pdf", PDF.to_vec())
        .await
        .expect("a manager uploads");

    // Staff with `view_internal` read the bytes the metadata names.
    for (who, c) in [("manager", &manager), ("coordinator", &coordinator)] {
        let f = k
            .get_file(c, &at)
            .await
            .unwrap_or_else(|e| panic!("{who}: {e:?}"));
        assert_eq!(
            (f.meta.clone(), f.bytes.as_slice()),
            (meta.clone(), PDF),
            "{who}"
        );
    }
    // The field is internal: a remote coordinator reads the partner but not its file. A tutor and another agency
    // see no partner. All three get the answer of a record that does not exist.
    for (who, c) in [
        ("remote coordinator", &remote),
        ("tutor", &tutor),
        ("another agency", &other_agency),
    ] {
        assert!(
            not_found(k.get_file(c, &at).await),
            "ADR 031: the {who} read a file the record's access hides"
        );
    }
    let field = FileAt {
        field: "name".into(),
        ..at.clone()
    };
    match k.get_file(&manager, &field).await {
        Err(PortError::Invalid(r)) => assert_eq!(r.code, "field.not_a_file"),
        other => panic!("{other:?}"),
    }

    // The bytes are the ones the field's digest names: a row of another digest is not this field's file.
    let second = k
        .put_file(&manager, &at, "b.pdf", [PDF, b"2"].concat())
        .await
        .expect("replace");
    let set_sha = |sha: String| {
        let admin = &admin;
        async move {
            let q = "UPDATE files SET sha256 = $2 WHERE record_id = $1";
            admin.execute(q, &[&id, &sha]).await.expect("sha256");
        }
    };
    set_sha("0".repeat(64)).await;
    assert!(
        not_found(k.get_file(&manager, &at).await),
        "ADR 031: a get returned bytes the field's digest does not name"
    );
    set_sha(second.sha256.clone()).await;
    // A delete is an update: coordinators here read the file and do not change partners; another agency sees
    // none.
    assert!(
        k.delete_file(&coordinator, &at).await.is_err(),
        "ADR 031: a file deleted without edit"
    );
    assert!(matches!(
        k.delete_file(&other_agency, &at).await,
        Err(PortError::NotFound)
    ));
    let rows = || async {
        let q = "SELECT count(*) FROM files WHERE record_id = $1";
        let n: i64 = admin.query_one(q, &[&id]).await.expect("count").get(0);
        n
    };
    assert_eq!(rows().await, 1, "a refused delete leaves the file");
    k.delete_file(&manager, &at)
        .await
        .expect("a manager deletes");
    assert_eq!(rows().await, 0, "ADR 031: a deleted file kept its bytes");
    let rec = Records::get(&k, &manager, "partners", RecordId(id))
        .await
        .expect("partner");
    assert!(
        matches!(rec.get("agreement"), None | Some(Value::Null)),
        "ADR 031: a deleted file left its metadata: {rec:?}"
    );
    assert!(not_found(k.get_file(&manager, &at).await), "deleted");
    // Each put, replace and delete leaves which file went and which came in the trail (digests, never the bytes).
    let q = "SELECT inputs::text FROM trail WHERE record_id = $1 AND inputs IS NOT NULL";
    let mut digests: Vec<serde_json::Value> = admin
        .query(q, &[&id])
        .await
        .expect("trail")
        .iter()
        .map(|r| serde_json::from_str(r.get::<_, &str>(0)).expect("json"))
        .collect();
    digests.sort_by_key(|d| d.to_string());
    let mut want = vec![
        serde_json::json!({ "agreement_to": meta.sha256 }),
        serde_json::json!({ "agreement_from": meta.sha256, "agreement_to": second.sha256 }),
        serde_json::json!({ "agreement_from": second.sha256 }),
    ];
    want.sort_by_key(|d| d.to_string());
    let wall = "ADR 031: a file's put, replace or delete left no digest in the trail";
    assert_eq!(digests, want, "{wall}");
    // An archived partner keeps its file: no delete (409, as any update in a read-only state).
    k.put_file(&manager, &at, "c.pdf", PDF.to_vec())
        .await
        .expect("put again");
    let v = version_of(&admin, "partners", id).await;
    k.command(
        &manager,
        "partners",
        RecordId(id),
        "archive",
        Record::new(),
        at_version(Record::new(), v),
    )
    .await
    .expect("archive");
    match k.delete_file(&manager, &at).await {
        Err(PortError::Refused(r)) => assert_eq!(r.code, "lifecycle.read_only"),
        other => panic!("ADR 031: a file deleted from a read-only record: {other:?}"),
    }
    db.drop_all(&[]).await;
}

/// A tenant's total (ADR 031 decision 3, `files.tenant_max_bytes`): a put past it is refused, a replace counts only
/// the new file, and two puts that each fit alone but not together, at once, cannot both pass.
#[tokio::test]
async fn a_tenants_files_stay_under_its_total() {
    let Some(db) = TestDb::new().await else {
        return;
    };
    let admin = db.admin().await;
    let a = seed_tenant(&admin, "public").await;
    add_tenant(&admin, a.id.0, "shared", None, None).await;
    let dir = Arc::new(StaticDirectory::default());
    let id = Uuid::new_v4();
    dir.insert(
        a.id,
        ActorId(id),
        PrincipalInfo::single("manager", vec![a.org.net], vec![]),
    );
    let manager = ctx(a.id, id);
    let k = db
        .kernel(dir.clone(), NOW, 4, &[])
        .with_platform_setting("files.tenant_max_bytes", serde_json::json!(1 << 20))
        .expect("files.tenant_max_bytes");
    let mut at = vec![];
    for name in ["A club", "B club", "C club"] {
        let p = Record::from([
            ("kind".to_string(), Value::Text("partner".into())),
            ("name".to_string(), Value::Text(name.into())),
        ]);
        let p = k.create(&manager, "partners", p).await.expect("partner");
        let Some(Value::Uuid(id)) = p.get("id").cloned() else {
            panic!("no id");
        };
        at.push(FileAt {
            entity: "partners".into(),
            id: RecordId(id),
            field: "agreement".into(),
        });
    }
    let kb = |n: usize| [PDF, &vec![b' '; n << 10]].concat();
    let full = |r: Result<kernel_api::FileMeta, PortError>| match r {
        Err(PortError::Refused(r)) => r.code == "file.tenant_full",
        _ => false,
    };
    k.put_file(&manager, &at[0], "a.pdf", kb(600))
        .await
        .expect("600 KB of 1 MB");
    assert!(
        full(k.put_file(&manager, &at[1], "b.pdf", kb(600)).await),
        "ADR 031: a put past the tenant's total was stored"
    );
    // A replace counts only the new file: 900 KB in place of the 600.
    k.put_file(&manager, &at[0], "a.pdf", kb(900))
        .await
        .expect("a replace within the total");
    k.delete_file(&manager, &at[0]).await.expect("delete");

    // Two puts at once, each fitting alone: one passes, the other finds the first's bytes. They are made to overlap:
    // a table lock lets both read the total but holds both writes until two backends wait.
    let locker = db.admin().await;
    let lock = "BEGIN; LOCK TABLE files IN EXCLUSIVE MODE";
    locker.batch_execute(lock).await.expect("lock files");
    let release = async {
        let q = "SELECT count(*) FROM pg_stat_activity \
                 WHERE wait_event_type = 'Lock' AND datname = current_database()";
        for _ in 0..1000 {
            let n: i64 = admin.query_one(q, &[]).await.expect("waiting").get(0);
            if n >= 2 {
                return locker.batch_execute("COMMIT").await.expect("release");
            }
            tokio::time::sleep(std::time::Duration::from_millis(10)).await;
        }
        panic!("the two puts never both waited");
    };
    let ((x, y), ()) = tokio::join!(
        async {
            tokio::join!(
                k.put_file(&manager, &at[1], "b.pdf", kb(600)),
                k.put_file(&manager, &at[2], "c.pdf", kb(600)),
            )
        },
        release,
    );
    let passed = usize::from(x.is_ok()) + usize::from(y.is_ok());
    let wall = "ADR 031: two puts at once both passed the tenant's total";
    assert_eq!(passed, 1, "{wall}: {x:?} {y:?}");
    assert!(full(x) || full(y), "the other is refused as full");
    db.drop_all(&[]).await;
}

/// The files port is a generic path: on a table whose update is a module's (`update.module_only`) a put and a delete
/// are refused (`record.module_only`), as the records edge and a bulk update refuse a write, while the module's own
/// batch still puts the file in its unit of work.
#[tokio::test]
async fn the_files_port_writes_nothing_where_a_module_alone_updates() {
    let Some(db) = TestDb::new().await else {
        return;
    };
    let admin = db.admin().await;
    let a = seed_tenant(&admin, "public").await;
    add_tenant(&admin, a.id.0, "shared", None, None).await;
    let dir = Arc::new(StaticDirectory::default());
    let id = Uuid::new_v4();
    dir.insert(
        a.id,
        ActorId(id),
        PrincipalInfo::single("manager", vec![a.org.net], vec![]),
    );
    let manager = ctx(a.id, id);
    let mut m = manifest::tutoring().clone();
    let b = m.blueprints.iter_mut().find(|b| b.entity == "partner");
    let update = b.expect("partner").update.as_mut().expect("an update");
    update.module_only = true;
    let k = db.kernel_for(dir.clone(), NOW, &m);
    let partner = Record::from([
        ("kind".to_string(), Value::Text("partner".into())),
        ("name".to_string(), Value::Text("A club".into())),
    ]);
    let p = k
        .create(&manager, "partners", partner)
        .await
        .expect("partner");
    let Some(Value::Uuid(rid)) = p.get("id").cloned() else {
        panic!("no id");
    };
    let at = FileAt {
        entity: "partners".into(),
        id: RecordId(rid),
        field: "agreement".into(),
    };
    let code = |r: Result<(), PortError>, wall: &str| match r {
        Err(PortError::Refused(r)) => r.code,
        other => panic!("{wall}: {other:?}"),
    };
    let put = k
        .put_file(&manager, &at, "a.pdf", PDF.to_vec())
        .await
        .map(drop);
    let wall = "MODULE ONLY: the files port wrote a file a module alone writes";
    assert_eq!(code(put, wall), "record.module_only", "{wall}");
    // The module's own path: a batch puts the file in its unit of work.
    let write = kernel_api::Write::File {
        at: at.clone(),
        name: "a.pdf".into(),
        bytes: PDF.to_vec(),
    };
    k.batch(&manager, vec![write])
        .await
        .expect("the module's batch");
    let del = k.delete_file(&manager, &at).await;
    let wall = "MODULE ONLY: the files port deleted a file a module alone writes";
    assert_eq!(code(del, wall), "record.module_only", "{wall}");
    let got = k.get_file(&manager, &at).await.expect("the file stays");
    assert_eq!(got.bytes, PDF);
}
