//! Who is sent to an agency's CRM, and when (ADR 041, part 2). `crm_people` has one row per person sent or to send:
//! its id is the person's key in the CRM, and it stays until the CRM accepted the person's removal, so a removal is
//! never lost. The agency's nightly round makes every row due; [`CrmSync`] then reads each person afresh and sends,
//! removes or leaves them. No value is stored: the names sent and a hash of what was sent.
use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

use chrono::{DateTime, NaiveTime, Utc};
use kernel_api::crm::{Crm, CrmPerson};
use kernel_api::{
    Cause, ConfigKey, PortError, PortResult, Reason, Record, RequestCtx, TenantId, Value, settings,
};
use sha2::{Digest, Sha256};
use uuid::Uuid;

use crate::access::Residual;
use crate::db::tx::TenantTx;
use crate::db::{self, Param};
use crate::lease::{ClaimSpec, LeasedTable, Release, Stop, backoff};
use crate::query::{self, Binder};
use crate::{Kernel, KernelError, command};

const PEOPLE: &str = "crm_people";
/// One row per tenant and local day: the day's round was planned.
const RUNS: &str = "crm_runs";
static QUEUE: LeasedTable = LeasedTable::new(PEOPLE, "pending", "sending");

const SYNC: ConfigKey = ConfigKey("crm.sync");
const SYNC_AT: ConfigKey = ConfigKey("crm.sync_at");
const KINDS: ConfigKey = ConfigKey("crm.people");
const REMOVE_WHEN_OFF: ConfigKey = ConfigKey("crm.remove_when_off");
const BATCH: ConfigKey = ConfigKey("automations.batch");
const LEASE: ConfigKey = ConfigKey("automations.lease_seconds");
const MAX_ATTEMPTS: ConfigKey = ConfigKey("automations.max_attempts");
const RETRY_BASE: ConfigKey = ConfigKey("automations.retry_base_seconds");
const RETRY_MAX: ConfigKey = ConfigKey("automations.retry_max_seconds");

const ANY: &str = "SELECT id FROM crm_people WHERE tenant_id = $1 LIMIT 1";
/// `$2` now. Every person is looked at again, whatever became of the last try; one being sent is left alone.
const ALL_DUE: &str = "UPDATE crm_people SET state = 'pending', attempts = 0, next_at = $2, reason = NULL \
     WHERE tenant_id = $1 AND state <> 'sending' RETURNING id";
/// `$2` id, `$3` owner, `$4` the names the CRM may hold from now on. The hash goes: until the CRM answers, nobody
/// knows what it holds.
const STARTED: &str = "UPDATE crm_people SET sent_names = $4, sent_hash = NULL WHERE tenant_id = $1 AND id = $2 \
     AND lease_owner = $3 AND state = 'sending' AND lease_until > now() RETURNING id";
/// `$2` id, `$3` owner, `$4` the names sent, `$5` the hash.
const SENT: &str = "UPDATE crm_people SET state = 'sent', sent_names = $4, sent_hash = $5, reason = NULL, \
     lease_owner = NULL, lease_until = NULL \
     WHERE tenant_id = $1 AND id = $2 AND lease_owner = $3 AND state = 'sending' RETURNING id";
/// `$2` id, `$3` owner. The CRM accepted the removal.
const GONE: &str = "DELETE FROM crm_people \
     WHERE tenant_id = $1 AND id = $2 AND lease_owner = $3 AND state = 'sending' RETURNING id";

pub(crate) fn static_sql() -> Vec<&'static str> {
    let mut v = vec![ANY, ALL_DUE, STARTED, SENT, GONE];
    v.extend(QUEUE.static_sql());
    v
}

/// A claimed row.
struct Held {
    key: Uuid,
    person: Uuid,
    attempts: i64,
    names: BTreeSet<String>,
    hash: Option<String>,
}

fn names_of(v: Option<&Value>) -> BTreeSet<String> {
    let Some(Value::Json(j)) = v else {
        return BTreeSet::new();
    };
    let list = j.as_array().into_iter().flatten();
    list.filter_map(|x| x.as_str().map(String::from)).collect()
}

fn names_json(names: &BTreeSet<String>) -> Param {
    Param::Json(names.iter().map(String::as_str).collect())
}

