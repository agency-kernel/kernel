//! G3 (access wall): a tutor reads the learner record of the beneficiary of an active pair they deliver
//! (engagement.yaml `access.pairs`, policies.d/provider-beneficiary.cedar), with its internal fields (contacts, birth
//! date, notes) as null; never the beneficiary of another provider's pair, of a paused or ended pair, or of a pair
//! in another tenant. Staff keep reading those fields (`view_internal`). Positive cases first (GQ1).
use std::collections::BTreeSet;
use std::sync::Arc;

use kernel_api::{ListQuery, RecordId, Records, Value};
use uuid::Uuid;

use super::fixtures::*;
use super::harness::TestDb;
use crate::access::{AccessEngine, PrincipalInfo};
use crate::catalog::Catalog;
use crate::{Kernel, StaticDirectory};

async fn seat(
    admin: &tokio_postgres::Client,
    t: &TenantFx,
    actor: Uuid,
    unit: Uuid,
    role: &str,
    scope: &[Uuid],
) {
    let scope = serde_json::json!(scope.iter().map(|u| u.to_string()).collect::<Vec<_>>());
    admin
        .execute(
            "INSERT INTO memberships (tenant_id, id, actor_id, org_unit_id, role, scope, children) \
             VALUES ($1, $2, $3, $4, $5, $6, '[]')",
            &[&t.id.0, &Uuid::new_v4(), &actor, &unit, &role, &scope],
        )
        .await
        .unwrap();
}

/// A pair `provider` delivers to `beneficiary` in state `status` (as the owner).
async fn pair(
    admin: &tokio_postgres::Client,
    t: &TenantFx,
    provider: Uuid,
    beneficiary: Uuid,
    status: &str,
) -> Uuid {
    let id = Uuid::new_v4();
    admin
        .execute(
            "INSERT INTO engagements (tenant_id, id, site_id, title, service_type_id, provider_id, beneficiary_id, \
             starts_on, status) VALUES ($1, $2, $3, 'pair', $4, $5, $6, DATE '2026-09-01', $7)",
            &[&t.id.0, &id, &t.org.sites[0][0], &Uuid::new_v4(), &provider, &beneficiary, &status],
        )
        .await
        .unwrap();
    id
}

/// A learner record of `person` with contacts, a birth date and notes (as the owner).
async fn learner(admin: &tokio_postgres::Client, t: &TenantFx, person: Uuid, last: &str) -> Uuid {
    let id = Uuid::new_v4();
    admin
        .execute(
            "INSERT INTO learners (tenant_id, id, site_id, first_name, last_name, level, email, birth_date, notes, \
             person_id, status) VALUES ($1, $2, $3, 'Ann', $4, 'high', 'ann@example.test', DATE '2012-05-01', \
             'private note', $5, 'active')",
            &[&t.id.0, &id, &t.org.sites[0][0], &last, &person],
        )
        .await
        .unwrap();
    id
}

