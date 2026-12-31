//! Automations and durable jobs on a real database (docs/automations.md): exactly once across two workers and a
//! crash mid-run, pinned versions, the tenant's zone and DST, tenant isolation, the principal's rights, chain
//! depth, writes that roll back plan nothing. Each protection is also run against a mutation of the code (see
//! `tools/mutations/automations.py` and the automation rows of docs/lessons.md).
use std::sync::{Arc, Mutex};

use chrono::{DateTime, TimeDelta, Utc};
use kernel_api::targets::Targets;
use kernel_api::{
    ActorId, Clock, ConfigKey, Record, RecordId, Records, RequestCtx, Settings, TenantId, Value,
    Write,
};
use manifest::{Manifest, Sources};
use uuid::Uuid;

use crate::automations::principal_actor;
use crate::testkit::{JobEntry, TestDb};
use crate::{Automations, JobOutcome, Kernel};

struct MutClock(Mutex<DateTime<Utc>>);

impl Clock for MutClock {
    fn now(&self, _: TenantId) -> DateTime<Utc> {
        *self.0.lock().unwrap()
    }
}

impl MutClock {
    fn set(&self, t: DateTime<Utc>) {
        *self.0.lock().unwrap() = t;
    }
}

fn at(s: &str) -> DateTime<Utc> {
    DateTime::parse_from_rfc3339(s).unwrap().with_timezone(&Utc)
}

/// Tuesday noon (UTC, the default tenant zone).
const NOON: &str = "2026-12-01T12:00:00Z";
const AUTO: &str = "packs/tutoring/automations.yaml";
const SECOND: TimeDelta = TimeDelta::seconds(1);

/// Rounds a test lets `drain` run before it fails: a loop in a test helper has a bound, so a broken protection
/// (a cycle of automations that never stops) fails the test instead of hanging it (lesson afu-2).
const MAX_ROUNDS: usize = 50;

/// `Automations::drain`, bounded: rounds until nothing is due, failing after `MAX_ROUNDS`.
async fn drain(a: &Automations, tenant: TenantId) -> crate::RunReport {
    let mut total = crate::RunReport::default();
    for _ in 0..MAX_ROUNDS {
        let r = a.run_once(tenant).await.unwrap();
        let more = r.handled() > 0 && r.done + r.skipped + r.dead > 0;
        total.done += r.done;
        total.skipped += r.skipped;
        total.retried += r.retried;
        total.dead += r.dead;
        total.lost += r.lost;
        total.planned += r.planned;
        if !more {
            return total;
        }
    }
    panic!("drain did not finish in {MAX_ROUNDS} rounds: {total:?}");
}

/// The header of the live (highest) version of `flow` in the tutoring pack: a test's `tenant:` block goes on the
/// version that runs, whichever version main adds next (rev8 #369).
pub(super) fn live(flow: &str) -> String {
    let sources = manifest::tutoring_sources();
    let text = sources
        .files
        .iter()
        .find(|(p, _)| *p == AUTO)
        .unwrap_or_else(|| panic!("no {AUTO}"))
        .1;
    let head = format!("  - id: {flow}\n    version: ");
    let n = text
        .match_indices(&head)
        .filter_map(|(i, _)| {
            text[i + head.len()..]
                .split('\n')
                .next()?
                .parse::<u32>()
                .ok()
        })
        .max()
        .unwrap_or_else(|| panic!("no {flow} in {AUTO}"));
    format!("{head}{n}\n")
}

/// The tutoring pack with text replaced in some files (a new automation version, a variant for one test).
fn pack_with(edits: &[(&str, &str, &str)]) -> &'static Manifest {
    let mut owned: Vec<(String, String)> = manifest::tutoring_sources()
        .files
        .iter()
        .map(|(p, t)| (p.to_string(), t.to_string()))
        .collect();
    // These tests count the jobs of the engine: what each planned session sends is left out, the message
    // (`message_names`) and the reminders by mode and role (server test `session_cancelled`), and nothing else.
    let autos = owned.iter_mut().find(|(p, _)| p == AUTO).unwrap();
    for (own, how_many) in [("session_planned\n", 1), ("session_reminder_", 8)] {
        let own = format!("  - id: {own}");
        assert_eq!(autos.1.matches(&own).count(), how_many, "{own}");
        while let Some(start) = autos.1.find(&own) {
            let next = autos.1[start + 1..].find("  - id: ");
            let end = next.map_or(autos.1.len(), |n| start + 1 + n);
            autos.1.replace_range(start..end, "");
        }
    }
    for (path, from, to) in edits {
        let f = owned.iter_mut().find(|(p, _)| p == path).unwrap();
        assert!(f.1.contains(from), "{path} does not contain {from:?}");
        f.1 = f.1.replacen(from, to, 1);
    }
    let m = Manifest::from_sources(&Sources {
        files: owned
            .iter()
            .map(|(p, t)| (p.as_str(), t.as_str()))
            .collect(),
    })
    .unwrap_or_else(|e| panic!("{e}"));
    Box::leak(Box::new(m))
}

/// A planned occurrence starting at `starts` (one hour long), created by a coordinator through `k`.
async fn occurrence_on(
    k: &Kernel,
    tenant: TenantId,
    admin: ActorId,
    site: Uuid,
    starts: DateTime<Utc>,
) -> Uuid {
    let fields = Record::from([
        ("site_id".to_string(), Value::Uuid(site)),
        ("provider_id".to_string(), Value::Uuid(Uuid::new_v4())),
        ("beneficiary_id".to_string(), Value::Uuid(Uuid::new_v4())),
        ("title".to_string(), Value::Text("Maths".into())),
        ("starts_at".to_string(), Value::Time(starts)),
        (
            "ends_at".to_string(),
            Value::Time(starts + TimeDelta::hours(1)),
        ),
    ]);
    let r = k
        .create(&RequestCtx::user(tenant, admin), "occurrences", fields)
        .await
        .unwrap();
    match r["id"] {
        Value::Uuid(u) => u,
        ref o => panic!("{o:?}"),
    }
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
    world_on(pack_with(&[])).await
}

async fn world_on(m: &'static Manifest) -> Option<W> {
    let db = TestDb::new().await?;
    let tenant = TenantId(Uuid::new_v4());
    db.add_tenant(tenant, true).await;
    let net = Uuid::new_v4();
    db.add_org(tenant, &[(net, None)]).await;
    let admin = ActorId(Uuid::new_v4());
    db.bootstrap_member(tenant, admin, net, "coordinator", &[net])
        .await;
    let clock = Arc::new(MutClock(Mutex::new(at(NOON))));
    let k = Arc::new(db.kernel_on(clock.clone(), m));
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
    fn admin_ctx(&self) -> RequestCtx {
        RequestCtx::user(self.tenant, self.admin)
    }
    /// A planned occurrence starting at `starts` (one hour long).
    async fn occurrence(&self, starts: DateTime<Utc>) -> Uuid {
        self.occurrence_in(self.tenant, self.admin, self.net, starts)
            .await
    }
    async fn occurrence_in(
        &self,
        tenant: TenantId,
        admin: ActorId,
        site: Uuid,
        starts: DateTime<Utc>,
    ) -> Uuid {
        occurrence_on(&self.k, tenant, admin, site, starts).await
    }
    async fn request_cancellation(&self, id: Uuid) {
        let set = Record::from([(
            "data".to_string(),
            Value::Json(serde_json::json!({ "cancel_requested": true })),
        )]);
        let set = self.versioned(id, set).await;
        self.k
            .update(&self.admin_ctx(), "occurrences", RecordId(id), set)
            .await
            .unwrap();
    }
    /// `fields` computed from the record's current version.
    async fn versioned(&self, id: Uuid, fields: Record) -> Record {
        let cur = self
            .k
            .get(&self.admin_ctx(), "occurrences", RecordId(id))
            .await
            .unwrap();
        let mut fields = fields;
        fields.insert("version".into(), cur["version"].clone());
        fields
    }
    async fn status(&self, id: Uuid) -> String {
        match &self
            .k
            .get(&self.admin_ctx(), "occurrences", RecordId(id))
            .await
            .unwrap()["status"]
        {
            Value::Text(s) => s.clone(),
            o => panic!("{o:?}"),
        }
    }
    async fn setting(&self, key: &str, v: serde_json::Value) {
        self.k
            .set_tenant_setting(&self.admin_ctx(), key, v)
            .await
            .unwrap();
    }
    /// Jobs of one automation.
    async fn jobs_of(&self, flow: &str) -> Vec<JobEntry> {
        self.db
            .jobs(self.tenant)
            .await
            .into_iter()
            .filter(|j| j.flow == flow)
            .collect()
    }
    /// Runs of one automation on a record's trail.
    async fn runs_of(&self, record: Uuid, flow: &str) -> usize {
        let a = format!("automation.{flow}@");
        self.runs(record)
            .await
            .iter()
            .filter(|r| r.starts_with(&a))
            .count()
    }
    /// Automation runs on a record's trail (one per committed run).
    async fn runs(&self, record: Uuid) -> Vec<String> {
        self.db
            .trail(self.tenant, record)
            .await
            .into_iter()
            .map(|t| t.0)
            .filter(|a| a.starts_with("automation."))
            .collect()
    }
    fn kernel_with(&self, settings: &[(&str, serde_json::Value)]) -> Arc<Kernel> {
        let mut k = self.db.kernel(self.clock.clone());
        for (key, v) in settings {
            k = k.with_platform_setting(key, v.clone()).unwrap();
        }
        Arc::new(k)
    }
    async fn done(self) {
        self.db.drop_db().await;
    }
}

/// ADR 008 check `two_instances_fire_each_timer_once`: two runners on two kernel instances drain the same due
/// jobs at once, with small batches so their rounds interleave. Every job runs once: one run on each record's
/// trail, one outbox row, every job done.
#[tokio::test]
async fn two_instances_fire_each_timer_once() {
    let Some(w) = world().await else {
        return;
    };
    let mut ids = vec![];
    for i in 0..12 {
        ids.push(
            w.occurrence(at("2026-12-03T09:00:00Z") + TimeDelta::minutes(i))
                .await,
        );
    }
    w.clock.set(at("2026-12-02T10:00:00Z"));
    let small = [("automations.batch", serde_json::json!(2))];
    let (a, b) = (
        Automations::new(w.kernel_with(&small)),
        Automations::new(w.kernel_with(&small)),
    );
    let (ra, rb) = tokio::join!(drain(&a, w.tenant), drain(&b, w.tenant));
    assert_eq!(ra.done + rb.done, 12, "{ra:?} {rb:?}");
    for id in &ids {
        assert_eq!(
            w.runs(*id).await,
            ["automation.session_reminder@v3"],
            "{id}"
        );
    }
    assert_eq!(w.db.deliveries(w.tenant).await.len(), 12);
    assert!(
        w.jobs_of("session_reminder")
            .await
            .iter()
            .all(|j| j.state == "done")
    );
    w.done().await;
}

/// A worker that dies after its actions and before its commit leaves nothing (no outbox row, no command, no
/// trail): actions and completion are one transaction. The job is claimed again after its lease and runs once;
/// the dead worker's claim, back later, changes nothing.
#[tokio::test]
async fn crash_mid_run_leaves_nothing_and_runs_once() {
    let Some(w) = world().await else {
        return;
    };
    let id = w.occurrence(at("2026-12-03T09:00:00Z")).await;
    w.request_cancellation(id).await;
    let a = Automations::new(w.k.clone());
    let claimed = a.claim(w.tenant).await.unwrap();
    assert_eq!(claimed.len(), 1, "{:?}", w.db.jobs(w.tenant).await);
    assert_eq!(claimed[0].flow, "requested_cancellation");
    a.run_then_crash(w.tenant, &claimed[0]).await.unwrap();
    assert_eq!(
        w.status(id).await,
        "planned",
        "the crashed run's command was rolled back"
    );
    assert!(w.runs(id).await.is_empty());
    assert_eq!(
        w.jobs_of("requested_cancellation").await[0].state,
        "running"
    );

    w.db.expire_job_leases(w.tenant).await;
    let b = Automations::new(w.k.clone());
    let r = drain(&b, w.tenant).await;
    // The reclaimed cancellation, then the two message runs its cancel planned (`session_cancelled`, `.._volunteers`).
    assert_eq!(r.done, 3, "{r:?}");
    assert_eq!(w.status(id).await, "cancelled");
    assert_eq!(
        a.run_job(w.tenant, &claimed[0]).await.unwrap(),
        JobOutcome::LostLease
    );
    // The completion committed with the effects: a later round, even after every lease ran out, finds nothing.
    w.db.expire_job_leases(w.tenant).await;
    assert_eq!(
        drain(&b, w.tenant).await.handled(),
        0,
        "a finished job ran again"
    );
    assert_eq!(
        w.runs(id).await,
        [
            "automation.requested_cancellation@v2",
            "automation.session_cancelled@v5",
            "automation.session_cancelled_volunteers@v1"
        ],
        "each ran once"
    );
    w.done().await;
}

/// The window between lease expiry and the touch, deterministically. (a) Expired and not taken: the stale holder
/// does nothing and the job runs once later. (b) Expired and taken by another worker that has not run it yet:
/// the stale holder does nothing (owner guard); the new holder runs it.
#[tokio::test]
async fn expired_lease_holder_changes_nothing() {
    let Some(w) = world().await else {
        return;
    };
    let (x, y) = (
        w.occurrence(at("2026-12-03T09:00:00Z")).await,
        w.occurrence(at("2026-12-03T10:00:00Z")).await,
    );
    w.clock.set(at("2026-12-02T09:30:00Z"));
    let b = Automations::new(w.k.clone());
    let batch = [("automations.batch", serde_json::json!(1))];
    let (a1, b1) = (
        Automations::new(w.kernel_with(&batch)),
        Automations::new(w.kernel_with(&batch)),
    );

    // (a) x is due; its holder's lease runs out before it runs.
    let held = a1.claim(w.tenant).await.unwrap();
    assert_eq!(held.len(), 1);
    assert_eq!(held[0].record, Some(x));
    w.db.expire_job_leases(w.tenant).await;
    assert_eq!(
        a1.run_job(w.tenant, &held[0]).await.unwrap(),
        JobOutcome::LostLease
    );
    assert!(w.runs(x).await.is_empty(), "the expired holder ran the job");
    assert_eq!(drain(&b, w.tenant).await.done, 1);
    assert_eq!(w.runs(x).await.len(), 1);

    // (b) y: taken over after expiry, then the stale holder comes back first.
    w.clock.set(at("2026-12-02T10:30:00Z"));
    let stale = a1.claim(w.tenant).await.unwrap();
    assert_eq!(stale[0].record, Some(y));
    w.db.expire_job_leases(w.tenant).await;
    let fresh = b1.claim(w.tenant).await.unwrap();
    assert_eq!(fresh[0].record, Some(y));
    assert_eq!(
        a1.run_job(w.tenant, &stale[0]).await.unwrap(),
        JobOutcome::LostLease
    );
    assert_eq!(
        b1.run_job(w.tenant, &fresh[0]).await.unwrap(),
        JobOutcome::Done
    );
    assert_eq!(w.runs(y).await.len(), 1);
    w.done().await;
}

