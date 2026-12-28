//! Command checks (ADR 047) on a real database: a check a command declares runs on every path that runs the
//! command (the edge, its idempotent replay, a batch and a dry run, a cascade, a flow, a timer job), in the command's
//! own transaction, as its declared principal only, and its refusal is the command's answer. No check installed: the
//! command is refused. The probe here stands in for the scheduling module's `scheduling.closed_day`; the real check
//! is tested over HTTP in `crates/server/tests/closed_day_move.rs`.
use std::sync::{Arc, Mutex};

use chrono::{DateTime, TimeDelta, Utc};
use kernel_api::{
    ActorId, CheckCall, Clock, CommandCheck, ConfigKey, ListQuery, Op, PortError, PortResult,
    Reason, Record, RecordId, Records, RequestCtx, Settings, TenantId, Value, Write,
    targets::Targets,
};
use manifest::{Manifest, Sources};
use serde_json::json;
use uuid::Uuid;

use crate::config_versions::ConfigDraft;
use crate::testkit::TestDb;
use crate::{Automations, Kernel};

const NOON: &str = "2026-12-01T12:00:00Z";
const CHECK: &str = "scheduling.closed_day";
/// The name of the holiday a batch creates before its move: the check sees it in the batch's transaction.
const HOLIDAY: &str = "Probe holiday";

struct FixedClock(DateTime<Utc>);
impl Clock for FixedClock {
    fn now(&self, _: TenantId) -> DateTime<Utc> {
        self.0
    }
}

fn at(s: &str) -> DateTime<Utc> {
    DateTime::parse_from_rfc3339(s).unwrap().with_timezone(&Utc)
}

/// What the probe saw, and whether it refuses (all moves, or only that of one record).
#[derive(Default)]
struct Seen {
    refuse: bool,
    refuse_only: Option<Uuid>,
    /// (record, the holidays named HOLIDAY the check read, the principal it was given)
    calls: Vec<(Uuid, usize, RequestCtx)>,
}

#[derive(Clone, Default)]
struct Probe(Arc<Mutex<Seen>>);

impl Probe {
    fn refuse(&self, on: bool) {
        self.0.lock().unwrap().refuse = on;
    }
    fn calls(&self) -> Vec<(Uuid, usize, RequestCtx)> {
        self.0.lock().unwrap().calls.clone()
    }
}

impl CommandCheck for Probe {
    fn handles(&self, name: &str) -> bool {
        name == CHECK
    }
    async fn check<U: Records + Settings>(
        &self,
        unit: &U,
        ctx: &RequestCtx,
        call: &CheckCall<'_>,
    ) -> PortResult<()> {
        let q = ListQuery::default().filter("name", Op::Eq, Value::Text(HOLIDAY.into()));
        let holidays = unit.list(ctx, "periods", q).await?.len();
        let id = match call.after.get("id") {
            Some(Value::Uuid(u)) => *u,
            other => panic!("{other:?}"),
        };
        let refuse = {
            let mut s = self.0.lock().unwrap();
            s.calls.push((id, holidays, *ctx));
            s.refuse || s.refuse_only == Some(id)
        };
        if refuse {
            return Err(PortError::Refused(
                Reason::new("occurrence.closed_day").with("day", "probe"),
            ));
        }
        Ok(())
    }
}

/// The tutoring pack with text replaced (a flow and a timer may run `move` here).
fn pack_with(edits: &[(&str, &str, &str)]) -> &'static Manifest {
    let mut owned: Vec<(String, String)> = manifest::tutoring_sources()
        .files
        .iter()
        .map(|(p, t)| (p.to_string(), t.to_string()))
        .collect();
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

struct W {
    db: TestDb,
    k: Arc<Kernel>,
    probe: Probe,
    tenant: TenantId,
    net: Uuid,
    admin: ActorId,
}

async fn world_on(m: &'static Manifest, install: bool) -> Option<W> {
    world_with(m, install, 4).await
}

