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
    world_on(manifest::tutoring()).await
}

/// The world on a pack (a patched copy of the tutoring pack, for example).
async fn world_on(m: &'static manifest::Manifest) -> Option<World> {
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
    let k = if std::ptr::eq(m, manifest::tutoring()) {
        db.kernel(Arc::new(StaticDirectory::default()), NOW, 4, &[])
    } else {
        db.kernel_for(Arc::new(StaticDirectory::default()), NOW, m)
    }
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

/// The requester's fields of a parent who accepts the agency's current terms (`v1`, set by [`World::open`]).
fn name(n: &str) -> Record {
    Record::from([
        ("name".to_string(), Value::Text(n.to_string())),
        ("account_type".to_string(), Value::Text("parent".into())),
        ("terms_version".to_string(), Value::Text("v1".into())),
    ])
}

impl World {
    /// Turns the tenant's `identity.self_signup` on with terms version `v1` and its text's address (the tenant
    /// overlay, as an admin's settings writes leave it).
    async fn open(&self, t: TenantId) {
        self.set(t, "identity.self_signup", "true").await;
        self.set(t, "identity.terms_version", "\"v1\"").await;
        self.set(t, "identity.terms_url", TERMS_AT).await;
    }
    async fn set(&self, t: TenantId, key: &str, json: &str) {
        self.admin
            .execute(
                "DELETE FROM config_values WHERE tenant_id = $1 AND key = $2",
                &[&t.0, &key],
            )
            .await
            .unwrap();
        self.admin
            .execute(
                "INSERT INTO config_values (tenant_id, id, key, value) VALUES ($1, $2, $3, $4::text::jsonb)",
                &[&t.0, &Uuid::new_v4(), &key, &json],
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
            .map(|r| r.0.0)
            .map_err(code)
    }
    async fn accept(&self, c: &RequestCtx, signup: Uuid, actor: Uuid) -> Result<ActorId, String> {
        self.k.accept_signup(c, signup, actor).await.map_err(code)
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
    // Terms are set in both agencies, so only `identity.self_signup` closes them below.
    for t in [w.a.id, w.b.id] {
        w.set(t, "identity.terms_version", "\"v1\"").await;
        w.set(t, "identity.terms_url", TERMS_AT).await;
    }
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

/// The address of the agencies' terms text in these tests (a JSON string).
const TERMS_AT: &str = "\"https://example.test/terms\"";

/// kmob #147: an agency with a terms version but no address of its text takes no request, and its screen says so (no
/// address): a consent is never taken to a text the person cannot read, whatever client asks.
#[tokio::test]
async fn an_agency_whose_terms_text_has_no_address_takes_no_request() {
    let Some(w) = world().await else { return };
    let email = Some("new@example.test");
    w.set(w.a.id, "identity.self_signup", "true").await;
    w.set(w.a.id, "identity.terms_version", "\"v1\"").await;
    assert_eq!(
        w.request(w.a.id, "sub-1", email, name("Ada")).await,
        Err("identity.signup_terms_unpublished".into()),
        "A VERSION WITHOUT AN ADDRESS TAKES NO CONSENT"
    );
    assert_eq!(w.one("SELECT count(*) FROM signups").await, 0);
    let st =
        w.k.signup_status(w.a.id, ISS, "sub-1")
            .await
            .map_err(code)
            .unwrap();
    assert_eq!(
        (st.terms_version.as_str(), st.terms_url),
        ("v1", None),
        "the screen: the version, no address"
    );
    w.set(w.a.id, "identity.terms_url", TERMS_AT).await;
    let st =
        w.k.signup_status(w.a.id, ISS, "sub-1")
            .await
            .map_err(code)
            .unwrap();
    assert_eq!(
        st.terms_url.as_deref(),
        Some("https://example.test/terms"),
        "THE SCREEN READS THE TERMS ADDRESS"
    );
    w.request(w.a.id, "sub-1", email, name("Ada"))
        .await
        .unwrap();
    // an emptied address closes it again, for the next requester
    w.set(w.a.id, "identity.terms_url", "\"\"").await;
    assert_eq!(
        w.request(w.a.id, "sub-2", email, name("Bo")).await,
        Err("identity.signup_terms_unpublished".into())
    );
}

/// The requester's fields of `name` with `k` set to `v`.
fn with(n: &str, k: &str, v: &str) -> Record {
    let mut r = name(n);
    r.insert(k.to_string(), Value::Text(v.to_string()));
    r
}

#[tokio::test]
async fn a_request_holds_the_current_terms_and_the_account_asked_for() {
    let Some(w) = world().await else { return };
    let email = Some("new@example.test");
    w.set(w.a.id, "identity.self_signup", "true").await;
    // Sign-up on, but no terms version: no request is ever filed without a consent to a known text.
    assert_eq!(
        w.request(w.a.id, "sub-1", email, name("Ada")).await,
        Err("identity.not_member".into()),
        "an agency without terms takes no request"
    );
    w.set(w.a.id, "identity.terms_version", "\"v2\"").await;
    w.set(w.a.id, "identity.terms_url", TERMS_AT).await;
    let mut none = name("Ada");
    none.remove("terms_version");
    for (fields, why) in [
        (name("Ada"), "an older version"),
        (none, "no version"),
        (
            with("Ada", "terms_version", "v3"),
            "a version that is not the agency's",
        ),
    ] {
        assert_eq!(
            w.request(w.a.id, "sub-1", email, fields).await,
            Err("identity.signup_terms_outdated".into()),
            "{why}"
        );
    }
    let mut manager = with("Ada", "account_type", "manager");
    manager.insert("terms_version".into(), Value::Text("v2".into()));
    assert_eq!(
        w.request(w.a.id, "sub-1", email, manager).await,
        Err("field.not_an_option".into()),
        "only the pack's account types"
    );
    assert_eq!(w.one("SELECT count(*) FROM signups").await, 0);
    let id = w
        .request(w.a.id, "sub-1", email, with("Ada", "terms_version", "v2"))
        .await
        .unwrap();
    let r = w
        .admin
        .query_one(
            "SELECT terms_version, terms_accepted_at = to_timestamp($2), account_type FROM signups WHERE id = $1",
            &[&id, &(NOW as f64)],
        )
        .await
        .unwrap();
    let got: (String, bool, String) = (r.get(0), r.get(1), r.get(2));
    assert_eq!(
        got,
        ("v2".into(), true, "parent".into()),
        "the consent and its time are kept"
    );
    // A tutor names how they work before anyone accepts the request.
    let mut tutor = with("Tim", "account_type", "tutor");
    tutor.insert("terms_version".into(), Value::Text("v2".into()));
    let t = w
        .request(w.a.id, "sub-2", Some("tim@example.test"), tutor)
        .await
        .unwrap();
    assert_eq!(
        w.accept(&w.coord, t, w.tutor).await,
        Err("command.field_required".into())
    );
    assert_eq!(w.row(t).await.0, "requested");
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
        ("terms_accepted_at", Value::Time(chrono::Utc::now())),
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
                ("account_type".into(), Value::Text("parent".into())),
                ("terms_version".into(), Value::Text("v1".into())),
                ("terms_accepted_at".into(), Value::Time(chrono::Utc::now())),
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
    for field in [
        "subject",
        "org_unit_id",
        "email",
        "issuer",
        "actor_id",
        "terms_accepted_at",
    ] {
        let e = load(&|b| b.update.as_mut().unwrap().fields = Some(vec![field.into()]));
        assert!(
            e.as_deref()
                .is_some_and(|e| e.contains("the sign-up table: update.fields")),
            "an update naming {field}: {e:?}"
        );
    }
    let terms = load(&|b| b.update.as_mut().unwrap().fields = Some(vec!["terms_version".into()]));
    assert!(
        terms
            .as_deref()
            .is_some_and(|e| e.contains("the sign-up table: update.fields")),
        "the accepted terms version is kept from updates: {terms:?}"
    );
    // The code's message carries the code only, as text (`identity::codes`).
    for (vars, why) in [
        (vec![], "no code's template"),
        (
            vec![
                ("code", manifest::VarType::Text),
                ("name", manifest::VarType::Text),
            ],
            "a code's template with more",
        ),
        (
            vec![("code", manifest::VarType::Text)],
            "a code's template that need not show it",
        ),
        (
            vec![("code", manifest::VarType::Text)],
            "a code's template an agency can switch off",
        ),
    ] {
        let mut m = manifest::tutoring().clone();
        let t = m
            .messaging
            .templates
            .iter_mut()
            .find(|t| t.key == "message.identity.code")
            .unwrap();
        if vars.is_empty() {
            t.key = "message.signup.other".into();
        } else {
            t.required = !why.ends_with("switch off");
            t.shows.retain(|_| vars.len() > 1 || !t.required);
            t.variables = vars.into_iter().map(|(k, v)| (k.to_string(), v)).collect();
        }
        let e = db
            .kernel_for(Arc::new(StaticDirectory::default()), NOW, &m)
            .roles_from_tenant_data()
            .err()
            .map(|e| e.to_string());
        assert!(
            e.as_deref()
                .is_some_and(|e| e.contains("message.identity.code")),
            "a pack with {why} does not load: {e:?}"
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
    // nor a screen: the terms of an agency that would refuse the request are not shown (k-signup-screen part B)
    assert_eq!(
        w.k.signup_status(w.a.id, ISS, "sub-1")
            .await
            .map(|s| s.terms_version)
            .map_err(code),
        Err("identity.not_member".into()),
        "two top units: no sign-up screen"
    );
    assert_eq!(w.one("SELECT count(*) FROM signups").await, 0);
}

#[tokio::test]
async fn the_sign_up_screen_reads_a_request_of_the_same_issuer_and_subject_only() {
    let Some(w) = world().await else { return };
    w.open(w.a.id).await;
    let id = w
        .request(w.a.id, "sub-1", Some("t@example.test"), name("T"))
        .await
        .unwrap();
    let open = |iss: &'static str, sub: &'static str| {
        let w = &w;
        async move {
            w.k.signup_status(w.a.id, iss, sub)
                .await
                .map(|s| s.open_request)
                .map_err(code)
        }
    };
    assert_eq!(
        open(ISS, "sub-1").await,
        Ok(Some(id)),
        "the requester's own request"
    );
    // the same subject at another provider is another person
    assert_eq!(
        open("https://other-idp.example.test", "sub-1").await,
        Ok(None),
        "another issuer: no request"
    );
    assert_eq!(
        open(ISS, "sub-2").await,
        Ok(None),
        "another subject: no request"
    );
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

#[tokio::test]
async fn an_accept_links_the_requester_to_a_person_of_the_coordinators_reach() {
    let Some(w) = world().await else { return };
    w.open(w.a.id).await;
    let id = w
        .request(w.a.id, "sub-1", Some("t@example.test"), name("T"))
        .await
        .unwrap();
    // The network's coordinator may accept (who reads which request: a_coordinator_reads_the_requests_of_their_scope_only).
    assert_eq!(w.accept(&w.coord, id, w.tutor).await, Ok(ActorId(w.tutor)));
    let (status, .., actor) = w.row(id).await;
    assert_eq!((status.as_str(), actor), ("approved", Some(w.tutor)));
    assert_eq!(w.sign_in(w.a.id, "sub-1").await, Ok(ActorId(w.tutor)));
    assert_eq!(
        w.sign_in(w.b.id, "sub-1").await,
        Err("identity.not_member".into())
    );
    assert_eq!(
        w.accept(&w.coord, id, w.a.tutors[1]).await,
        Err("identity.signup_not_pending".into()),
        "a request is accepted once"
    );
}

#[tokio::test]
async fn a_refused_accept_leaves_the_request_open_and_links_nothing() {
    let Some(w) = world().await else { return };
    w.open(w.a.id).await;
    let site = w.a.org.sites[0][0];
    let (manager, site_coord, linked, here) =
        (Uuid::new_v4(), Uuid::new_v4(), w.a.tutors[1], w.a.tutors[2]);
    // A manager ranks above a coordinator: no coordinator vouches for them.
    member_at(&w.admin, &w.a, manager, site, "manager", &[]).await;
    member_at(&w.admin, &w.a, site_coord, site, "coordinator", &[site]).await;
    member_at(&w.admin, &w.a, linked, site, "tutor", &[]).await;
    member_at(&w.admin, &w.a, here, site, "tutor", &[]).await;
    // A person already linked to another sign-in.
    let other = w
        .request(w.a.id, "sub-other", Some("o@example.test"), name("O"))
        .await
        .unwrap();
    w.accept(&w.coord, other, linked).await.unwrap();
    let id = w
        .request(w.a.id, "sub-1", Some("t@example.test"), name("T"))
        .await
        .unwrap();
    let (links, accounts) = (
        w.one("SELECT count(*) FROM account_links").await,
        w.one("SELECT count(*) FROM accounts").await,
    );
    let foreign = w.b.tutors[0];
    member_at(&w.admin, &w.b, foreign, w.b.org.net, "tutor", &[]).await;
    let tutor = ctx(w.a.id, w.tutor);
    for (c, actor, want, why) in [
        (
            &w.coord,
            manager,
            "identity.invitee_out_of_scope",
            "a person above the coordinator's rank",
        ),
        (
            &w.coord,
            foreign,
            "identity.invitee_out_of_scope",
            "a person of another agency",
        ),
        (
            &w.coord,
            Uuid::nil(),
            "identity.invitee_out_of_scope",
            "the system principal",
        ),
        (
            &w.coord,
            Uuid::new_v4(),
            "identity.invitee_out_of_scope",
            "nobody",
        ),
        (
            &w.coord,
            linked,
            "identity.already_linked",
            "a person linked to another sign-in",
        ),
        // The site's coordinator does not see a request filed at the network.
        (
            &ctx(w.a.id, site_coord),
            w.tutor,
            "record.not_found",
            "a coordinator outside the request's unit",
        ),
        (&tutor, w.tutor, "record.not_found", "a tutor"),
        (
            &w.coord_b,
            w.tutor,
            "record.not_found",
            "another agency's coordinator",
        ),
    ] {
        assert_eq!(
            w.accept(c, id, actor).await,
            Err(want.into()),
            "accept refused: {why}"
        );
        let (status, .., set) = w.row(id).await;
        assert_eq!(
            (status.as_str(), set),
            ("requested", None),
            "{why}: the request stays open"
        );
        assert_eq!(
            w.one("SELECT count(*) FROM account_links").await,
            links,
            "{why}: no link"
        );
        assert_eq!(
            w.one("SELECT count(*) FROM accounts").await,
            accounts,
            "{why}: no account"
        );
    }
    // The same request, a person of the coordinator's reach: accepted.
    assert_eq!(w.accept(&w.coord, id, here).await, Ok(ActorId(here)));
}

#[tokio::test]
async fn an_accept_for_a_tenant_wide_admin_needs_a_tenant_wide_admin_acting_for_themself() {
    // The rule this test is about (a tenant-wide admin is accepted for only by a tenant-wide admin acting for themself)
    // stands behind reach and rank: under the tutoring pack's `admin.roles: [manager]` whoever reaches a network
    // manager is already one, so it runs on a copy whose admin role is the coordinator, as before the amendment.
    let mut m = manifest::tutoring().clone();
    m.pack_config
        .insert("admin.roles".into(), serde_json::json!(["coordinator"]));
    let Some(w) = world_on(Box::leak(Box::new(m))).await else {
        return;
    };
    w.open(w.a.id).await;
    // The pack lets only a coordinator whose scope holds the agency's top unit (so a tenant-wide admin) handle
    // requests, and nobody acts for a tenant-wide admin (`check_acting_for`). A tenant may publish a wider policy: here
    // every coordinator and manager handles requests, so the accept's own check is what stands.
    let wider = format!(
        "{}{}",
        manifest::tutoring().policies.as_str(),
        ["coordinator", "manager"].map(|r| format!(
            "\n@id(\"tenant-every-{r}-signups\")\npermit (principal in Role::\"{r}\", action in [Action::\"view\", Action::\"edit\"], resource is Signup)\nwhen {{ resource.tenant == principal.tenant }};\n"
        )).concat()
    );
    w.k.publish_policies(&w.coord, &wider).await.unwrap();
    let site = w.a.org.sites[0][0];
    // A site's coordinator (not tenant-wide), a network manager (above coordinators, but no admin role), another
    // network coordinator (tenant-wide) holding a delegation from
    // them, and an unlinked network coordinator (a tenant-wide admin) to accept the request for.
    let (site_coord, manager, coord2, admin2) = (
        Uuid::new_v4(),
        Uuid::new_v4(),
        Uuid::new_v4(),
        Uuid::new_v4(),
    );
    member_at(&w.admin, &w.a, site_coord, site, "coordinator", &[site]).await;
    member_at(
        &w.admin,
        &w.a,
        manager,
        w.a.org.net,
        "manager",
        &[w.a.org.net],
    )
    .await;
    for p in [coord2, admin2] {
        member_at(
            &w.admin,
            &w.a,
            p,
            w.a.org.net,
            "coordinator",
            &[w.a.org.net],
        )
        .await;
    }
    w.admin
        .execute(
            "INSERT INTO delegations (tenant_id, id, actor_id, subject_id, org_unit_id) VALUES ($1, $2, $3, $4, $5)",
            &[&w.a.id.0, &Uuid::new_v4(), &coord2, &site_coord, &site],
        )
        .await
        .unwrap();
    let id = w
        .request(w.a.id, "sub-1", Some("t@example.test"), name("T"))
        .await
        .unwrap();
    let (links, accounts) = (
        w.one("SELECT count(*) FROM account_links").await,
        w.one("SELECT count(*) FROM accounts").await,
    );
    let acting = RequestCtx::on_behalf(w.a.id, ActorId(coord2), ActorId(site_coord));
    for (c, why) in [
        (
            ctx(w.a.id, site_coord),
            "a coordinator who is not tenant-wide",
        ),
        (
            ctx(w.a.id, manager),
            "a manager of the network who is no admin",
        ),
        (acting, "a tenant-wide admin acting for someone"),
    ] {
        assert_eq!(
            w.accept(&c, id, admin2).await,
            Err("identity.invitee_out_of_scope".into()),
            "accept for a tenant-wide admin refused: {why}"
        );
        assert_eq!(
            w.row(id).await.0,
            "requested",
            "{why}: the request stays open"
        );
        assert_eq!(
            (
                w.one("SELECT count(*) FROM account_links").await,
                w.one("SELECT count(*) FROM accounts").await
            ),
            (links, accounts),
            "{why}: no link and no account"
        );
    }
    // The same tenant-wide admin acting for themself: accepted.
    assert_eq!(
        w.accept(&ctx(w.a.id, coord2), id, admin2).await,
        Ok(ActorId(admin2))
    );
}

/// A request a parent or tutor files with their names, of `kind`, accepting the current terms.
fn opening(kind: &str, track: Option<&str>) -> Record {
    let mut r = with("Ada Lovelace", "account_type", kind);
    r.insert("first_name".into(), Value::Text("Ada".into()));
    r.insert("last_name".into(), Value::Text("Lovelace".into()));
    if let Some(t) = track {
        r.insert("track".into(), Value::Text(t.into()));
    }
    r
}

impl World {
    /// The requester's person in tenant A: kind, status, names, email, site and modes, by their user id.
    async fn person_of(
        &self,
        actor: Uuid,
    ) -> Option<(
        String,
        String,
        String,
        String,
        String,
        Uuid,
        Option<serde_json::Value>,
    )> {
        self.admin
            .query_opt(
                "SELECT kind, status, first_name, last_name, email, site_id, modes FROM individuals WHERE actor_id = $1",
                &[&actor],
            )
            .await
            .unwrap()
            .map(|r| (r.get(0), r.get(1), r.get(2), r.get(3), r.get(4), r.get(5), r.get(6)))
    }
    /// The memberships of `actor`: their unit and role.
    async fn memberships_of(&self, actor: Uuid) -> Vec<(Uuid, String)> {
        self.admin
            .query(
                "SELECT org_unit_id, role FROM memberships WHERE actor_id = $1",
                &[&actor],
            )
            .await
            .unwrap()
            .iter()
            .map(|r| (r.get(0), r.get(1)))
            .collect()
    }
}

/// f-self-signup, opened at once (`identity.signup_opens`, kernel `identity::signup_open`): a request of a type the
/// agency opens lets its requester in now, as the pack's `open` declares: their own pre-registered person (so their
/// onboarding starts), a membership in the type's role at the agency's top unit, their sign-in linked, and the request
/// approved for them. A type the agency does not open waits for a coordinator as before.
#[tokio::test]
async fn a_request_of_a_type_the_agency_opens_lets_its_requester_in_at_once() {
    let Some(w) = world().await else { return };
    let email = Some("ada@example.test");
    w.open(w.a.id).await;
    // Not opened (the default): the request waits, nobody is in.
    let waits = w
        .request(w.a.id, "sub-w", email, opening("parent", None))
        .await
        .unwrap();
    assert_eq!(
        w.row(waits).await.0,
        "requested",
        "A TYPE THE AGENCY DOES NOT OPEN WAITS FOR AN ACCEPT"
    );
    assert_eq!(
        w.sign_in(w.a.id, "sub-w").await,
        Err("identity.unknown_account".into())
    );
    w.set(w.a.id, "identity.signup_opens", "[\"tutor\"]").await;
    let still = w
        .request(w.a.id, "sub-x", email, opening("parent", None))
        .await
        .unwrap();
    assert_eq!(
        w.row(still).await.0,
        "requested",
        "A TYPE THE AGENCY DOES NOT OPEN WAITS FOR AN ACCEPT"
    );
    assert_eq!(w.one("SELECT count(*) FROM account_links").await, 0);
    // A tutor's track is their mode, a list of one.
    let id = w
        .request(
            w.a.id,
            "sub-2",
            Some("tut@example.test"),
            opening("tutor", Some("remote")),
        )
        .await
        .expect("AN OPENED TUTOR IS IN AT ONCE, AS THE OPENING'S OWN PRINCIPAL");
    let (status, _, _, _, _, actor) = w.row(id).await;
    assert_eq!(
        status, "approved",
        "AN OPENED REQUEST READS AS APPROVED FOR ITS REQUESTER"
    );
    let actor = actor.unwrap();
    let p = w.person_of(actor).await.unwrap();
    assert_eq!(
        (p.0.as_str(), p.1.as_str(), p.6),
        (
            "tutor",
            "pre_registered",
            Some(serde_json::json!(["remote"]))
        )
    );
    assert_eq!(
        w.memberships_of(actor).await,
        vec![(w.a.org.net, "tutor".to_string())]
    );
    // The opening's own principal wrote the membership and the person, never the identity callback.
    let by = crate::automations::principal_actor("signup_open").0;
    assert_eq!(
        w.one(&format!(
            "SELECT count(*) FROM trail WHERE action = 'create' AND actor_id = '{by}'"
        ))
        .await,
        2,
        "AN OPENING RUNS AS ITS OWN PRINCIPAL"
    );
    // Parents opened too: in at once.
    w.set(w.a.id, "identity.signup_opens", "[\"parent\", \"tutor\"]")
        .await;
    let id = w
        .request(w.a.id, "sub-1", email, opening("parent", None))
        .await
        .expect("A REQUEST OF AN OPENED TYPE LETS ITS REQUESTER IN AT ONCE");
    let (status, unit, _, _, _, actor) = w.row(id).await;
    assert_eq!(
        status, "approved",
        "AN OPENED REQUEST READS AS APPROVED FOR ITS REQUESTER"
    );
    let actor = actor.expect("the request names the requester's person");
    assert_eq!(
        w.sign_in(w.a.id, "sub-1").await,
        Ok(ActorId(actor)),
        "A REQUEST OF AN OPENED TYPE LETS ITS REQUESTER IN AT ONCE"
    );
    assert_eq!(
        w.person_of(actor).await,
        Some((
            "guardian".into(),
            "pre_registered".into(),
            "Ada".into(),
            "Lovelace".into(),
            "ada@example.test".into(),
            unit,
            None
        )),
        "AN OPENED REQUESTER STARTS PRE-REGISTERED, AS THEIR TYPE SAYS"
    );
    assert_eq!(
        w.memberships_of(actor).await,
        vec![(w.a.org.net, "parent".to_string())],
        "AN OPENED REQUESTER HOLDS THEIR TYPE'S ROLE AT THE REQUEST'S UNIT"
    );
    // Tenant B opens nothing.
    assert_eq!(w.one("SELECT count(*) FROM account_links").await, 2);
}

/// rev9 MUST: someone the agency has on file with the request's email (here a guardian staff pre-registered) waits for a
/// coordinator, who links the request to them: never refused, so nobody hears of it, and never made a second person
/// without their pairs or children. So whether the agency keeps emails unique or not, and whatever the record's status.
#[tokio::test]
async fn a_requester_the_agency_has_on_file_waits_for_a_coordinator() {
    let Some(w) = world().await else { return };
    w.open(w.a.id).await;
    w.set(w.a.id, "identity.signup_opens", "[\"parent\"]").await;
    w.admin
        .execute(
            "INSERT INTO individuals (tenant_id, id, site_id, first_name, last_name, kind, email)
             VALUES ($1, gen_random_uuid(), $2, 'Ada', 'Lovelace', 'guardian', 'ada@example.test')",
            &[&w.a.id.0, &w.a.org.net],
        )
        .await
        .unwrap();
    let on_file = "SELECT count(*) FROM individuals WHERE lower(email) = 'ada@example.test'";
    for (i, (unique, status)) in [
        ("[\"email\", \"phone\"]", None),
        ("[\"email\"]", Some("active")),
        ("[]", None),
    ]
    .into_iter()
    .enumerate()
    {
        w.set(w.a.id, "person.unique_contacts", unique).await;
        if let Some(st) = status {
            w.admin
                .execute(
                    "UPDATE individuals SET status = $1 WHERE email = 'ada@example.test'",
                    &[&st],
                )
                .await
                .unwrap();
        }
        let sub = format!("sub-{i}");
        let id = w
            .request(
                w.a.id,
                &sub,
                Some("Ada@Example.test"),
                opening("parent", None),
            )
            .await
            .expect("A REQUESTER THE AGENCY HAS ON FILE WAITS FOR A COORDINATOR: never refused");
        assert_eq!(
            (w.row(id).await.0.as_str(), w.one(on_file).await),
            ("requested", 1),
            "A REQUESTER THE AGENCY HAS ON FILE WAITS FOR A COORDINATOR ({unique}, {status:?})"
        );
        assert_eq!(
            w.sign_in(w.a.id, &sub).await,
            Err("identity.unknown_account".into())
        );
    }
    assert_eq!(w.one("SELECT count(*) FROM account_links").await, 0);
    // Someone else's email still opens at once.
    let id = w
        .request(
            w.a.id,
            "sub-new",
            Some("grace@example.test"),
            opening("parent", None),
        )
        .await
        .unwrap();
    assert_eq!(
        w.row(id).await.0,
        "approved",
        "a contact nobody holds opens"
    );
}

/// An opening the person's own rules refuse (no first name here) leaves nothing: no request, person, membership, link
/// or account; the same request with the name then opens.
#[tokio::test]
async fn a_refused_opening_leaves_nothing_the_request_included() {
    let Some(w) = world().await else { return };
    w.open(w.a.id).await;
    w.set(w.a.id, "identity.signup_opens", "[\"parent\"]").await;
    let before = (
        w.one("SELECT count(*) FROM individuals").await,
        w.one("SELECT count(*) FROM memberships").await,
    );
    let mut nameless = opening("parent", None);
    nameless.remove("first_name");
    let e = w
        .request(w.a.id, "sub-1", Some("ada@example.test"), nameless)
        .await;
    assert!(
        e.is_err(),
        "A REFUSED OPENING LEAVES NOTHING, THE REQUEST INCLUDED: a person without a first name is refused: {e:?}"
    );
    assert_eq!(
        (
            w.one("SELECT count(*) FROM signups").await,
            w.one("SELECT count(*) FROM individuals").await,
            w.one("SELECT count(*) FROM memberships").await,
            w.one("SELECT count(*) FROM account_links").await,
            w.one("SELECT count(*) FROM accounts").await,
        ),
        (0, before.0, before.1, 0, 0),
        "A REFUSED OPENING LEAVES NOTHING, THE REQUEST INCLUDED"
    );
    let id = w
        .request(
            w.a.id,
            "sub-1",
            Some("ada@example.test"),
            opening("parent", None),
        )
        .await;
    assert!(id.is_ok(), "the same request with the name opens: {id:?}");
}

/// The load check of `open` (`check_signup_open`): a type's role is a role of the role order ranked below every admin
/// role, and only the sign-up table opens; the membership is the kernel's own write, so this is its wall.
#[tokio::test]
async fn a_pack_whose_requests_open_as_staff_does_not_load() {
    let Some(db) = TestDb::new().await else {
        return;
    };
    let load = |edit: &dyn Fn(&mut manifest::Manifest)| {
        let mut m = manifest::tutoring().clone();
        edit(&mut m);
        db.kernel_for(Arc::new(StaticDirectory::default()), NOW, &m)
            .roles_from_tenant_data()
            .err()
            .map(|e| e.to_string())
    };
    let signup = |m: &mut manifest::Manifest| -> manifest::SignupOpenDecl {
        m.blueprints
            .iter()
            .find(|b| b.entity == "signup")
            .unwrap()
            .open
            .clone()
            .unwrap()
    };
    let role = |r: &'static str| {
        move |m: &mut manifest::Manifest| {
            let mut o = signup(m);
            o.types.get_mut("parent").unwrap().role = r.into();
            m.blueprints
                .iter_mut()
                .find(|b| b.entity == "signup")
                .unwrap()
                .open = Some(o);
        }
    };
    assert_eq!(load(&|_| {}), None, "the pack as it is loads");
    // Roles the pack does not list as grantable (`identity.signup_roles`), staff ones ranked below an admin included.
    for r in [
        "referent",
        "remote_coordinator",
        "coordinator",
        "manager",
        "learner",
    ] {
        let e = load(&role(r));
        assert!(
            e.as_deref()
                .is_some_and(|e| e.contains(&format!("{r} is not a role sign-ups may grant"))),
            "A REQUEST NEVER OPENS AS STAFF: {r}: {e:?}"
        );
    }
    // A pack that lists a role anyway: it must still be in the order and rank below every admin role (the tutoring
    // pack's is the manager since 30 Dec; the coordinator now ranks below it).
    for (r, needle) in [
        ("manager", "does not rank below the admin role manager"),
        ("robot", "robot is no role of access.role_order"),
    ] {
        let e = load(&|m: &mut manifest::Manifest| {
            role(r)(m);
            m.pack_config.insert(
                "identity.signup_roles".into(),
                serde_json::json!(["parent", "tutor", r]),
            );
        });
        assert!(
            e.as_deref().is_some_and(|e| e.contains(needle)),
            "A LISTED ROLE STILL RANKS BELOW EVERY ADMIN ROLE: {r}: {e:?}"
        );
    }
    let elsewhere = load(&|m| {
        let o = signup(m);
        m.blueprints
            .iter_mut()
            .find(|b| b.entity == "individual")
            .unwrap()
            .open = Some(o);
    });
    assert!(
        elsewhere
            .as_deref()
            .is_some_and(|e| e.contains("only the signups table lets a request in at once")),
        "only the sign-up table opens: {elsewhere:?}"
    );
}

/// The pack's own wall on an opened person (`signup-opens-person`): a pack whose `open` would create an active person,
/// or a staff one, is refused at the create by the access rules, and nothing is left; the kernel is not the only wall.
#[tokio::test]
async fn the_identity_callback_creates_only_a_pre_registered_guardian_or_tutor() {
    let Some(w) = world().await else { return };
    w.open(w.a.id).await;
    w.set(w.a.id, "identity.signup_opens", "[\"parent\"]").await;
    for (field, value) in [("status", "active"), ("kind", "staff")] {
        let mut m = manifest::tutoring().clone();
        let b = m
            .blueprints
            .iter_mut()
            .find(|b| b.entity == "signup")
            .unwrap();
        let o = b.open.as_mut().unwrap();
        o.types.get_mut("parent").unwrap().set.remove(field);
        o.set.remove(field);
        o.set.insert(field.into(), value.into());
        let k = w
            ._db
            .kernel_for(Arc::new(StaticDirectory::default()), NOW, &m)
            .roles_from_tenant_data()
            .unwrap();
        let sub = format!("sub-{field}");
        let r = k
            .request_signup(
                w.a.id,
                ISS,
                &sub,
                Some("x@example.test"),
                opening("parent", None),
            )
            .await
            .map_err(code);
        assert_eq!(
            r.map(|_| ()),
            Err("access.forbidden".into()),
            "THE IDENTITY CALLBACK CREATES ONLY A PRE-REGISTERED GUARDIAN OR TUTOR: {field} {value}"
        );
    }
    assert_eq!(
        (
            w.one("SELECT count(*) FROM signups").await,
            w.one("SELECT count(*) FROM account_links").await
        ),
        (0, 0)
    );
}

/// The admin roles and the role order keep a platform level, so an operator may move them on a running server: the
/// opening checks its roles again every time, and a parent ranked at an admin role by a later platform value is no
/// longer let in.
#[tokio::test]
async fn a_later_platform_admin_role_is_checked_on_every_opening() {
    let Some(w) = world().await else { return };
    const ADMINS: &str = "admin.roles";
    w.open(w.a.id).await;
    w.set(w.a.id, "identity.signup_opens", "[\"parent\"]").await;
    let mut m = manifest::tutoring().clone();
    m.pack_config.remove(ADMINS);
    let k = w
        ._db
        .kernel_for(Arc::new(StaticDirectory::default()), NOW, &m)
        .roles_from_tenant_data()
        .unwrap();
    w.admin
        .batch_execute(&format!(
            "INSERT INTO platform_operators (id, issuer, subject, email, role)
             VALUES (gen_random_uuid(), '{ISS}', 'op', 'op@example.test', 'platform_admin')"
        ))
        .await
        .unwrap();
    let by = k.operator_sign_in(ISS, "op").await.expect("operator");
    let admins = |v: i64, roles: &[&str]| crate::platform::values::PlatformValuesChange {
        version: v,
        values: [(ADMINS.to_string(), Some(serde_json::json!(roles)))].into(),
        reason: "x".into(),
    };
    k.set_platform_values(&by, &admins(0, &["coordinator"]))
        .await
        .expect("set");
    let ask = |sub: &'static str| {
        k.request_signup(
            w.a.id,
            ISS,
            sub,
            Some("x@example.test"),
            opening("parent", None),
        )
    };
    assert!(
        ask("sub-1").await.is_ok_and(|(_, opened)| opened),
        "opened under the pack's own ranks"
    );
    k.set_platform_values(&by, &admins(1, &["parent"]))
        .await
        .expect("set");
    let got = ask("sub-2").await.err().map(|e| e.to_string());
    assert!(
        got.as_deref()
            .is_some_and(|e| e.contains("parent does not rank below the admin role parent")),
        "A LATER PLATFORM ADMIN ROLE IS CHECKED ON EVERY OPENING: {got:?}"
    );
}
