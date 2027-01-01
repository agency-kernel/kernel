//! The `counted` trigger on a real database: in the order sessions stand in, over what is skipped, once for each time,
//! and never with another agency's rows.
use std::sync::{Arc, Mutex};

use chrono::{DateTime, TimeDelta, Utc};
use kernel_api::{ActorId, Clock, Record, RecordId, Records, RequestCtx, TenantId, Value};
use manifest::Manifest;
use uuid::Uuid;

use super::commands;
use crate::testkit::TestDb;
use crate::{Automations, Kernel};

struct MutClock(Mutex<DateTime<Utc>>);

impl Clock for MutClock {
    fn now(&self, _: TenantId) -> DateTime<Utc> {
        *self.0.lock().unwrap()
    }
}

fn day(n: i64) -> DateTime<Utc> {
    let first: DateTime<Utc> = "2026-12-01T12:00:00Z".parse().unwrap();
    first + TimeDelta::days(n)
}

/// A number of the pack that may be 0 here.
const LATE: &str = "  - key: occurrence.pupil_late_minutes\n    owner: mod-occurrences\n    type: int\n    unit: minutes\n    default: 5\n    min: 0\n    max: 120\n";
const FROM_NONE: &str = "  - key: occurrence.pupil_late_minutes\n    owner: mod-occurrences\n    type: int\n    unit: minutes\n    default: 5\n    min: 0\n    max: 60\n";

/// A video session that is cancelled counts, one at a school is skipped.
fn pack(run_by: &str) -> &'static Manifest {
    let auto = |rule: &str| {
        format!(
            "  - id: told_{rule}\n    version: 1\n    label: automation.report_nudge\n    run_as: reminders\n    \
             trigger: {{ counted: {{ entity: engagement, by: cancels, rules: [{rule}] }} }}\n    \
             when: \"record.status == 'active'\"\n    actions:\n      - notify:\n          id: tell\n          \
             recipients: [{{ field: provider_id }}]\n          channel: in_app\n          \
             template: message.occurrence.cancelled_often\n          purpose: session_updates\n          payload: {{}}\n          \
             names: {{ pupil_name: beneficiary_label }}\n"
        )
    };
    let all = format!(
        "counting:\n  - id: cancels\n    entity: occurrence\n    of: engagement_id\n    order: starts_at\n    \
         counts: {{ status: [cancelled], delivery_mode: [remote] }}\n    skips: {{ status: [cancelled] }}\n{run_by}    rules:\n      \
         - {{ id: window, count: occurrence.cancel_alert_count, among_last: occurrence.cancel_alert_days }}\n      \
         - {{ id: in_a_row, count: occurrence.pupil_late_minutes }}\nautomations:\n{}{}",
        auto("window"),
        auto("in_a_row")
    );
    const REGISTRY: &str = "packs/core/config-registry.yaml";
    let days = "    unit: days\n    default: 30\n    min: 1\n    max: 366\n    scopes: [platform, pack, tenant]\n    consumers: [kernel]\n    label: config.occurrence.cancel_alert_days";
    let fewer = days.replace("366", "60");
    let edits: [(&str, &str, &str); 3] = [
        ("packs/tutoring/automations.yaml", "automations:\n", &all),
        (REGISTRY, days, &fewer),
        (REGISTRY, LATE, FROM_NONE),
    ];
    commands::pack_of(commands::without_message_files(), &edits)
}

struct W {
    db: TestDb,
    k: Arc<Kernel>,
    clock: Arc<MutClock>,
}

struct Agency {
    id: TenantId,
    admin: ActorId,
    site: Uuid,
}

struct Pair {
    id: Uuid,
    provider: Uuid,
    beneficiary: Uuid,
}

impl W {
    async fn new() -> Option<Self> {
        Self::on(pack("")).await
    }

    async fn on(m: &'static Manifest) -> Option<Self> {
        let db = TestDb::new().await?;
        let clock = Arc::new(MutClock(Mutex::new(day(0))));
        let k = Arc::new(db.kernel_on(clock.clone(), m));
        Some(W { db, k, clock })
    }

    /// An agency told of `row` in a row, and of `count` among the last `last`.
    async fn agency(&self, row: i64, count: i64, last: i64) -> Agency {
        let a = Agency {
            id: TenantId(Uuid::new_v4()),
            admin: ActorId(Uuid::new_v4()),
            site: Uuid::new_v4(),
        };
        self.db.add_tenant(a.id, true).await;
        self.db.add_org(a.id, &[(a.site, None)]).await;
        self.db
            .bootstrap_admin(a.id, a.admin, a.site, &[a.site])
            .await;
        let ctx = RequestCtx::user(a.id, a.admin);
        for (key, v) in [
            ("occurrence.pupil_late_minutes", row),
            ("occurrence.cancel_alert_count", count),
            ("occurrence.cancel_alert_days", last),
        ] {
            self.k
                .set_tenant_setting(&ctx, key, v.into())
                .await
                .unwrap();
        }
        a
    }