/// [`world_on`] with `pool_size` database connections.
async fn world_with(m: &'static Manifest, install: bool, pool_size: usize) -> Option<W> {
    let db = TestDb::new().await?;
    let tenant = TenantId(Uuid::new_v4());
    db.add_tenant(tenant, true).await;
    let net = Uuid::new_v4();
    db.add_org(tenant, &[(net, None)]).await;
    let admin = ActorId(Uuid::new_v4());
    db.bootstrap_member(tenant, admin, net, "coordinator", &[net])
        .await;
    let clock = Arc::new(FixedClock(at(NOON)));
    let k = Arc::new(db.kernel_of(clock, m, pool_size));
    let probe = Probe::default();
    if install {
        assert!(k.install_checks(probe.clone()));
        assert!(
            !k.install_checks(Probe::default()),
            "the checks are installed once"
        );
    }
    Some(W {
        db,
        k,
        probe,
        tenant,
        net,
        admin,
    })
}

async fn world() -> Option<W> {
    world_on(manifest::tutoring(), true).await
}

const SOON: &str = "2026-12-02T09:00:00Z";
const LATER: &str = "2026-12-09T09:00:00Z";

impl W {
    fn ctx(&self) -> RequestCtx {
        RequestCtx::user(self.tenant, self.admin)
    }
    async fn occurrence(&self, parent: Option<Uuid>) -> Uuid {
        self.occurrence_of(parent, "tutorial", SOON).await
    }
    async fn occurrence_of(&self, parent: Option<Uuid>, kind: &str, starts: &str) -> Uuid {
        let s = at(starts);
        let mut fields = Record::from([
            ("site_id".to_string(), Value::Uuid(self.net)),
            ("provider_id".to_string(), Value::Uuid(Uuid::new_v4())),
            ("beneficiary_id".to_string(), Value::Uuid(Uuid::new_v4())),
            ("title".to_string(), Value::Text("Maths".into())),
            ("kind".to_string(), Value::Text(kind.into())),
            ("starts_at".to_string(), Value::Time(s)),
            ("ends_at".to_string(), Value::Time(s + TimeDelta::hours(1))),
        ]);
        if let Some(p) = parent {
            fields.insert("parent_id".into(), Value::Uuid(p));
        }
        match self
            .k
            .create(&self.ctx(), "occurrences", fields)
            .await
            .unwrap()["id"]
        {
            Value::Uuid(u) => u,
            ref o => panic!("{o:?}"),
        }
    }
    async fn starts(&self, id: Uuid) -> Value {
        self.k
            .get(&self.ctx(), "occurrences", RecordId(id))
            .await
            .unwrap()["starts_at"]
            .clone()
    }
    async fn holidays(&self) -> usize {
        let q = ListQuery::default().filter("name", Op::Eq, Value::Text(HOLIDAY.into()));
        self.k.list(&self.ctx(), "periods", q).await.unwrap().len()
    }
    async fn done(self) {
        self.db.drop_db().await;
    }
}

fn move_inputs() -> Record {
    let s = at(LATER);
    Record::from([
        ("starts_at".to_string(), Value::Time(s)),
        ("ends_at".to_string(), Value::Time(s + TimeDelta::hours(1))),
        ("reason".to_string(), Value::Text("schedule_change".into())),
    ])
}

fn move_of(id: Uuid) -> Write {
    Write::Command {
        entity: "occurrences".into(),
        id: RecordId(id),
        command: "move".into(),
        inputs: move_inputs(),
        fields: Record::new(),
    }
}

fn refused<T: std::fmt::Debug>(r: Result<T, PortError>, wall: &str) {
    match r {
        Err(PortError::Refused(r)) => assert_eq!(r.code, "occurrence.closed_day", "{wall}"),
        other => panic!("{wall}: {other:?}"),
    }
}

