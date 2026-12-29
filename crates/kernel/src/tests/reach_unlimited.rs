//! A role not limited to a unit is handed out tenant-wide only (kernel `reach`). The tutoring pack's remote
//! coordinator ranks below the coordinator but its policies reach every site's remote pairs, sessions, availability
//! and org units: a site coordinator must not make one, by a membership write or by an invitation. A granter whose
//! one membership manages every unit (a network coordinator, a network manager), or whose own role is not limited to
//! a unit, may. Positive cases first on the same data (GQ1).
use std::collections::BTreeSet;
use std::sync::Arc;

use kernel_api::{PortError, Record, Records, RequestCtx, Value};
use tokio_postgres::Client;
use uuid::Uuid;

use super::fixtures::*;
use super::harness::TestDb;
use crate::access::{AccessEngine, unit_unlimited_roles};
use crate::catalog::Catalog;
use crate::{Kernel, StaticDirectory};

/// The pack's roles that are not limited to a unit, derived from its policies: managers and remote coordinators.
/// A policy change that widens or narrows a role shows here.
#[test]
fn the_packs_unit_unlimited_roles_are_derived_from_its_policies() {
    let eng = AccessEngine::builtin().unwrap();
    let cat = Catalog::builtin();
    // The map kernel `reach` judges over (Catalog::unit_attrs_by_type, review round 3: no copy of its code here).
    let units = cat.unit_attrs_by_type();
    let located: BTreeSet<&str> = units.keys().copied().collect();
    let ranked: Vec<String> = [
        "learner",
        "parent",
        "tutor",
        "referent",
        "remote_coordinator",
        "coordinator",
        "manager",
    ]
    .map(String::from)
    .to_vec();
    // A record in no unit (k-programme-window-site) is told by the attribute of its own type (review round 2): an
    // availability without its one unit attribute is in no unit; the root unit's record has no parent but its unit.
    assert_eq!(units["Availability"], BTreeSet::from(["site"]));
    assert!(
        units["OrgUnitRecord"].len() > 1,
        "the root unit's record is placed by more than one attribute: {:?}",
        units["OrgUnitRecord"]
    );
    for (ty, attr, charged) in [
        ("Availability", "site", false),
        ("OrgUnitRecord", "parent", true),
    ] {
        let probe: cedar_policy::PolicySet = format!(
            r#"permit (principal in Role::"tutor", action, resource is {ty}) when {{ !(resource has {attr}) }};"#
        )
        .parse()
        .unwrap();
        let got = unit_unlimited_roles(&probe, &located, &units, &ranked).unwrap();
        assert_eq!(
            got.contains("tutor"),
            charged,
            "{ty} without {attr}: {got:?}"
        );
    }
    let got: BTreeSet<String> = unit_unlimited_roles(&eng.policies, &located, &units, &ranked)
        .unwrap()
        .into_iter()
        .filter(|r| !r.starts_with(manifest::SYSTEM_ROLE_PREFIX))
        .collect();
    assert_eq!(
        got,
        // The support role reads every site under a grant; it is in no rank, so nobody hands it out.
        ["manager", "remote_coordinator", "support_reader"]
            .map(String::from)
            .into()
    );
}

async fn seat(admin: &Client, t: &TenantFx, actor: Uuid, unit: Uuid, role: &str, scope: &[Uuid]) {
    let scope = serde_json::json!(scope.iter().map(|u| u.to_string()).collect::<Vec<_>>());
    admin
        .execute(
            "INSERT INTO memberships (tenant_id, id, actor_id, org_unit_id, role, scope) VALUES ($1, $2, $3, $4, $5, $6)",
            &[&t.id.0, &Uuid::new_v4(), &actor, &unit, &role, &scope],
        )
        .await
        .unwrap();
}

fn membership(unit: Uuid, role: &str) -> Record {
    Record::from([
        ("actor_id".into(), Value::Uuid(Uuid::new_v4())),
        ("org_unit_id".into(), Value::Uuid(unit)),
        ("role".into(), Value::Text(role.into())),
        ("scope".into(), Value::Json(serde_json::json!([]))),
    ])
}

struct World {
    _db: TestDb,
    admin: Client,
    k: Kernel,
    t: TenantFx,
    site: Uuid,
    /// coordinator of the site, of the network; manager of the network, manager seated at the site.
    site_coord: Uuid,
    net_coord: Uuid,
    net_manager: Uuid,
    site_manager: Uuid,
}