impl Held {
    fn from_row(r: &Record) -> Result<Self, KernelError> {
        let (Some(Value::Uuid(key)), Some(Value::Uuid(person)), Some(Value::Int(attempts))) =
            (r.get("id"), r.get("person_id"), r.get("attempts"))
        else {
            return Err(KernelError::Db("crm row".into()));
        };
        Ok(Self {
            key: *key,
            person: *person,
            attempts: *attempts,
            names: names_of(r.get("sent_names")),
            hash: match r.get("sent_hash") {
                Some(Value::Text(h)) => Some(h.clone()),
                _ => None,
            },
        })
    }
}

/// A value as the CRM gets it: a list as its items joined by commas.
fn text_of(v: &Value) -> Option<String> {
    match command::value_json(v) {
        serde_json::Value::Null => None,
        serde_json::Value::String(s) => Some(s),
        serde_json::Value::Array(a) => {
            let items: Vec<&str> = a.iter().filter_map(|x| x.as_str()).collect();
            (!items.is_empty()).then(|| items.join(","))
        }
        other => Some(other.to_string()),
    }
}

/// What becomes of one person.
enum Turn {
    Send(BTreeMap<String, Option<String>>),
    Remove,
    /// The sync is off and the agency did not ask for removals: the CRM keeps what it has.
    Leave,
}

impl Kernel {
    /// The pack's list, or `None` for a pack that lets nothing leave.
    fn crm_list(&self) -> Option<&manifest::CrmPeople> {
        let list = self.config.as_ref().map(|c| &c.crm)?;
        (!list.entity.is_empty()).then_some(list)
    }

    async fn kinds_in(&self, tx: &TenantTx, tenant: TenantId) -> Result<Vec<String>, KernelError> {
        let v = self.setting_in(tx, tenant, KINDS).await?;
        let list = v.as_array().into_iter().flatten();
        Ok(list.filter_map(|x| x.as_str().map(String::from)).collect())
    }

    async fn on_in(
        &self,
        tx: &TenantTx,
        tenant: TenantId,
        key: ConfigKey,
    ) -> Result<bool, KernelError> {
        Ok(self.setting_in(tx, tenant, key).await?.as_bool() == Some(true))
    }

    /// Plans the tenant's round of the day once its hour has come: a row for each person not known yet, and every
    /// row due. Whether it was planned now.
    async fn crm_plan_in(
        &self,
        tx: &TenantTx,
        tenant: TenantId,
        now: DateTime<Utc>,
    ) -> Result<bool, KernelError> {
        let Some(list) = self.crm_list() else {
            return Ok(false);
        };
        let on = self.on_in(tx, tenant, SYNC).await?;
        let known = tx.query(&Binder::new(tenant).finish(ANY.into())).await?;
        if !on && known.is_empty() {
            return Ok(false);
        }
        let local = now.with_timezone(&self.zone_in(tx, tenant).await?);
        let at = self.setting_in(tx, tenant, SYNC_AT).await?;
        let at = at
            .as_str()
            .and_then(|s| NaiveTime::parse_from_str(s, "%H:%M").ok())
            .ok_or_else(|| KernelError::Config("crm.sync_at is no time of day".into()))?;
        if local.time() < at {
            return Ok(false);
        }
        let run = Record::from([("day".to_string(), Value::Date(local.date_naive()))]);
        let (run, _) = query::insert(self.internal(RUNS)?, tenant, &run)?;
        if tx.query(&query::ignoring_duplicates(run)).await?.is_empty() {
            return Ok(false);
        }
        if on {
            let mut b = Binder::new(tenant);
            b.bind(Param::Time(now));
            b.bind(Param::TextArray(self.kinds_in(tx, tenant).await?));
            b.bind(Param::TextArray(list.left.values.clone()));
            // The names are the blueprint's, checked when the pack loaded.
            let sql = format!(
                "INSERT INTO crm_people (tenant_id, id, person_id, next_at) \
                 SELECT p.tenant_id, gen_random_uuid(), p.id, $2 FROM {t} p \
                 WHERE p.tenant_id = $1 AND p.{kind} = ANY($3) AND NOT (p.{left} = ANY($4)) \
                 ON CONFLICT DO NOTHING RETURNING id",
                t = self.exposed(&list.table)?.name,
                kind = list.kind,
                left = list.left.field,
            );
            tx.query(&b.finish(sql)).await?;
        }
        let mut b = Binder::new(tenant);
        b.bind(Param::Time(now));
        tx.query(&b.finish(ALL_DUE.into())).await?;
        Ok(true)
    }

