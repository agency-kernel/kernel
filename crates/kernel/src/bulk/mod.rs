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
//!   `command.replay_mismatch`. Once a job has ended its items lose what they held, and a digest answers for them
//!   (`crate::copies`).
//! - **Status.** A job is visible only to the actor who sent it, while they may still view its table; anyone else
//!   gets `record.not_found` (ADR 024: 404 = not visible).
//! - **Bulk create** (lane KD4, D18: CSV import). The command name `create` ([`CREATE`]), on a table that declares no
//!   command of that name, makes each item a new record: its `fields` go through the single create's path (fields,
//!   rules, refs, the caller's `create` access, RLS) with an id the kernel picks when the job is planned, so each row's
//!   outcome names the record it made, and a replayed chunk makes the same records. A caller with no `create` right
//!   on the table is refused before any job is planned; an item carries fields only. At most `bulk.create_max_items`
//!   items (a declared ceiling, never above `bulk.max_items`). A table may declare an `import`: its duplicate rule
//!   (`duplicates`) then refuses a row equal to an earlier one of the file, or to a record the importer sees.
//! - **Bulk update** (G-PCW-40). The command name `update` ([`UPDATE`]), on a table that declares no command of that
//!   name, writes the same kind of change on every item: each item's `fields` go through the single update's path
//!   (the update's fields, rules, refs, guards, version, the caller's `edit` access as it is when the item runs, RLS),
//!   so an item the caller may not update is refused with exactly the single update's answer, never written under a
//!   wider right. An item carries an id and fields only. A table whose update is a module's (`module_only`) is
//!   refused before any job is planned.
//! - **Preview** (`preview`): the same job, whose items run and are undone. Its results are what a real run would
//!   answer; nothing it writes stays, no message leaves. The items of one run see each other; those of two runs do not,
//!   the duplicate rule apart (it reads the file).
mod duplicates;

use std::collections::BTreeMap;

use kernel_api::{
    ActorId, BulkItem, BulkJob, BulkResult, Cause, ConfigKey, Dir, ListQuery, Op, PortError,
    PortResult, Reason, Record, RecordId, RequestCtx, TenantId, Uuid, Value, Write, settings,
};
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value as J};
use sha2::{Digest, Sha256};

use crate::access::Residual;
use crate::automations::{JOBS, JobKind, asap};
use crate::catalog::Table;
use crate::session::{CONTENDED_RETRIES, unit};
use crate::{Kernel, KernelError, Session, command, db, query};

/// Most items one request may carry (declared, bounded; a tenant can only lower it).
const MAX_ITEMS: ConfigKey = ConfigKey("bulk.max_items");
/// Items one job run (one transaction) takes.
const CHUNK: ConfigKey = ConfigKey("bulk.chunk_items");
/// Most items one bulk create may carry (declared, bounded; a tenant can only lower it).
const CREATE_MAX_ITEMS: ConfigKey = ConfigKey("bulk.create_max_items");
/// The bulk route's name for a records create, on a table that declares no command of that name.
pub const CREATE: &str = "create";
/// The bulk route's name for a records update, on a table that declares no command of that name.
pub const UPDATE: &str = "update";