async fn world() -> Option<World> {
    let db = TestDb::new().await?;
    let admin = db.admin().await;
    let t = seed_tenant(&admin, "public").await;
    add_tenant(&admin, t.id.0, "shared", None, None).await;
    let site = t.org.sites[0][0];
    let net = t.org.net;
    // Org units are records too: an invitation's unit is a reference to one.
    for (unit, name) in [(net, "net"), (site, "site")] {
        admin
            .execute(
                // Upsert: the shared fixture seeds the tenant's units (G-PCA2-9b); this test's own values win.
                "INSERT INTO org_units (tenant_id, id, parent_id, kind, name) VALUES ($1, $2, NULL, 'site', $3) \
                 ON CONFLICT (tenant_id, id) DO UPDATE SET parent_id = EXCLUDED.parent_id, kind = EXCLUDED.kind, name = EXCLUDED.name",
                &[&t.id.0, &unit, &name],
            )
            .await
            .unwrap();
    }
    let ids: [Uuid; 4] = std::array::from_fn(|_| Uuid::new_v4());
    seat(&admin, &t, ids[0], site, "coordinator", &[site]).await;
    seat(&admin, &t, ids[1], net, "coordinator", &[net]).await;
    seat(&admin, &t, ids[2], net, "manager", &[net]).await;
    seat(&admin, &t, ids[3], site, "manager", &[site]).await;
    let k = db
        .kernel(Arc::new(StaticDirectory::default()), NOW, 4, &[])
        .roles_from_tenant_data()
        .unwrap();
    Some(World {
        _db: db,
        admin,
        k,
        t,
        site,
        site_coord: ids[0],
        net_coord: ids[1],
        net_manager: ids[2],
        site_manager: ids[3],
    })
}

impl World {
    fn c(&self, who: Uuid) -> RequestCtx {
        ctx(self.t.id, who)
    }
    /// Reach alone (`within_reach`), whatever the policies let the granter write.
    async fn reaches(&self, granter: Uuid, m: &Record) -> bool {
        let s = self.k.open(&self.c(granter), false).await.unwrap();
        self.k
            .within_reach(&s.tx, self.t.id, granter, m)
            .await
            .is_ok()
    }
}

#[tokio::test]
async fn only_a_tenant_wide_granter_hands_out_a_role_that_reaches_every_unit() {
    let Some(w) = world().await else { return };
    let remote = membership(w.site, "remote_coordinator");
    // Positive cases: the site coordinator grants a unit-limited role at their site; a network coordinator, a
    // network manager and a manager (a role not limited to a unit) grant a remote coordinator.
    assert!(w.reaches(w.site_coord, &membership(w.site, "tutor")).await);
    assert!(
        w.reaches(w.site_coord, &membership(w.site, "referent"))
            .await
    );
    for (who, name) in [
        (w.net_coord, "a network coordinator"),
        (w.net_manager, "a network manager"),
        (w.site_manager, "a manager seated at the site"),
    ] {
        assert!(
            w.reaches(who, &remote).await,
            "{name} grants a remote coordinator"
        );
    }
    // Refused: the site coordinator, though ranked above a remote coordinator.
    assert!(
        !w.reaches(w.site_coord, &remote).await,
        "a site coordinator grants a remote coordinator"
    );

    // Through the membership write: the network coordinator's create passes, the site coordinator's is refused.
    let code =
        |r: Result<Record, PortError>| r.map_or_else(|e| e.reason().code, |_| "created".into());
    assert_eq!(
        code(
            w.k.create(&w.c(w.net_coord), "memberships", remote.clone())
                .await
        ),
        "created"
    );
    assert_eq!(
        code(
            w.k.create(
                &w.c(w.site_coord),
                "memberships",
                membership(w.site, "remote_coordinator")
            )
            .await
        ),
        "membership.beyond_reach",
        "a site coordinator writes a remote coordinator membership"
    );
    assert_eq!(
        code(
            w.k.create(
                &w.c(w.site_coord),
                "memberships",
                membership(w.site, "tutor")
            )
            .await
        ),
        "created",
        "the same writer's unit-limited grant"
    );

    // Through an invitation: a person seated as remote coordinator at the site is invited by the network
    // coordinator, not by the site coordinator.
    let person = Uuid::new_v4();
    seat(&w.admin, &w.t, person, w.site, "remote_coordinator", &[]).await;
    let invite = |who: Uuid| {
        let (k, c) = (&w.k, w.c(who));
        let rec = Record::from([
            ("org_unit_id".into(), Value::Uuid(w.site)),
            ("actor_id".into(), Value::Uuid(person)),
            ("email".into(), Value::Text("remote@example.test".into())),
        ]);
        async move { k.create(&c, "invitations", rec).await }
    };
    assert_eq!(code(invite(w.net_coord).await), "created");
    assert_eq!(
        code(invite(w.site_coord).await),
        "identity.invitee_out_of_scope",
        "a site coordinator invites a remote coordinator"
    );
}