    /// What becomes of `person` now, read afresh: a person who left the set is removed, sync on or off.
    async fn crm_turn_in(
        &self,
        tx: &TenantTx,
        tenant: TenantId,
        person: Uuid,
    ) -> Result<Turn, KernelError> {
        let Some(list) = self.crm_list() else {
            return Ok(Turn::Remove);
        };
        let t = self.exposed(&list.table)?;
        let rows = tx
            .query(&query::select_by_id(t, tenant, person, &Residual::Always)?)
            .await?;
        let Some(row) = rows.first() else {
            return Ok(Turn::Remove);
        };
        let rec = db::decode(t, row)?;
        let is_one_of = |field: &str, of: &[String]| matches!(rec.get(field), Some(Value::Text(v)) if of.contains(v));
        let kinds = self.kinds_in(tx, tenant).await?;
        if !is_one_of(&list.kind, &kinds) || is_one_of(&list.left.field, &list.left.values) {
            return Ok(Turn::Remove);
        }
        if self.on_in(tx, tenant, SYNC).await? {
            let value = |f: &str| rec.get(f).and_then(text_of);
            let fields = list.fields.iter();
            return Ok(Turn::Send(
                fields.map(|f| (f.name.clone(), value(&f.name))).collect(),
            ));
        }
        Ok(if self.on_in(tx, tenant, REMOVE_WHEN_OFF).await? {
            Turn::Remove
        } else {
            Turn::Leave
        })
    }
}

/// What one round did for a tenant.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct CrmReport {
    /// People sent, or found unchanged.
    pub kept: usize,
    pub removed: usize,
    /// Tried again later.
    pub failed: usize,
}

/// The worker's side: plans each tenant's round and sends what is due.
pub struct CrmSync<C> {
    kernel: Arc<Kernel>,
    crm: C,
    owner: Uuid,
    stop: Stop,
}

impl<C: Crm> CrmSync<C> {
    pub fn new(kernel: Arc<Kernel>, crm: C) -> Self {
        Self {
            kernel,
            crm,
            owner: Uuid::new_v4(),
            stop: Stop::default(),
        }
    }

    /// Stops between two people when `stop` is requested.
    pub fn with_stop(mut self, stop: Stop) -> Self {
        self.stop = stop;
        self
    }

    /// Writes with the guard of the lease; `false`: another worker has the row now.
    async fn write(
        &self,
        tenant: TenantId,
        sql: &str,
        h: &Held,
        more: Vec<Param>,
    ) -> Result<bool, KernelError> {
        let mut b = Binder::new(tenant);
        b.bind(Param::Uuid(h.key));
        b.bind(Param::Uuid(self.owner));
        for p in more {
            b.bind(p);
        }
        self.kernel.lease_write(tenant, b.finish(sql.into())).await
    }

    /// Done for now, with what the CRM has as it was.
    async fn keep(&self, tenant: TenantId, h: &Held) -> Result<bool, KernelError> {
        let hash = h.hash.clone().map_or(Param::Null, Param::Text);
        self.write(tenant, SENT, h, vec![names_json(&h.names), hash])
            .await
    }

    /// One person's turn. `true`: removed.
    async fn turn(&self, ctx: &RequestCtx, h: &Held, lease_secs: i64) -> PortResult<bool> {
        let k = &*self.kernel;
        let t = ctx.tenant;
        // A row another worker took is theirs to finish.
        if !k
            .lease_touch(&QUEUE, t, h.key, self.owner, lease_secs)
            .await?
        {
            return Ok(false);
        }
        let tx = k.begin(t, false).await?;
        let turn = k.crm_turn_in(&tx, t, h.person).await;
        let fields = match Kernel::end(tx, turn).await? {
            Turn::Send(fields) => fields,
            Turn::Leave => {
                self.keep(t, h).await?;
                return Ok(false);
            }
            Turn::Remove => {
                // Someone the CRM never heard of needs no call. One whose fields were all emptied is still there.
                if !h.names.is_empty() || h.hash.is_some() {
                    self.crm.remove(ctx, h.key).await?;
                }
                return Ok(self.write(t, GONE, h, vec![]).await?);
            }
        };
        let plan = self.crm.plan(ctx).await?;
        let mut hash = Sha256::new();
        // The key makes equal people hash differently.
        hash.update(serde_json::json!([h.key, plan.stamp, fields]).to_string());
        let hash = format!("{:x}", hash.finalize());
        if h.hash.as_deref() == Some(hash.as_str()) {
            self.keep(t, h).await?;
            return Ok(false);
        }
        // Noted before the call: if its answer is lost, these are still emptied or removed later.
        let names: BTreeSet<String> = h.names.union(&plan.names).cloned().collect();
        // Emptied before and no field chosen now: nothing to send. The old hash stays, the one sign that the CRM still
        // has the person.
        if names.is_empty() && h.hash.is_some() {
            self.keep(t, h).await?;
            return Ok(false);
        }
        if !self.write(t, STARTED, h, vec![names_json(&names)]).await? {
            return Ok(false);
        }
        let person = CrmPerson {
            key: h.key,
            fields,
            noted: names,
        };
        let sent = self.crm.put(ctx, &person).await?;
        self.write(t, SENT, h, vec![names_json(&sent), Param::Text(hash)])
            .await?;
        Ok(false)
    }