#[tokio::test]
async fn a_provider_reads_the_beneficiaries_of_their_active_pairs_only() {
    let Some(db) = TestDb::new().await else {
        return;
    };
    let admin = db.admin().await;
    let t = seed_tenant(&admin, "public").await;
    add_tenant(&admin, t.id.0, "shared", None, None).await;
    let o = seed_tenant(&admin, "public").await;
    add_tenant(&admin, o.id.0, "shared", None, None).await;
    let site = t.org.sites[0][0];
    let (tutor, other_tutor, coord) = (t.tutors[0], t.tutors[1], Uuid::new_v4());
    seat(&admin, &t, tutor, site, "tutor", &[]).await;
    seat(&admin, &t, other_tutor, site, "tutor", &[]).await;
    seat(&admin, &t, coord, site, "coordinator", &[site]).await;
    // The same person is a tutor in another tenant, with an active pair there.
    seat(&admin, &o, tutor, o.org.sites[0][0], "tutor", &[]).await;
    let [mine, others, ended, paused, foreign] = [0, 1, 2, 3, 4].map(|i| t.children[i]);
    pair(&admin, &t, tutor, mine, "active").await;
    pair(&admin, &t, other_tutor, others, "active").await;
    pair(&admin, &t, tutor, ended, "ended").await;
    pair(&admin, &t, tutor, paused, "paused").await;
    pair(&admin, &o, tutor, foreign, "active").await;
    let l_mine = learner(&admin, &t, mine, "Mine").await;
    let l_others = learner(&admin, &t, others, "Others").await;
    let l_ended = learner(&admin, &t, ended, "Ended").await;
    let l_paused = learner(&admin, &t, paused, "Paused").await;
    // The other tenant's beneficiary has a learner record here too (same person id): our tutor's pair there gives
    // nothing here.
    let l_foreign = learner(&admin, &t, foreign, "Foreign").await;
    // A learner in no pair at all.
    let l_stranger = learner(&admin, &t, t.children[5], "Stranger").await;
    let k: Kernel = db
        .kernel(Arc::new(StaticDirectory::default()), NOW, 4, &[])
        .roles_from_tenant_data()
        .unwrap();
    let ids = |who: Uuid| {
        let k = &k;
        let c = ctx(t.id, who);
        async move {
            k.list(&c, "learners", ListQuery::default())
                .await
                .unwrap()
                .iter()
                .map(|r| kernel_api::read::uuid(r, "id").unwrap())
                .collect::<BTreeSet<_>>()
        }
    };
    // Positive cases: the coordinator reads every learner of the site; the tutor the one of their active pair.
    assert_eq!(
        ids(coord).await,
        BTreeSet::from([l_mine, l_others, l_ended, l_paused, l_foreign, l_stranger]),
        "the site's coordinator reads every learner"
    );
    let seen = ids(tutor).await;
    assert!(
        seen.contains(&l_mine),
        "a provider reads the beneficiary of their active pair"
    );
    assert!(
        !seen.contains(&l_stranger),
        "a provider never lists a learner in none of their pairs"
    );
    assert!(
        !seen.contains(&l_others),
        "a provider never lists the beneficiary of another provider's pair"
    );
    assert!(
        !seen.contains(&l_ended),
        "a provider never lists the beneficiary of an ended pair"
    );
    assert!(
        !seen.contains(&l_paused),
        "a provider never lists the beneficiary of a paused pair"
    );
    assert!(
        !seen.contains(&l_foreign),
        "a provider never lists the beneficiary of a pair in another tenant"
    );
    assert_eq!(seen.len(), 1, "a provider lists nothing else");
    assert_eq!(
        ids(other_tutor).await,
        BTreeSet::from([l_others]),
        "the other provider reads their own beneficiary only"
    );
    let get = |who: Uuid, id: Uuid| {
        let k = &k;
        let c = ctx(t.id, who);
        async move { k.get(&c, "learners", RecordId(id)).await }
    };
    // The record itself: name and level, never the internal fields; staff read them.
    let r = get(tutor, l_mine)
        .await
        .expect("the provider reads their beneficiary's record");
    assert_eq!(
        r.get("last_name"),
        Some(&Value::Text("Mine".into())),
        "a provider reads the name"
    );
    assert_eq!(
        r.get("level"),
        Some(&Value::Text("high".into())),
        "a provider reads the level"
    );
    for f in ["email", "birth_date", "notes"] {
        assert_eq!(
            r.get(f),
            Some(&Value::Null),
            "a provider never reads the beneficiary's {f}"
        );
    }
    let r = get(coord, l_mine)
        .await
        .expect("the coordinator reads the record");
    assert_eq!(
        r.get("email"),
        Some(&Value::Text("ann@example.test".into())),
        "staff keep reading a learner's contacts"
    );
    for (id, why) in [
        (l_others, "another provider's pair"),
        (l_ended, "an ended pair"),
        (l_paused, "a paused pair"),
        (l_foreign, "a pair in another tenant"),
    ] {
        assert!(
            get(tutor, id).await.is_err(),
            "a provider never reads the beneficiary of {why}"
        );
    }
    // Ending the pair takes the reader's sight of the beneficiary away on the next request.
    admin
        .execute(
            "UPDATE engagements SET status = 'ended' WHERE provider_id = $1 AND tenant_id = $2",
            &[&tutor, &t.id.0],
        )
        .await
        .unwrap();
    assert_eq!(
        ids(tutor).await,
        BTreeSet::new(),
        "a provider reads no beneficiary once the pair ends"
    );
}

/// The Cedar side, without a database: the residual of a tutor on learners names only their beneficiaries, and a
/// role that is not the pairs' (a parent, a learner, a coordinator with no scope) gets nothing from a beneficiaries
/// set it would hold under that role.
#[test]
fn beneficiaries_belong_to_the_tutor_role_only() {
    let eng = AccessEngine::builtin().unwrap();
    let cat = Catalog::builtin();
    let map = cat.table("learners").unwrap().access.as_ref().unwrap();
    let (tenant, actor) = (
        kernel_api::TenantId(Uuid::new_v4()),
        kernel_api::ActorId(Uuid::new_v4()),
    );
    let who = Uuid::new_v4();
    let with = |role: &str| {
        let mut p = PrincipalInfo::single(role, vec![], vec![]);
        p.paired.insert(role.to_string(), vec![who]);
        p
    };
    let names = |p: &PrincipalInfo, action: &str| {
        let r = eng.residual(map, tenant, actor, p, action, NOW).unwrap();
        format!("{r:?}").contains(&who.to_string())
    };
    assert!(
        names(&with("tutor"), "view"),
        "a tutor's beneficiary is in their view of learners"
    );
    assert!(
        !names(&with("tutor"), "view_internal"),
        "a tutor never reads a beneficiary's internal fields"
    );
    assert!(
        !names(&with("tutor"), "edit"),
        "a tutor never changes a beneficiary's record"
    );
    for role in [
        "parent",
        "learner",
        "referent",
        "coordinator",
        "manager",
        "remote_coordinator",
    ] {
        assert!(
            !names(&with(role), "view"),
            "{role}: beneficiaries read only under the tutor head"
        );
    }
}