/// ADR 008: a run keeps the version it was planned with. Version 2 (reminding the provider instead of the
/// beneficiary) is published while a version-1 job is pending: that job still runs version 1; a record planned
/// afterwards gets version 2.
#[tokio::test]
async fn pinned_job_runs_its_version_after_a_new_one_is_published() {
    let Some(w) = world().await else {
        return;
    };
    let old = w.occurrence(at("2026-12-03T09:00:00Z")).await;
    let v2 = pack_with(&[(
        AUTO,
        "automations:\n",
        "automations:\n  - id: session_reminder\n    version: 4\n    label: automation.session_reminder\n    run_as: reminders\n    trigger: { relative_time: { entity: occurrence, field: starts_at, offset: { days: -1 } } }\n    when: \"record.status == 'planned'\"\n    actions:\n      - notify:\n          id: tell_provider\n          to: provider_id\n          channel: in_app\n          template: message.occurrence.reminder\n          purpose: session_updates\n          payload: { title: title, starts_at: starts_at }\n",
    )]);
    // The new version is deployed: another kernel (instance) on the new pack, same database.
    let k2 = Arc::new(w.db.kernel_on(w.clock.clone(), v2));
    let new = occurrence_on(&k2, w.tenant, w.admin, w.net, at("2026-12-03T10:00:00Z")).await;
    let versions: Vec<(Option<Uuid>, i64)> = w
        .jobs_of("session_reminder")
        .await
        .iter()
        .map(|j| (j.record, j.version))
        .collect();
    assert_eq!(versions, [(Some(old), 3), (Some(new), 4)]);
    w.clock.set(at("2026-12-02T11:00:00Z"));
    let r = drain(&Automations::new(k2), w.tenant).await;
    assert_eq!(r.done, 2, "{r:?}");
    let steps: Vec<String> =
        w.db.deliveries(w.tenant)
            .await
            .iter()
            .map(|d| d.step.clone())
            .collect();
    assert_eq!(steps, ["v3.tell_beneficiary", "v4.tell_provider"]);
    assert_eq!(w.runs(old).await, ["automation.session_reminder@v3"]);
    assert_eq!(w.runs(new).await, ["automation.session_reminder@v4"]);
    w.done().await;
}

/// Schedules and day offsets follow the tenant's zone from typed config, across the spring DST change in Paris
/// (29 March 2026): 18:00 on Friday is 17:00Z, the next working day (Monday, after the change) 16:00Z. A reminder
/// "the day before at the same time" for a 16:00 session on the 29th is 15:00Z on the 28th (23 hours, not 24).
#[tokio::test]
async fn schedules_and_offsets_follow_the_tenant_zone_across_dst() {
    let Some(w) = world().await else {
        return;
    };
    w.setting("tenant.time_zone", serde_json::json!("Europe/Paris"))
        .await;
    w.clock.set(at("2026-03-27T10:00:00Z")); // Friday 11:00 CET
    let sunday = w.occurrence(at("2026-03-29T14:00:00Z")).await; // 16:00 CEST
    let reminder = w.jobs_of("session_reminder").await;
    assert_eq!(reminder[0].next_at, at("2026-03-28T15:00:00Z"));

    let runner = Automations::new(w.k.clone());
    // One firing planned per schedule of the pack (the evening reminder, the daily staff notice, the
    // erasing of guests and the pupils who came to enough sessions).
    assert_eq!(runner.run_once(w.tenant).await.unwrap().planned, 4);
    // The planned instant of each firing (`next_at` of a finished job is when it finished).
    let firings = |jobs: Vec<JobEntry>| -> Vec<DateTime<Utc>> {
        jobs.iter()
            .filter(|j| j.kind == "fanout")
            .map(|j| at(j.event_at.as_deref().unwrap()))
            .collect()
    };
    assert_eq!(
        firings(w.jobs_of("evening_reminder").await),
        [at("2026-03-27T17:00:00Z")]
    );
    // A tutor with a session tomorrow at 09:00 is reminded at the firing.
    let tomorrow = w.occurrence(at("2026-03-28T08:00:00Z")).await;
    w.clock.set(at("2026-03-27T17:00:00Z") + SECOND);
    drain(&runner, w.tenant).await;
    assert_eq!(
        firings(w.jobs_of("evening_reminder").await),
        [at("2026-03-27T17:00:00Z"), at("2026-03-30T16:00:00Z")]
    );
    assert_eq!(w.runs_of(tomorrow, "evening_reminder").await, 1);
    // The Sunday session is more than 24 hours away at the Friday firing: condition false, no message.
    assert_eq!(w.runs_of(sunday, "evening_reminder").await, 0);
    w.done().await;
}

/// Jobs are per tenant: a round for one tenant never claims, runs or plans another's jobs, even for a record id
/// that exists in both.
#[tokio::test]
async fn jobs_are_tenant_isolated() {
    let Some(w) = world().await else {
        return;
    };
    let other = TenantId(Uuid::new_v4());
    w.db.add_tenant(other, true).await;
    let net2 = Uuid::new_v4();
    w.db.add_org(other, &[(net2, None)]).await;
    let admin2 = ActorId(Uuid::new_v4());
    w.db.bootstrap_member(other, admin2, net2, "coordinator", &[net2])
        .await;
    let mine = w.occurrence(at("2026-12-03T09:00:00Z")).await;
    let theirs = w
        .occurrence_in(other, admin2, net2, at("2026-12-03T09:00:00Z"))
        .await;
    w.clock.set(at("2026-12-02T10:00:00Z"));
    let r = drain(&Automations::new(w.k.clone()), other).await;
    assert_eq!(r.done, 1);
    assert!(
        w.jobs_of("session_reminder")
            .await
            .iter()
            .all(|j| j.state == "pending")
    );
    assert!(w.runs(mine).await.is_empty());
    let theirs_jobs: Vec<JobEntry> = w.db.jobs(other).await;
    assert!(
        theirs_jobs
            .iter()
            .any(|j| j.record == Some(theirs) && j.state == "done")
    );
    assert!(w.db.deliveries(w.tenant).await.is_empty());
    w.done().await;
}

/// An automation acts with its declared principal's rights and nothing else (never bypasses access). Run as
/// `reminders` (view only), the requested cancellation is refused and dead-lettered with the reason; the
/// occurrence stays planned. As `planning` (view and edit) it is cancelled.
#[tokio::test]
async fn automations_act_with_their_principals_rights_only() {
    let m = pack_with(&[(AUTO, "    run_as: planning\n", "    run_as: reminders\n")]);
    let Some(w) = world_on(m).await else {
        return;
    };
    let id = w.occurrence(at("2026-12-03T09:00:00Z")).await;
    w.request_cancellation(id).await;
    let r = drain(&Automations::new(w.k.clone()), w.tenant).await;
    assert_eq!(r.dead, 1, "{r:?}");
    let job = &w.jobs_of("requested_cancellation").await[0];
    assert_eq!(
        (job.state.as_str(), job.reason.as_deref()),
        ("dead", Some("access.forbidden"))
    );
    assert_eq!(w.status(id).await, "planned");
    assert!(w.runs(id).await.is_empty());
    w.done().await;

    let Some(w) = world().await else {
        return;
    };
    let id = w.occurrence(at("2026-12-03T09:00:00Z")).await;
    w.request_cancellation(id).await;
    // The cancellation and the two message runs it plans (`session_cancelled`, `session_cancelled_volunteers`).
    assert_eq!(
        drain(&Automations::new(w.k.clone()), w.tenant).await.done,
        3
    );
    assert_eq!(w.status(id).await, "cancelled");
    let trail = w.db.trail(w.tenant, id).await;
    let cancel = trail.iter().find(|t| t.0 == "cancel").unwrap();
    assert_eq!(
        (cancel.1, cancel.3.as_str()),
        (principal_actor("planning").0, "flow"),
        "the trail names the principal and the flow cause"
    );
    w.done().await;
}

/// System roles are for system principals: a user whose membership names `system_planning` gets none of its
/// rights (here: no occurrence is visible to them).
#[tokio::test]
async fn users_never_hold_system_roles() {
    let Some(w) = world().await else {
        return;
    };
    w.occurrence(at("2026-12-03T09:00:00Z")).await;
    let sneaky = ActorId(Uuid::new_v4());
    w.db.bootstrap_member(w.tenant, sneaky, w.net, "system_planning", &[])
        .await;
    let seen =
        w.k.list(
            &RequestCtx::user(w.tenant, sneaky),
            "occurrences",
            kernel_api::ListQuery::default(),
        )
        .await;
    assert!(
        matches!(&seen, Ok(v) if v.is_empty()) || seen.is_err(),
        "a user got a system role's rights: {seen:?}"
    );
    w.done().await;
}

/// Writes by a job plan jobs one level deeper; past `automations.max_chain_depth` they are planned dead with
/// `automation.chain_too_deep` instead of running, so automations cannot trigger each other without end.
#[tokio::test]
async fn chain_depth_is_bounded_by_config() {
    let m = pack_with(&[(
        AUTO,
        "automations:\n",
        "automations:\n  - id: cancelled_note\n    version: 1\n    label: automation.report_nudge\n    run_as: reminders\n    trigger: { state_entered: { entity: occurrence, states: [cancelled] } }\n    actions:\n      - notify:\n          id: tell_provider\n          to: provider_id\n          channel: in_app\n          template: message.report.write_now\n          purpose: session_updates\n          payload: { title: title }\n",
    )]);
    let Some(w) = world_on(m).await else {
        return;
    };
    // Depth 1 allowed: the user's change runs the cancellation (depth 0); the note it triggers would be depth 1.
    w.setting("automations.max_chain_depth", serde_json::json!(1))
        .await;
    let id = w.occurrence(at("2026-12-03T09:00:00Z")).await;
    w.request_cancellation(id).await;
    drain(&Automations::new(w.k.clone()), w.tenant).await;
    assert_eq!(w.status(id).await, "cancelled");
    let note = &w.jobs_of("cancelled_note").await[0];
    assert_eq!(
        (note.state.as_str(), note.depth, note.reason.as_deref()),
        ("dead", 1, Some("automation.chain_too_deep"))
    );
    // With the default depth the note runs.
    w.setting("automations.max_chain_depth", serde_json::json!(3))
        .await;
    let id = w.occurrence(at("2026-12-03T10:00:00Z")).await;
    w.request_cancellation(id).await;
    drain(&Automations::new(w.k.clone()), w.tenant).await;
    assert_eq!(
        w.runs(id).await,
        [
            "automation.requested_cancellation@v2",
            "automation.cancelled_note@v1",
            "automation.session_cancelled@v5",
            "automation.session_cancelled_volunteers@v1"
        ]
    );
    w.done().await;
}

/// C2: jobs are planned in the write's transaction, so a unit of work that fails after a planning write plans
/// nothing, and nothing runs before the write commits.
#[tokio::test]
async fn a_rolled_back_write_plans_nothing() {
    let Some(w) = world().await else {
        return;
    };
    let fields = Record::from([
        ("site_id".to_string(), Value::Uuid(w.net)),
        ("provider_id".to_string(), Value::Uuid(Uuid::new_v4())),
        ("beneficiary_id".to_string(), Value::Uuid(Uuid::new_v4())),
        ("title".to_string(), Value::Text("Maths".into())),
        (
            "starts_at".to_string(),
            Value::Time(at("2026-12-03T09:00:00Z")),
        ),
        (
            "ends_at".to_string(),
            Value::Time(at("2026-12-03T10:00:00Z")),
        ),
    ]);
    let bad = Write::Update {
        entity: "occurrences".into(),
        id: RecordId(Uuid::new_v4()),
        fields: Record::from([("title".to_string(), Value::Text("x".into()))]),
    };
    let r =
        w.k.batch(
            &w.admin_ctx(),
            vec![
                Write::Create {
                    entity: "occurrences".into(),
                    fields,
                },
                bad,
            ],
        )
        .await;
    assert!(r.is_err());
    assert!(w.db.jobs(w.tenant).await.is_empty());
    w.done().await;
}

/// A schedule firing reads records a page at a time (`automations.fanout_page`) and plans one job per record; a
/// second runner, or the same firing planned again, adds nothing.
#[tokio::test]
async fn schedule_firings_fan_out_in_pages_once() {
    let Some(w) = world().await else {
        return;
    };
    w.setting("tenant.time_zone", serde_json::json!("Europe/Paris"))
        .await;
    let mut ids = vec![];
    for i in 0..5 {
        ids.push(
            w.occurrence(at("2026-12-02T08:00:00Z") + TimeDelta::minutes(i))
                .await,
        );
    }
    let k = w.kernel_with(&[("automations.fanout_page", serde_json::json!(2))]);
    let (a, b) = (Automations::new(k.clone()), Automations::new(k));
    a.run_once(w.tenant).await.unwrap();
    b.run_once(w.tenant).await.unwrap();
    w.clock.set(at("2026-12-01T17:00:00Z") + SECOND); // Tuesday 18:00 Paris
    let _ = tokio::join!(drain(&a, w.tenant), drain(&b, w.tenant));
    let jobs = w.jobs_of("evening_reminder").await;
    let pages = jobs
        .iter()
        .filter(|j| j.kind == "fanout" && j.state == "done")
        .count();
    // Only the first page takes the day (ADR 008 amendment of 22 Dec): the later ones reach their records.
    for id in &ids {
        assert_eq!(
            w.runs_of(*id, "evening_reminder").await,
            1,
            "A LATER PAGE OF A FIRING WAS SKIPPED: {jobs:?}"
        );
    }
    assert_eq!(pages, 3, "pages of 2, 2 and 1: {jobs:?}");
    w.done().await;
}

