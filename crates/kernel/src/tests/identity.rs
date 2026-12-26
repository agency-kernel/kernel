//! Sign-in identity (kernel `identity`, ADR 006): subject → account → person → membership, and invitations that
//! link an account once, before they expire, to the invited email only. Every refusal is checked to leave the
//! invitation open and no link, and every refused case first passes on the same data with the rule satisfied.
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
    coord: RequestCtx,
    coord_id: Uuid,
    /// A tutor of tenant A with a membership, not yet linked to any account.
    tutor: Uuid,
}

/// A membership of `actor` at `unit`, managing `scope`.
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

/// A membership at the network level, managing the whole network.
async fn member(admin: &Client, t: &TenantFx, actor: Uuid, role: &str) {
    member_at(admin, t, actor, t.org.net, role, &[t.org.net]).await;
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
    // The invitation's org unit is a reference: the record must exist.
    for (unit, name) in [
        (a.org.net, "net"),
        (a.org.sites[0][0], "site-a"),
        (a.org.sites[1][0], "site-b"),
    ] {
        admin
            .execute(
                // Upsert: the shared fixture seeds the tenant's units (G-PCA2-9b); this test's own values win.
                "INSERT INTO org_units (tenant_id, id, parent_id, kind, name) VALUES ($1, $2, NULL, 'site', $3) \
                 ON CONFLICT (tenant_id, id) DO UPDATE SET parent_id = EXCLUDED.parent_id, kind = EXCLUDED.kind, name = EXCLUDED.name",
                &[&a.id.0, &unit, &name],
            )
            .await
            .unwrap();
    }
    let coord = Uuid::new_v4();
    member(&admin, &a, coord, "coordinator").await;
    let tutor = a.tutors[0];
    member(&admin, &a, tutor, "tutor").await;
    let k = db
        .kernel(Arc::new(StaticDirectory::default()), NOW, 4, &[])
        .roles_from_tenant_data()
        .unwrap();
    Some(World {
        coord: ctx(a.id, coord),
        coord_id: coord,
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

impl World {
    /// An invitation row as the pack's commands leave it (state and expiry set directly: fixtures), created by the
    /// network coordinator for the network.
    async fn invitation(
        &self,
        t: TenantId,
        actor: Uuid,
        email: &str,
        status: &str,
        expires: i64,
    ) -> Uuid {
        self.invitation_by(
            t,
            self.coord_id,
            self.a.org.net,
            actor,
            email,
            status,
            expires,
        )
        .await
    }

    /// The same, created by `creator` for `unit` (its create trail row names the creator).
    #[allow(clippy::too_many_arguments)]
    async fn invitation_by(
        &self,
        t: TenantId,
        creator: Uuid,
        unit: Uuid,
        actor: Uuid,
        email: &str,
        status: &str,
        expires: i64,
    ) -> Uuid {
        let id = Uuid::new_v4();
        self.admin
            .execute(
                "INSERT INTO invitations (tenant_id, id, org_unit_id, actor_id, email, status, expires_at)
                 VALUES ($1, $2, $3, $4, $5, $6, to_timestamp($7::bigint))",
                &[&t.0, &id, &unit, &actor, &email, &status, &expires],
            )
            .await
            .unwrap();
        self.admin
            .execute(
                "INSERT INTO trail (tenant_id, id, entity, record_id, action, actor_id, subject_id, cause)
                 VALUES ($1, $2, 'invitations', $3, 'create', $4, $4, 'user')",
                &[&t.0, &Uuid::new_v4(), &id, &creator],
            )
            .await
            .unwrap();
        id
    }
    async fn accounts(&self) -> i64 {
        self.admin
            .query_one("SELECT count(*) FROM accounts", &[])
            .await
            .unwrap()
            .get(0)
    }
    async fn status(&self, id: Uuid) -> String {
        self.admin
            .query_one("SELECT status FROM invitations WHERE id = $1", &[&id])
            .await
            .unwrap()
            .get(0)
    }
    async fn links(&self) -> i64 {
        self.admin
            .query_one("SELECT count(*) FROM account_links", &[])
            .await
            .unwrap()
            .get(0)
    }
    async fn accept(
        &self,
        t: TenantId,
        inv: Uuid,
        sub: &str,
        email: Option<&str>,
    ) -> Result<ActorId, String> {
        self.k
            .accept_invitation(t, inv, ISS, sub, email)
            .await
            .map_err(code)
    }
    async fn sign_in(&self, t: TenantId, sub: &str) -> Result<ActorId, String> {
        self.k.sign_in(t, ISS, sub).await.map_err(code)
    }
}

#[tokio::test]
async fn staff_invite_through_the_pack_command_and_the_invitation_expires_from_its_input() {
    let Some(w) = world().await else { return };
    let rec =
        w.k.create(
            &w.coord,
            "invitations",
            Record::from([
                ("org_unit_id".into(), Value::Uuid(w.a.org.net)),
                ("actor_id".into(), Value::Uuid(w.tutor)),
                ("email".into(), Value::Text("tutor@example.test".into())),
            ]),
        )
        .await
        .unwrap();
    let id = match rec.get("id") {
        Some(Value::Uuid(u)) => *u,
        o => panic!("id {o:?}"),
    };
    let sent =
        w.k.command(
            &w.coord,
            "invitations",
            RecordId(id),
            "invite",
            Record::from([("valid_hours".into(), Value::Int(48))]),
            Record::new(),
        )
        .await
        .unwrap();
    assert_eq!(sent.get("status"), Some(&Value::Text("open".into())));
    match sent.get("expires_at") {
        Some(Value::Time(t)) => assert_eq!(t.timestamp(), NOW + 48 * 3600),
        o => panic!("expires_at {o:?}"),
    }
    // Invitations are staff records: a tutor sees none (the coordinator sees this one). Nobody may run `redeem`
    // through the records API.
    let tutor = ctx(w.a.id, w.tutor);
    let mine =
        w.k.list(&w.coord, "invitations", ListQuery::default())
            .await
            .unwrap();
    assert_eq!(mine.len(), 1);
    let theirs = w.k.list(&tutor, "invitations", ListQuery::default()).await;
    assert!(
        theirs.as_ref().map_or(true, |r| r.is_empty()),
        "a tutor sees no invitation: {theirs:?}"
    );
    let user_accept =
        w.k.command(
            &w.coord,
            "invitations",
            RecordId(id),
            "redeem",
            Record::new(),
            Record::new(),
        )
        .await
        .map_or_else(|e| e.reason().code, |r| format!("redeemed {r:?}"));
    assert_eq!(
        user_accept, "command.cause_not_allowed",
        "a user cannot accept for someone"
    );
}

#[tokio::test]
async fn an_accepted_invitation_links_the_account_and_sign_in_maps_it_in_its_tenant_only() {
    let Some(w) = world().await else { return };
    assert_eq!(
        w.sign_in(w.a.id, "sub-1").await,
        Err("identity.unknown_account".into()),
        "unknown subject refused"
    );
    let inv = w
        .invitation(w.a.id, w.tutor, "Tutor@Example.test", "open", NOW + 3600)
        .await;
    assert_eq!(
        w.accept(w.a.id, inv, "sub-1", Some(" tutor@example.TEST"))
            .await,
        Ok(ActorId(w.tutor))
    );
    assert_eq!(w.status(inv).await, "redeemed");
    assert_eq!(w.sign_in(w.a.id, "sub-1").await, Ok(ActorId(w.tutor)));
    // The same account in another tenant (another tenant's token) and in a tenant that does not exist.
    assert_eq!(
        w.sign_in(w.b.id, "sub-1").await,
        Err("identity.not_member".into()),
        "account of tenant A refused in tenant B"
    );
    assert_eq!(
        w.sign_in(TenantId(Uuid::new_v4()), "sub-1").await,
        Err("identity.not_member".into())
    );
    // Another issuer with the same subject is another account.
    assert_eq!(
        w.k.sign_in(w.a.id, "https://other.example.test", "sub-1")
            .await
            .map_err(code),
        Err("identity.unknown_account".into())
    );
}

#[tokio::test]
async fn an_invitation_is_used_once() {
    let Some(w) = world().await else { return };
    let inv = w
        .invitation(w.a.id, w.tutor, "tutor@example.test", "open", NOW + 3600)
        .await;
    assert!(
        w.accept(w.a.id, inv, "sub-1", Some("tutor@example.test"))
            .await
            .is_ok()
    );
    for sub in ["sub-1", "sub-2"] {
        assert_eq!(
            w.accept(w.a.id, inv, sub, Some("tutor@example.test")).await,
            Err("identity.invitation_not_open".into()),
            "invitation reuse refused"
        );
    }
    assert_eq!(w.links().await, 1);
    // The refused second subject got no account.
    assert_eq!(
        w.sign_in(w.a.id, "sub-2").await,
        Err("identity.unknown_account".into())
    );
    member(&w.admin, &w.a, w.a.tutors[1], "tutor").await;
    let revoked = w
        .invitation(
            w.a.id,
            w.a.tutors[1],
            "t2@example.test",
            "withdrawn",
            NOW + 3600,
        )
        .await;
    assert_eq!(
        w.accept(w.a.id, revoked, "sub-3", Some("t2@example.test"))
            .await,
        Err("identity.invitation_not_open".into())
    );
}

#[tokio::test]
async fn an_expired_invitation_is_refused_and_stays_open() {
    let Some(w) = world().await else { return };
    let inv = w
        .invitation(w.a.id, w.tutor, "tutor@example.test", "open", NOW - 1)
        .await;
    assert_eq!(
        w.accept(w.a.id, inv, "sub-1", Some("tutor@example.test"))
            .await,
        Err("identity.invitation_expired".into()),
        "expired invitation refused"
    );
    assert_eq!(w.status(inv).await, "open");
    assert_eq!(w.links().await, 0);
}

#[tokio::test]
async fn only_the_invited_verified_email_links() {
    let Some(w) = world().await else { return };
    let inv = w
        .invitation(w.a.id, w.tutor, "tutor@example.test", "open", NOW + 3600)
        .await;
    for email in [Some("someone@example.test"), Some(" "), None] {
        assert_eq!(
            w.accept(w.a.id, inv, "sub-1", email).await,
            Err("identity.invitation_email_mismatch".into()),
            "another email refused: {email:?}"
        );
    }
    assert_eq!(w.status(inv).await, "open");
    assert_eq!(w.links().await, 0);
    assert!(
        w.accept(w.a.id, inv, "sub-1", Some("tutor@example.test"))
            .await
            .is_ok()
    );
}

#[tokio::test]
async fn one_person_per_account_and_one_account_per_person_in_a_tenant() {
    let Some(w) = world().await else { return };
    let first = w
        .invitation(w.a.id, w.tutor, "tutor@example.test", "open", NOW + 3600)
        .await;
    assert!(
        w.accept(w.a.id, first, "sub-1", Some("tutor@example.test"))
            .await
            .is_ok()
    );
    // The same account for a second person, and a second account for the same person.
    member(&w.admin, &w.a, w.a.tutors[1], "tutor").await;
    let other_person = w
        .invitation(
            w.a.id,
            w.a.tutors[1],
            "tutor@example.test",
            "open",
            NOW + 3600,
        )
        .await;
    assert_eq!(
        w.accept(w.a.id, other_person, "sub-1", Some("tutor@example.test"))
            .await,
        Err("identity.already_linked".into()),
        "one person per account"
    );
    let same_person = w
        .invitation(w.a.id, w.tutor, "new@example.test", "open", NOW + 3600)
        .await;
    assert_eq!(
        w.accept(w.a.id, same_person, "sub-2", Some("new@example.test"))
            .await,
        Err("identity.already_linked".into()),
        "one account per person"
    );
    assert_eq!(w.status(other_person).await, "open");
    assert_eq!(w.status(same_person).await, "open");
    assert_eq!(w.links().await, 1);
    assert_eq!(w.accounts().await, 1, "no account for a refused link");
}

#[tokio::test]
async fn a_linked_person_without_a_membership_is_not_a_member() {
    let Some(w) = world().await else { return };
    let p = w.a.tutors[5];
    member(&w.admin, &w.a, p, "parent").await;
    let inv = w
        .invitation(w.a.id, p, "p@example.test", "open", NOW + 3600)
        .await;
    assert_eq!(
        w.accept(w.a.id, inv, "sub-1", Some("p@example.test")).await,
        Ok(ActorId(p))
    );
    assert_eq!(w.sign_in(w.a.id, "sub-1").await, Ok(ActorId(p)));
    // The membership ends (deleted): the link alone signs in nobody.
    w.admin
        .execute("DELETE FROM memberships WHERE actor_id = $1", &[&p])
        .await
        .unwrap();
    assert_eq!(
        w.sign_in(w.a.id, "sub-1").await,
        Err("identity.not_member".into()),
        "a person without a membership refused"
    );
}

#[tokio::test]
async fn an_unknown_or_invisible_invitation_answers_like_an_unknown_tenant() {
    let Some(w) = world().await else { return };
    let inv = w
        .invitation(w.a.id, w.tutor, "tutor@example.test", "open", NOW + 3600)
        .await;
    let answer = |r: Result<ActorId, KernelError>| format!("{:?}", r.map_err(PortError::from));
    let unknown_tenant = answer(
        w.k.accept_invitation(
            TenantId(Uuid::new_v4()),
            inv,
            ISS,
            "sub-1",
            Some("tutor@example.test"),
        )
        .await,
    );
    let other_tenant = answer(
        w.k.accept_invitation(w.b.id, inv, ISS, "sub-1", Some("tutor@example.test"))
            .await,
    );
    let unknown_invitation = answer(
        w.k.accept_invitation(
            w.a.id,
            Uuid::new_v4(),
            ISS,
            "sub-1",
            Some("tutor@example.test"),
        )
        .await,
    );
    assert!(
        unknown_tenant.contains("identity.not_member"),
        "{unknown_tenant}"
    );
    assert_eq!(
        (&other_tenant, &unknown_invitation),
        (&unknown_tenant, &unknown_tenant),
        "an invisible or unknown invitation answers exactly like an unknown tenant"
    );
    assert_eq!(w.status(inv).await, "open");
    assert_eq!((w.links().await, w.accounts().await), (0, 0));
}

#[tokio::test]
async fn only_a_person_in_the_inviters_reach_can_be_invited_or_redeemed() {
    let Some(w) = world().await else { return };
    let (site, other_site) = (w.a.org.sites[0][0], w.a.org.sites[1][0]);
    // A coordinator of one site; the network's director; people of that site, of another site, and of both.
    let (site_coord, director, here, there, both) = (
        Uuid::new_v4(),
        Uuid::new_v4(),
        Uuid::new_v4(),
        Uuid::new_v4(),
        Uuid::new_v4(),
    );
    member_at(&w.admin, &w.a, site_coord, site, "coordinator", &[site]).await;
    member_at(
        &w.admin,
        &w.a,
        director,
        w.a.org.net,
        "manager",
        &[w.a.org.net],
    )
    .await;
    // Also seated inside the invitation's unit, so the unit check passes and the reach check refuses.
    member_at(&w.admin, &w.a, director, site, "manager", &[]).await;
    member_at(&w.admin, &w.a, here, site, "tutor", &[]).await;
    member_at(&w.admin, &w.a, there, other_site, "tutor", &[]).await;
    member_at(&w.admin, &w.a, both, site, "tutor", &[]).await;
    member_at(
        &w.admin,
        &w.a,
        both,
        other_site,
        "coordinator",
        &[other_site],
    )
    .await;
    let sc = ctx(w.a.id, site_coord);
    let create = |actor: Uuid| {
        w.k.create(
            &sc,
            "invitations",
            Record::from([
                ("org_unit_id".into(), Value::Uuid(site)),
                ("actor_id".into(), Value::Uuid(actor)),
                ("email".into(), Value::Text("x@example.test".into())),
            ]),
        )
    };
    let refused = |r: Result<Record, PortError>| r.err().map(|e| e.reason().code);
    for (who, name) in [
        (director, "the director"),
        (there, "a person of another site"),
        (both, "a person with a membership outside the scope"),
    ] {
        assert_eq!(
            refused(create(who).await),
            Some("identity.invitee_out_of_scope".into()),
            "inviting {name} refused"
        );
    }
    assert_eq!(
        refused(create(here).await),
        None,
        "an in-scope person can be invited"
    );
    // The same at redeem, for invitations that reached the table some other way (or whose reach changed since).
    for (who, name) in [
        (director, "the director"),
        (there, "a person of another site"),
        (both, "a person with a membership outside the scope"),
    ] {
        let inv = w
            .invitation_by(
                w.a.id,
                site_coord,
                site,
                who,
                "x@example.test",
                "open",
                NOW + 3600,
            )
            .await;
        assert_eq!(
            w.accept(w.a.id, inv, "sub-x", Some("x@example.test")).await,
            Err("identity.invitee_out_of_scope".into()),
            "redeeming for {name} refused"
        );
        assert_eq!(w.status(inv).await, "open");
    }
    // The network coordinator's scope holds both sites, but the person must belong to the invitation's unit.
    let elsewhere = w
        .invitation_by(
            w.a.id,
            w.coord_id,
            site,
            there,
            "x@example.test",
            "open",
            NOW + 3600,
        )
        .await;
    assert_eq!(
        w.accept(w.a.id, elsewhere, "sub-x", Some("x@example.test"))
            .await,
        Err("identity.invitee_out_of_scope".into()),
        "a person outside the invitation's unit refused"
    );
    assert_eq!(
        (w.links().await, w.accounts().await),
        (0, 0),
        "no link and no account after a refusal"
    );
    let ok = w
        .invitation_by(
            w.a.id,
            site_coord,
            site,
            here,
            "x@example.test",
            "open",
            NOW + 3600,
        )
        .await;
    assert_eq!(
        w.accept(w.a.id, ok, "sub-x", Some("x@example.test")).await,
        Ok(ActorId(here))
    );
    assert_eq!((w.links().await, w.accounts().await), (1, 1));
}

#[tokio::test]
async fn someone_with_another_email_learns_nothing_about_the_invitation() {
    let Some(w) = world().await else { return };
    let expired = w
        .invitation(w.a.id, w.tutor, "tutor@example.test", "open", NOW - 1)
        .await;
    let withdrawn = w
        .invitation(
            w.a.id,
            w.tutor,
            "tutor@example.test",
            "withdrawn",
            NOW + 3600,
        )
        .await;
    for inv in [expired, withdrawn] {
        assert_eq!(
            w.accept(w.a.id, inv, "sub-9", Some("other@example.test"))
                .await,
            Err("identity.invitation_email_mismatch".into()),
            "the email is checked before the invitation's state"
        );
    }
    assert_eq!(w.accounts().await, 0, "no account after a refusal");
}

#[tokio::test]
async fn an_invitee_above_the_inviters_role_or_scope_is_refused_wherever_seated() {
    let Some(w) = world().await else { return };
    let site = w.a.org.sites[0][0];
    let site_coord = Uuid::new_v4();
    member_at(&w.admin, &w.a, site_coord, site, "coordinator", &[site]).await;
    let sc = ctx(w.a.id, site_coord);
    // All seated at the coordinator's own site: a manager; a coordinator managing the whole network; an unranked
    // role. And, allowed on the same site, a tutor.
    let (manager, net_scoped, unranked, tutor) = (
        Uuid::new_v4(),
        Uuid::new_v4(),
        Uuid::new_v4(),
        Uuid::new_v4(),
    );
    member_at(&w.admin, &w.a, manager, site, "manager", &[]).await;
    member_at(
        &w.admin,
        &w.a,
        net_scoped,
        site,
        "coordinator",
        &[w.a.org.net],
    )
    .await;
    member_at(&w.admin, &w.a, unranked, site, "night_nurse", &[]).await;
    member_at(&w.admin, &w.a, tutor, site, "tutor", &[]).await;
    for (who, name) in [
        (manager, "a manager seated at the inviter's site"),
        (
            net_scoped,
            "a membership managing the network seated at the inviter's site",
        ),
        (unranked, "an unranked role"),
    ] {
        let r =
            w.k.create(
                &sc,
                "invitations",
                Record::from([
                    ("org_unit_id".into(), Value::Uuid(site)),
                    ("actor_id".into(), Value::Uuid(who)),
                    ("email".into(), Value::Text("x@example.test".into())),
                ]),
            )
            .await;
        assert_eq!(
            r.err().map(|e| e.reason().code),
            Some("identity.invitee_out_of_scope".into()),
            "inviting {name} refused"
        );
        let inv = w
            .invitation_by(
                w.a.id,
                site_coord,
                site,
                who,
                "x@example.test",
                "open",
                NOW + 3600,
            )
            .await;
        assert_eq!(
            w.accept(w.a.id, inv, "sub-x", Some("x@example.test")).await,
            Err("identity.invitee_out_of_scope".into()),
            "redeeming for {name} refused"
        );
    }
    let ok = w
        .invitation_by(
            w.a.id,
            site_coord,
            site,
            tutor,
            "x@example.test",
            "open",
            NOW + 3600,
        )
        .await;
    assert_eq!(
        w.accept(w.a.id, ok, "sub-x", Some("x@example.test")).await,
        Ok(ActorId(tutor))
    );
}

#[tokio::test]
async fn the_inviter_and_the_invitee_are_judged_again_at_redeem() {
    let Some(w) = world().await else { return };
    let site = w.a.org.sites[0][0];
    let site_coord = Uuid::new_v4();
    member_at(&w.admin, &w.a, site_coord, site, "coordinator", &[site]).await;
    let (p1, p2, p3, nobody) = (
        Uuid::new_v4(),
        Uuid::new_v4(),
        Uuid::new_v4(),
        Uuid::new_v4(),
    );
    for p in [p1, p2] {
        member_at(&w.admin, &w.a, p, site, "tutor", &[]).await;
    }
    // p3 is a coordinator of the site: they could vouch for themself, never for their own invitation.
    member_at(&w.admin, &w.a, p3, site, "coordinator", &[site]).await;
    let refused = |r: Result<ActorId, String>| r == Err("identity.invitee_out_of_scope".into());
    // No trail entry naming a creator: nobody vouches.
    let untrailed = Uuid::new_v4();
    w.admin
        .execute(
            "INSERT INTO invitations (tenant_id, id, org_unit_id, actor_id, email, status, expires_at)
             VALUES ($1, $2, $3, $4, 'x@example.test', 'open', to_timestamp($5::bigint))",
            &[&w.a.id.0, &untrailed, &site, &p1, &(NOW + 3600)],
        )
        .await
        .unwrap();
    assert!(
        refused(
            w.accept(w.a.id, untrailed, "s1", Some("x@example.test"))
                .await
        ),
        "an invitation without a creator refused"
    );
    // A membership the invitee got after the invitation was created, above the inviter's reach.
    let later = w
        .invitation_by(
            w.a.id,
            site_coord,
            site,
            p2,
            "x@example.test",
            "open",
            NOW + 3600,
        )
        .await;
    member_at(&w.admin, &w.a, p2, site, "manager", &[]).await;
    assert!(
        refused(w.accept(w.a.id, later, "s2", Some("x@example.test")).await),
        "a membership added after the invitation refused"
    );
    // A person with no membership at all.
    let none = w
        .invitation_by(
            w.a.id,
            site_coord,
            site,
            nobody,
            "x@example.test",
            "open",
            NOW + 3600,
        )
        .await;
    assert!(
        refused(w.accept(w.a.id, none, "s3", Some("x@example.test")).await),
        "a person without a membership refused"
    );
    // The creator has lost their memberships since: the invitation no longer holds.
    let orphan = w
        .invitation_by(
            w.a.id,
            site_coord,
            site,
            p3,
            "x@example.test",
            "open",
            NOW + 3600,
        )
        .await;
    assert_eq!(
        w.accept(w.a.id, orphan, "s4", Some("other@example.test"))
            .await,
        Err("identity.invitation_email_mismatch".into())
    );
    w.admin
        .execute(
            "DELETE FROM memberships WHERE actor_id = $1",
            &[&site_coord],
        )
        .await
        .unwrap();
    assert!(
        refused(w.accept(w.a.id, orphan, "s4", Some("x@example.test")).await),
        "an inviter who lost their memberships no longer vouches"
    );
    assert_eq!((w.links().await, w.accounts().await), (0, 0));
}

/// An inviter whose record is closed since (suspended, archived) lost the role that vouched: their open invitations
/// link nobody until the record is active again (k-closed-role-reach). The pack's own policies, no other role needed.
#[tokio::test]
async fn an_inviter_whose_access_is_closed_no_longer_vouches() {
    let Some(w) = world().await else { return };
    let site = w.a.org.sites[0][0];
    let (inviter, invitee) = (Uuid::new_v4(), Uuid::new_v4());
    member_at(&w.admin, &w.a, inviter, site, "coordinator", &[site]).await;
    member_at(&w.admin, &w.a, invitee, site, "tutor", &[]).await;
    let record = Uuid::new_v4();
    w.admin
        .execute(
            "INSERT INTO individuals (tenant_id, id, site_id, first_name, last_name, kind, actor_id, status) VALUES ($1, $2, $3, 'Kit', 'Bee', 'staff', $4, 'active')",
            &[&w.a.id.0, &record, &site, &inviter],
        )
        .await
        .unwrap();
    let inv = w
        .invitation_by(
            w.a.id,
            inviter,
            site,
            invitee,
            "x@example.test",
            "open",
            NOW + 3600,
        )
        .await;
    for (status, expect) in [
        (
            "suspended",
            Err("identity.invitee_out_of_scope".to_string()),
        ),
        ("archived", Err("identity.invitee_out_of_scope".to_string())),
        ("active", Ok(ActorId(invitee))),
    ] {
        w.admin
            .execute(
                "UPDATE individuals SET status = $2 WHERE id = $1",
                &[&record, &status],
            )
            .await
            .unwrap();
        assert_eq!(
            w.accept(w.a.id, inv, "s1", Some("x@example.test")).await,
            expect,
            "A CLOSED INVITER VOUCHES: their record is {status}"
        );
    }
}

#[tokio::test]
async fn an_invitees_children_delegations_and_membership_count_are_checked() {
    let Some(w) = world().await else { return };
    let (site, other_site) = (w.a.org.sites[0][0], w.a.org.sites[1][0]);
    let site_coord = Uuid::new_v4();
    member_at(&w.admin, &w.a, site_coord, site, "coordinator", &[site]).await;
    let (learner_here, learner_there) = (Uuid::new_v4(), Uuid::new_v4());
    member_at(&w.admin, &w.a, learner_here, site, "learner", &[]).await;
    member_at(&w.admin, &w.a, learner_there, other_site, "learner", &[]).await;
    async fn seat_parent(w: &World, site: Uuid, children: &[Uuid]) -> Uuid {
        let p = Uuid::new_v4();
        let c = serde_json::json!(children.iter().map(|u| u.to_string()).collect::<Vec<_>>());
        w.admin
            .execute(
                "INSERT INTO memberships (tenant_id, id, actor_id, org_unit_id, role, children) VALUES ($1, $2, $3, $4, 'parent', $5)",
                &[&w.a.id.0, &Uuid::new_v4(), &p, &site, &c],
            )
            .await
            .unwrap();
        p
    }
    async fn redeem(
        w: &World,
        creator: Uuid,
        site: Uuid,
        p: Uuid,
        sub: &str,
    ) -> Result<ActorId, String> {
        let inv = w
            .invitation_by(
                w.a.id,
                creator,
                site,
                p,
                "x@example.test",
                "open",
                NOW + 3600,
            )
            .await;
        w.accept(w.a.id, inv, sub, Some("x@example.test")).await
    }
    // A parent of a learner of the site: accepted. Of a learner of another site: refused.
    let inside = seat_parent(&w, site, &[learner_here]).await;
    assert_eq!(
        redeem(&w, site_coord, site, inside, "p1").await,
        Ok(ActorId(inside))
    );
    let outside = seat_parent(&w, site, &[learner_there]).await;
    assert_eq!(
        redeem(&w, site_coord, site, outside, "p2").await,
        Err("identity.invitee_out_of_scope".into()),
        "a parent of a child outside the inviter's scope refused"
    );
    // A tutor of the site who holds a delegation: refused.
    let delegate = Uuid::new_v4();
    member_at(&w.admin, &w.a, delegate, site, "tutor", &[]).await;
    w.admin
        .execute(
            "INSERT INTO delegations (tenant_id, id, actor_id, subject_id, org_unit_id) VALUES ($1, $2, $3, $4, $5)",
            &[&w.a.id.0, &Uuid::new_v4(), &delegate, &learner_there, &other_site],
        )
        .await
        .unwrap();
    assert_eq!(
        redeem(&w, site_coord, site, delegate, "p3").await,
        Err("identity.invitee_out_of_scope".into()),
        "a person holding a delegation refused"
    );
    // A person with as many memberships as the read cap: not every one could be checked, refused.
    let many = Uuid::new_v4();
    w.admin
        .execute(
            "INSERT INTO memberships (tenant_id, id, actor_id, org_unit_id, role, scope)
             SELECT $1, gen_random_uuid(), $2, $3, 'tutor', '[]'::jsonb FROM generate_series(1, 200)",
            &[&w.a.id.0, &many, &site],
        )
        .await
        .unwrap();
    assert_eq!(
        redeem(&w, site_coord, site, many, "p4").await,
        Err("identity.invitee_out_of_scope".into()),
        "a person past the membership read cap refused"
    );
}

#[tokio::test]
async fn records_naming_the_invitee_must_be_in_the_inviters_reach() {
    let Some(w) = world().await else { return };
    let (site, other_site) = (w.a.org.sites[0][0], w.a.org.sites[1][0]);
    let site_coord = Uuid::new_v4();
    member_at(&w.admin, &w.a, site_coord, site, "coordinator", &[site]).await;
    let occ = |site: Uuid, provider: Uuid| Occ {
        site,
        provider,
        beneficiary: Uuid::new_v4(),
        substitute: None,
        status: "planned",
        starts_at: NOW + 3600,
    };
    async fn redeem(
        w: &World,
        creator: Uuid,
        site: Uuid,
        p: Uuid,
        sub: &str,
    ) -> Result<ActorId, String> {
        let inv = w
            .invitation_by(
                w.a.id,
                creator,
                site,
                p,
                "x@example.test",
                "open",
                NOW + 3600,
            )
            .await;
        w.accept(w.a.id, inv, sub, Some("x@example.test")).await
    }
    // Tutors seated only at the coordinator's site.
    let (local, provider_elsewhere, author_elsewhere) =
        (Uuid::new_v4(), Uuid::new_v4(), Uuid::new_v4());
    for p in [local, provider_elsewhere, author_elsewhere] {
        member_at(&w.admin, &w.a, p, site, "tutor", &[]).await;
    }
    // The local tutor delivers a session of the site: accepted.
    insert_occ(&w.admin, "public", w.a.id, &occ(site, local)).await;
    assert_eq!(
        redeem(&w, site_coord, site, local, "t1").await,
        Ok(ActorId(local))
    );
    // Provider of a session of another site: refused.
    insert_occ(
        &w.admin,
        "public",
        w.a.id,
        &occ(other_site, provider_elsewhere),
    )
    .await;
    assert_eq!(
        redeem(&w, site_coord, site, provider_elsewhere, "t2").await,
        Err("identity.invitee_out_of_scope".into()),
        "a provider of another site's session refused"
    );
    // Author of another site's report: refused.
    let elsewhere = insert_occ(&w.admin, "public", w.a.id, &occ(other_site, Uuid::new_v4())).await;
    w.admin
        .execute(
            "INSERT INTO reports (tenant_id, id, occurrence_id, site_id, author_id, beneficiary_id, status)
             VALUES ($1, $2, $3, $4, $5, $6, 'draft')",
            &[&w.a.id.0, &Uuid::new_v4(), &elsewhere, &other_site, &author_elsewhere, &Uuid::new_v4()],
        )
        .await
        .unwrap();
    assert_eq!(
        redeem(&w, site_coord, site, author_elsewhere, "t3").await,
        Err("identity.invitee_out_of_scope".into()),
        "an author of another site's report refused"
    );
    // A delegation that has already ended still refuses (any delegation).
    let ended = Uuid::new_v4();
    member_at(&w.admin, &w.a, ended, site, "tutor", &[]).await;
    w.admin
        .execute(
            "INSERT INTO delegations (tenant_id, id, actor_id, subject_id, org_unit_id, until)
             VALUES ($1, $2, $3, $4, $5, to_timestamp($6::bigint))",
            &[
                &w.a.id.0,
                &Uuid::new_v4(),
                &ended,
                &Uuid::new_v4(),
                &site,
                &(NOW - 86_400),
            ],
        )
        .await
        .unwrap();
    assert_eq!(
        redeem(&w, site_coord, site, ended, "t4").await,
        Err("identity.invitee_out_of_scope".into()),
        "a person with an ended delegation refused"
    );
}

#[tokio::test]
async fn a_person_with_only_system_roles_is_not_a_member() {
    let Some(w) = world().await else { return };
    let p = w.a.tutors[7];
    member(&w.admin, &w.a, p, "tutor").await;
    let inv = w
        .invitation(w.a.id, p, "p@example.test", "open", NOW + 3600)
        .await;
    assert_eq!(
        w.accept(w.a.id, inv, "sys-1", Some("p@example.test")).await,
        Ok(ActorId(p))
    );
    // The person's memberships become system roles only.
    w.admin
        .execute(
            "UPDATE memberships SET role = 'system_flow' WHERE actor_id = $1",
            &[&p],
        )
        .await
        .unwrap();
    assert_eq!(
        w.sign_in(w.a.id, "sys-1").await,
        Err("identity.not_member".into()),
        "a person holding only system roles is not a member"
    );
}

#[tokio::test]
async fn records_naming_the_invitees_children_or_without_a_unit_are_judged_too() {
    let Some(w) = world().await else { return };
    let (site, other_site) = (w.a.org.sites[0][0], w.a.org.sites[1][0]);
    let site_coord = Uuid::new_v4();
    member_at(&w.admin, &w.a, site_coord, site, "coordinator", &[site]).await;
    async fn redeem(
        w: &World,
        creator: Uuid,
        site: Uuid,
        p: Uuid,
        sub: &str,
    ) -> Result<ActorId, String> {
        let inv = w
            .invitation_by(
                w.a.id,
                creator,
                site,
                p,
                "x@example.test",
                "open",
                NOW + 3600,
            )
            .await;
        w.accept(w.a.id, inv, sub, Some("x@example.test")).await
    }
    async fn parent_of(w: &World, site: Uuid, child: Uuid) -> Uuid {
        let p = Uuid::new_v4();
        w.admin
            .execute(
                "INSERT INTO memberships (tenant_id, id, actor_id, org_unit_id, role, children) VALUES ($1, $2, $3, $4, 'parent', $5)",
                &[&w.a.id.0, &Uuid::new_v4(), &p, &site, &serde_json::json!([child.to_string()])],
            )
            .await
            .unwrap();
        p
    }
    let occ = |site: Uuid, beneficiary: Uuid| Occ {
        site,
        provider: Uuid::new_v4(),
        beneficiary,
        substitute: None,
        status: "planned",
        starts_at: NOW + 3600,
    };
    // Two learners of the site: one whose sessions are all at the site, one with a session at another site.
    let (home, away) = (Uuid::new_v4(), Uuid::new_v4());
    for c in [home, away] {
        member_at(&w.admin, &w.a, c, site, "learner", &[]).await;
    }
    insert_occ(&w.admin, "public", w.a.id, &occ(site, home)).await;
    insert_occ(&w.admin, "public", w.a.id, &occ(other_site, away)).await;
    let p_home = parent_of(&w, site, home).await;
    assert_eq!(
        redeem(&w, site_coord, site, p_home, "c1").await,
        Ok(ActorId(p_home))
    );
    let p_away = parent_of(&w, site, away).await;
    assert_eq!(
        redeem(&w, site_coord, site, p_away, "c2").await,
        Err("identity.invitee_out_of_scope".into()),
        "a parent of a child named on another site's records refused"
    );
    // A record naming the person without a unit (forced here: no blueprint allows it today) refuses.
    let unplaced = Uuid::new_v4();
    member_at(&w.admin, &w.a, unplaced, site, "tutor", &[]).await;
    w.admin
        .batch_execute("ALTER TABLE availabilities ALTER COLUMN site_id DROP NOT NULL")
        .await
        .unwrap();
    w.admin
        .execute(
            "INSERT INTO availabilities (tenant_id, id, site_id, party_id, start_minute, end_minute, valid_from, status)
             VALUES ($1, $2, NULL, $3, 540, 600, DATE '2026-01-01', 'active')",
            &[&w.a.id.0, &Uuid::new_v4(), &unplaced],
        )
        .await
        .unwrap();
    assert_eq!(
        redeem(&w, site_coord, site, unplaced, "c3").await,
        Err("identity.invitee_out_of_scope".into()),
        "a record naming the person without a unit refused"
    );
}

#[tokio::test]
async fn a_record_naming_the_invitee_in_a_table_without_scope_refuses_cleanly() {
    let Some(w) = world().await else { return };
    // A pack whose availabilities name a person but have no scope attribute (no org-unit closure).
    let m = super::commands::pack_with(&[(
        "packs/tutoring/blueprints/availability.yaml",
        "site: { field: site_id, ref: OrgUnit, closure: org_closure }",
        "site: { field: site_id, ref: OrgUnit }",
    )]);
    let k = w
        ._db
        .kernel_for(Arc::new(StaticDirectory::default()), NOW, m)
        .roles_from_tenant_data()
        .unwrap();
    let p = Uuid::new_v4();
    member(&w.admin, &w.a, p, "tutor").await;
    w.admin
        .execute(
            "INSERT INTO availabilities (tenant_id, id, site_id, party_id, start_minute, end_minute, valid_from, status)
             VALUES ($1, $2, $3, $4, 540, 600, DATE '2026-01-01', 'active')",
            &[&w.a.id.0, &Uuid::new_v4(), &w.a.org.sites[0][0], &p],
        )
        .await
        .unwrap();
    let inv = w
        .invitation(w.a.id, p, "p@example.test", "open", NOW + 3600)
        .await;
    let r = k
        .accept_invitation(w.a.id, inv, ISS, "u1", Some("p@example.test"))
        .await
        .map_err(code);
    assert_eq!(
        r,
        Err("identity.invitee_out_of_scope".into()),
        "a record in a table without scope refuses with the declared code"
    );
}

#[tokio::test]
async fn the_system_principal_is_never_invited_or_signed_in() {
    let Some(w) = world().await else { return };
    let sys = kernel_api::SYSTEM_ACTOR.0;
    // Even with a membership row (never written by the kernel, forced here).
    member(&w.admin, &w.a, sys, "tutor").await;
    let inv = w
        .invitation(w.a.id, sys, "s@example.test", "open", NOW + 3600)
        .await;
    assert_eq!(
        w.accept(w.a.id, inv, "sys", Some("s@example.test")).await,
        Err("identity.invitee_out_of_scope".into()),
        "the system principal is never invited"
    );
    // A link to it, forced: sign-in still refuses.
    let account = Uuid::new_v4();
    w.admin
        .execute(
            "INSERT INTO accounts (id, issuer, subject) VALUES ($1, $2, 'sys-2')",
            &[&account, &ISS],
        )
        .await
        .unwrap();
    w.admin
        .execute(
            "INSERT INTO account_links (tenant_id, id, account_id, actor_id) VALUES ($1, $2, $3, $4)",
            &[&w.a.id.0, &Uuid::new_v4(), &account, &sys],
        )
        .await
        .unwrap();
    assert_eq!(
        w.sign_in(w.a.id, "sys-2").await,
        Err("identity.not_member".into()),
        "the system principal never signs in"
    );
    // An automation principal (a declared flow's actor) likewise, with a forced membership and link.
    let flow = crate::automations::principal_actor("reminders").0;
    member(&w.admin, &w.a, flow, "tutor").await;
    let inv = w
        .invitation(w.a.id, flow, "f@example.test", "open", NOW + 3600)
        .await;
    assert_eq!(
        w.accept(w.a.id, inv, "flow", Some("f@example.test")).await,
        Err("identity.invitee_out_of_scope".into()),
        "an automation principal is never invited"
    );
    let account = Uuid::new_v4();
    w.admin
        .execute(
            "INSERT INTO accounts (id, issuer, subject) VALUES ($1, $2, 'flow-2')",
            &[&account, &ISS],
        )
        .await
        .unwrap();
    w.admin
        .execute(
            "INSERT INTO account_links (tenant_id, id, account_id, actor_id) VALUES ($1, $2, $3, $4)",
            &[&w.a.id.0, &Uuid::new_v4(), &account, &flow],
        )
        .await
        .unwrap();
    assert_eq!(
        w.sign_in(w.a.id, "flow-2").await,
        Err("identity.not_member".into()),
        "an automation principal never signs in"
    );
}

/// A person whose only role has ended is outside every unit, so an inviter cannot invite them (k-access-end); with
/// the end an hour ahead they can.
#[tokio::test]
async fn a_person_whose_only_role_ended_is_not_invited() {
    let Some(w) = world().await else { return };
    let site = w.a.org.sites[0][0];
    let site_coord = Uuid::new_v4();
    member_at(&w.admin, &w.a, site_coord, site, "coordinator", &[site]).await;
    let sc = ctx(w.a.id, site_coord);
    for (secs, expect) in [(-3600, Some("identity.invitee_out_of_scope")), (3600, None)] {
        let person = Uuid::new_v4();
        member_at(&w.admin, &w.a, person, site, "tutor", &[]).await;
        w.admin
            .execute(
                "UPDATE memberships SET ends_at = to_timestamp($3) WHERE tenant_id = $1 AND actor_id = $2",
                &[&w.a.id.0, &person, &((NOW + secs) as f64)],
            )
            .await
            .unwrap();
        let r =
            w.k.create(
                &sc,
                "invitations",
                Record::from([
                    ("org_unit_id".into(), Value::Uuid(site)),
                    ("actor_id".into(), Value::Uuid(person)),
                    ("email".into(), Value::Text("x@example.test".into())),
                ]),
            )
            .await;
        assert_eq!(
            r.err().map(|e| e.reason().code),
            expect.map(String::from),
            "inviting a person whose only role ends {secs} s from now"
        );
    }
}
