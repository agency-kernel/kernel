//! Self sign-up (kernel `identity::signup`, f-self-signup): a request is filed only where the agency takes them, with
//! the kernel's subject, email and unit; a coordinator's accept links the requester to a person of their reach only.
//! Every refusal is checked to leave the request open, no link and no account, and every refused case first
//! passes on the same data with the rule satisfied.
use std::sync::Arc;

use kernel_api::{
    ActorId, ListQuery, PortError, Record, RecordId, Records, RequestCtx, TenantId, Value,
};
use tokio_postgres::Client;
use uuid::Uuid;

use super::fixtures::*;
use super::harness::TestDb;
use crate::{Kernel, KernelError, StaticDirectory};

const ISS: &str = "https://id.example.test";

struct World {
    _db: TestDb,
    admin: Client,
    k: Kernel,
    a: TenantFx,
    b: TenantFx,
    /// The network's coordinator of tenant A (a tenant-wide admin) and of tenant B.
    coord: RequestCtx,
    coord_b: RequestCtx,
    /// A tutor of tenant A with a membership, not linked to any account.
    tutor: Uuid,
}

async fn member_at(
    admin: &Client,
    t: &TenantFx,
    actor: Uuid,
    unit: Uuid,
    role: &str,
    scope: &[Uuid],
) {
    let scope = serde_json::json!(scope.iter().map(|u| u.to_string()).collect::<Vec<_>>());
    admin
        .execute(
            "INSERT INTO memberships (tenant_id, id, actor_id, org_unit_id, role, scope) VALUES ($1, $2, $3, $4, $5, $6)",
            &[&t.id.0, &Uuid::new_v4(), &actor, &unit, &role, &scope],
        )
        .await
        .unwrap();
}

async fn world() -> Option<World> {
    let db = TestDb::new().await?;
    let admin = db.admin().await;
    let (a, b) = (
        seed_tenant(&admin, "public").await,
        seed_tenant(&admin, "public").await,
    );
    add_tenant(&admin, a.id.0, "shared", None, None).await;
    add_tenant(&admin, b.id.0, "shared", None, None).await;
    let (coord, coord_b) = (Uuid::new_v4(), Uuid::new_v4());
    member_at(&admin, &a, coord, a.org.net, "coordinator", &[a.org.net]).await;
    member_at(&admin, &b, coord_b, b.org.net, "coordinator", &[b.org.net]).await;
    let tutor = a.tutors[0];
    member_at(&admin, &a, tutor, a.org.sites[0][0], "tutor", &[]).await;
    let k = db
        .kernel(Arc::new(StaticDirectory::default()), NOW, 4, &[])
        .roles_from_tenant_data()
        .unwrap();
    Some(World {
        coord: ctx(a.id, coord),
        coord_b: ctx(b.id, coord_b),
        admin,
        k,
        a,
        b,
        tutor,
        _db: db,
    })
}

fn code(e: KernelError) -> String {
    PortError::from(e).reason().code
}

fn name(n: &str) -> Record {
    Record::from([("name".to_string(), Value::Text(n.to_string()))])
}