/// Due times are on the database clock: an instance whose own clock runs ten minutes ahead does not run a job
/// early (its clock shift is not a test-clock shift).
#[tokio::test]
async fn skewed_instances_run_jobs_on_the_database_clock() {
    let Some(w) = world().await else {
        return;
    };
    let id = w.occurrence(at("2026-12-03T09:00:00Z")).await;
    // Real time: the tenant clock is the wall clock, for both instances.
    let wall: Arc<dyn Clock> = Arc::new(crate::SystemClock);
    let ahead: Arc<dyn Clock> = Arc::new(Ahead(TimeDelta::minutes(10)));
    let due = Utc::now() + TimeDelta::minutes(5);
    w.db.exec(&format!(
        "UPDATE jobs SET next_at = '{}' WHERE tenant_id = '{}'",
        due.to_rfc3339(),
        w.tenant.0
    ))
    .await;
    let skewed = Arc::new(w.db.kernel(ahead.clone()).with_wall_clock(ahead));
    assert_eq!(
        drain(&Automations::new(skewed), w.tenant).await.handled(),
        0,
        "ran early"
    );
    let exact = Arc::new(w.db.kernel(wall.clone()).with_wall_clock(wall));
    assert_eq!(drain(&Automations::new(exact), w.tenant).await.handled(), 0);
    assert!(w.runs(id).await.is_empty());
    w.done().await;
}

/// A process clock running ahead of real time.
struct Ahead(TimeDelta);

impl Clock for Ahead {
    fn now(&self, _: TenantId) -> DateTime<Utc> {
        Utc::now() + self.0
    }
}

const OCC: &str = "packs/tutoring/blueprints/occurrence.yaml";

/// A command a flow may run that leaves the state as it is: each run is a change of the record (a cycle seed).
const HOLD: (&str, &str, &str) = (
    OCC,
    "commands:\n",
    "commands:\n  hold:\n    label: command.occurrence.cancel\n    from: [planned]\n    to: planned\n    by: [flow]\n",
);
/// The module that provides occurrences lists the new command (gap 4).
const HOLD_LISTED: (&str, &str, &str) = (
    "packs/tutoring/modules/scheduling.yaml",
    "commands: [occurrence.cancel,",
    "commands: [occurrence.hold, occurrence.cancel,",
);

fn on_status_change(id: &str) -> String {
    format!(
        "  - id: {id}\n    version: 1\n    label: automation.requested_cancellation\n    run_as: planning\n    trigger: {{ record_changed: {{ entity: occurrence, fields: [status] }} }}\n    actions:\n      - command: {{ name: hold }}\n"
    )
}

/// Review F1: an A→B→A cycle (each automation's command changes the record, which triggers both again) stops at
/// the platform's chain depth. A tenant cannot switch the guard off: a value past the key's declared bound is
/// refused, and one within it but above the platform value is held to the platform value (a ceiling key).
#[tokio::test]
async fn a_cycle_of_automations_stops_at_the_platform_depth() {
    let autos = format!(
        "automations:\n{}{}",
        on_status_change("ping"),
        on_status_change("pong")
    );
    let m = pack_with(&[HOLD, HOLD_LISTED, (AUTO, "automations:\n", &autos)]);
    let Some(w) = world_on(m).await else {
        return;
    };
    let refused =
        w.k.set_tenant_setting(
            &w.admin_ctx(),
            "automations.max_chain_depth",
            serde_json::json!(1_000_000_000),
        )
        .await;
    assert!(
        matches!(&refused, Err(kernel_api::PortError::Invalid(r)) if r.code == "config.bad_value"),
        "an out-of-bounds depth was accepted: {refused:?}"
    );
    // Within the bound but above the platform value (3): held to 3.
    w.setting("automations.max_chain_depth", serde_json::json!(5))
        .await;
    let id = w.occurrence(at("2026-12-03T09:00:00Z")).await;
    let set = Record::from([("status".to_string(), Value::Text("planned".into()))]);
    let set = w.versioned(id, set).await;
    w.k.update(&w.admin_ctx(), "occurrences", RecordId(id), set)
        .await
        .unwrap();
    let r = drain(&Automations::new(w.k.clone()), w.tenant).await;
    // Depths 0, 1, 2 run (2 + 4 + 8 jobs); the 16 planned at depth 3 are dead.
    assert_eq!(r.done, 14, "{r:?}");
    let jobs: Vec<JobEntry> =
        w.db.jobs(w.tenant)
            .await
            .into_iter()
            .filter(|j| j.flow == "ping" || j.flow == "pong")
            .collect();
    assert_eq!(jobs.iter().map(|j| j.depth).max(), Some(3));
    assert!(
        jobs.iter()
            .filter(|j| j.depth == 3)
            .all(|j| j.reason.as_deref() == Some("automation.chain_too_deep"))
    );
    assert_eq!(jobs.len(), 30);
    w.done().await;
}

/// k-school-core: a code the kernel reads from another field is a change like any other: what watches it runs.
#[tokio::test]
async fn a_code_read_by_the_kernel_starts_what_watches_it() {
    let coded = (
        OCC,
        "commands:\n",
        "coded:\n  - { field: class_name, from: title, setting: site.department_table, refused: site_profile.department_mismatch, tables: { fr_departments: { digits: 5, prefixes: { '75': '75' } } } }\ncommands:\n  hold:\n    label: command.occurrence.cancel\n    from: [planned]\n    to: planned\n    by: [flow]\n",
    );
    let autos = format!("automations:\n{}", on_status_change("ping"))
        .replace("fields: [status]", "fields: [class_name]");
    let m = pack_with(&[coded, HOLD_LISTED, (AUTO, "automations:\n", &autos)]);
    let Some(w) = world_on(m).await else {
        return;
    };
    let id = w.occurrence(at("2026-12-03T09:00:00Z")).await;
    for (title, ran) in [("Maths", 0), ("75011", 1), ("75012", 1)] {
        let set = Record::from([("title".to_string(), Value::Text(title.into()))]);
        let set = w.versioned(id, set).await;
        w.k.update(&w.admin_ctx(), "occurrences", RecordId(id), set)
            .await
            .unwrap();
        drain(&Automations::new(w.k.clone()), w.tenant).await;
        assert_eq!(w.jobs_of("ping").await.len(), ran, "A NEW CODE: {title}");
    }
    w.done().await;
}

/// k-person-status: a field a change empties (`clears`) is a change like any other: what watches it runs, whether a
/// command or a plain update emptied it.
#[tokio::test]
async fn a_field_a_change_empties_starts_what_watches_it() {
    // `hold`, run by the automation, gives the title that empties the class again, once.
    let emptied = (
        OCC,
        "commands:\n",
        "clears:\n  - { when: \"before.title != record.title\", fields: [class_name] }\ncommands:\n  hold:\n    label: command.occurrence.cancel\n    from: [planned]\n    to: planned\n    by: [flow]\n    set: { title: \"'Held'\" }\n",
    );
    let autos = format!("automations:\n{}", on_status_change("ping"))
        .replace("fields: [status]", "fields: [class_name]");
    let m = pack_with(&[emptied, HOLD_LISTED, (AUTO, "automations:\n", &autos)]);
    let Some(w) = world_on(m).await else {
        return;
    };
    let id = w.occurrence(at("2026-12-03T09:00:00Z")).await;
    for (field, value, ran, why) in [
        ("class_name", "5B", 2, "EMPTIED BY A COMMAND"),
        ("class_name", "5C", 3, "A PLAIN CHANGE"),
        ("title", "Maths", 4, "EMPTIED BY AN UPDATE"),
    ] {
        let set = Record::from([(field.to_string(), Value::Text(value.into()))]);
        let set = w.versioned(id, set).await;
        w.k.update(&w.admin_ctx(), "occurrences", RecordId(id), set)
            .await
            .unwrap();
        drain(&Automations::new(w.k.clone()), w.tenant).await;
        assert_eq!(w.jobs_of("ping").await.len(), ran, "{why}");
    }
    w.done().await;
}

/// Review F2: a condition that fails at run time (an unknown field) dead-letters the job with
/// `automation.condition_error`; it is never a silent skip.
#[tokio::test]
async fn a_condition_error_is_a_dead_letter() {
    let m = pack_with(&[(
        AUTO,
        "    when: \"has(record.data.cancel_requested) && record.data.cancel_requested == true\"",
        "    when: \"record.nope == 1\"",
    )]);
    let Some(w) = world_on(m).await else {
        return;
    };
    let id = w.occurrence(at("2026-12-03T09:00:00Z")).await;
    w.request_cancellation(id).await;
    let r = drain(&Automations::new(w.k.clone()), w.tenant).await;
    assert_eq!(r.dead, 1, "{r:?}");
    let job = &w.jobs_of("requested_cancellation").await[0];
    assert_eq!(
        (job.state.as_str(), job.reason.as_deref()),
        ("dead", Some("automation.condition_error"))
    );
    assert_eq!(w.status(id).await, "planned");
    w.done().await;
}

/// Review F3: a burst of 1,000 jobs due at once, planned after a reminder became due, does not delay the reminder
/// beyond one round: claims take jobs in the order they were planned for.
#[tokio::test]
async fn a_burst_does_not_starve_a_due_reminder() {
    let Some(w) = world().await else {
        return;
    };
    let due = w.occurrence(at("2026-12-02T11:00:00Z")).await; // reminder at 2026-12-01T11:00Z, due at noon
    let mut creates = vec![];
    for i in 0..1000 {
        creates.push(Write::Create {
            entity: "occurrences".into(),
            fields: Record::from([
                ("site_id".to_string(), Value::Uuid(w.net)),
                ("provider_id".to_string(), Value::Uuid(Uuid::new_v4())),
                ("beneficiary_id".to_string(), Value::Uuid(Uuid::new_v4())),
                ("title".to_string(), Value::Text(format!("burst {i}"))),
                (
                    "starts_at".to_string(),
                    Value::Time(at("2026-12-10T09:00:00Z")),
                ),
                (
                    "ends_at".to_string(),
                    Value::Time(at("2026-12-10T10:00:00Z")),
                ),
            ]),
        });
    }
    let made = w.k.batch(&w.admin_ctx(), creates).await.unwrap();
    let cancel = serde_json::json!({ "cancel_requested": true });
    let updates: Vec<Write> = made
        .iter()
        .map(|r| Write::Update {
            entity: "occurrences".into(),
            id: RecordId(match r["id"] {
                Value::Uuid(u) => u,
                _ => panic!(),
            }),
            fields: Record::from([
                ("data".to_string(), Value::Json(cancel.clone())),
                ("version".to_string(), r["version"].clone()),
            ]),
        })
        .collect();
    w.k.batch(&w.admin_ctx(), updates).await.unwrap();
    assert_eq!(w.jobs_of("requested_cancellation").await.len(), 1000);
    let r = Automations::new(w.k.clone())
        .run_once(w.tenant)
        .await
        .unwrap();
    assert_eq!(
        w.runs_of(due, "session_reminder").await,
        1,
        "the reminder waited behind the burst: {r:?}"
    );
    w.done().await;
}

/// Review F4: one schedule firing plans jobs for at most `automations.fanout_max` records; the page past the cap
/// is dead with `automation.fanout_capped`.
#[tokio::test]
async fn a_schedule_firing_is_capped() {
    let Some(w) = world().await else {
        return;
    };
    for i in 0..5 {
        w.occurrence(at("2026-12-02T08:00:00Z") + TimeDelta::minutes(i))
            .await;
    }
    let k = w.kernel_with(&[
        ("automations.fanout_page", serde_json::json!(2)),
        ("automations.fanout_max", serde_json::json!(3)),
    ]);
    let a = Automations::new(k);
    a.run_once(w.tenant).await.unwrap();
    w.clock.set(at("2026-12-01T18:00:00Z") + SECOND);
    drain(&a, w.tenant).await;
    let jobs = w.jobs_of("evening_reminder").await;
    let runs = jobs.iter().filter(|j| j.kind == "run").count();
    assert_eq!(runs, 3, "{jobs:?}");
    let capped: Vec<&JobEntry> = jobs
        .iter()
        .filter(|j| j.reason.as_deref() == Some("automation.fanout_capped"))
        .collect();
    assert_eq!(capped.len(), 1, "{jobs:?}");
    w.done().await;
}

/// Review F5: changing the tenant's zone re-plans pending relative-time jobs in the new zone (the old one is
/// skipped as stale), and does not fire a schedule a second time on a day it already fired.
#[tokio::test]
async fn a_zone_change_replans_and_never_fires_twice() {
    let Some(w) = world().await else {
        return;
    };
    w.clock.set(at("2026-03-25T12:00:00Z"));
    w.occurrence(at("2026-03-29T14:00:00Z")).await; // the day before in UTC: 14:00Z; in Paris: 15:00Z
    assert_eq!(
        w.jobs_of("session_reminder").await[0].next_at,
        at("2026-03-28T14:00:00Z")
    );
    w.setting("tenant.time_zone", serde_json::json!("Europe/Paris"))
        .await;
    let jobs = w.jobs_of("session_reminder").await;
    let states: Vec<(String, DateTime<Utc>)> =
        jobs.iter().map(|j| (j.state.clone(), j.next_at)).collect();
    assert_eq!(states.len(), 2, "{states:?}");
    assert_eq!(jobs[0].reason.as_deref(), Some("automation.stale"));
    assert_eq!(
        (jobs[1].state.as_str(), jobs[1].next_at),
        ("pending", at("2026-03-28T15:00:00Z"))
    );

    // Schedules: today's 18:00 fired in Paris; after a move to New York (18:00 there is later the same day) the
    // same local firing is not planned again.
    w.clock.set(at("2026-12-01T12:00:00Z"));
    let runner = Automations::new(w.k.clone());
    runner.run_once(w.tenant).await.unwrap();
    w.clock.set(at("2026-12-01T17:00:00Z") + SECOND);
    drain(&runner, w.tenant).await;
    w.setting("tenant.time_zone", serde_json::json!("America/New_York"))
        .await;
    w.clock.set(at("2026-12-01T18:00:00Z"));
    assert_eq!(
        runner.run_once(w.tenant).await.unwrap().planned,
        0,
        "today's firing planned again"
    );
    let today = w
        .jobs_of("evening_reminder")
        .await
        .into_iter()
        .filter(|j| j.kind == "fanout" && j.key.contains("2026-12-01T18:00"))
        .count();
    assert_eq!(today, 1);
    w.done().await;
}

