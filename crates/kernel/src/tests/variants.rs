//! Lifecycle variants (ADR 018, planning step 9) through the real kernel path: the fields that choose a record's
//! variant are fixed at creation, and every write runs the record's own variant. Each refusal follows the same
//! writer passing with an allowed write (GQ1) and is checked to have written nothing.
use kernel_api::{Record, RecordId, Records, RequestCtx, Value, Write};
use uuid::Uuid;

use super::commands::{World, code, inputs, world};
use super::fixtures::*;

fn time(s: i64) -> Value {
    Value::Time(chrono::DateTime::from_timestamp(s, 0).unwrap())
}

/// An occurrence of `kind` and `mode` one hour after `NOW`, as a create sends it.
fn new_occ(w: &World, kind: &str, mode: &str) -> Record {
    Record::from([
        ("id".to_string(), Value::Uuid(Uuid::new_v4())),
        ("site_id".to_string(), Value::Uuid(w.t.org.sites[0][0])),
        ("provider_id".to_string(), Value::Uuid(w.t.tutors[0])),
        ("beneficiary_id".to_string(), Value::Uuid(w.t.children[0])),
        ("title".to_string(), Value::Text("new".into())),
        ("starts_at".to_string(), time(NOW + 3600)),
        ("ends_at".to_string(), time(NOW + 7200)),
        ("kind".to_string(), Value::Text(kind.into())),
        ("delivery_mode".to_string(), Value::Text(mode.into())),
    ])
}

fn set(f: &[(&str, &str)]) -> Record {
    f.iter()
        .map(|(k, v)| (k.to_string(), Value::Text(v.to_string())))
        .collect()
}

/// (kind, mode, status, version) as stored.
async fn stored(w: &World, id: RecordId) -> (String, String, String, i64) {
    let r = w
        .admin
        .query_one(
            "SELECT kind, delivery_mode, status, version FROM occurrences WHERE id = $1",
            &[&id.0],
        )
        .await
        .unwrap();
    (r.get(0), r.get(1), r.get(2), r.get(3))
}

#[tokio::test]
async fn variant_fields_are_fixed_at_creation() {
    let Some(w) = world().await else {
        return;
    };
    let k = w.kernel(manifest::tutoring(), NOW);
    let rec = k
        .create(&w.coord, "occurrences", new_occ(&w, "meeting", "in_person"))
        .await
        .expect("a create gives the fixed fields");
    let id = RecordId(match rec.get("id") {
        Some(Value::Uuid(u)) => *u,
        other => panic!("id {other:?}"),
    });
    // The same writer changes an ordinary field...
    k.update(
        &w.coord,
        "occurrences",
        id,
        at_version(set(&[("title", "B")]), 1),
    )
    .await
    .expect("an ordinary field changes");
    // ...but no later write may name a field that chose the variant, not even with the value it holds.
    for f in [
        [("kind", "tutorial")],
        [("delivery_mode", "remote")],
        [("kind", "meeting")],
    ] {
        assert_eq!(
            code(
                k.update(&w.coord, "occurrences", id, at_version(set(&f), 2))
                    .await
            ),
            "field.immutable",
            "{f:?}"
        );
    }
    // Both variant fields named: both refused, in one answer (review F5 of the multi-refusal branch).
    let both = k
        .update(
            &w.coord,
            "occurrences",
            id,
            at_version(set(&[("kind", "tutorial"), ("delivery_mode", "remote")]), 2),
        )
        .await;
    let fields: Vec<(String, String)> = match both {
        Err(kernel_api::PortError::Invalid(r)) => r
            .each()
            .into_iter()
            .map(|x| {
                let f = x
                    .params
                    .get("field")
                    .and_then(|v| v.as_str())
                    .unwrap_or("")
                    .to_string();
                (x.code, f)
            })
            .collect(),
        other => panic!("not a refusal: {other:?}"),
    };
    assert_eq!(
        fields,
        [
            ("field.immutable".to_string(), "delivery_mode".to_string()),
            ("field.immutable".to_string(), "kind".to_string()),
        ],
        "an update answered fewer than its two variant-field refusals"
    );
    // Nor the fields of a command (refused before the record is read, like a command's subject).
    let cancel = Write::Command {
        entity: "occurrences".into(),
        id,
        command: "cancel".into(),
        inputs: inputs(&[("reason", "site_closed")]),
        fields: at_version(set(&[("kind", "tutorial")]), 2),
    };
    assert_eq!(
        code(k.batch(&w.coord, vec![cancel]).await),
        "field.immutable"
    );
    assert_eq!(
        stored(&w, id).await,
        ("meeting".into(), "in_person".into(), "planned".into(), 2),
        "nothing written by the refused writes"
    );
}

