//! Who a message step reaches (`notify.recipients`, docs/messaging.md), on a real database: named people and
//! guardians, one row per person, and the agency's own cap.
use std::sync::Arc;

use chrono::{DateTime, TimeDelta, Utc};
use kernel_api::{ActorId, Clock, Record, Records, RequestCtx, TenantId, Value};
use manifest::Manifest;
use uuid::Uuid;

use super::commands::pack_with;
use crate::testkit::TestDb;
use crate::{Automations, Kernel};

const NOON: &str = "2026-12-01T12:00:00Z";

struct Fixed(DateTime<Utc>);

impl Clock for Fixed {
    fn now(&self, _: TenantId) -> DateTime<Utc> {
        self.0
    }
}

fn noon() -> DateTime<Utc> {
    NOON.parse().unwrap()
}

/// The tutoring pack with one more automation: a new session tells `recipients`.
fn telling(recipients: &str) -> &'static Manifest {
    let auto = format!(
        "automations:\n  - id: told\n    version: 1\n    label: automation.report_nudge\n    run_as: reminders\n    \
         trigger: {{ record_created: {{ entity: occurrence }} }}\n    actions:\n      - notify:\n          id: tell\n          \
         recipients: {recipients}\n          channel: in_app\n          template: message.report.write_now\n          \
         purpose: session_updates\n          payload: {{ title: title }}\n"
    );
    pack_with(&[("packs/tutoring/automations.yaml", "automations:\n", &auto)])
}

struct Agency {
    id: TenantId,
    here: Uuid,
    admin: ActorId,
}

struct W {
    db: TestDb,
    k: Arc<Kernel>,
}

async fn world(recipients: &str) -> Option<W> {
    let db = TestDb::new().await?;
    let k = Arc::new(db.kernel_on(Arc::new(Fixed(noon())), telling(recipients)));
    Some(W { db, k })
}

struct Session {
    provider: Uuid,
    beneficiary: Uuid,
}

impl W {
    async fn agency(&self) -> Agency {
        let id = TenantId(Uuid::new_v4());
        self.db.add_tenant(id, true).await;
        let [net, here, there] = [(); 3].map(|_| Uuid::new_v4());
        self.db
            .add_org(id, &[(net, None), (here, Some(net)), (there, Some(net))])
            .await;
        let admin = ActorId(Uuid::new_v4());
        self.db
            .bootstrap_member(id, admin, net, "coordinator", &[net])
            .await;
        Agency { id, here, admin }
    }

    async fn session(&self, a: &Agency) -> Session {
        let [provider, beneficiary] = [(); 2].map(|_| Uuid::new_v4());
        let fields = Record::from([
            ("site_id".to_string(), Value::Uuid(a.here)),
            ("provider_id".to_string(), Value::Uuid(provider)),
            ("beneficiary_id".to_string(), Value::Uuid(beneficiary)),
            ("title".to_string(), Value::Text("Maths".into())),
            (
                "starts_at".to_string(),
                Value::Time(noon() + TimeDelta::days(2)),
            ),
            (
                "ends_at".to_string(),
                Value::Time(noon() + TimeDelta::days(2) + TimeDelta::hours(1)),
            ),
        ]);
        let ctx = RequestCtx::user(a.id, a.admin);
        self.k.create(&ctx, "occurrences", fields).await.unwrap();
        Session {
            provider,
            beneficiary,
        }
    }

    /// Runs what is due and returns the people the agency's outbox holds, sorted.
    async fn told(&self, a: &Agency) -> Vec<Uuid> {
        Automations::new(self.k.clone()).drain(a.id).await.unwrap();
        let rows = self.db.deliveries(a.id).await;
        sorted(rows.iter().map(|r| r.recipient).collect())
    }
}

fn sorted(mut v: Vec<Uuid>) -> Vec<Uuid> {
    v.sort();
    v
}

/// A party's guardians always, and one row per person when several sets name them: the tutor is also a guardian.
#[tokio::test]
async fn guardians_are_reached_and_nobody_twice() {
    let Some(w) = world(
        "[{ field: provider_id }, { guardians_of: beneficiary_id }, { field: beneficiary_id }, { field: provider_id }]",
    )
    .await
    else {
        return;
    };
    let a = w.agency().await;
    let s = w.session(&a).await;
    let guardian = Uuid::new_v4();
    for (g, child) in [
        (guardian, s.beneficiary),
        (s.provider, s.beneficiary),
        (Uuid::new_v4(), Uuid::new_v4()),
    ] {
        w.db.add_guardian(a.id, ActorId(g), a.here, &[child]).await;
    }
    // The cap counts people, not mentions: three people named five times fit a cap of three.
    let ctx = RequestCtx::user(a.id, a.admin);
    w.k.set_tenant_setting(&ctx, "messaging.recipients_max", serde_json::json!(3))
        .await
        .unwrap();
    let want = sorted(vec![s.provider, s.beneficiary, guardian]);
    assert_eq!(w.told(&a).await, want, "each once, and no other guardian");
    assert_eq!(w.told(&a).await, want, "a second run adds nobody");
    w.db.drop_db().await;
}

/// The cap is each agency's own: over it the step is refused with its reason and reaches nobody, never the first few.
#[tokio::test]
async fn a_step_over_the_agencys_cap_reaches_nobody() {
    let Some(w) = world("[{ field: provider_id }, { guardians_of: beneficiary_id }]").await else {
        return;
    };
    let (small, large) = (w.agency().await, w.agency().await);
    for (a, max) in [(&small, 2), (&large, 3)] {
        let ctx = RequestCtx::user(a.id, a.admin);
        w.k.set_tenant_setting(&ctx, "messaging.recipients_max", serde_json::json!(max))
            .await
            .unwrap();
        let s = w.session(a).await;
        for _ in 0..2 {
            w.db.add_guardian(a.id, ActorId(Uuid::new_v4()), a.here, &[s.beneficiary])
                .await;
        }
    }
    assert!(w.told(&small).await.is_empty(), "nobody, not the first two");
    let jobs = w.db.jobs(small.id).await;
    let told = jobs.iter().find(|j| j.flow == "told").unwrap();
    assert_eq!(
        (told.state.as_str(), told.reason.as_deref()),
        ("dead", Some("messaging.too_many_recipients"))
    );
    assert_eq!(
        w.told(&large).await.len(),
        3,
        "the other agency allows three"
    );
    w.db.drop_db().await;
}