/// A record moved after its relative-time job was planned: the old job is skipped as stale and the job the move
/// planned runs, once.
#[tokio::test]
async fn a_moved_record_skips_its_stale_job() {
    let Some(w) = world().await else {
        return;
    };
    let id = w.occurrence(at("2026-12-03T09:00:00Z")).await;
    let moved = Record::from([
        (
            "starts_at".to_string(),
            Value::Time(at("2026-12-03T10:00:00Z")),
        ),
        (
            "ends_at".to_string(),
            Value::Time(at("2026-12-03T11:00:00Z")),
        ),
    ]);
    let moved = w.versioned(id, moved).await;
    w.k.update(&w.admin_ctx(), "occurrences", RecordId(id), moved)
        .await
        .unwrap();
    w.clock.set(at("2026-12-02T11:00:00Z"));
    drain(&Automations::new(w.k.clone()), w.tenant).await;
    let jobs = w.jobs_of("session_reminder").await;
    let got: Vec<(&str, Option<&str>)> = jobs
        .iter()
        .map(|j| (j.state.as_str(), j.reason.as_deref()))
        .collect();
    assert_eq!(got, [("skipped", Some("automation.stale")), ("done", None)]);
    assert_eq!(w.runs_of(id, "session_reminder").await, 1);
    w.done().await;
}

/// Review F7: a zone changed and changed back (UTC → Paris → UTC) leaves exactly one pending reminder, at the
/// original instant. The way back finds the first job's key taken by its skipped row: that row is made pending
/// again, and the job it replaces is skipped only then.
#[tokio::test]
async fn a_zone_round_trip_keeps_one_pending_job() {
    let Some(w) = world().await else {
        return;
    };
    w.clock.set(at("2026-03-25T12:00:00Z"));
    w.occurrence(at("2026-03-29T14:00:00Z")).await;
    w.setting("tenant.time_zone", serde_json::json!("Europe/Paris"))
        .await;
    w.setting("tenant.time_zone", serde_json::json!("UTC"))
        .await;
    let pending: Vec<DateTime<Utc>> = w
        .jobs_of("session_reminder")
        .await
        .iter()
        .filter(|j| j.state == "pending")
        .map(|j| j.next_at)
        .collect();
    assert_eq!(
        pending,
        [at("2026-03-28T14:00:00Z")],
        "the round trip lost or doubled the reminder"
    );
    w.done().await;
}

/// Review F8: a relative-time job a worker holds when the zone changes is not re-planned by the change (only
/// pending jobs are); when it runs it is stale, and the run plans its replacement in the new zone.
#[tokio::test]
async fn a_held_job_is_replanned_when_it_runs_stale() {
    let Some(w) = world().await else {
        return;
    };
    w.clock.set(at("2026-03-25T12:00:00Z"));
    w.occurrence(at("2026-03-29T14:00:00Z")).await;
    w.clock.set(at("2026-03-28T14:00:00Z") + SECOND);
    let runner = Automations::new(w.k.clone());
    let held = runner.claim(w.tenant).await.unwrap();
    assert_eq!(held.len(), 1);
    w.setting("tenant.time_zone", serde_json::json!("Europe/Paris"))
        .await;
    assert_eq!(
        runner.run_job(w.tenant, &held[0]).await.unwrap(),
        JobOutcome::Skipped("automation.stale".into())
    );
    let pending: Vec<DateTime<Utc>> = w
        .jobs_of("session_reminder")
        .await
        .iter()
        .filter(|j| j.state == "pending")
        .map(|j| j.next_at)
        .collect();
    assert_eq!(
        pending,
        [at("2026-03-28T15:00:00Z")],
        "the held job was not re-planned"
    );
    w.done().await;
}

/// Review F10: a re-plan whose replacement key is held by a dead job (here dead at planning, as a chain too deep
/// or a job out of attempts would be) plans nothing live, so the job it would replace stays pending: a zone change
/// never leaves a record without its reminder.
#[tokio::test]
async fn a_replan_onto_a_dead_key_keeps_the_current_job() {
    let Some(w) = world().await else {
        return;
    };
    w.clock.set(at("2026-03-25T12:00:00Z"));
    w.occurrence(at("2026-03-29T14:00:00Z")).await;
    w.setting("tenant.time_zone", serde_json::json!("Europe/Paris"))
        .await;
    let jobs = w.jobs_of("session_reminder").await;
    assert_eq!(jobs.len(), 2);
    // The first job (key of the UTC instant) ends dead.
    w.db.exec(&format!(
        "UPDATE jobs SET state = 'dead', reason = '{{\"code\": \"automation.attempts_exhausted\"}}' WHERE tenant_id = '{}' AND id = '{}'",
        w.tenant.0, jobs[0].id
    ))
    .await;
    w.setting("tenant.time_zone", serde_json::json!("UTC"))
        .await;
    let after: Vec<(String, DateTime<Utc>)> = w
        .jobs_of("session_reminder")
        .await
        .iter()
        .map(|j| (j.state.clone(), j.next_at))
        .collect();
    assert!(
        after.contains(&("pending".to_string(), at("2026-03-28T15:00:00Z"))),
        "the current job was skipped although no live replacement exists: {after:?}"
    );
    w.done().await;
}

/// Record rules hold for flows too (step 3b): the planning principal may cancel, but a record rule the cancelled
/// row breaks refuses the run with the rule's code, dead-lettered, and the occurrence stays planned. The same
/// automation passes on the unpatched pack (`automations_act_with_their_principals_rights_only`).
#[tokio::test]
async fn a_flow_write_is_held_to_the_record_rules() {
    let m = pack_with(&[(
        "packs/tutoring/blueprints/occurrence.yaml",
        "\nrules:\n",
        "\nrules:\n  - { require: \"record.status != 'cancelled'\", refused: occurrence.already_ended }\n",
    )]);
    let Some(w) = world_on(m).await else {
        return;
    };
    let id = w.occurrence(at("2026-12-03T09:00:00Z")).await;
    w.request_cancellation(id).await;
    let r = drain(&Automations::new(w.k.clone()), w.tenant).await;
    assert_eq!(r.dead, 1, "{r:?}");
    let job = &w.jobs_of("requested_cancellation").await[0];
    assert_eq!(
        (job.state.as_str(), job.reason.as_deref()),
        ("dead", Some("occurrence.already_ended")),
        "the flow's cancel was not held to the record rule"
    );
    assert_eq!(w.status(id).await, "planned");
    assert!(w.runs(id).await.is_empty());
    w.done().await;
}

// ---- Follow-ups (branch feat/automations-jobs): module timers on the job table, fan-out filters, pause, shadow.

/// The occurrence module's timer jobs, as the server wires them.
fn occurrence_timers(clock: &Arc<MutClock>) -> mod_occurrences::derived::OccurrenceTimers {
    let c: Arc<dyn Clock> = clock.clone();
    mod_occurrences::derived::OccurrenceTimers::new(c, manifest::tutoring()).unwrap()
}

impl W {
    /// Timer jobs of one record.
    async fn timers_of(&self, record: Uuid) -> Vec<JobEntry> {
        self.db
            .jobs(self.tenant)
            .await
            .into_iter()
            .filter(|j| j.kind == "timer" && j.record == Some(record))
            .collect()
    }
    /// Lifecycle changes on a record's trail into `state`.
    async fn entered(&self, record: Uuid, state: &str) -> usize {
        self.db
            .trail(self.tenant, record)
            .await
            .iter()
            .filter(|t| t.5.as_deref() == Some(state))
            .count()
    }
}

/// Module timers are durable (lesson auto-jobs-1): the create plans them in its own transaction (one per declared
/// instant, keyed by kind, record and instant); a later process — the one that planned them is gone — runs them
/// from the table, two runners at once run each one once, and a finished one never runs again.
#[tokio::test]
async fn module_timers_survive_a_restart_and_fire_once() {
    let Some(w) = world().await else {
        return;
    };
    let start = at("2026-12-01T13:00:00Z");
    let id = w.occurrence(start).await;
    let mut kinds: Vec<(String, String)> = w
        .timers_of(id)
        .await
        .iter()
        .map(|j| (j.flow.clone(), j.state.clone()))
        .collect();
    kinds.sort();
    assert_eq!(
        kinds,
        [
            ("occurrence.derive".to_string(), "pending".to_string()),
            ("occurrence.derive".to_string(), "pending".to_string()),
            (
                "occurrence.timer.provider_late".to_string(),
                "pending".to_string()
            ),
        ],
        "derive at start and end, the late alert at start + 5 minutes"
    );
    // Saving the same instants again plans nothing new.
    let same = w
        .versioned(
            id,
            Record::from([("starts_at".to_string(), Value::Time(start))]),
        )
        .await;
    w.k.update(&w.admin_ctx(), "occurrences", RecordId(id), same)
        .await
        .unwrap();
    assert_eq!(
        w.timers_of(id).await.len(),
        3,
        "the same instants plan nothing new"
    );

    // Only a remote session can miss its tutor.
    w.db.exec(&format!(
        "UPDATE occurrences SET delivery_mode = 'remote' WHERE id = '{id}'"
    ))
    .await;
    // "Restart": two fresh kernel instances and runners, small batches so their rounds interleave.
    w.clock.set(start + TimeDelta::minutes(6));
    let small = [("automations.batch", serde_json::json!(1))];
    let (ka, kb) = (w.kernel_with(&small), w.kernel_with(&small));
    let a = Automations::new(ka.clone()).with_timers(occurrence_timers(&w.clock));
    let b = Automations::new(kb.clone()).with_timers(occurrence_timers(&w.clock));
    let (ra, rb) = tokio::join!(a.drain(w.tenant), b.drain(w.tenant));
    let (ra, rb) = (ra.unwrap(), rb.unwrap());
    assert_eq!(w.status(id).await, "in_progress", "{ra:?} {rb:?}");
    assert_eq!(w.entered(id, "in_progress").await, 1, "derived once");
    let done: Vec<String> = w
        .timers_of(id)
        .await
        .into_iter()
        .filter(|j| j.state == "done")
        .map(|j| j.flow)
        .collect();
    assert_eq!(
        done.len(),
        2,
        "the start's derive and the late alert: {done:?}"
    );
    let steps: Vec<String> =
        w.db.deliveries(w.tenant)
            .await
            .into_iter()
            .filter(|d| d.step.starts_with("provider_late."))
            .map(|d| d.step)
            .collect();
    let unique: std::collections::BTreeSet<&String> = steps.iter().collect();
    assert_eq!(
        unique.len(),
        steps.len(),
        "one row per alert step: {steps:?}"
    );
    assert!(!steps.is_empty(), "the late alert wrote its messages");
    // Nothing runs twice, even after every lease ran out.
    w.db.expire_job_leases(w.tenant).await;
    let again = a.drain(w.tenant).await.unwrap();
    assert_eq!((again.done, again.dead), (0, 0), "{again:?}");
    assert_eq!(w.entered(id, "in_progress").await, 1);
    w.done().await;
}

/// A timer job's module writes and its completion are one transaction: a worker that dies before the commit
/// leaves the status as it was; the job runs once after the lease, and the dead worker's claim changes nothing.
#[tokio::test]
async fn a_crashed_timer_job_leaves_nothing_and_runs_once() {
    let Some(w) = world().await else {
        return;
    };
    let start = at("2026-12-01T13:00:00Z");
    let id = w.occurrence(start).await;
    w.clock.set(start + TimeDelta::minutes(1));
    let a = Automations::new(w.k.clone()).with_timers(occurrence_timers(&w.clock));
    let claimed = a.claim(w.tenant).await.unwrap();
    let job = claimed
        .iter()
        .find(|j| j.kind == crate::automations::JobKind::Timer)
        .expect("the start's derive job is due")
        .clone();
    a.run_then_crash(w.tenant, &job).await.unwrap();
    assert_eq!(
        w.status(id).await,
        "planned",
        "the crashed run's update was rolled back"
    );
    w.db.expire_job_leases(w.tenant).await;
    let b = Automations::new(w.k.clone()).with_timers(occurrence_timers(&w.clock));
    b.drain(w.tenant).await.unwrap();
    assert_eq!(w.status(id).await, "in_progress");
    assert_eq!(
        a.run_job(w.tenant, &job).await.unwrap(),
        JobOutcome::LostLease
    );
    assert_eq!(w.entered(id, "in_progress").await, 1);
    w.done().await;
}

/// A timer job of a runner without a handler for its kind is deferred with its attempt given back (another
/// runner takes it later), never dead.
#[tokio::test]
async fn a_timer_job_without_a_handler_is_deferred() {
    let Some(w) = world().await else {
        return;
    };
    let start = at("2026-12-01T13:00:00Z");
    let id = w.occurrence(start).await;
    w.clock.set(start + TimeDelta::minutes(1));
    let r = Automations::new(w.k.clone()).drain(w.tenant).await.unwrap();
    assert!(r.deferred >= 1 && r.dead == 0, "{r:?}");
    let j = w
        .timers_of(id)
        .await
        .into_iter()
        .find(|j| j.reason.as_deref() == Some("automation.no_handler"))
        .expect("deferred");
    assert_eq!((j.state.as_str(), j.attempts), ("pending", 0), "{j:?}");
    assert!(j.next_at > start + TimeDelta::minutes(1));
    w.done().await;
}