#[tokio::test]
async fn each_record_runs_its_variants_lifecycle() {
    let Some(w) = world().await else {
        return;
    };
    // About lifecycles: the fixtures book one tutor several times at once (the overlap rule is tested elsewhere).
    let k = w.kernel(super::commands::without_conflicts(&[]), NOW);
    let timer = RequestCtx::system(w.t.id, kernel_api::Cause::Timer);
    // Created without the fields: their defaults (an in-person tutorial) choose.
    let tutorial = w.occ("T").await;
    let meeting = k
        .create(&w.coord, "occurrences", new_occ(&w, "meeting", "remote"))
        .await
        .unwrap();
    let meeting = RecordId(match meeting.get("id") {
        Some(Value::Uuid(u)) => *u,
        other => panic!("id {other:?}"),
    });
    let absent = || at_version(set(&[("status", "beneficiary_absent")]), 1);
    // A tutorial's beneficiary can be absent...
    k.update(&timer, "occurrences", tutorial, absent())
        .await
        .expect("a tutorial's transition");
    // ...a meeting has no such transition in its variant, whoever writes.
    assert_eq!(
        code(k.update(&timer, "occurrences", meeting, absent()).await),
        "lifecycle.transition_not_allowed"
    );
    assert_eq!(stored(&w, meeting).await.2, "planned", "nothing written");
    // Its own transitions hold, and the shared ones.
    k.update(
        &timer,
        "occurrences",
        meeting,
        at_version(set(&[("status", "missed")]), 1),
    )
    .await
    .expect("a meeting's own transition");
    k.update(
        &w.coord,
        "occurrences",
        meeting,
        at_version(set(&[("status", "archived")]), 2),
    )
    .await
    .expect("a transition every variant shares");
    // A value no variant fits is refused before anything is written.
    let before = w
        .admin
        .query_one("SELECT count(*) FROM occurrences", &[])
        .await
        .unwrap()
        .get::<_, i64>(0);
    assert_eq!(
        code(
            k.create(&w.coord, "occurrences", new_occ(&w, "webinar", "remote"))
                .await
        ),
        "lifecycle.no_variant"
    );
    let after = w
        .admin
        .query_one("SELECT count(*) FROM occurrences", &[])
        .await
        .unwrap()
        .get::<_, i64>(0);
    assert_eq!(before, after);
}

// Derived status per variant, through the real kernel and the occurrences module's derivation runner: declared
// instants (a field plus or minus a configured offset) and rules over related records.
mod derived {
    use std::sync::{Arc, Mutex};

    use chrono::{DateTime, TimeDelta, Utc};
    use kernel_api::{
        ActorId, Cause, Clock, Record, RecordId, Records, RequestCtx, TenantId, Value,
    };
    use mod_occurrences::derived::Derivation;
    use uuid::Uuid;

    use crate::Kernel;
    use crate::testkit::TestDb;

    struct MutClock(Mutex<DateTime<Utc>>);

    impl Clock for MutClock {
        fn now(&self, _: TenantId) -> DateTime<Utc> {
            *self.0.lock().unwrap()
        }
    }

    fn at(s: &str) -> DateTime<Utc> {
        DateTime::parse_from_rfc3339(s).unwrap().with_timezone(&Utc)
    }

    struct W {
        db: TestDb,
        k: Arc<Kernel>,
        clock: Arc<MutClock>,
        tenant: TenantId,
        net: Uuid,
        admin: ActorId,
    }

    async fn world() -> Option<W> {
        let db = TestDb::new().await?;
        let tenant = TenantId(Uuid::new_v4());
        db.add_tenant(tenant, true).await;
        let net = Uuid::new_v4();
        db.add_org(tenant, &[(net, None)]).await;
        let admin = ActorId(Uuid::new_v4());
        db.bootstrap_member(tenant, admin, net, "coordinator", &[net])
            .await;
        let clock = Arc::new(MutClock(Mutex::new(at("2026-12-01T12:00:00Z"))));
        let k = Arc::new(db.kernel(clock.clone()));
        Some(W {
            db,
            k,
            clock,
            tenant,
            net,
            admin,
        })
    }