    /// One bounded round for one tenant.
    pub async fn run_once(&self, tenant: TenantId) -> PortResult<CrmReport> {
        let k = &*self.kernel;
        let mut rep = CrmReport::default();
        if self.stop.requested() || k.crm_list().is_none() {
            return Ok(rep);
        }
        let ctx = RequestCtx::system(tenant, Cause::Timer);
        let now = k.due_now(tenant).await?;
        let tx = k.begin(tenant, true).await?;
        let planned = k.crm_plan_in(&tx, tenant, now).await;
        Kernel::end(tx, planned).await?;
        let lease_secs = settings::int(k, &ctx, LEASE).await?;
        let gave_up = Reason::new("crm.unavailable");
        let spec = ClaimSpec {
            owner: self.owner,
            lease_secs,
            batch: settings::int(k, &ctx, BATCH).await?,
            now,
            max_attempts: settings::int(k, &ctx, MAX_ATTEMPTS).await?,
            exhausted: &gave_up,
        };
        let claim = k.lease_claim(&QUEUE, tenant, &spec).await?;
        rep.failed += claim.dead;
        for row in &claim.rows {
            if self.stop.requested() {
                k.lease_release_owned(&QUEUE, tenant, self.owner, None)
                    .await?;
                break;
            }
            let h = Held::from_row(row)?;
            let e = match self.turn(&ctx, &h, lease_secs).await {
                Ok(true) => {
                    rep.removed += 1;
                    continue;
                }
                Ok(false) => {
                    rep.kept += 1;
                    continue;
                }
                Err(e) => e,
            };
            rep.failed += 1;
            // Tried again with backoff, then every night: a removal too, until the CRM accepts it.
            let base = settings::int(k, &ctx, RETRY_BASE).await?;
            let max = settings::int(k, &ctx, RETRY_MAX).await?;
            let reason = match &e {
                PortError::Refused(r) | PortError::Invalid(r) | PortError::Unavailable(r) => {
                    Some(r)
                }
                _ => None,
            };
            let later = Release {
                state: QUEUE.ready,
                next_at: now + backoff(base, max, h.attempts),
                reason,
                give_back: false,
            };
            k.lease_release(&QUEUE, tenant, h.key, self.owner, later)
                .await?;
        }
        Ok(rep)
    }

    /// One bounded round for every tenant; a failing one does not stop the others.
    pub async fn run_all(&self) -> Vec<(TenantId, PortResult<CrmReport>)> {
        let tenants = match self.kernel.tenant_ids().await {
            Ok(t) => t,
            Err(e) => return vec![(TenantId(Uuid::nil()), Err(e.into()))],
        };
        let mut out = vec![];
        for t in tenants {
            if self.stop.requested() {
                break;
            }
            out.push((t, self.run_once(t).await));
        }
        out
    }

    /// Gives back every row this worker still holds (see `Automations::release_held`).
    pub async fn release_held(&self) -> Vec<(TenantId, PortResult<usize>)> {
        let tenants = match self.kernel.tenant_ids().await {
            Ok(t) => t,
            Err(e) => return vec![(TenantId(Uuid::nil()), Err(e.into()))],
        };
        let mut out = vec![];
        for t in tenants {
            let r = self.kernel.lease_release_owned(&QUEUE, t, self.owner, None);
            out.push((t, r.await.map_err(Into::into)));
        }
        out
    }
}