    async fn pair(&self, a: &Agency) -> Pair {
        self.pair_of(a, Uuid::now_v7()).await
    }

    async fn pair_of(&self, a: &Agency, provider: Uuid) -> Pair {
        let [id, beneficiary] = [(); 2].map(|_| Uuid::now_v7());
        self.db
            .exec(&format!(
                "INSERT INTO service_types (tenant_id, id, name, status) VALUES ('{t}', '{id}', 'Mentoring {id}', 'active'); \
                 INSERT INTO engagements (tenant_id, id, site_id, title, service_type_id, provider_id, beneficiary_id, \
                 starts_on, status) VALUES ('{t}', '{id}', '{}', 'Pair', '{id}', '{provider}', '{beneficiary}', \
                 '2026-11-01', 'active')",
                a.site,
                t = a.id.0,
            ))
            .await;
        Pair {
            id,
            provider,
            beneficiary,
        }
    }

    /// A planned session of the pair on day `n`, by video or at a school.
    async fn session(&self, a: &Agency, p: &Pair, n: i64, mode: &str) -> Uuid {
        let fields = Record::from([
            ("site_id".to_string(), Value::Uuid(a.site)),
            ("provider_id".to_string(), Value::Uuid(p.provider)),
            ("beneficiary_id".to_string(), Value::Uuid(p.beneficiary)),
            ("engagement_id".to_string(), Value::Uuid(p.id)),
            ("title".to_string(), Value::Text("Maths".into())),
            ("delivery_mode".to_string(), Value::Text(mode.into())),
            ("starts_at".to_string(), Value::Time(day(n))),
            (
                "ends_at".to_string(),
                Value::Time(day(n) + TimeDelta::hours(1)),
            ),
        ]);
        let ctx = RequestCtx::user(a.id, a.admin);
        let r = self.k.create(&ctx, "occurrences", fields).await.unwrap();
        match r["id"] {
            Value::Uuid(id) => id,
            ref o => panic!("{o:?}"),
        }
    }

    /// Sessions by video on these days.
    async fn sessions<const N: usize>(&self, a: &Agency, p: &Pair, days: [i64; N]) -> [Uuid; N] {
        let mut out = [Uuid::nil(); N];
        for (i, n) in days.into_iter().enumerate() {
            out[i] = self.session(a, p, n, "remote").await;
        }
        out
    }

    async fn cancel(&self, a: &Agency, id: Uuid) {
        let ctx = RequestCtx::user(a.id, a.admin);
        let why = Record::from([(
            "reason".to_string(),
            Value::Text("provider_unavailable".into()),
        )]);
        let none = Record::new();
        self.k
            .command(&ctx, "occurrences", RecordId(id), "cancel", why, none)
            .await
            .unwrap();
    }

    /// Runs what is due and returns how often each rule was told: the window, in a row.
    async fn told(&self, a: &Agency) -> (usize, usize) {
        let r = Automations::new(self.k.clone()).drain(a.id).await.unwrap();
        assert_eq!(r.dead, 0, "{r:?}");
        let of = |rule: &str| {
            format!(
                "SELECT count(*) FROM deliveries WHERE tenant_id = '{}' AND flow LIKE '%told_{rule}'",
                a.id.0
            )
        };
        let (window, row) = (of("window"), of("in_a_row"));
        let n = [self.db.scalar(&window).await, self.db.scalar(&row).await];
        (n[0] as usize, n[1] as usize)
    }

    fn at(&self, n: i64) {
        *self.clock.0.lock().unwrap() = day(n);
    }
}

/// In the order they are planned, whichever is cancelled first; one that is skipped does not end the run, one that stands does.
#[tokio::test]
async fn a_run_is_told_of_in_the_order_planned() {
    let Some(w) = W::new().await else { return };
    let a = w.agency(2, 0, 8).await;
    let p = w.pair(&a).await;
    let [one, two, three] = w.sessions(&a, &p, [2, 3, 5]).await;
    let school = w.session(&a, &p, 4, "in_person").await;
    w.cancel(&a, school).await;
    w.cancel(&a, three).await;
    assert_eq!(w.told(&a).await, (0, 0), "a SKIPPED one was counted");
    w.cancel(&a, one).await;
    assert_eq!(w.told(&a).await, (0, 0), "two with one KEPT BETWEEN them");
    w.cancel(&a, two).await;
    assert_eq!(
        w.told(&a).await,
        (0, 1),
        "three in a row, over the skipped one"
    );
    let [four] = w.sessions(&a, &p, [6]).await;
    w.cancel(&a, four).await;
    assert_eq!(w.told(&a).await, (0, 1), "the SAME RUN is told of again");
    let [_, six, seven] = w.sessions(&a, &p, [7, 8, 9]).await;
    w.cancel(&a, six).await;
    w.cancel(&a, seven).await;
    assert_eq!(w.told(&a).await, (0, 2), "ANOTHER run, once");
    w.db.drop_db().await;
}