/// A timer job reads its settings on its own connection, after it locked the records it changed: on a second one it
/// would wait for ever once every other connection waits for one of them. Here the job has the only one there is.
#[tokio::test]
async fn a_timer_job_reads_its_settings_on_its_own_connection() {
    const DAYS: ConfigKey = ConfigKey("calendar.closed_days");
    const ZONE: ConfigKey = ConfigKey("tenant.time_zone");
    #[derive(Clone)]
    struct Reads(Arc<Mutex<Vec<serde_json::Value>>>, Option<RequestCtx>);
    impl kernel_api::TimerHandler for Reads {
        fn handles(&self, _: &str) -> bool {
            true
        }
        async fn run<U: Records + Settings>(
            &self,
            unit: &U,
            ctx: &RequestCtx,
            job: &kernel_api::TimerJob,
        ) -> kernel_api::PortResult<()> {
            let soon = std::time::Duration::from_secs(5);
            let of = unit.get(ctx, "occurrences", job.record).await?;
            let Some(Value::Uuid(site)) = of.get("site_id") else {
                panic!("{of:?}")
            };
            let none = Targets::default();
            let zone = tokio::time::timeout(soon, unit.setting_for(ctx, ZONE, &none))
                .await
                .expect("JOB CONNECTION: A SETTING WAITS FOR A SECOND CONNECTION")?;
            let days = tokio::time::timeout(soon, unit.setting_at(ctx, DAYS, *site))
                .await
                .expect("JOB CONNECTION UNIT: A SITE'S VALUE WAITS FOR A SECOND CONNECTION")?;
            // A member who reads both anywhere else: refused, for the unit answers its own principal only.
            let other = self.1.as_ref().unwrap();
            assert!(
                unit.setting_for(other, ZONE, &none).await.is_err(),
                "JOB SETTINGS OTHER: A SETTING FOR ANOTHER PRINCIPAL"
            );
            assert!(
                unit.setting_at(other, DAYS, *site).await.is_err(),
                "JOB SETTINGS OTHER UNIT: A SITE'S VALUE FOR ANOTHER PRINCIPAL"
            );
            self.0.lock().unwrap().extend([zone, days]);
            Ok(())
        }
    }
    let Some(w) = world().await else {
        return;
    };
    let start = at("2026-12-01T13:00:00Z");
    let id = w.occurrence(start).await;
    let later = w.occurrence(start + TimeDelta::hours(3)).await;
    let ctx = w.admin_ctx();
    w.k.set_org_unit_setting(&ctx, DAYS.0, w.net, serde_json::json!(["2026-12-25"]))
        .await
        .unwrap();
    w.setting("tenant.time_zone", serde_json::json!("Europe/Paris"))
        .await;
    let one = Arc::new(w.db.kernel_of(w.clock.clone(), manifest::tutoring(), 1));
    w.clock.set(start + SECOND);
    let reads = Reads(Default::default(), Some(ctx));
    let a = Automations::new(one.clone()).with_timers(reads.clone());
    a.run_once(w.tenant).await.unwrap();
    assert_eq!(
        reads.0.lock().unwrap().clone(),
        [
            serde_json::json!("Europe/Paris"),
            serde_json::json!(["2026-12-25"])
        ],
        "what the agency and the site set"
    );
    assert_eq!(w.status(id).await, "planned", "the reader writes nothing");

    // The module's own jobs, which write and then read: the session starts.
    w.clock.set(start + TimeDelta::hours(3) + SECOND);
    let own = Automations::new(one).with_timers(occurrence_timers(&w.clock));
    tokio::time::timeout(std::time::Duration::from_secs(60), own.drain(w.tenant))
        .await
        .expect("JOB CONNECTION OWN: A MODULE'S JOB WAITS FOR A SECOND CONNECTION")
        .unwrap();
    assert_eq!(w.status(later).await, "in_progress");
    w.done().await;
}

/// The unit a module gets inside a timer job acts as the job's principal only: a call as anyone else is refused,
/// and the job is a dead letter (`access.forbidden`) with nothing written.
#[tokio::test]
async fn a_timer_job_unit_refuses_another_principal() {
    struct Impostor;
    impl kernel_api::TimerHandler for Impostor {
        fn handles(&self, _: &str) -> bool {
            true
        }
        async fn run<U: Records + Settings>(
            &self,
            unit: &U,
            _: &RequestCtx,
            job: &kernel_api::TimerJob,
        ) -> kernel_api::PortResult<()> {
            let someone = RequestCtx::user(job.tenant, ActorId(Uuid::new_v4()));
            let set = Record::from([("title".to_string(), Value::Text("hijacked".into()))]);
            unit.update(&someone, "occurrences", job.record, set)
                .await
                .map(|_| ())
        }
    }
    let Some(w) = world().await else {
        return;
    };
    let start = at("2026-12-01T13:00:00Z");
    let id = w.occurrence(start).await;
    w.clock.set(start + TimeDelta::minutes(1));
    let r = Automations::new(w.k.clone())
        .with_timers(Impostor)
        .drain(w.tenant)
        .await
        .unwrap();
    let due: Vec<JobEntry> = w
        .timers_of(id)
        .await
        .into_iter()
        .filter(|j| j.state != "pending")
        .collect();
    assert!(!due.is_empty(), "{r:?}");
    for j in &due {
        assert_eq!(
            (j.state.as_str(), j.reason.as_deref()),
            ("dead", Some("access.forbidden")),
            "refused as another principal: {j:?}"
        );
    }
    let rec =
        w.k.get(&w.admin_ctx(), "occurrences", RecordId(id))
            .await
            .unwrap();
    assert_eq!(rec["title"], Value::Text("Maths".into()));
    w.done().await;
}

/// GC3: a paused flow's due runs wait (`held`, never claimed, attempts untouched) and resuming runs them once.
/// A platform pause holds every tenant's work and a tenant cannot lift it (additive `flow_set`); a tenant value
/// naming an undeclared automation is refused.
#[tokio::test]
async fn a_paused_flow_holds_its_runs_and_resume_continues_them() {
    let Some(w) = world().await else {
        return;
    };
    let e =
        w.k.set_tenant_setting(
            &w.admin_ctx(),
            "automations.paused",
            serde_json::json!(["nope"]),
        )
        .await
        .expect_err("an undeclared flow is refused");
    assert_eq!(e.reason().code, "config.unknown_flow");

    let id = w.occurrence(at("2026-12-03T09:00:00Z")).await;
    w.setting(
        "automations.paused",
        serde_json::json!(["requested_cancellation"]),
    )
    .await;
    w.request_cancellation(id).await;
    let a = Automations::new(w.k.clone());
    let r = a.drain(w.tenant).await.unwrap();
    assert_eq!((r.held, r.done), (1, 0), "a paused flow's run waits: {r:?}");
    assert_eq!(w.status(id).await, "planned");
    let j = &w.jobs_of("requested_cancellation").await[0];
    assert_eq!((j.state.as_str(), j.attempts), ("held", 0), "{j:?}");
    assert_eq!(
        a.drain(w.tenant).await.unwrap().handled(),
        0,
        "a held job is not claimed"
    );

    // Platform pause: the tenant's empty list does not lift it.
    w.setting("automations.paused", serde_json::json!([])).await;
    let paused = w.kernel_with(&[(
        "automations.paused",
        serde_json::json!(["requested_cancellation"]),
    )]);
    let p = Automations::new(paused).drain(w.tenant).await.unwrap();
    assert_eq!(
        (p.resumed, p.done),
        (0, 0),
        "a tenant cannot lift a platform pause: {p:?}"
    );
    assert_eq!(w.status(id).await, "planned");

    // Resumed everywhere: the held run continues, once (done 3: the cancel it applies plans two message runs).
    let r = a.drain(w.tenant).await.unwrap();
    assert_eq!(
        (r.resumed, r.done),
        (1, 3),
        "resume continues the held run: {r:?}"
    );
    assert_eq!(w.status(id).await, "cancelled");
    assert_eq!(w.runs_of(id, "requested_cancellation").await, 1);
    w.done().await;
}

/// Shadow mode (ADR 008, GC3): a run evaluates its condition and its actions with every check, records what it
/// would do (trail `...@vN.shadow`, job reason `automation.shadow`) and writes and sends nothing: no command, no
/// outbox row, no job planned by the actions. Shadowing comes from the tenant's `automations.shadow` or from the
/// version's `mode: shadow`.
#[tokio::test]
async fn a_shadow_run_records_what_it_would_do_and_writes_nothing() {
    let Some(w) = world().await else {
        return;
    };
    w.setting(
        "automations.shadow",
        serde_json::json!(["requested_cancellation", "session_reminder"]),
    )
    .await;
    let id = w.occurrence(at("2026-12-03T09:00:00Z")).await;
    w.request_cancellation(id).await;
    w.clock.set(at("2026-12-02T09:30:00Z"));
    let r = Automations::new(w.k.clone()).drain(w.tenant).await.unwrap();
    assert_eq!((r.shadowed, r.done), (2, 0), "{r:?}");
    assert_eq!(w.status(id).await, "planned", "the cancel was not written");
    assert!(
        w.db.deliveries(w.tenant).await.is_empty(),
        "nothing was sent"
    );
    let mut runs = w.runs(id).await;
    runs.sort();
    assert_eq!(
        runs,
        [
            "automation.requested_cancellation@v2.shadow",
            "automation.session_reminder@v3.shadow"
        ]
    );
    // The runs that are due: the reminders of the session's report wait for its end.
    let ran = |j: &&JobEntry| j.kind == "run" && j.state != "pending";
    for j in w.db.jobs(w.tenant).await.iter().filter(ran) {
        assert_eq!(j.reason.as_deref(), Some("automation.shadow"), "{j:?}");
    }

    // Declared on the version instead.
    let m = pack_with(&[(
        AUTO,
        "    run_as: planning\n",
        "    run_as: planning\n    mode: shadow\n",
    )]);
    let Some(w2) = world_on(m).await else {
        return;
    };
    let id2 = w2.occurrence(at("2026-12-03T09:00:00Z")).await;
    w2.request_cancellation(id2).await;
    let r = Automations::new(w2.k.clone())
        .drain(w2.tenant)
        .await
        .unwrap();
    assert_eq!(r.shadowed, 1, "{r:?}");
    assert_eq!(w2.status(id2).await, "planned");
    w.done().await;
    w2.done().await;
}

/// A shadow run's refusals are the live ones: an action the principal may not do is a dead letter with its
/// reason in shadow mode too (the checks ran), and still nothing is written.
#[tokio::test]
async fn a_shadow_run_is_refused_like_a_live_one() {
    let m = pack_with(&[(
        "packs/tutoring/access/policies.cedar",
        "principal in Role::\"system_planning\", action in [Action::\"view\", Action::\"edit\"]",
        "principal in Role::\"system_planning\", action == Action::\"view\"",
    )]);
    let Some(w) = world_on(m).await else {
        return;
    };
    w.setting(
        "automations.shadow",
        serde_json::json!(["requested_cancellation"]),
    )
    .await;
    let id = w.occurrence(at("2026-12-03T09:00:00Z")).await;
    w.request_cancellation(id).await;
    let r = Automations::new(w.k.clone()).drain(w.tenant).await.unwrap();
    assert_eq!((r.shadowed, r.dead), (0, 1), "{r:?}");
    assert_eq!(w.status(id).await, "planned");
    w.done().await;
}

/// The declared fan-out filter selects in SQL: one firing plans runs only for the records it matches (planned,
/// starting in the next 24 hours), and the cap counts matching records only.
#[tokio::test]
async fn a_fanout_filter_reads_only_matching_records() {
    let Some(w) = world().await else {
        return;
    };
    let soon = w.occurrence(at("2026-12-02T08:00:00Z")).await;
    let later = w.occurrence(at("2026-12-04T08:00:00Z")).await;
    let cancelled = w.occurrence(at("2026-12-02T09:00:00Z")).await;
    w.k.command(
        &w.admin_ctx(),
        "occurrences",
        RecordId(cancelled),
        "cancel",
        Record::from([(
            "reason".to_string(),
            Value::Text("beneficiary_unavailable".into()),
        )]),
        Record::new(),
    )
    .await
    .unwrap();
    // A cap of one record: without the filter the firing would read three and cap.
    let k = w.kernel_with(&[
        ("automations.fanout_page", serde_json::json!(1)),
        ("automations.fanout_max", serde_json::json!(1)),
    ]);
    let a = Automations::new(k);
    a.run_once(w.tenant).await.unwrap();
    w.clock.set(at("2026-12-01T18:00:00Z") + SECOND);
    a.drain(w.tenant).await.unwrap();
    let jobs = w.jobs_of("evening_reminder").await;
    let runs: Vec<Option<Uuid>> = jobs
        .iter()
        .filter(|j| j.kind == "run")
        .map(|j| j.record)
        .collect();
    assert_eq!(runs, [Some(soon)], "only the matching record: {jobs:?}");
    assert!(
        jobs.iter()
            .all(|j| j.reason.as_deref() != Some("automation.fanout_capped")),
        "the cap counts matching records only: {jobs:?}"
    );
    assert_eq!(w.runs_of(soon, "evening_reminder").await, 1);
    assert_eq!(w.runs_of(later, "evening_reminder").await, 0);
    w.done().await;
}

/// The kernel's half of the load-time check: a filter the manifest type-checks (a string compared with a string)
/// but the table's contract refuses (not a declared state) stops the host at start, not a firing.
#[tokio::test]
async fn a_fanout_filter_the_table_refuses_stops_start_up() {
    let Some(w) = world().await else {
        return;
    };
    w.k.check_fanout_filters()
        .expect("the pack's filters check");
    // Versions 3 and 4 carry the same filter: both are broken.
    let bad = (
        AUTO,
        "filter: \"record.status == 'planned' && record.kind",
        "filter: \"record.status == 'someday' && record.kind",
    );
    let m = pack_with(&[bad, bad]);
    let e =
        w.db.kernel_on(w.clock.clone(), m)
            .check_fanout_filters()
            .unwrap_err();
    assert!(e.to_string().contains("evening_reminder v"), "{e}");
    w.done().await;
}

