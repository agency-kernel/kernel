//! ADR 031 at the database: a file's metadata is written only by the files port, through the record update path
//! (`s_update_as`), so it passes every check a written field does: the record's `edit`, the field among its update
//! fields, its read-only states. A plain record write naming it is refused.
use std::sync::Arc;

use kernel_api::{ActorId, PortError, Record, RecordId, Records, RequestCtx, Value};
use uuid::Uuid;

use super::fixtures::*;
use super::harness::TestDb;
use crate::{KernelError, PrincipalInfo, StaticDirectory};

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
    let k = db.kernel(dir.clone(), NOW, 4, &[]);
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
    // The port's write needs the record's edit: a coordinator reads partners but does not change them.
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
    // A writer with edit but not view_internal (a tenant policy lets remote coordinators change partners): the
    // internal file field is refused as hidden, as a written internal field is, and the row stays as it was.
    let set = format!(
        "{}\n@id(\"probe-remote-coordinators-edit-partners\")\npermit (principal in Role::\"remote_coordinator\", \
         action == Action::\"edit\", resource is Partner)\nwhen {{ resource.tenant == principal.tenant }};\n",
        manifest::tutoring().policies
    );
    // Only an admin whose one membership manages every unit publishes: the network coordinator, seated at the
    // network.
    let net = Uuid::new_v4();
    admin
        .execute(
            "INSERT INTO memberships (tenant_id, id, actor_id, org_unit_id, role, scope) \
             VALUES ($1, $2, $3, $4, 'coordinator', $5)",
            &[
                &a.id.0,
                &Uuid::new_v4(),
                &net,
                &a.org.net,
                &serde_json::json!([a.org.net.to_string()]),
            ],
        )
        .await
        .expect("seat");
    let publisher = db
        .kernel(Arc::new(StaticDirectory::default()), NOW, 4, &[])
        .roles_from_tenant_data()
        .expect("roles from tenant data");
    publisher
        .publish_policies(&ctx(a.id, net), &set)
        .await
        .expect("a network coordinator publishes");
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