/// The command edge: the check's refusal is the answer and nothing is written; once it lets the move through, the
/// session moves. The check reads as the declared principal `calendar`, not as the caller.
#[tokio::test]
async fn a_check_runs_on_the_command_edge_as_its_principal() {
    let Some(w) = world().await else { return };
    let id = w.occurrence(None).await;
    w.probe.refuse(true);
    refused(
        w.k.command(
            &w.ctx(),
            "occurrences",
            RecordId(id),
            "move",
            move_inputs(),
            Record::new(),
        )
        .await,
        "CHECK EDGE: A REFUSING CHECK IS NOT THE ANSWER",
    );
    assert_eq!(w.starts(id).await, Value::Time(at(SOON)), "nothing written");
    w.probe.refuse(false);
    w.k.command(
        &w.ctx(),
        "occurrences",
        RecordId(id),
        "move",
        move_inputs(),
        Record::new(),
    )
    .await
    .unwrap();
    assert_eq!(w.starts(id).await, Value::Time(at(LATER)));
    let calls = w.probe.calls();
    assert_eq!(calls.len(), 2, "CHECK EDGE: THE CHECK DID NOT RUN");
    assert_eq!(
        calls[0].2,
        crate::automations::principal_ctx(w.tenant, "calendar"),
        "CHECK PRINCIPAL: THE CHECK READS AS THE CALLER"
    );
    w.done().await;
}

/// The idempotent command edge (`command_once`) runs the check too.
#[tokio::test]
async fn a_check_runs_on_the_idempotent_command() {
    let Some(w) = world().await else { return };
    let id = w.occurrence(None).await;
    w.probe.refuse(true);
    let r =
        w.k.command_once(
            &w.ctx(),
            "key-1",
            "occurrences",
            RecordId(id),
            "move",
            move_inputs(),
            Record::new(),
        )
        .await;
    refused(
        r.map(|_| ()),
        "CHECK REPLAY: THE IDEMPOTENT COMMAND SKIPS THE CHECK",
    );
    assert_eq!(w.starts(id).await, Value::Time(at(SOON)));
    w.done().await;
}

/// A batch: the check reads in the batch's own transaction (it sees the holiday the batch created before the move,
/// not yet committed), and its refusal rolls the whole batch back. A dry run is refused the same way.
#[tokio::test]
async fn a_check_runs_in_the_transaction_of_a_batch() {
    let Some(w) = world().await else { return };
    let id = w.occurrence(None).await;
    let holiday = Write::Create {
        entity: "periods".into(),
        fields: Record::from([
            ("org_unit_id".to_string(), Value::Uuid(w.net)),
            ("kind".to_string(), Value::Text("holiday".into())),
            ("name".to_string(), Value::Text(HOLIDAY.into())),
            ("starts_on".to_string(), Value::Date(at(LATER).date_naive())),
            ("ends_on".to_string(), Value::Date(at(LATER).date_naive())),
            ("time_zone".to_string(), Value::Text("Europe/Paris".into())),
        ]),
    };
    w.probe.refuse(true);
    refused(
        w.k.batch(&w.ctx(), vec![holiday.clone(), move_of(id)])
            .await,
        "CHECK BATCH: A BATCH SKIPS THE CHECK",
    );
    assert_eq!(
        w.probe.calls()[0].1,
        1,
        "CHECK BATCH: THE CHECK DOES NOT READ IN THE COMMAND'S TRANSACTION"
    );
    assert_eq!(w.holidays().await, 0, "the refusal rolls the batch back");
    refused(
        w.k.dry_run(&w.ctx(), vec![move_of(id)]).await,
        "CHECK DRY RUN: A DRY RUN SKIPS THE CHECK",
    );
    w.probe.refuse(false);
    w.k.batch(&w.ctx(), vec![holiday, move_of(id)])
        .await
        .unwrap();
    assert_eq!(w.holidays().await, 1);
    w.done().await;
}