    impl W {
        fn deriv(&self) -> Derivation<Arc<Kernel>, Arc<Kernel>> {
            let clock: Arc<dyn Clock> = self.clock.clone();
            Derivation::new(self.k.clone(), self.k.clone(), clock, manifest::tutoring()).unwrap()
        }
        /// An occurrence of `kind` and `mode` from `start` for an hour; the create plans its derivation jobs (the
        /// durable job table, in the create's transaction).
        async fn occ(&self, kind: &str, mode: &str, start: DateTime<Utc>, child: Uuid) -> RecordId {
            let r = self
                .k
                .create(
                    &RequestCtx::user(self.tenant, self.admin),
                    "occurrences",
                    Record::from([
                        ("site_id".into(), Value::Uuid(self.net)),
                        ("provider_id".into(), Value::Uuid(Uuid::new_v4())),
                        ("beneficiary_id".into(), Value::Uuid(child)),
                        ("title".into(), Value::Text("Outing".into())),
                        ("starts_at".into(), Value::Time(start)),
                        ("ends_at".into(), Value::Time(start + TimeDelta::hours(1))),
                        ("kind".into(), Value::Text(kind.into())),
                        ("delivery_mode".into(), Value::Text(mode.into())),
                    ]),
                )
                .await
                .unwrap();
            match r["id"] {
                Value::Uuid(u) => RecordId(u),
                _ => panic!(),
            }
        }
        async fn attended(&self, occ: RecordId, party: Uuid, joined: DateTime<Utc>) {
            self.k
                .create(
                    &RequestCtx::system(self.tenant, Cause::Webhook),
                    "participations",
                    Record::from([
                        ("occurrence_id".into(), Value::Uuid(occ.0)),
                        ("site_id".into(), Value::Uuid(self.net)),
                        ("party_id".into(), Value::Uuid(party)),
                        ("role".into(), Value::Text("beneficiary".into())),
                        ("joined_at".into(), Value::Time(joined)),
                    ]),
                )
                .await
                .unwrap();
        }
        /// The derivation instants planned for `occ` (pending derive jobs on the job table).
        async fn derive_at(&self, occ: RecordId) -> Vec<DateTime<Utc>> {
            let kind = manifest::tutoring()
                .blueprint("occurrence")
                .unwrap()
                .derive_job();
            let mut v: Vec<_> = self
                .db
                .jobs(self.tenant)
                .await
                .into_iter()
                .filter(|j| j.record == Some(occ.0) && j.flow == kind && j.state == "pending")
                .map(|j| j.next_at)
                .collect();
            v.sort();
            v
        }
        async fn derive_at_time(&self, occ: RecordId, now: DateTime<Utc>) -> Option<String> {
            *self.clock.0.lock().unwrap() = now;
            self.deriv()
                .derive(&RequestCtx::system(self.tenant, Cause::Timer), occ)
                .await
                .unwrap()
        }
    }

    /// Declared defaults: join window 10 minutes, overrun grace 15 minutes.
    const WINDOW: i64 = 10;
    const GRACE: i64 = 15;
    const LATE: i64 = 5;

    #[tokio::test]
    async fn a_field_event_is_done_by_the_clock_after_the_grace() {
        let Some(w) = world().await else {
            return;
        };
        let start = at("2026-12-01T14:00:00Z");
        let end = start + TimeDelta::hours(1);
        let closes = end + TimeDelta::minutes(GRACE);
        let child = Uuid::new_v4();
        let went = w.occ("field_event", "in_person", start, child).await;
        let empty = w
            .occ("field_event", "in_person", start, Uuid::new_v4())
            .await;
        // The derivation runs at the start and at the end plus the configured grace, not at the end itself.
        assert_eq!(w.derive_at(went).await, [start, closes]);
        w.attended(went, child, start + TimeDelta::minutes(20))
            .await;
        assert_eq!(
            w.derive_at_time(went, start).await.as_deref(),
            Some("in_progress")
        );
        // Past the end but inside the grace: not settled yet.
        assert_eq!(
            w.derive_at_time(went, end + TimeDelta::minutes(1)).await,
            None
        );
        // At the closing instant it took place, whoever was there.
        assert_eq!(
            w.derive_at_time(went, closes).await.as_deref(),
            Some("done")
        );
        assert_eq!(
            w.derive_at_time(empty, closes).await.as_deref(),
            Some("done")
        );
        w.db.drop_db().await;
    }