impl World {
    /// Turns the tenant's `identity.self_signup` on (the tenant overlay, as an admin's settings write leaves it).
    async fn open(&self, t: TenantId) {
        self.admin
            .execute(
                "INSERT INTO config_values (tenant_id, id, key, value) VALUES ($1, $2, 'identity.self_signup', 'true')",
                &[&t.0, &Uuid::new_v4()],
            )
            .await
            .unwrap();
    }
    async fn request(
        &self,
        t: TenantId,
        sub: &str,
        email: Option<&str>,
        fields: Record,
    ) -> Result<Uuid, String> {
        self.k
            .request_signup(t, ISS, sub, email, fields)
            .await
            .map(|r| r.0)
            .map_err(code)
    }
    /// Links the subject to `actor` in `t` as an invitation's redeem leaves it (account and link rows).
    async fn link(&self, t: TenantId, sub: &str, actor: Uuid) {
        let account = Uuid::new_v4();
        self.admin
            .execute(
                "INSERT INTO accounts (id, issuer, subject) VALUES ($1, $2, $3)",
                &[&account, &ISS, &sub],
            )
            .await
            .unwrap();
        self.admin
            .execute(
                "INSERT INTO account_links (tenant_id, id, account_id, actor_id) VALUES ($1, $2, $3, $4)",
                &[&t.0, &Uuid::new_v4(), &account, &actor],
            )
            .await
            .unwrap();
    }
    async fn one(&self, sql: &str) -> i64 {
        self.admin.query_one(sql, &[]).await.unwrap().get(0)
    }
    async fn row(&self, id: Uuid) -> (String, Uuid, String, String, String, Option<Uuid>) {
        let r = self
            .admin
            .query_one(
                "SELECT status, org_unit_id, issuer, subject, email, actor_id FROM signups WHERE id = $1",
                &[&id],
            )
            .await
            .unwrap();
        (r.get(0), r.get(1), r.get(2), r.get(3), r.get(4), r.get(5))
    }
    async fn sign_in(&self, t: TenantId, sub: &str) -> Result<ActorId, String> {
        self.k.sign_in(t, ISS, sub).await.map_err(code)
    }
}

#[tokio::test]
async fn a_request_is_filed_only_where_the_agency_takes_them_and_answers_alike_elsewhere() {
    let Some(w) = world().await else { return };
    let email = Some("new@example.test");
    // Off by default: the same answer as an agency that does not exist.
    assert_eq!(
        w.request(w.a.id, "sub-1", email, name("Ada")).await,
        Err("identity.not_member".into()),
        "an agency without self sign-up takes no request"
    );
    assert_eq!(
        w.request(TenantId(Uuid::new_v4()), "sub-1", email, name("Ada"))
            .await,
        Err("identity.not_member".into())
    );
    w.open(w.a.id).await;
    // Tenant B stays closed.
    assert_eq!(
        w.request(w.b.id, "sub-1", email, name("Ada")).await,
        Err("identity.not_member".into())
    );
    assert_eq!(
        w.request(w.a.id, "sub-1", None, name("Ada")).await,
        Err("identity.signup_email_unverified".into()),
        "a sign-in without a verified email files nothing"
    );
    let id = w
        .request(w.a.id, "sub-1", email, name("Ada"))
        .await
        .unwrap();
    // The kernel's columns are the kernel's: the agency's top unit, the provider subject, the verified email.
    assert_eq!(
        w.row(id).await,
        (
            "requested".into(),
            w.a.org.net,
            ISS.into(),
            "sub-1".into(),
            "new@example.test".into(),
            None
        )
    );
    assert_eq!(
        w.request(w.a.id, "sub-1", email, name("Ada again")).await,
        Err("identity.signup_pending".into()),
        "one open request per subject"
    );
    assert_eq!(w.one("SELECT count(*) FROM signups").await, 1);
    // No account until a coordinator accepts.
    assert_eq!(w.one("SELECT count(*) FROM accounts").await, 0);
    assert_eq!(
        w.sign_in(w.a.id, "sub-1").await,
        Err("identity.unknown_account".into())
    );
}

#[tokio::test]
async fn a_requester_sets_only_their_own_fields() {
    let Some(w) = world().await else { return };
    w.open(w.a.id).await;
    for (f, v) in [
        ("actor_id", Value::Uuid(w.tutor)),
        ("email", Value::Text("other@example.test".into())),
        ("org_unit_id", Value::Uuid(w.a.org.sites[0][0])),
        ("subject", Value::Text("someone-else".into())),
        ("issuer", Value::Text("https://evil.example.test".into())),
        ("status", Value::Text("approved".into())),
    ] {
        let mut fields = name("Ada");
        fields.insert(f.into(), v);
        assert_eq!(
            w.request(w.a.id, "sub-1", Some("new@example.test"), fields)
                .await,
            Err("field.not_creatable".into()),
            "a requester never sets the kernel's {f}"
        );
    }
    assert_eq!(w.one("SELECT count(*) FROM signups").await, 0);
    let mut fields = name("Ada");
    fields.insert("message".into(), Value::Text("I tutor maths".into()));
    assert!(
        w.request(w.a.id, "sub-1", Some("new@example.test"), fields)
            .await
            .is_ok()
    );
}