/// A bulk job's `spec`: who sent it, what to run, and the results so far (one per item run, in item order).
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Spec {
    tenant: Uuid,
    actor: Uuid,
    subject: Uuid,
    cause: String,
    command: String,
    /// A bulk create (each item a new record), not a command.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    create: bool,
    /// A bulk update (each item the single update of its record), not a command.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    update: bool,
    /// Every item is tried and undone.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    preview: bool,
    items: Vec<Item>,
    #[serde(default)]
    results: Vec<Done>,
    /// The job has ended and its items were emptied ([`without_values`]): what they held, as one digest.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    digest: Option<String>,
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
        preview: spec.preview,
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
        preview: bool,
    ) -> PortResult<BulkJob> {
        let t = self.exposed(entity)?;
        let create = creates(t, command);
        let update = updates(t, command);
        if !create && !update && !t.commands.contains_key(command) {
            return Err(PortError::Invalid(
                Reason::new("command.unknown")
                    .with("entity", t.name)
                    .with("command", command),
            ));
        }
        // A module's create is the module's (its own route, its own checks): no bulk path makes one, whoever calls
        // (the edge refuses it first, `server::bulk`).
        if create && t.create_module_only {
            return Err(PortError::Invalid(
                Reason::new("record.module_only").with("entity", t.name),
            ));
        }
        // The same for a module's update: no bulk path writes it.
        if update && t.update_module_only {
            return Err(PortError::Invalid(
                Reason::new("record.module_only").with("entity", t.name),
            ));
        }
        // A create's items carry fields only: the edge refuses anything else (`server::bulk`), and inputs are not
        // read below.
        let mut max = settings::int(self, ctx, MAX_ITEMS).await?;
        if create {
            max = max.min(settings::int(self, ctx, CREATE_MAX_ITEMS).await?);
        }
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
                // Per sender and per subject: the same key sent acting for someone else is another request.
                format!("bk/{}/{}/{k}", ctx.actor.0, ctx.subject.0)
            }
            None => format!("bk/{}", Uuid::now_v7()),
        };
        let spec = Spec {
            tenant: ctx.tenant.0,
            actor: ctx.actor.0,
            subject: ctx.subject.0,
            cause: ctx.cause.as_str().to_string(),
            command: command.to_string(),
            create,
            update,
            preview,
            items: items
                .iter()
                .map(|i| Item {
                    // A new record's id is the kernel's, picked now (the item's own is ignored).
                    id: if create { Uuid::now_v7() } else { i.id.0 },
                    inputs: to_map(&i.inputs),
                    fields: to_map(&i.fields),
                })
                .collect(),
            results: vec![],
            digest: None,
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
        // A bulk create by a caller who may create no record of the table plans nothing (the single create's 403).
        if spec.create && !self.creates_some(s, ctx, t).await? {
            return Err(KernelError::Forbidden);
        }
        // The job row is kept: an import's items are stored with what the tenant keeps short already cut.
        let mut spec = spec.clone();
        if spec.create {
            let mut items: Vec<_> = spec.items.iter_mut().map(|i| &mut i.fields).collect();
            self.shorten_items(&s.tx, ctx.tenant, t, &mut items).await?;
        }
        // An update's item names no kind or mode, so what the tenant keeps of a shortened text depends on the stored
        // record: while the rule is on, a bulk update does not carry that field (a single update writes it).
        if spec.update {
            let shortened = self.shortened_now(&s.tx, ctx.tenant, t).await?;
            if let Some(f) = shortened
                .iter()
                .find(|f| spec.items.iter().any(|i| i.fields.contains_key(**f)))
            {
                return Err(KernelError::Invalid(
                    Reason::new("bulk.shortened_field").with("field", *f),
                ));
            }
        }
        let spec = &spec;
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
        let Some(Value::Uuid(held_id)) = held.get("id") else {
            return Err(KernelError::Db("bulk job without id".into()));
        };
        let same = match &first.digest {
            Some(d) => *d == digest(*held_id, spec)?,
            None => same_items(&first.items, &spec.items, spec.create),
        };
        let same = same
            && crate::text_of(&held, "entity").as_deref() == Some(t.name)
            && first.command == spec.command
            && first.create == spec.create
            && first.update == spec.update
            && first.preview == spec.preview;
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
        let t = self.exposed(&table)?;
        let compared = match spec.create {
            true => self.duplicate_fields(s, ctx, t).await?,
            false => vec![],
        };
        if spec.preview {
            s.tx.preview_savepoint().await?;
        }
        for at in from..spec.items.len().min(from.saturating_add(chunk)) {
            let item = &spec.items[at];
            let refused = match self.bulk_write(&table, &spec, item) {
                Err(e) => Some(e),
                Ok(w) => {
                    s.tx.batch_savepoint().await?;
                    let done = match self.check_duplicate(s, ctx, t, &spec, at, &compared).await {
                        Ok(()) => self.s_batch(s, ctx, vec![w]).await.map(|_| ()),
                        Err(e) => Err(e),
                    };
                    match done {
                        Ok(()) => {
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
            let id = item.id;
            spec.results.push(Done { id, refused });
        }
        if spec.preview {
            s.tx.rollback_to_preview_savepoint().await?;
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
    /// A create's item is the single create's write, with the id picked when the job was planned.
    /// For a create, every field refusal of the row at once (as the single create answers them). For a create and an
    /// update, an empty optional text is no value (a CSV cell, as the records edge reads a form and a single update).
    fn bulk_write(&self, table: &str, spec: &Spec, item: &Item) -> Result<Write, PortError> {
        let t = self.exposed(table)?;
        let mut fields = Record::new();
        let mut refused = vec![];
        for (k, v) in &item.fields {
            match self.value_of(table, k, v) {
                Ok(Value::Text(x))
                    if (spec.create || spec.update)
                        && x.is_empty()
                        && t.column(k).is_some_and(|c| c.nullable) =>
                {
                    fields.insert(k.clone(), Value::Null);
                }
                Ok(x) => {
                    fields.insert(k.clone(), x);
                }
                Err(e) if spec.create => refused.extend(e.reason().each()),
                Err(e) => return Err(e),
            }
        }
        if spec.create {
            let id_column = t.id_column;
            if item.fields.contains_key(id_column) {
                refused.push(Reason::new("field.not_creatable").with("field", id_column));
            }
            if let Some(r) = Reason::gather(refused) {
                return Err(PortError::Invalid(r));
            }
            fields.insert(id_column.to_string(), Value::Uuid(item.id));
            return Ok(Write::Create {
                entity: table.to_string(),
                fields,
            });
        }
        // An update's items carry an id and fields only (the edge refuses inputs): the single update of the record.
        if spec.update {
            return Ok(Write::Update {
                entity: table.to_string(),
                id: RecordId(item.id),
                fields,
            });
        }
        Ok(Write::Command {
            entity: table.to_string(),
            id: RecordId(item.id),
            command: spec.command.clone(),
            inputs: item
                .inputs
                .iter()
                .map(|(k, v)| (k.clone(), Value::Json(v.clone())))
                .collect(),
            fields,
        })
    }
}

impl Kernel {
    /// The columns, the duplicate fields and the row limit of an import, as this agency has them.
    pub async fn import_settings(
        &self,
        ctx: &RequestCtx,
        i: &manifest::ImportDecl,
    ) -> PortResult<(J, J, i64)> {
        let max = settings::int(self, ctx, MAX_ITEMS)
            .await?
            .min(settings::int(self, ctx, CREATE_MAX_ITEMS).await?);
        let tx = self.begin(ctx.tenant, false).await?;
        let read = async {
            Ok::<_, KernelError>((
                self.setting_in_str(&tx, ctx.tenant, &i.columns).await?,
                self.setting_in_str(&tx, ctx.tenant, &i.duplicates).await?,
            ))
        }
        .await;
        let _ = tx.commit().await;
        let (columns, by) = read?;
        Ok((columns, by, max))
    }
}

/// Whether `command` on `t` is a bulk create: the name [`CREATE`], which the table does not declare as a command (a
/// declared command of that name keeps its meaning, as on the single command route).
fn creates(t: &Table, command: &str) -> bool {
    command == CREATE && !t.commands.contains_key(CREATE)
}

/// Whether `command` on `t` is a bulk update: the name [`UPDATE`], which the table does not declare as a command.
fn updates(t: &Table, command: &str) -> bool {
    command == UPDATE && !t.commands.contains_key(UPDATE)
}

/// The same values in one order of keys: the database gives them back in an order of its own.
fn ordered(v: &J) -> J {
    match v {
        J::Object(m) => {
            let sorted: BTreeMap<_, _> = m.iter().map(|(k, v)| (k.clone(), ordered(v))).collect();
            J::Object(sorted.into_iter().collect())
        }
        J::Array(a) => a.iter().map(ordered).collect(),
        v => v.clone(),
    }
}

/// What the items hold, compared as [`same_items`] compares them. The job's own id is part of it: two jobs with the
/// same file have different digests.
fn digest(job: Uuid, spec: &Spec) -> Result<String, KernelError> {
    let items: Vec<_> = (spec.items.iter())
        .map(|i| {
            (
                if spec.create { None } else { Some(i.id) },
                &i.inputs,
                &i.fields,
            )
        })
        .collect();
    let all = serde_json::to_value((job, items))
        .map_err(|e| KernelError::Db(format!("bulk digest: {e}")))?;
    Ok(format!("{:x}", Sha256::digest(ordered(&all).to_string())))
}

/// The spec of a job that has ended, with the ids and results of its items and none of their values.
pub(crate) fn without_values(job: Uuid, spec: J) -> Result<J, KernelError> {
    let bad = |e| KernelError::Db(format!("bulk job spec: {e}"));
    let mut spec: Spec = serde_json::from_value(spec).map_err(bad)?;
    spec.digest = Some(digest(job, &spec)?);
    for i in &mut spec.items {
        i.inputs.clear();
        i.fields.clear();
    }
    serde_json::to_value(spec).map_err(bad)
}

/// The same request's items: for a create, the same fields and inputs in the same order (the ids are the kernel's,
/// picked per request); for a command, the same items.
fn same_items(a: &[Item], b: &[Item], create: bool) -> bool {
    if !create {
        return a == b;
    }
    a.len() == b.len()
        && a.iter()
            .zip(b)
            .all(|(x, y)| x.fields == y.fields && x.inputs == y.inputs)
}