/// A cascade: moving a joint session moves each child with `move`, and a child's refusal refuses the parent's move.
#[tokio::test]
async fn a_check_runs_on_a_cascaded_command() {
    let Some(w) = world().await else { return };
    let parent = w.occurrence_of(None, "joint", SOON).await;
    let child = w.occurrence(Some(parent)).await;
    w.probe.0.lock().unwrap().refuse_only = Some(child);
    refused(
        w.k.command(
            &w.ctx(),
            "occurrences",
            RecordId(parent),
            "move",
            move_inputs(),
            Record::new(),
        )
        .await,
        "CHECK CASCADE: A CASCADED MOVE SKIPS THE CHECK",
    );
    assert!(
        w.probe.calls().iter().any(|c| c.0 == child),
        "the child was checked"
    );
    assert_eq!(
        w.starts(parent).await,
        Value::Time(at(SOON)),
        "nothing written"
    );
    w.done().await;
}

/// The pack with `move` run by a flow (the requested cancellation moves instead) and by a timer.
fn moving_pack() -> &'static Manifest {
    pack_with(&[
        (
            "packs/tutoring/blueprints/occurrence.yaml",
            "    label: command.occurrence.move\n    from: [planned]\n    to: planned\n    by: [user]\n",
            "    label: command.occurrence.move\n    from: [planned]\n    to: planned\n    by: [user, flow, timer]\n",
        ),
        (
            "packs/tutoring/automations.yaml",
            "      - command: { name: cancel, inputs: { reason: beneficiary_unavailable } }\n",
            "      - command: { name: move, inputs: { starts_at: \"2026-12-09T09:00:00Z\", ends_at: \"2026-12-09T10:00:00Z\", reason: schedule_change } }\n",
        ),
    ])
}

/// A flow that runs `move`: the check refuses it and the run is a dead letter with the check's reason.
#[tokio::test]
async fn a_check_runs_on_a_flow_command() {
    let Some(w) = world_on(moving_pack(), true).await else {
        return;
    };
    let id = w.occurrence(None).await;
    w.probe.refuse(true);
    let cur =
        w.k.get(&w.ctx(), "occurrences", RecordId(id))
            .await
            .unwrap();
    let set = Record::from([
        (
            "data".to_string(),
            Value::Json(serde_json::json!({ "cancel_requested": true })),
        ),
        ("version".to_string(), cur["version"].clone()),
    ]);
    w.k.update(&w.ctx(), "occurrences", RecordId(id), set)
        .await
        .unwrap();
    Automations::new(w.k.clone()).drain(w.tenant).await.unwrap();
    assert!(
        !w.probe.calls().is_empty(),
        "CHECK FLOW: A FLOW SKIPS THE CHECK"
    );
    assert_eq!(w.starts(id).await, Value::Time(at(SOON)), "nothing written");
    w.done().await;
}

/// A timer job's unit runs `move` (on a session that has not started, the one the job fires on has): refused by the
/// check, nothing written.
#[tokio::test]
async fn a_check_runs_on_a_timer_job_command() {
    struct Mover(Uuid, Arc<Mutex<Vec<String>>>);
    impl kernel_api::TimerHandler for Mover {
        fn handles(&self, _: &str) -> bool {
            true
        }
        async fn run<U: Records + Settings>(
            &self,
            unit: &U,
            ctx: &RequestCtx,
            job: &kernel_api::TimerJob,
        ) -> PortResult<()> {
            let _ = job;
            let r = unit
                .command(
                    ctx,
                    "occurrences",
                    RecordId(self.0),
                    "move",
                    move_inputs(),
                    Record::new(),
                )
                .await;
            self.1
                .lock()
                .unwrap()
                .push(format!("{:?}", r.as_ref().err()));
            r.map(|_| ())
        }
    }
    let Some(w) = world_on(moving_pack(), true).await else {
        return;
    };
    w.occurrence(None).await;
    let id = w
        .occurrence_of(None, "tutorial", "2026-12-03T09:00:00Z")
        .await;
    w.probe.refuse(true);
    let later = Arc::new(FixedClock(at(SOON) + TimeDelta::minutes(90)));
    let k = Arc::new(w.db.kernel_on(later, moving_pack()));
    k.install_checks(w.probe.clone());
    let ran = Arc::new(Mutex::new(Vec::new()));
    let r = Automations::new(k)
        .with_timers(Mover(id, ran.clone()))
        .drain(w.tenant)
        .await
        .unwrap();
    assert!(
        w.probe.calls().iter().any(|c| c.0 == id),
        "CHECK TIMER: A TIMER JOB SKIPS THE CHECK {r:?} {:?}",
        ran.lock().unwrap()
    );
    assert_eq!(
        w.starts(id).await,
        Value::Time(at("2026-12-03T09:00:00Z")),
        "nothing written"
    );
    w.done().await;
}