    #[tokio::test]
    async fn a_meeting_opens_before_its_start_and_a_tutorial_does_not() {
        let Some(w) = world().await else {
            return;
        };
        let start = at("2026-12-01T14:00:00Z");
        let opens = start - TimeDelta::minutes(WINDOW);
        let meeting = w.occ("meeting", "remote", start, Uuid::new_v4()).await;
        let tutorial = w.occ("tutorial", "in_person", start, Uuid::new_v4()).await;
        assert_eq!(
            w.derive_at(meeting).await,
            [opens, start, start + TimeDelta::hours(1)]
        );
        assert_eq!(
            w.derive_at(tutorial).await,
            [
                start,
                start + TimeDelta::hours(1) + TimeDelta::minutes(GRACE)
            ]
        );
        assert_eq!(
            w.derive_at_time(meeting, opens).await.as_deref(),
            Some("in_progress")
        );
        assert_eq!(
            w.derive_at_time(tutorial, opens).await,
            None,
            "the same instant, its own lifecycle"
        );
        // Nobody joined the meeting: missed, never an absent beneficiary (not a meeting's state).
        assert_eq!(
            w.derive_at_time(meeting, start + TimeDelta::hours(1))
                .await
                .as_deref(),
            Some("missed")
        );
        w.db.drop_db().await;
    }

    /// Review F1: an offset raised after the jobs were planned must not strand an open record. The run at the
    /// old closing instant finds nothing to change and plans the next derivation at the instant as configured now.
    #[tokio::test]
    async fn a_raised_grace_after_scheduling_still_settles_the_record() {
        let Some(w) = world().await else {
            return;
        };
        let start = at("2026-12-01T14:00:00Z");
        let end = start + TimeDelta::hours(1);
        let child = Uuid::new_v4();
        let occ = w.occ("field_event", "in_person", start, child).await;
        assert_eq!(
            w.derive_at(occ).await,
            [start, end + TimeDelta::minutes(GRACE)]
        );
        w.attended(occ, child, start + TimeDelta::minutes(20)).await;
        assert_eq!(
            w.derive_at_time(occ, start).await.as_deref(),
            Some("in_progress")
        );
        // The tenant raises the grace to an hour once the record is under way and its jobs exist.
        w.db.exec(&format!(
            "INSERT INTO config_values (tenant_id, id, key, value) \
             VALUES ('{}', gen_random_uuid(), 'occurrence.overrun_grace_minutes', '60'::jsonb)",
            w.tenant.0
        ))
        .await;
        let late = end + TimeDelta::hours(1);
        // The old closing instant: not settled under the new grace.
        assert_eq!(
            w.derive_at_time(occ, end + TimeDelta::minutes(GRACE)).await,
            None
        );
        assert!(
            w.derive_at(occ).await.contains(&late),
            "stranded: no derivation planned at the new closing instant {late}: {:?}",
            w.derive_at(occ).await
        );
        assert_eq!(w.derive_at_time(occ, late).await.as_deref(), Some("done"));
        w.db.drop_db().await;
    }

    /// The outcome of an in-person tutorial is settled after the overrun grace (attendance is taken on site); a
    /// remote one is settled at its end. Same attendance, same instant, each its own variant.
    #[tokio::test]
    async fn an_in_person_tutorial_is_settled_after_the_grace_and_a_remote_one_at_its_end() {
        let Some(w) = world().await else {
            return;
        };
        let start = at("2026-12-01T14:00:00Z");
        let end = start + TimeDelta::hours(1);
        let closes = end + TimeDelta::minutes(GRACE);
        let (a, b) = (Uuid::new_v4(), Uuid::new_v4());
        let on_site = w.occ("tutorial", "in_person", start, a).await;
        let remote = w.occ("tutorial", "remote", start, b).await;
        assert_eq!(w.derive_at(on_site).await, [start, closes]);
        assert_eq!(
            w.derive_at(remote).await,
            [
                start - TimeDelta::minutes(WINDOW),
                start,
                start + TimeDelta::minutes(LATE),
                end
            ],
            "a remote one is looked at again when whoever has not joined is late"
        );
        w.attended(on_site, a, start + TimeDelta::minutes(5)).await;
        w.attended(remote, b, start + TimeDelta::minutes(5)).await;
        assert_eq!(
            w.derive_at_time(on_site, start).await.as_deref(),
            Some("in_progress")
        );
        assert_eq!(
            w.derive_at_time(remote, start).await.as_deref(),
            Some("in_progress")
        );
        // At the end: the remote tutorial is settled (only the beneficiary joined), the in-person one is not yet.
        assert_eq!(
            w.derive_at_time(remote, end).await.as_deref(),
            Some("provider_absent")
        );
        assert_eq!(
            w.derive_at_time(on_site, end).await,
            None,
            "an in-person tutorial was settled at its end, before the overrun grace"
        );
        assert_eq!(
            w.derive_at_time(on_site, closes).await.as_deref(),
            Some("provider_absent")
        );
        w.db.drop_db().await;
    }
}
