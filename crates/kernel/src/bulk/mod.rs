//! Bulk commands (planning step 6): one declared command over many records, each item with its own outcome.
//!
//! - **Any declared command.** The caller names a table and one of its blueprint commands; nothing here names an
//!   entity, a command, a state or a limit (`bulk.max_items` and `bulk.chunk_items` are declared, bounded keys).
//! - **A job on the job table.** The request is checked (command declared, item count, replay key) and stored as
//!   one `jobs` row of kind `bulk`, in the request's transaction; the runner (`kernel::Automations`) claims it under
//!   its lease like any job. Nothing runs before the request commits.
//! - **The single command's path, item by item.** Each item is a unit-of-work write (`Write::Command`, the
//!   `Records::batch` path) run as the caller who sent the job, with their access as it is when the item runs:
//!   inputs, guards, rules, locks, conflict checks, version, the access residual and RLS all apply. An item runs
//!   under a savepoint; a refusal (422, 409, 404, 403) rolls back that item only and is kept as its result, with
//!   exactly the reason the single command would answer. Any other error rolls back the whole chunk, which runs
//!   again (the lease core's retry).
//! - **Exactly once per item.** A chunk's writes, its outbox rows and planned jobs, and the results it adds to the
//!   job commit in one transaction with the guarded lease touch; a crash keeps none of them, and the next claim
//!   starts after the last committed result. Messages are sent after commit by the dispatcher.
//! - **Idempotent replay.** A request with a replay key is stored under a per-actor job key: the same key again
//!   answers the same job and plans nothing; the same key with another table, command or items is
//!   `command.replay_mismatch`.
//! - **Status.** A job is visible only to the actor who sent it, while they may still view its table; anyone else
//!   gets `record.not_found` (ADR 024: 404 = not visible).
use std::collections::BTreeMap;

use kernel_api::{
    ActorId, BulkItem, BulkJob, BulkResult, Cause, ConfigKey, Dir, ListQuery, Op, PortError,
    PortResult, Reason, Record, RecordId, RequestCtx, TenantId, Uuid, Value, Write, settings,
};
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value as J};

use crate::access::Residual;
use crate::automations::{JOBS, JobKind, asap};
use crate::catalog::Table;
use crate::session::{CONTENDED_RETRIES, unit};
use crate::{Kernel, KernelError, Session, command, db, query};

/// Most items one request may carry (declared, bounded; a tenant can only lower it).
const MAX_ITEMS: ConfigKey = ConfigKey("bulk.max_items");
/// Items one job run (one transaction) takes.
const CHUNK: ConfigKey = ConfigKey("bulk.chunk_items");

