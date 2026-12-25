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
            .map(|r| r.0)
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
    let Some(w) = world().await else { return };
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