/// Review F1 (round 1) and F3 (round 2): a refusal whose reason the registry declares `rerun_cures` is retried,
/// whichever way it reached the runner. Postgres aborting a module timer job's transaction comes back through the
/// module's port as `Refused(write.contended)`; a derivation overtaken by concurrent writes more often than it
/// recomputes returns `record.stale`. Either way the job is retried with backoff, never dead-lettered.
#[tokio::test]
async fn a_rerun_curable_refusal_from_a_module_is_retried_not_dead() {
    struct Refuses(kernel_api::PortError);
    impl kernel_api::TimerHandler for Refuses {
        fn handles(&self, _: &str) -> bool {
            true
        }
        async fn run<U: Records + Settings>(
            &self,
            _: &U,
            _: &RequestCtx,
            _: &kernel_api::TimerJob,
        ) -> kernel_api::PortResult<()> {
            Err(self.0.clone())
        }
    }
    let contended: kernel_api::PortError = crate::KernelError::Contended("deadlock".into()).into();
    let stale = kernel_api::PortError::Refused(
        kernel_api::Reason::new("record.stale").with("entity", "occurrences"),
    );
    for e in [contended, stale] {
        let code = e.reason().code;
        let Some(w) = world().await else {
            return;
        };
        let start = at("2026-12-01T13:00:00Z");
        let id = w.occurrence(start).await;
        w.clock.set(start + TimeDelta::minutes(1));
        let r = Automations::new(w.k.clone())
            .with_timers(Refuses(e))
            .run_once(w.tenant)
            .await
            .unwrap();
        assert!(
            r.retried >= 1,
            "a rerun-curable refusal is retried, not dead ({code}): {r:?}"
        );
        let j = w
            .timers_of(id)
            .await
            .into_iter()
            .find(|j| j.attempts == 1)
            .expect("the start's derive job ran once");
        assert_eq!(
            (j.state.as_str(), j.reason.as_deref()),
            ("pending", Some("automation.run_failed")),
            "a rerun-curable refusal is retried, not dead ({code}): {j:?}"
        );
        assert!(
            j.next_at > start + TimeDelta::minutes(1),
            "after the backoff"
        );
        w.done().await;
    }
}

/// Review round 4 (merge of lifecycle variants): the kernel plans a record's derive jobs at its lifecycle
/// variant's instants, as configured, in the create's transaction: a field event at its start and at its end
/// plus the overrun grace (a declared instant), a remote meeting from its join window before the start.
#[tokio::test]
async fn derive_jobs_follow_the_variant_and_its_declared_instants() {
    let Some(w) = world().await else {
        return;
    };
    let start = at("2026-12-01T14:00:00Z");
    let make = |kind: &str| {
        Record::from([
            ("site_id".to_string(), Value::Uuid(w.net)),
            ("provider_id".to_string(), Value::Uuid(Uuid::new_v4())),
            ("beneficiary_id".to_string(), Value::Uuid(Uuid::new_v4())),
            ("title".to_string(), Value::Text("Outing".into())),
            ("starts_at".to_string(), Value::Time(start)),
            (
                "ends_at".to_string(),
                Value::Time(start + TimeDelta::hours(1)),
            ),
            ("kind".to_string(), Value::Text(kind.into())),
            ("delivery_mode".to_string(), Value::Text("remote".into())),
        ])
    };
    let mut planned = vec![];
    for kind in ["field_event", "meeting"] {
        let r =
            w.k.create(&w.admin_ctx(), "occurrences", make(kind))
                .await
                .unwrap();
        let Value::Uuid(id) = r["id"] else { panic!() };
        let mut at: Vec<DateTime<Utc>> = w
            .timers_of(id)
            .await
            .into_iter()
            .filter(|j| j.flow == "occurrence.derive")
            .map(|j| j.next_at)
            .collect();
        at.sort();
        planned.push(at);
    }
    // Declared defaults: join window 10 minutes, overrun grace 15 minutes.
    assert_eq!(
        planned,
        [
            vec![start, start + TimeDelta::minutes(75)],
            vec![
                start - TimeDelta::minutes(10),
                start,
                start + TimeDelta::hours(1)
            ],
        ],
        "derive jobs at the variant's declared instants"
    );
    w.done().await;
}

/// `Write::Timer`: a module plans a timer job of a declared kind on a record it can see, keyed by instant
/// (planning it again is a duplicate); an undeclared kind and a record the caller cannot see are refused.
/// Inside a timer job's unit the planned job commits with the job: a crash before the commit leaves none.
#[tokio::test]
async fn a_module_plans_timers_in_its_unit_of_work() {
    let Some(w) = world().await else {
        return;
    };
    let start = at("2026-12-01T13:00:00Z");
    let id = w.occurrence(start).await;
    let later = start + TimeDelta::hours(5);
    let job = |kind: &str, record: Uuid| kernel_api::TimerJob {
        tenant: w.tenant,
        at: later,
        kind: kind.into(),
        record: RecordId(record),
    };
    let timer = RequestCtx::system(w.tenant, kernel_api::Cause::Timer);
    let plan = |j| w.k.batch(&timer, vec![Write::Timer(j)]);
    let first = plan(job("occurrence.derive", id)).await.unwrap();
    let again = plan(job("occurrence.derive", id)).await.unwrap();
    assert_eq!(
        (&first[0]["duplicate"], &again[0]["duplicate"]),
        (&Value::Bool(false), &Value::Bool(true))
    );
    let e = plan(job("occurrence.anything", id))
        .await
        .expect_err("an undeclared timer kind is refused");
    assert_eq!(
        e.reason().code,
        "automation.spec_invalid",
        "an undeclared timer kind is refused"
    );
    let e = plan(job("occurrence.derive", Uuid::new_v4()))
        .await
        .expect_err("a timer on a record the caller cannot see is refused");
    assert_eq!(
        e,
        kernel_api::PortError::NotFound,
        "a timer on a record the caller cannot see is refused"
    );

    // Inside a job: planned with the job's writes, rolled back with them.
    struct PlansNext(DateTime<Utc>);
    impl kernel_api::TimerHandler for PlansNext {
        fn handles(&self, _: &str) -> bool {
            true
        }
        async fn run<U: Records + Settings>(
            &self,
            unit: &U,
            ctx: &RequestCtx,
            job: &kernel_api::TimerJob,
        ) -> kernel_api::PortResult<()> {
            let next = kernel_api::TimerJob {
                at: self.0,
                ..job.clone()
            };
            unit.batch(ctx, vec![Write::Timer(next)]).await.map(|_| ())
        }
    }
    let next = start + TimeDelta::hours(9);
    w.clock.set(start + TimeDelta::minutes(1));
    let a = Automations::new(w.k.clone()).with_timers(PlansNext(next));
    let claimed = a.claim(w.tenant).await.unwrap();
    let due = claimed
        .iter()
        .find(|j| j.kind == crate::automations::JobKind::Timer)
        .expect("a due timer job")
        .clone();
    a.run_then_crash(w.tenant, &due).await.unwrap();
    let at_next = |jobs: Vec<JobEntry>| jobs.iter().any(|j| j.next_at == next);
    assert!(
        !at_next(w.timers_of(id).await),
        "the crashed job's planned timer is rolled back"
    );
    w.db.expire_job_leases(w.tenant).await;
    a.drain(w.tenant).await.unwrap();
    assert!(
        at_next(w.timers_of(id).await),
        "the job's planned timer commits with it"
    );
    w.done().await;
}

/// Worker drain (ADR 027): a runner asked to stop claims nothing; jobs stay as they were.
#[tokio::test]
async fn a_stopped_runner_claims_nothing() {
    let Some(w) = world().await else {
        return;
    };
    for i in 0..3 {
        w.occurrence(at("2026-12-03T09:00:00Z") + TimeDelta::minutes(i))
            .await;
    }
    w.clock.set(at("2026-12-02T10:00:00Z"));
    let stop = crate::Stop::default();
    stop.request();
    let a = Automations::new(w.k.clone()).with_stop(stop);
    assert_eq!(
        a.run_once(w.tenant).await.unwrap(),
        crate::RunReport::default()
    );
    assert!(
        a.run_all().await.is_empty(),
        "a stopped runner visits no tenant"
    );
    let jobs = w.jobs_of("session_reminder").await;
    assert_eq!(jobs.len(), 3);
    assert!(
        jobs.iter().all(|j| j.state == "pending" && j.attempts == 0),
        "a stopped runner claimed: {jobs:?}"
    );
    w.done().await;
}

/// A stop mid-batch: the job running finishes, the claimed jobs not started are given back at once (pending, due
/// as before, attempt not counted), and another worker runs each of them exactly once without waiting for a lease.
#[tokio::test]
async fn a_stop_mid_batch_finishes_the_running_job_and_gives_the_rest_back() {
    let Some(w) = world().await else {
        return;
    };
    let mut ids = vec![];
    for i in 0..5 {
        ids.push(
            w.occurrence(at("2026-12-03T09:00:00Z") + TimeDelta::minutes(i))
                .await,
        );
    }
    w.clock.set(at("2026-12-02T10:00:00Z"));
    let before = w.jobs_of("session_reminder").await;
    let five = [("automations.batch", serde_json::json!(5))];
    let a = Automations::new(w.kernel_with(&five)).stop_after(1);
    let r = a.run_once(w.tenant).await.unwrap();
    assert_eq!((r.done, r.released), (1, 4), "{r:?}");
    let after = w.jobs_of("session_reminder").await;
    let pending: Vec<_> = after.iter().filter(|j| j.state == "pending").collect();
    assert_eq!(
        pending.len(),
        4,
        "the claimed jobs not started were not given back: {after:?}"
    );
    for j in &pending {
        let b = before.iter().find(|x| x.id == j.id).unwrap();
        assert_eq!(
            (j.attempts, j.next_at, &j.reason),
            (0, b.next_at, &b.reason),
            "given back as it was"
        );
    }
    // Another worker takes them now: no lease to wait for.
    let b = Automations::new(w.k.clone());
    assert_eq!(drain(&b, w.tenant).await.done, 4);
    for id in &ids {
        assert_eq!(
            w.runs(*id).await,
            ["automation.session_reminder@v3"],
            "{id}"
        );
    }
    w.done().await;
}

/// After the grace period a run is cut off (its transaction rolled back): `release_held` gives back every job the
/// stopping worker still holds, and only its own; another worker runs them at once, each once.
#[tokio::test]
async fn release_held_gives_back_only_the_stopping_workers_jobs() {
    let Some(w) = world().await else {
        return;
    };
    let mut ids = vec![];
    for i in 0..3 {
        ids.push(
            w.occurrence(at("2026-12-03T09:00:00Z") + TimeDelta::minutes(i))
                .await,
        );
    }
    w.clock.set(at("2026-12-02T10:00:00Z"));
    let two = [("automations.batch", serde_json::json!(2))];
    let a = Automations::new(w.kernel_with(&two));
    let held = a.claim(w.tenant).await.unwrap();
    assert_eq!(held.len(), 2);
    a.run_then_crash(w.tenant, &held[0]).await.unwrap();
    let other = Automations::new(w.kernel_with(&two));
    assert_eq!(other.claim(w.tenant).await.unwrap().len(), 1);

    let released: usize = a
        .release_held()
        .await
        .into_iter()
        .map(|(_, r)| r.unwrap())
        .sum();
    assert_eq!(
        released, 2,
        "release_held gives back the stopping worker's jobs and no other worker's"
    );
    let jobs = w.jobs_of("session_reminder").await;
    let states: Vec<(&str, i64)> = jobs
        .iter()
        .map(|j| (j.state.as_str(), j.attempts))
        .collect();
    assert_eq!(
        states.iter().filter(|s| **s == ("pending", 0)).count(),
        2,
        "the stopping worker's jobs are given back: {jobs:?}"
    );
    assert_eq!(
        states.iter().filter(|s| s.0 == "running").count(),
        1,
        "another worker's lease is not touched: {jobs:?}"
    );
    let b = Automations::new(w.k.clone());
    assert_eq!(drain(&b, w.tenant).await.done, 2);
    w.done().await;
}