#[tokio::test]
async fn a_member_already_linked_files_no_request() {
    let Some(w) = world().await else { return };
    w.open(w.a.id).await;
    let first = w
        .request(w.a.id, "sub-1", Some("t@example.test"), name("T"))
        .await
        .unwrap();
    w.link(w.a.id, "sub-1", w.tutor).await;
    let _ = first;
    assert_eq!(
        w.request(w.a.id, "sub-1", Some("t@example.test"), name("T"))
            .await,
        Err("identity.already_linked".into()),
        "a linked subject files no second request"
    );
    // The same account may still ask another agency that takes requests.
    w.open(w.b.id).await;
    assert!(
        w.request(w.b.id, "sub-1", Some("t@example.test"), name("T"))
            .await
            .is_ok()
    );
}

#[tokio::test]
async fn nobody_files_or_edits_a_request_through_the_records_api() {
    let Some(w) = world().await else { return };
    w.open(w.a.id).await;
    let made =
        w.k.create(
            &w.coord,
            "signups",
            Record::from([
                ("org_unit_id".into(), Value::Uuid(w.a.org.net)),
                ("issuer".into(), Value::Text(ISS.into())),
                ("subject".into(), Value::Text("forged".into())),
                ("email".into(), Value::Text("f@example.test".into())),
                ("name".into(), Value::Text("F".into())),
            ]),
        )
        .await
        .map_or_else(|e| e.reason().code, |r| format!("created {r:?}"));
    assert_eq!(
        made, "access.forbidden",
        "a coordinator files no request for a subject"
    );
    let id = w
        .request(w.a.id, "sub-1", Some("t@example.test"), name("T"))
        .await
        .unwrap();
    let edit =
        w.k.update(
            &w.coord,
            "signups",
            RecordId(id),
            Record::from([("subject".into(), Value::Text("forged".into()))]),
        )
        .await
        .map_or_else(|e| e.reason().code, |r| format!("updated {r:?}"));
    assert_eq!(
        edit, "field.not_updatable",
        "nobody rewrites a request's subject"
    );
    // A declined request lets the person ask again.
    w.k.command(
        &w.coord,
        "signups",
        RecordId(id),
        "decline",
        Record::new(),
        Record::new(),
    )
    .await
    .unwrap();
    assert!(
        w.request(w.a.id, "sub-1", Some("t@example.test"), name("T"))
            .await
            .is_ok()
    );
}

/// The load-time contract of the sign-up table (`check_signups`): a pack whose requests a member could file through
/// the generic create, or edit in the kernel's columns, does not load; Cedar is never the only wall.
#[tokio::test]
async fn a_pack_whose_requests_members_could_file_or_edit_does_not_load() {
    let Some(db) = TestDb::new().await else {
        return;
    };
    let load = |edit: &dyn Fn(&mut manifest::Blueprint)| {
        let mut m = manifest::tutoring().clone();
        edit(
            m.blueprints
                .iter_mut()
                .find(|b| b.entity == "signup")
                .unwrap(),
        );
        db.kernel_for(Arc::new(StaticDirectory::default()), NOW, &m)
            .roles_from_tenant_data()
            .err()
            .map(|e| e.to_string())
    };
    assert_eq!(load(&|_| {}), None, "the pack as it is loads");
    let generic = load(&|b| b.create.as_mut().unwrap().module_only = false);
    assert!(
        generic
            .as_deref()
            .is_some_and(|e| e.contains("the sign-up table: create must be module_only")),
        "a generic create of requests: {generic:?}"
    );
    let open = load(&|b| b.update.as_mut().unwrap().fields = None);
    assert!(
        open.as_deref()
            .is_some_and(|e| e.contains("the sign-up table: update.fields")),
        "an update left open: {open:?}"
    );
    for field in ["subject", "org_unit_id", "email", "issuer", "actor_id"] {
        let e = load(&|b| b.update.as_mut().unwrap().fields = Some(vec![field.into()]));
        assert!(
            e.as_deref()
                .is_some_and(|e| e.contains("the sign-up table: update.fields")),
            "an update naming {field}: {e:?}"
        );
    }
}