/// Among the last that have begun: one to come does not count, and it is told again once it has gone below.
#[tokio::test]
async fn a_window_is_told_of_again_once_it_went_below() {
    let Some(w) = W::new().await else { return };
    let a = w.agency(0, 2, 3).await;
    let p = w.pair(&a).await;
    let s = w.sessions(&a, &p, [1, 2, 3, 4, 5, 6, 7, 8]).await;
    w.cancel(&a, s[0]).await;
    w.cancel(&a, s[2]).await;
    assert_eq!(w.told(&a).await, (0, 0), "sessions STILL TO COME counted");
    w.at(3);
    let told = w.told(&a).await;
    assert!(told.0 > 0, "told WHEN THE LAST ONE'S TIME CAME");
    assert_eq!(told, (1, 0), "looked at three times, ALERTED ONCE");
    w.at(4);
    assert_eq!(w.told(&a).await, (1, 0), "one of the last three: below");
    w.cancel(&a, s[4]).await;
    w.at(5);
    assert_eq!(w.told(&a).await, (2, 0), "told AGAIN after it went below");
    w.cancel(&a, s[5]).await;
    w.at(6);
    assert_eq!(w.told(&a).await, (2, 0), "STILL REACHED, told once");
    w.db.drop_db().await;
}

/// More asked for than are looked at: as many as asked for are.
#[tokio::test]
async fn three_of_the_last_two_are_three() {
    let Some(w) = W::new().await else { return };
    let a = w.agency(0, 3, 2).await;
    let p = w.pair(&a).await;
    let s = w.sessions(&a, &p, [1, 2, 3]).await;
    w.cancel(&a, s[0]).await;
    w.cancel(&a, s[1]).await;
    w.at(2);
    assert_eq!(w.told(&a).await, (0, 0), "two are not three");
    w.cancel(&a, s[2]).await;
    w.at(3);
    assert_eq!(
        w.told(&a).await,
        (1, 0),
        "three of the LAST TWO are never told of"
    );
    w.db.drop_db().await;
}

/// Both at once give the first rule's alert alone; the pair's own sessions, of its own agency; and an agency that asks
/// for none has none.
#[tokio::test]
async fn one_alert_for_a_pair_and_none_for_another() {
    let Some(w) = W::new().await else { return };
    let (a, b, off) = (
        w.agency(2, 2, 8).await,
        w.agency(2, 2, 8).await,
        w.agency(0, 0, 8).await,
    );
    let (p, q, r, o) = (
        w.pair(&a).await,
        w.pair(&a).await,
        w.pair(&b).await,
        w.pair(&off).await,
    );
    let mut ids = vec![];
    for (of, p) in [(&a, &p), (&off, &o)] {
        ids.push((of, w.sessions(of, p, [1, 2, 3]).await));
    }
    let [other] = w.sessions(&a, &q, [1]).await;
    let [theirs] = w.sessions(&b, &r, [1]).await;
    w.cancel(&a, other).await;
    w.cancel(&b, theirs).await;
    // One of its own beside it: two in the agency, one for each pair.
    w.cancel(&a, ids[0].1[0]).await;
    w.at(3);
    for a in [&a, &b] {
        assert_eq!(w.told(a).await, (0, 0), "one of ANOTHER PAIR counted");
    }
    assert_eq!(w.told(&off).await, (0, 0), "at 0 a rule is OFF");
    w.db.exec(
        "UPDATE occurrences SET status = 'cancelled' WHERE starts_at <= '2026-12-03T12:00:00Z'",
    )
    .await;
    w.at(0);
    w.db.exec("DELETE FROM jobs").await;
    for (of, [_, _, third]) in &ids {
        w.cancel(of, *third).await;
    }
    w.at(3);
    assert_eq!(w.told(&a).await, (1, 0), "ONE ALERT, the first rule's");
    assert_eq!(w.told(&off).await, (0, 0), "at 0 a rule is OFF");
    assert_eq!(w.told(&b).await, (0, 0), "ANOTHER AGENCY is told");
    w.db.drop_db().await;
}

/// `run_by`: a session counts when the person it names cancelled it; one that somebody else cancelled is passed over.
#[tokio::test]
async fn what_somebody_else_cancelled_is_passed_over() {
    let by = "    run_by: { command: cancel, field: provider_id }\n";
    let Some(w) = W::on(pack(by)).await else {
        return;
    };
    let a = w.agency(2, 0, 8).await;
    let (own, other) = (w.pair_of(&a, a.admin.0).await, w.pair(&a).await);
    for id in w.sessions(&a, &other, [1, 2, 3]).await {
        w.cancel(&a, id).await;
    }
    assert_eq!(w.told(&a).await, (0, 0), "cancelled by SOMEBODY ELSE");
    for id in w.sessions(&a, &own, [1, 2]).await {
        w.cancel(&a, id).await;
    }
    assert_eq!(w.told(&a).await, (0, 1), "cancelled by the one it names");
    w.db.drop_db().await;
}