/// No module code installed for a declared check: the command is refused (fail closed), and the host is told.
#[tokio::test]
async fn a_declared_check_without_code_refuses_the_command() {
    let Some(w) = world_on(manifest::tutoring(), false).await else {
        return;
    };
    assert_eq!(
        w.k.unhandled_checks(),
        vec![CHECK.to_string()],
        "CHECK START: AN UNHANDLED CHECK IS NOT REPORTED"
    );
    let id = w.occurrence(None).await;
    let r =
        w.k.command(
            &w.ctx(),
            "occurrences",
            RecordId(id),
            "move",
            move_inputs(),
            Record::new(),
        )
        .await;
    assert!(
        matches!(r, Err(PortError::Internal(_))),
        "CHECK UNHANDLED: A CHECK WITH NO CODE LETS THE MOVE THROUGH {r:?}"
    );
    assert_eq!(w.starts(id).await, Value::Time(at(SOON)));
    w.done().await;
}

/// The unit a check gets reads as its principal only and writes nothing: a read as anyone else is refused, and so is
/// a write. (That it is given the declared principal, whose policies bound what it reads, is the edge test's.)
#[tokio::test]
async fn a_check_reads_as_its_principal_only_and_writes_nothing() {
    #[derive(Clone, Default)]
    struct Reach(Arc<Mutex<Vec<String>>>);
    impl CommandCheck for Reach {
        fn handles(&self, n: &str) -> bool {
            n == CHECK
        }
        async fn check<U: Records + Settings>(
            &self,
            unit: &U,
            ctx: &RequestCtx,
            call: &CheckCall<'_>,
        ) -> PortResult<()> {
            let caller = RequestCtx::user(ctx.tenant, ActorId(Uuid::new_v4()));
            let as_caller = unit.list(&caller, "periods", ListQuery::default()).await;
            let write = unit.create(ctx, "periods", Record::new()).await;
            let mut seen = self.0.lock().unwrap();
            seen.push(format!("caller:{}", as_caller.is_err()));
            seen.push(format!("write:{}", write.is_err()));
            seen.push(format!("call:{}.{}", call.entity, call.command));
            Ok(())
        }
    }
    let Some(w) = world_on(manifest::tutoring(), false).await else {
        return;
    };
    let reach = Reach::default();
    w.k.install_checks(reach.clone());
    let id = w.occurrence(None).await;
    w.k.command(
        &w.ctx(),
        "occurrences",
        RecordId(id),
        "move",
        move_inputs(),
        Record::new(),
    )
    .await
    .unwrap();
    let seen = reach.0.lock().unwrap().clone();
    assert_eq!(
        seen[0], "caller:true",
        "CHECK REACH CALLER: A CHECK READS AS ANOTHER PRINCIPAL"
    );
    assert_eq!(seen[1], "write:true", "CHECK REACH WRITE: A CHECK WRITES");
    assert_eq!(seen[2], "call:occurrences.move");
    w.done().await;
}