/// A bulk job's `spec`: who sent it, what to run, and the results so far (one per item run, in item order).
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Spec {
    tenant: Uuid,
    actor: Uuid,
    subject: Uuid,
    cause: String,
    command: String,
    items: Vec<Item>,
    #[serde(default)]
    results: Vec<Done>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Item {
    id: Uuid,
    #[serde(default)]
    inputs: Map<String, J>,
    #[serde(default)]
    fields: Map<String, J>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Done {
    id: Uuid,
    /// Empty: done. Otherwise every refusal of the item, as the single command answers them.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    refused: Vec<Refusal>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Refusal {
    code: String,
    #[serde(default)]
    params: BTreeMap<String, J>,
}

fn to_map(r: &Record) -> Map<String, J> {
    r.iter()
        .map(|(k, v)| (k.clone(), command::value_json(v)))
        .collect()
}

fn spec_of(row: &Record) -> Result<Spec, KernelError> {
    match row.get("spec") {
        Some(Value::Json(j)) => serde_json::from_value(j.clone())
            .map_err(|e| KernelError::Db(format!("bulk job spec: {e}"))),
        _ => Err(KernelError::Db("bulk job without spec".into())),
    }
}

/// The request context a bulk job runs as: the caller who sent it (`None` when the stored spec does not read).
pub(crate) fn requester(spec: &J) -> Option<RequestCtx> {
    let s: Spec = serde_json::from_value(spec.clone()).ok()?;
    Some(RequestCtx {
        tenant: TenantId(s.tenant),
        actor: ActorId(s.actor),
        subject: ActorId(s.subject),
        cause: Cause::parse(&s.cause)?,
    })
}

fn view_of(row: &Record) -> Result<BulkJob, KernelError> {
    let spec = spec_of(row)?;
    let text = |f: &str| crate::text_of(row, f).unwrap_or_default();
    let Some(Value::Uuid(id)) = row.get("id") else {
        return Err(KernelError::Db("bulk job without id".into()));
    };
    let results = spec
        .results
        .iter()
        .enumerate()
        .map(|(item, d)| BulkResult {
            item,
            id: RecordId(d.id),
            refused: Reason::gather(d.refused.iter().map(|r| Reason {
                code: r.code.clone(),
                params: r.params.clone(),
                also: vec![],
            })),
        })
        .collect();
    Ok(BulkJob {
        id: *id,
        entity: text("entity"),
        command: spec.command,
        state: text("state"),
        total: spec.items.len(),
        results,
    })
}

impl Kernel {
    /// Plans a bulk command (see the module doc) and answers its job. With `key`, the same request again answers
    /// the same job.
    pub async fn bulk_submit(
        &self,
        ctx: &RequestCtx,
        key: Option<&str>,
        entity: &str,
        command: &str,
        items: Vec<BulkItem>,
    ) -> PortResult<BulkJob> {
        let t = self.exposed(entity)?;
        if !t.commands.contains_key(command) {
            return Err(PortError::Invalid(
                Reason::new("command.unknown")
                    .with("entity", t.name)
                    .with("command", command),
            ));
        }
        let max = settings::int(self, ctx, MAX_ITEMS).await?;
        if items.is_empty() || i64::try_from(items.len()).unwrap_or(i64::MAX) > max {
            return Err(PortError::Invalid(
                Reason::new("bulk.item_count").with("max", max),
            ));
        }
        let job_key = match key {
            Some(k) => {
                crate::replay::check_key(
                    k,
                    settings::int(self, ctx, crate::replay::KEY_MAX).await?,
                )?;
                format!("bk/{}/{k}", ctx.actor.0)
            }
            None => format!("bk/{}", Uuid::now_v7()),
        };
        let spec = Spec {
            tenant: ctx.tenant.0,
            actor: ctx.actor.0,
            subject: ctx.subject.0,
            cause: ctx.cause.as_str().to_string(),
            command: command.to_string(),
            items: items
                .iter()
                .map(|i| Item {
                    id: i.id.0,
                    inputs: to_map(&i.inputs),
                    fields: to_map(&i.fields),
                })
                .collect(),
            results: vec![],
        };
        let out: Result<BulkJob, KernelError> = unit!(self, ctx, true, |s| self
            .s_submit(s, ctx, t, &job_key, &spec)
            .await);
        Ok(out?)
    }

    async fn s_submit(
        &self,
        s: &Session,
        ctx: &RequestCtx,
        t: &Table,
        job_key: &str,
        spec: &Spec,
    ) -> Result<BulkJob, KernelError> {
        let jobs = self.internal(JOBS)?;
        let text = |v: &str| Value::Text(v.to_string());
        let spec_json =
            serde_json::to_value(spec).map_err(|e| KernelError::Db(format!("bulk spec: {e}")))?;
        let rec = Record::from([
            ("kind".to_string(), text(JobKind::Bulk.as_str())),
            ("flow".to_string(), text(&spec.command)),
            ("version".to_string(), Value::Int(0)),
            ("job_key".to_string(), text(job_key)),
            ("entity".to_string(), text(t.name)),
            ("spec".to_string(), Value::Json(spec_json)),
            ("event".to_string(), Value::Json(serde_json::json!({}))),
            ("depth".to_string(), Value::Int(0)),
            ("next_at".to_string(), Value::Time(asap())),
            (
                "planned_at".to_string(),
                Value::Time(self.clock.now(ctx.tenant)),
            ),
        ]);
        let (ins, new_id) = query::insert(jobs, ctx.tenant, &rec)?;
        if !s
            .tx
            .query(&query::ignoring_duplicates(ins))
            .await?
            .is_empty()
        {
            return self.s_job(s, ctx, new_id).await;
        }
        // The key is held (the unique index made a racing request wait for its commit): the same request only.
        let q = ListQuery::default()
            .filter("job_key", Op::Eq, text(job_key))
            .order("id", Dir::Asc)
            .limit(1);
        let rows =
            s.tx.query(&query::select_list(
                jobs,
                ctx.tenant,
                &q,
                &Residual::Always,
                self.limits.list,
            )?)
            .await?;
        let held = db::decode(jobs, rows.first().ok_or(KernelError::NotFound)?)?;
        let first = spec_of(&held)?;
        let same = crate::text_of(&held, "entity").as_deref() == Some(t.name)
            && first.command == spec.command
            && first.items == spec.items;
        if !same {
            return Err(KernelError::Invalid(Reason::new("command.replay_mismatch")));
        }
        view_of(&held)
    }

    /// One job by id, in the caller's session: a bulk job they sent, else not found.
    async fn s_job(&self, s: &Session, ctx: &RequestCtx, id: Uuid) -> Result<BulkJob, KernelError> {
        let jobs = self.internal(JOBS)?;
        let rows =
            s.tx.query(&query::select_by_id(
                jobs,
                ctx.tenant,
                id,
                &Residual::Always,
            )?)
            .await?;
        let row = db::decode(jobs, rows.first().ok_or(KernelError::NotFound)?)?;
        let theirs = crate::text_of(&row, "kind").as_deref() == Some(JobKind::Bulk.as_str())
            && spec_of(&row)?.actor == ctx.actor.0;
        if !theirs {
            return Err(KernelError::NotFound);
        }
        view_of(&row)
    }

    /// A bulk job's status: only for the actor who sent it, while they may view its table (else not found).
    pub async fn bulk_status(
        &self,
        ctx: &RequestCtx,
        entity: &str,
        id: Uuid,
    ) -> PortResult<BulkJob> {
        let t = self.exposed(entity)?;
        let s = self.open(ctx, false).await?;
        let r = async {
            if self.residual(&s, ctx, t, "view")? == Residual::Never {
                return Err(KernelError::NotFound);
            }
            let job = self.s_job(&s, ctx, id).await?;
            if job.entity != t.name {
                return Err(KernelError::NotFound);
            }
            Ok(job)
        }
        .await;
        Ok(self.finish(s, r).await?)
    }

    /// One chunk of a bulk job, in the job's transaction (after the lease touch, as the job's caller): the next
    /// items, each through the unit-of-work command path under a savepoint, and their results written to the job.
    /// `true` when every item has a result.
    pub(crate) async fn s_bulk(
        &self,
        s: &Session,
        ctx: &RequestCtx,
        job: Uuid,
    ) -> Result<bool, KernelError> {
        let jobs = self.internal(JOBS)?;
        let rows =
            s.tx.query(&query::select_by_id(
                jobs,
                ctx.tenant,
                job,
                &Residual::Always,
            )?)
            .await?;
        let row = db::decode(jobs, rows.first().ok_or(KernelError::NotFound)?)?;
        let table = crate::text_of(&row, "entity").unwrap_or_default();
        let mut spec = spec_of(&row)?;
        let chunk = self
            .setting_in(&s.tx, ctx.tenant, CHUNK)
            .await?
            .as_i64()
            .and_then(|n| usize::try_from(n).ok())
            .ok_or_else(|| KernelError::Config("bulk.chunk_items: not a count".into()))?;
        let from = spec.results.len();
        for item in spec.items.iter().skip(from).take(chunk) {
            let refused = match self.bulk_write(&table, &spec.command, item) {
                Err(e) => Some(e),
                Ok(w) => {
                    s.tx.batch_savepoint().await?;
                    match self.s_batch(s, ctx, vec![w]).await {
                        Ok(_) => {
                            s.tx.release_batch_savepoint().await?;
                            None
                        }
                        Err(
                            e @ (KernelError::Invalid(_)
                            | KernelError::Refused(_)
                            | KernelError::NotFound
                            | KernelError::Forbidden),
                        ) => {
                            s.tx.rollback_to_batch_savepoint().await?;
                            Some(PortError::from(e))
                        }
                        Err(e) => return Err(e),
                    }
                }
            };
            let refused = refused.map_or_else(Vec::new, |e| {
                e.reason()
                    .each()
                    .into_iter()
                    .map(|r| Refusal {
                        code: r.code,
                        params: r.params,
                    })
                    .collect()
            });
            spec.results.push(Done {
                id: item.id,
                refused,
            });
        }
        let json =
            serde_json::to_value(&spec).map_err(|e| KernelError::Db(format!("bulk spec: {e}")))?;
        let set = Record::from([("spec".to_string(), Value::Json(json))]);
        s.tx.query(&query::update(
            jobs,
            ctx.tenant,
            job,
            &set,
            &Residual::Always,
        )?)
        .await?;
        Ok(spec.results.len() >= spec.items.len())
    }

    /// An item as the unit-of-work write the single command route builds: inputs as given, fields typed by their
    /// columns (an unknown or mistyped field is the item's refusal).
    fn bulk_write(&self, table: &str, command: &str, item: &Item) -> Result<Write, PortError> {
        let mut fields = Record::new();
        for (k, v) in &item.fields {
            fields.insert(k.clone(), self.value_of(table, k, v)?);
        }
        Ok(Write::Command {
            entity: table.to_string(),
            id: RecordId(item.id),
            command: command.to_string(),
            inputs: item
                .inputs
                .iter()
                .map(|(k, v)| (k.clone(), Value::Json(v.clone())))
                .collect(),
            fields,
        })
    }
}