/// ADR 008 amendment of 22 Dec: a tenant turns off only a flow whose live version declares `can_turn_off`, and sets
/// only the timing fields the live version declares tunable, inside their ranges. A version that declares nothing
/// (the pack as shipped) lets a tenant change nothing.
#[tokio::test]
async fn a_tenant_changes_only_what_the_live_version_allows() {
    let rel = live("session_reminder");
    let sch = live("evening_reminder");
    let tuned = pack_with(&[
        (
            AUTO,
            &rel,
            &format!(
                "{rel}    tenant: {{ can_turn_off: true, offset: {{ days: {{ min: -3, max: -1 }} }} }}\n"
            ),
        ),
        (
            AUTO,
            &sch,
            &format!("{sch}    tenant: {{ at: {{ from: \"16:00\", to: \"20:00\" }} }}\n"),
        ),
    ]);
    let Some(w) = world_on(tuned).await else {
        return;
    };
    let code = |r: Result<(), kernel_api::PortError>| r.err().map(|e| e.reason().code.clone());
    let set = |key: &'static str, v: serde_json::Value| {
        let w = &w;
        async move {
            w.k.set_tenant_setting(&w.admin_ctx(), key, v)
                .await
                .map(|_| ())
        }
    };
    use serde_json::json;
    // Allowed: off for a flow that declares it, a timing inside its ranges.
    assert_eq!(
        code(set("automations.off", json!(["session_reminder"])).await),
        None
    );
    assert_eq!(
        code(
            set(
                "automations.timing",
                json!({ "session_reminder": { "offset": { "days": -2 } }, "evening_reminder": { "at": "19:30" } })
            )
            .await
        ),
        None
    );
    // Setting a timing runs its checks (an undeclared flow is refused by nothing else).
    assert_eq!(
        code(set("automations.timing", json!({ "nope": { "at": "10:00" } })).await).as_deref(),
        Some("config.unknown_flow"),
        "A TIMING WAS SET UNCHECKED"
    );
    for (key, v, want, wall) in [
        (
            "automations.off",
            json!(["evening_reminder"]),
            "automations.not_optional",
            "A FLOW THE PACK NEEDS WAS TURNED OFF",
        ),
        (
            "automations.off",
            json!(["nope"]),
            "config.unknown_flow",
            "AN UNDECLARED FLOW WAS TURNED OFF",
        ),
        (
            "automations.timing",
            json!({ "session_reminder": { "offset": { "days": -5 } } }),
            "automations.timing_out_of_range",
            "AN OFFSET OUTSIDE ITS RANGE WAS ACCEPTED",
        ),
        (
            "automations.timing",
            json!({ "session_reminder": { "offset": { "minutes": -60 } } }),
            "automations.not_tunable",
            "AN OFFSET UNIT THE VERSION DOES NOT OPEN WAS ACCEPTED",
        ),
        (
            "automations.timing",
            json!({ "evening_reminder": { "at": "21:00" } }),
            "automations.timing_out_of_range",
            "A TIME OUTSIDE ITS RANGE WAS ACCEPTED",
        ),
        (
            "automations.timing",
            json!({ "evening_reminder": { "at": "1:00" } }),
            "automations.timing_out_of_range",
            "A ONE-DIGIT HOUR OUTSIDE THE RANGE WAS ACCEPTED AS TEXT",
        ),
        (
            "automations.timing",
            json!({ "evening_reminder": { "days": ["mon"] } }),
            "automations.not_tunable",
            "DAYS THE VERSION DOES NOT OPEN WERE ACCEPTED",
        ),
        (
            "automations.timing",
            json!({ "report_nudge": { "at": "10:00" } }),
            "automations.not_tunable",
            "A FLOW WITHOUT A TENANT BLOCK WAS RETIMED",
        ),
        (
            "automations.timing",
            json!({ "session_reminder": { "offset": { "days": -2 }, "at": "10:00" } }),
            "config.bad_value",
            "A MIXED TIMING WAS ACCEPTED",
        ),
    ] {
        assert_eq!(code(set(key, v).await).as_deref(), Some(want), "{wall}");
    }
    // A draft is held to the same checks when it is saved.
    let base = w.k.config_draft(&w.admin_ctx()).await.unwrap().version;
    let draft = crate::config_versions::ConfigDraft {
        base_version: base,
        changes: [(
            "automations.timing".to_string(),
            Some(json!({ "evening_reminder": { "at": "21:00" } })),
        )]
        .into(),
    };
    let e =
        w.k.save_config_draft(&w.admin_ctx(), draft)
            .await
            .expect_err("A DRAFT TIMING OUTSIDE ITS RANGE WAS SAVED");
    assert!(
        format!("{:?}", e.reason()).contains("automations.timing_out_of_range"),
        "A DRAFT TIMING OUTSIDE ITS RANGE WAS SAVED: {e:?}"
    );
    w.done().await;
    // The pack as shipped declares nothing: nothing is changeable.
    let Some(w) = world().await else {
        return;
    };
    let e =
        w.k.set_tenant_setting(
            &w.admin_ctx(),
            "automations.off",
            json!(["session_reminder"]),
        )
        .await
        .expect_err("THE SHIPPED PACK LET A FLOW BE TURNED OFF");
    assert_eq!(e.reason().code, "automations.not_optional");
    w.done().await;
}

/// The tutoring pack with a `tenant:` block on the live session reminder (relative time, a day offset) and on the live
/// evening reminder (schedule, time and days).
fn tuned(rel: &str, sch: &str) -> &'static Manifest {
    let r = live("session_reminder");
    let s = live("evening_reminder");
    pack_with(&[
        (AUTO, &r, &format!("{r}    tenant: {rel}\n")),
        (AUTO, &s, &format!("{s}    tenant: {sch}\n")),
    ])
}

const REL_TUNED: &str = "{ can_turn_off: true, offset: { days: { min: -3, max: -1 } } }";
const SCH_TUNED: &str =
    "{ can_turn_off: true, at: { from: \"16:00\", to: \"20:00\" }, days: true }";

/// The schedule firings of the evening reminder whose key holds `day`: (local date and time, state, reason).
async fn fired(w: &W, day: &str) -> Vec<(String, String, Option<String>)> {
    w.jobs_of("evening_reminder")
        .await
        .into_iter()
        .filter(|j| j.kind == "fanout" && j.key.contains(day))
        .map(|j| {
            (
                j.key.rsplit('/').next().unwrap().to_string(),
                j.state,
                j.reason,
            )
        })
        .collect()
}

/// The planned instants of the pending jobs of `flow` of `kind`.
async fn pending(w: &W, flow: &str, kind: &str) -> Vec<DateTime<Utc>> {
    w.jobs_of(flow)
        .await
        .iter()
        .filter(|j| j.kind == kind && j.state == "pending")
        .map(|j| at(j.event_at.as_deref().unwrap()))
        .collect()
}

/// ADR 008 amendment of 22 Dec, point 1: a due job of a flow the tenant turned off is skipped (`automation.off`)
/// and never runs later, not after the flow is on again, not when a re-plan lands on its key (REVIVE leaves it).
#[tokio::test]
async fn an_off_flow_skips_its_due_job_and_never_runs_it_later() {
    let Some(w) = world_on(tuned(REL_TUNED, SCH_TUNED)).await else {
        return;
    };
    let id = w.occurrence(at("2026-12-03T09:00:00Z")).await; // reminder due 2 Dec 09:00Z
    w.setting("automations.off", serde_json::json!(["session_reminder"]))
        .await;
    let a = Automations::new(w.k.clone());
    w.clock.set(at("2026-12-02T09:00:00Z") + SECOND);
    drain(&a, w.tenant).await;
    let j = &w.jobs_of("session_reminder").await[0];
    assert_eq!(
        (j.state.as_str(), j.reason.as_deref()),
        ("skipped", Some("automation.off")),
        "AN OFF FLOW RAN: {j:?}"
    );
    assert_eq!(
        w.runs_of(id, "session_reminder").await,
        0,
        "AN OFF FLOW RAN"
    );
    // On again; the record moves away and back, so the job it moved to runs stale and re-plans onto the skipped key.
    w.setting("automations.off", serde_json::json!([])).await;
    for h in ["10", "09"] {
        let moved = Record::from([
            (
                "starts_at".to_string(),
                Value::Time(at(&format!("2026-12-03T{h}:00:00Z"))),
            ),
            (
                "ends_at".to_string(),
                Value::Time(at(&format!("2026-12-03T{h}:00:00Z")) + TimeDelta::hours(1)),
            ),
        ]);
        let moved = w.versioned(id, moved).await;
        w.k.update(&w.admin_ctx(), "occurrences", RecordId(id), moved)
            .await
            .unwrap();
    }
    w.clock.set(at("2026-12-02T10:00:00Z") + SECOND);
    drain(&a, w.tenant).await;
    assert_eq!(
        w.runs_of(id, "session_reminder").await,
        0,
        "A JOB SKIPPED AS OFF RAN LATER"
    );
    let first = &w.jobs_of("session_reminder").await[0];
    assert_eq!(first.reason.as_deref(), Some("automation.off"), "{first:?}");
    // A schedule firing of an off flow is skipped too, and takes no day.
    w.setting("automations.off", serde_json::json!(["evening_reminder"]))
        .await;
    w.clock.set(at("2026-12-02T12:00:00Z"));
    a.run_once(w.tenant).await.unwrap();
    w.clock.set(at("2026-12-02T18:00:00Z") + SECOND);
    drain(&a, w.tenant).await;
    let fired: Vec<_> = w
        .jobs_of("evening_reminder")
        .await
        .into_iter()
        .filter(|j| j.key.contains("2026-12-02T18:00"))
        .map(|j| j.reason)
        .collect();
    assert_eq!(
        fired,
        [Some("automation.off".to_string())],
        "AN OFF FLOW FIRED"
    );
    assert_eq!(w.db.count(w.tenant, "automation_days").await, 0);
    w.done().await;
}

/// Point 2, relative time: the tenant's offset plans new jobs; a change re-plans the pending ones in its own
/// transaction (a moved instant already past runs at the next round, once); a held job that missed the re-plan is
/// stale when it runs and is replaced.
#[tokio::test]
async fn a_tenant_offset_plans_and_replans_reminders_once() {
    let Some(w) = world_on(tuned(REL_TUNED, SCH_TUNED)).await else {
        return;
    };
    use serde_json::json;
    let timing = |d: i64| json!({ "session_reminder": { "offset": { "days": d } } });
    // Another tenant's pending reminder: no change of this tenant's timing moves it.
    let other = TenantId(Uuid::new_v4());
    w.db.add_tenant(other, true).await;
    let net2 = Uuid::new_v4();
    w.db.add_org(other, &[(net2, None)]).await;
    let admin2 = ActorId(Uuid::new_v4());
    w.db.bootstrap_member(other, admin2, net2, "coordinator", &[net2])
        .await;
    w.occurrence_in(other, admin2, net2, at("2026-12-05T09:00:00Z"))
        .await;
    let theirs = || async {
        w.db.jobs(other)
            .await
            .into_iter()
            .filter(|j| j.flow == "session_reminder")
            .map(|j| (j.state, j.event_at))
            .collect::<Vec<_>>()
    };
    let before = theirs().await;
    w.setting("automations.timing", timing(-2)).await;
    let a = w.occurrence(at("2026-12-05T09:00:00Z")).await;
    assert_eq!(
        pending(&w, "session_reminder", "run").await,
        [at("2026-12-03T09:00:00Z")],
        "A NEW JOB IGNORED THE TENANT OFFSET"
    );
    // The change re-plans: the job at -2 days is stale, the one at -1 day pending.
    w.setting("automations.timing", timing(-1)).await;
    assert_eq!(
        pending(&w, "session_reminder", "run").await,
        [at("2026-12-04T09:00:00Z")],
        "A TIMING CHANGE LEFT THE OLD JOB"
    );
    assert_eq!(
        theirs().await,
        before,
        "A TIMING CHANGE MOVED ANOTHER TENANT'S JOB"
    );
    // Moved into the past: runs at the next round, once.
    w.clock.set(at("2026-12-03T12:00:00Z"));
    w.setting("automations.timing", timing(-3)).await;
    let runner = Automations::new(w.k.clone());
    drain(&runner, w.tenant).await;
    drain(&runner, w.tenant).await;
    assert_eq!(
        w.runs_of(a, "session_reminder").await,
        1,
        "A MOVED REMINDER DID NOT RUN ONCE"
    );
    let states: Vec<_> = w
        .jobs_of("session_reminder")
        .await
        .into_iter()
        .map(|j| (j.state, j.reason))
        .collect();
    assert_eq!(
        states.iter().filter(|(s, _)| s == "done").count(),
        1,
        "{states:?}"
    );

    // Held while the timing changes (a paused flow is untouched by the re-plan), then run: stale, replaced.
    let b = w.occurrence(at("2026-12-08T09:00:00Z")).await; // -3 days: 5 Dec 09:00Z
    w.setting("automations.paused", json!(["session_reminder"]))
        .await;
    w.clock.set(at("2026-12-05T09:00:00Z") + SECOND);
    drain(&runner, w.tenant).await;
    w.setting("automations.timing", timing(-1)).await;
    w.setting("automations.paused", json!([])).await;
    drain(&runner, w.tenant).await;
    let of_b: Vec<_> = w
        .jobs_of("session_reminder")
        .await
        .into_iter()
        .filter(|j| j.record == Some(b))
        .map(|j| (j.state, j.reason, j.event_at))
        .collect();
    assert_eq!(
        of_b[0].1.as_deref(),
        Some("automation.stale"),
        "A JOB RAN AT A TIMING NO LONGER IN FORCE: {of_b:?}"
    );
    assert_eq!(w.runs_of(b, "session_reminder").await, 0);
    assert_eq!(
        pending(&w, "session_reminder", "run").await,
        [at("2026-12-07T09:00:00Z")]
    );
    w.done().await;
}

/// A tenant moves a reminder by a number: an offset that names a setting (`before`, `after` are the pack's) is
/// refused when set, and one stored before is ignored, so the declared offset plans and a session is still created
/// (review of the merge of 3119ccb3: the named setting would win over the range check).
#[tokio::test]
async fn a_tenant_offset_that_names_a_setting_is_refused_and_one_stored_is_ignored() {
    let Some(w) = world_on(tuned(REL_TUNED, SCH_TUNED)).await else {
        return;
    };
    use serde_json::json;
    let named = [
        json!({ "days": -2, "after": "command.replay_window_minutes" }),
        json!({ "days": -2, "before": "no.such_key" }),
        json!({ "days": -2, "before": "tenant.time_zone" }),
    ];
    for o in &named {
        let e =
            w.k.set_tenant_setting(
                &w.admin_ctx(),
                "automations.timing",
                json!({ "session_reminder": { "offset": o } }),
            )
            .await
            .expect_err("A TENANT OFFSET NAMING A SETTING WAS ACCEPTED");
        assert_eq!(
            e.reason().code,
            "config.bad_value",
            "A TENANT OFFSET NAMING A SETTING WAS ACCEPTED: {o}"
        );
    }
    // Stored before the check (planted): the declared offset, a day before, plans; the create is not refused.
    for (i, o) in named.iter().enumerate() {
        let v = json!({ "session_reminder": { "offset": o } });
        w.db.exec(&format!(
            "DELETE FROM config_values WHERE tenant_id = '{t}' AND key = 'automations.timing'; \
             INSERT INTO config_values (tenant_id, id, key, value) \
             VALUES ('{t}', '{id}', 'automations.timing', '{v}'::jsonb)",
            t = w.tenant.0,
            id = Uuid::new_v4(),
        ))
        .await;
        let day = 10 + 2 * i;
        let id = w.occurrence(at(&format!("2026-12-{day}T09:00:00Z"))).await;
        let planned: Vec<_> = w
            .jobs_of("session_reminder")
            .await
            .into_iter()
            .filter(|j| j.record == Some(id) && j.kind == "run" && j.state == "pending")
            .map(|j| at(j.event_at.as_deref().unwrap()))
            .collect();
        assert_eq!(
            planned,
            [at(&format!("2026-12-{:02}T09:00:00Z", day - 1))],
            "A STORED OFFSET NAMING A SETTING WAS USED: {o}"
        );
    }
    w.done().await;
}