/// A check reads its settings on the connection of the command, which holds its record locked: on a second one it would
/// wait for ever once every other connection waits for that lock. Here the command has the only connection there is.
/// What it reads is what its declared principal reads anywhere: a site's value, and none of the caller's groups.
#[tokio::test]
async fn a_check_reads_its_settings_on_the_connection_of_the_command() {
    const DAYS: ConfigKey = ConfigKey("calendar.closed_days");
    const PLACES: ConfigKey = ConfigKey("booking.default_places");
    type Read = (serde_json::Value, serde_json::Value);
    #[derive(Clone)]
    struct Reads(Arc<Mutex<Vec<Read>>>, Option<RequestCtx>);
    impl CommandCheck for Reads {
        fn handles(&self, n: &str) -> bool {
            n == CHECK
        }
        async fn check<U: Records + Settings>(
            &self,
            unit: &U,
            ctx: &RequestCtx,
            call: &CheckCall<'_>,
        ) -> PortResult<()> {
            let Some(Value::Uuid(site)) = call.after.get("site_id") else {
                panic!("{:?}", call.after)
            };
            let soon = std::time::Duration::from_secs(5);
            let days = tokio::time::timeout(soon, unit.setting_at(ctx, DAYS, *site))
                .await
                .expect("CHECK CONNECTION UNIT: A SITE'S VALUE WAITS FOR A SECOND CONNECTION")?;
            let none = Targets::default();
            let places = tokio::time::timeout(soon, unit.setting_for(ctx, PLACES, &none))
                .await
                .expect("CHECK CONNECTION: A SETTING WAITS FOR A SECOND CONNECTION")?;
            // A member who reads both anywhere else: refused, for the unit answers its own principal only.
            let other = self.1.as_ref().unwrap();
            assert!(
                unit.setting_for(other, PLACES, &none).await.is_err(),
                "CHECK SETTINGS OTHER: A SETTING FOR ANOTHER PRINCIPAL"
            );
            assert!(
                unit.setting_at(other, DAYS, *site).await.is_err(),
                "CHECK SETTINGS OTHER UNIT: A SITE'S VALUE FOR ANOTHER PRINCIPAL"
            );
            self.0.lock().unwrap().push((days, places));
            Ok(())
        }
    }
    let m = pack_with(&[(
        "packs/core/config-registry.yaml",
        "    label: config.booking.default_places\n",
        "    label: config.booking.default_places\n    targets: [audience]\n",
    )]);
    let Some(w) = world_with(m, false, 1).await else {
        return;
    };
    let reads = Reads(Default::default(), Some(w.ctx()));
    w.k.install_checks(reads.clone());
    let id = w.occurrence(None).await;
    w.k.set_org_unit_setting(&w.ctx(), DAYS.0, w.net, json!(["2026-12-25"]))
        .await
        .unwrap();
    let group = json!({ "label": "Coordinators", "when": { "audience": ["coordinator"] } });
    let base_version = w.k.config_draft(&w.ctx()).await.unwrap().version;
    let changes = std::collections::BTreeMap::from([
        (PLACES.0.to_string(), Some(json!(4))),
        ("group:staff".to_string(), Some(group)),
        (format!("group:staff:{}", PLACES.0), Some(json!(7))),
    ]);
    let draft = ConfigDraft {
        base_version,
        changes,
    };
    w.k.save_config_draft(&w.ctx(), draft).await.unwrap();
    w.k.publish_config_draft(&w.ctx(), "places").await.unwrap();
    let own = w.k.setting_for(&w.ctx(), PLACES, &Targets::default()).await;
    assert_eq!(own.unwrap(), json!(7), "the caller's own group holds");
    w.k.command(
        &w.ctx(),
        "occurrences",
        RecordId(id),
        "move",
        move_inputs(),
        Record::new(),
    )
    .await
    .unwrap();
    assert_eq!(
        reads.0.lock().unwrap().clone(),
        vec![(json!(["2026-12-25"]), json!(4))],
        "CHECK SETTINGS: NOT WHAT ITS PRINCIPAL READS"
    );
    w.done().await;
}