#[tokio::test]
async fn a_coordinator_reads_the_requests_of_their_scope_only() {
    let Some(w) = world().await else { return };
    w.open(w.a.id).await;
    let id = w
        .request(w.a.id, "sub-1", Some("t@example.test"), name("T"))
        .await
        .unwrap();
    // The network's coordinator sees the request filed at the network; a tutor, a site's coordinator and another
    // agency's coordinator see none and read none.
    let seen =
        w.k.list(&w.coord, "signups", ListQuery::default())
            .await
            .unwrap();
    assert_eq!(seen.len(), 1);
    let site = w.a.org.sites[0][0];
    let site_coord = Uuid::new_v4();
    member_at(&w.admin, &w.a, site_coord, site, "coordinator", &[site]).await;
    for (c, who) in [
        (ctx(w.a.id, w.tutor), "a tutor"),
        (ctx(w.a.id, site_coord), "a site's coordinator"),
        (w.coord_b, "another agency's coordinator"),
    ] {
        let theirs = w.k.list(&c, "signups", ListQuery::default()).await;
        assert!(
            theirs.as_ref().map_or(true, |r| r.is_empty()),
            "{who} sees no request filed at the network: {theirs:?}"
        );
        let read = w.k.get(&c, "signups", RecordId(id)).await;
        assert!(
            read.is_err(),
            "{who} reads no request filed at the network: {read:?}"
        );
    }
}

#[tokio::test]
async fn an_agency_with_two_top_units_takes_no_request() {
    let Some(w) = world().await else { return };
    w.open(w.a.id).await;
    // A second unit with no parent: which top unit's coordinators would see the request is not the kernel's guess.
    let other = Uuid::new_v4();
    w.admin
        .execute(
            "INSERT INTO org_units (tenant_id, id, parent_id, kind, name) VALUES ($1, $2, NULL, 'network', 'unit')",
            &[&w.a.id.0, &other],
        )
        .await
        .unwrap();
    w.admin
        .execute(
            "INSERT INTO org_closure (tenant_id, ancestor, descendant) VALUES ($1, $2, $2)",
            &[&w.a.id.0, &other],
        )
        .await
        .unwrap();
    assert_eq!(
        w.request(w.a.id, "sub-1", Some("t@example.test"), name("T"))
            .await,
        Err("identity.not_member".into()),
        "two top units: no request"
    );
    assert_eq!(w.one("SELECT count(*) FROM signups").await, 0);
}

#[tokio::test]
async fn the_system_timer_reads_no_request() {
    let Some(w) = world().await else { return };
    w.open(w.a.id).await;
    let id = w
        .request(w.a.id, "sub-1", Some("t@example.test"), name("T"))
        .await
        .unwrap();
    let timer = RequestCtx::system(w.a.id, kernel_api::Cause::Timer);
    let listed = w.k.list(&timer, "signups", ListQuery::default()).await;
    assert!(
        listed.as_ref().map_or(true, |r| r.is_empty()),
        "the timer lists no request: {listed:?}"
    );
    let read = w.k.get(&timer, "signups", RecordId(id)).await;
    assert!(read.is_err(), "the timer reads no request: {read:?}");
}