/// The version decides: a newer version that narrows the range plans with its declared offset, and its run's trail
/// says the tenant's timing was ignored (`automation.timing_ignored`).
#[tokio::test]
async fn a_narrower_version_ignores_the_tenant_offset() {
    let Some(w) = world_on(tuned(REL_TUNED, SCH_TUNED)).await else {
        return;
    };
    w.setting(
        "automations.timing",
        serde_json::json!({ "session_reminder": { "offset": { "days": -2 } } }),
    )
    .await;
    // The same database served by a pack whose live version allows only -1 day.
    let narrow = tuned("{ offset: { days: { min: -1, max: -1 } } }", SCH_TUNED);
    // It does not let a tenant turn the flow off: the stored value does not stop its jobs.
    w.setting("automations.off", serde_json::json!(["session_reminder"]))
        .await;
    let k = Arc::new(w.db.kernel_on(w.clock.clone(), narrow));
    let id = occurrence_on(&k, w.tenant, w.admin, w.net, at("2026-12-05T09:00:00Z")).await;
    assert_eq!(
        pending(&w, "session_reminder", "run").await,
        [at("2026-12-04T09:00:00Z")],
        "A VERSION USED A TIMING IT DOES NOT ALLOW"
    );
    w.clock.set(at("2026-12-04T09:00:00Z") + SECOND);
    drain(&Automations::new(k.clone()), w.tenant).await;
    assert_eq!(
        w.runs_of(id, "session_reminder").await,
        1,
        "A VERSION WITHOUT CAN_TURN_OFF WAS TURNED OFF"
    );
    let inputs =
        w.db.trail_inputs(w.tenant, id, "automation.session_reminder@")
            .await;
    assert_eq!(
        inputs,
        [Some(
            serde_json::json!({ "reason": "automation.timing_ignored" })
        )],
        "THE TRAIL DOES NOT SAY THE TIMING WAS IGNORED"
    );
    w.done().await;
}

/// Point 3, schedules: the tenant's time and days plan the firing; a change before the firing replaces it (a new
/// time already past today runs late, once); a change after it never fires the flow a second time that day
/// (`automation.already_fired_today`, the `automation_days` row); a held firing that missed the change is stale.
#[tokio::test]
async fn a_tenant_schedule_fires_once_a_day_whatever_the_order() {
    let Some(w) = world_on(tuned(REL_TUNED, SCH_TUNED)).await else {
        return;
    };
    use serde_json::json;
    let at_ = |t: &str| json!({ "evening_reminder": { "at": t } });
    let runner = Automations::new(w.k.clone());
    // Tuesday 1 Dec, noon UTC. Planned at the tenant's time.
    w.setting("automations.timing", at_("19:30")).await;
    runner.run_once(w.tenant).await.unwrap();
    assert_eq!(
        pending(&w, "evening_reminder", "fanout").await,
        [at("2026-12-01T19:30:00Z")],
        "A FIRING IGNORED THE TENANT TIME"
    );
    // Changed before the firing, to a time already past: the 19:30 firing is stale, 17:00 runs late, once.
    let tue = w.occurrence(at("2026-12-02T09:00:00Z")).await;
    w.clock.set(at("2026-12-01T17:30:00Z"));
    w.setting("automations.timing", at_("17:00")).await;
    assert!(
        !pending(&w, "evening_reminder", "fanout")
            .await
            .contains(&at("2026-12-01T19:30:00Z")),
        "A TIMING CHANGE LEFT THE OLD FIRING"
    );
    drain(&runner, w.tenant).await;
    assert_eq!(
        w.runs_of(tue, "evening_reminder").await,
        1,
        "A RETIMED FIRING DID NOT RUN LATE ONCE"
    );
    // Changed after the firing, to a later time today: it fires no second time.
    w.setting("automations.timing", at_("19:00")).await;
    w.clock.set(at("2026-12-01T19:00:00Z") + SECOND);
    drain(&runner, w.tenant).await;
    assert_eq!(
        w.runs_of(tue, "evening_reminder").await,
        1,
        "A FLOW FIRED TWICE THE SAME DAY"
    );
    let mut today = fired(&w, "2026-12-01").await;
    today.sort();
    let want = |t: &str, s: &str, r: Option<&str>| {
        (
            format!("2026-12-01T{t}"),
            s.to_string(),
            r.map(String::from),
        )
    };
    assert_eq!(
        today,
        [
            want("17:00", "done", None),
            want("19:00", "skipped", Some("automation.already_fired_today")),
            want("19:30", "skipped", Some("automation.stale")),
        ],
        "{today:?}"
    );
    assert_eq!(w.db.count(w.tenant, "automation_days").await, 1);

    // Days: Wednesday only. Thursday's firing is planned for the next Wednesday.
    w.setting(
        "automations.timing",
        json!({ "evening_reminder": { "at": "18:00", "days": ["wed"] } }),
    )
    .await;
    w.clock.set(at("2026-12-03T12:00:00Z"));
    drain(&runner, w.tenant).await;
    assert_eq!(
        pending(&w, "evening_reminder", "fanout").await,
        [at("2026-12-09T18:00:00Z")],
        "A FIRING IGNORED THE TENANT DAYS"
    );

    // Held while the time changes, resumed before the new time: the old firing is stale on its first page, the
    // new one fires at its time.
    w.setting("automations.timing", at_("18:00")).await;
    w.setting("automations.paused", json!(["evening_reminder"]))
        .await;
    w.clock.set(at("2026-12-04T12:00:00Z"));
    runner.run_once(w.tenant).await.unwrap();
    w.clock.set(at("2026-12-04T18:00:00Z") + SECOND);
    drain(&runner, w.tenant).await;
    w.setting("automations.timing", at_("19:00")).await;
    w.clock.set(at("2026-12-04T18:30:00Z"));
    w.setting("automations.paused", json!([])).await;
    drain(&runner, w.tenant).await;
    let fri = fired(&w, "2026-12-04T18:00").await;
    assert_eq!(
        fri[0].2.as_deref(),
        Some("automation.stale"),
        "A HELD FIRING RAN AT A TIME NO LONGER IN FORCE: {fri:?}"
    );
    w.clock.set(at("2026-12-04T19:00:00Z") + SECOND);
    drain(&runner, w.tenant).await;
    assert_eq!(fired(&w, "2026-12-04T19:00").await[0].1, "done");
    w.done().await;
}

/// rev6 #173 point 3: what the console's read says of each flow, beside what the route test covers. With a draft
/// retiming two reminder flows and the schedule, the burst counts, per flow, its own pending jobs that would be due at
/// once (not one due later, not another flow's) and the schedule's late firing today. Read by a kernel whose versions
/// allow none of it: the tenant's off and timing are flagged ignored, and a platform pause shows at its level.
#[tokio::test]
async fn the_console_read_counts_each_flows_burst_and_flags_what_is_ignored() {
    let other = "  - id: other_reminder\n    version: 1\n    label: automation.session_reminder\n    run_as: reminders\n    \
                 tenant: { offset: { days: { min: -3, max: -1 } } }\n    \
                 trigger: { relative_time: { entity: occurrence, field: starts_at, offset: { days: -1 } } }\n    \
                 actions:\n      - notify:\n          id: tell_beneficiary\n          to: beneficiary_id\n          \
                 channel: in_app\n          template: message.occurrence.reminder\n          purpose: session_updates\n          \
                 payload: { title: title, starts_at: starts_at }\n  - id: report_nudge\n    version: 2\n";
    let r = live("session_reminder");
    let s = live("evening_reminder");
    let m = pack_with(&[
        (AUTO, &r, &format!("{r}    tenant: {REL_TUNED}\n")),
        (AUTO, &s, &format!("{s}    tenant: {SCH_TUNED}\n")),
        (AUTO, "  - id: report_nudge\n    version: 2\n", other),
    ]);
    let Some(w) = world_on(m).await else {
        return;
    };
    use serde_json::json;
    let runner = Automations::new(w.k.clone());
    // Tuesday 1 Dec, 17:00 UTC: the evening firing is planned at the tenant's 19:30.
    w.clock.set(at("2026-12-01T17:00:00Z"));
    w.setting("automations.off", json!(["session_reminder"]))
        .await;
    w.setting(
        "automations.timing",
        json!({ "evening_reminder": { "at": "19:30" } }),
    )
    .await;
    runner.run_once(w.tenant).await.unwrap();
    // One reminder due at 18:00 today, two due next week: right, each flow's burst is 1; counting the jobs not due
    // at once gives 3, counting the other flow's gives 2.
    w.occurrence(at("2026-12-02T18:00:00Z")).await;
    w.occurrence(at("2026-12-11T12:00:00Z")).await;
    w.occurrence(at("2026-12-12T12:00:00Z")).await;
    let ctx = w.admin_ctx();
    let version = w.k.automations_doc(&ctx).await.unwrap().version;
    let two_days = json!({ "offset": { "days": -2 } });
    w.k.save_config_draft(
        &ctx,
        crate::config_versions::ConfigDraft {
            base_version: version,
            changes: [(
                "automations.timing".to_string(),
                Some(json!({
                    "session_reminder": two_days, "other_reminder": two_days,
                    "evening_reminder": { "at": "16:00" },
                })),
            )]
            .into(),
        },
    )
    .await
    .unwrap();
    let d = w.k.automations_doc(&ctx).await.unwrap();
    let burst = |id: &str| d.flows.iter().find(|f| f.id == id).and_then(|f| f.burst);
    for id in ["session_reminder", "other_reminder"] {
        let got = burst(id);
        assert_ne!(got, Some(3), "{id}: A BURST COUNTED JOBS NOT DUE AT ONCE");
        assert_ne!(got, Some(2), "{id}: A BURST COUNTED ANOTHER FLOW'S JOBS");
        assert_eq!(got, Some(1), "{id}");
    }
    assert_eq!(
        burst("evening_reminder"),
        Some(1),
        "A SCHEDULE'S LATE FIRING IS NOT IN THE BURST"
    );

    // The plain pack allows none of it, and the platform pauses the evening reminder.
    let narrow =
        w.db.kernel_on(w.clock.clone(), manifest::tutoring())
            .with_platform_setting("automations.paused", json!(["evening_reminder"]))
            .unwrap();
    let d = narrow.automations_doc(&ctx).await.unwrap();
    let flow = |id: &str| d.flows.iter().find(|f| f.id == id).unwrap().clone();
    let (rel, sch) = (flow("session_reminder"), flow("evening_reminder"));
    // `off` is what applies: this version cannot be turned off, so it runs, and the stored value shows as ignored.
    assert!(
        !rel.off && rel.off_ignored,
        "AN OFF THIS VERSION CANNOT TAKE IS NOT FLAGGED: {rel:?}"
    );
    assert!(
        sch.timing_ignored,
        "A TIMING THIS VERSION DOES NOT ALLOW IS NOT FLAGGED: {sch:?}"
    );
    assert!(
        sch.paused.platform && !sch.paused.tenant,
        "A PLATFORM PAUSE IS NOT SHOWN: {sch:?}"
    );
    w.done().await;
}

/// rev6 #173: a schedule's time or days changed and changed back before the firing (or the setting removed) is the
/// firing it was: it runs once that day, not never. The replacement finds its key skipped as stale and revives it.
#[tokio::test]
async fn a_schedule_moved_and_moved_back_still_fires_once() {
    let Some(w) = world_on(tuned(REL_TUNED, SCH_TUNED)).await else {
        return;
    };
    use serde_json::json;
    let runner = Automations::new(w.k.clone());
    let cases = [
        // Tuesday: the time moved and moved back.
        (
            "2026-12-01",
            "2026-12-02T09:00:00Z",
            json!({ "evening_reminder": { "at": "19:00" } }),
            json!({ "evening_reminder": { "at": "18:00" } }),
        ),
        // Wednesday: the days changed to skip today, then the setting removed.
        (
            "2026-12-02",
            "2026-12-03T09:00:00Z",
            json!({ "evening_reminder": { "days": ["thu"] } }),
            json!({}),
        ),
        // Thursday: the time moved, then the setting removed.
        (
            "2026-12-03",
            "2026-12-04T09:00:00Z",
            json!({ "evening_reminder": { "at": "19:30" } }),
            json!({}),
        ),
    ];
    for (day, session, away, back) in cases {
        w.clock.set(at(&format!("{day}T12:00:00Z")));
        let occ = w.occurrence(at(session)).await;
        drain(&runner, w.tenant).await;
        w.setting("automations.timing", away).await;
        w.setting("automations.timing", back).await;
        assert!(
            pending(&w, "evening_reminder", "fanout")
                .await
                .contains(&at(&format!("{day}T18:00:00Z"))),
            "{day}: THE FIRING MOVED BACK IS NOT PENDING"
        );
        w.clock.set(at(&format!("{day}T18:00:00Z")) + SECOND);
        drain(&runner, w.tenant).await;
        assert_eq!(
            w.runs_of(occ, "evening_reminder").await,
            1,
            "{day}: A FIRING MOVED AND MOVED BACK LOST ITS DAY"
        );
    }
    w.done().await;
}

/// The day is taken in the first page's transaction (point 3): a first page that crashes before its commit leaves
/// the day free, and its retry takes it and runs the firing once.
#[tokio::test]
async fn a_crashed_first_page_leaves_the_day_free_and_runs_once() {
    let Some(w) = world_on(tuned(REL_TUNED, SCH_TUNED)).await else {
        return;
    };
    let id = w.occurrence(at("2026-12-02T09:00:00Z")).await;
    let a = Automations::new(w.k.clone());
    a.run_once(w.tenant).await.unwrap();
    w.clock.set(at("2026-12-01T18:00:00Z") + SECOND);
    let claimed = a.claim(w.tenant).await.unwrap();
    let first = claimed
        .iter()
        .find(|j| j.flow == "evening_reminder")
        .unwrap_or_else(|| panic!("{claimed:?}"));
    a.run_then_crash(w.tenant, first).await.unwrap();
    assert_eq!(
        w.db.count(w.tenant, "automation_days").await,
        0,
        "A CRASHED FIRING KEPT THE DAY"
    );
    w.db.expire_job_leases(w.tenant).await;
    drain(&a, w.tenant).await;
    assert_eq!(w.runs_of(id, "evening_reminder").await, 1);
    assert_eq!(w.db.count(w.tenant, "automation_days").await, 1);
    w.done().await;
}
