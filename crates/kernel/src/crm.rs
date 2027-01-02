//! Who is sent to an agency's CRM, and when (ADR 041, part 2). `crm_people` has one row per person sent or to send:
//! its id is the person's key in the CRM, and it stays until the CRM accepted the person's removal, so a removal is
//! never lost. The agency's nightly round makes every row due; [`CrmSync`] then reads each person afresh and sends,
//! removes or leaves them. No value is stored: the names sent and a hash of what was sent.
use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

use chrono::{DateTime, NaiveTime, Utc};
use kernel_api::crm::{Crm, CrmPerson};
use kernel_api::{ConfigKey, PortResult, Record, RequestCtx, TenantId, Value};
use sha2::{Digest, Sha256};
use uuid::Uuid;

use crate::access::Residual;
use crate::db::tx::TenantTx;
use crate::db::{self, Param};
use crate::lease::LeasedTable;
use crate::query::{self, Binder};
use crate::sync::{Link, Reports, Round, Row};
use crate::{Kernel, KernelError, command};

const PEOPLE: &str = "crm_people";
/// One row per tenant and local day: the day's round was planned.
const RUNS: &str = "crm_runs";
static QUEUE: LeasedTable = LeasedTable::new(PEOPLE, "pending", "sending");

const SYNC: ConfigKey = ConfigKey("crm.sync");
const SYNC_AT: ConfigKey = ConfigKey("crm.sync_at");
const KINDS: ConfigKey = ConfigKey("crm.people");
const REMOVE_WHEN_OFF: ConfigKey = ConfigKey("crm.remove_when_off");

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
pub(crate) struct Held {
    row: Row,
    person: Uuid,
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
    fn from_row(row: Row, r: &Record) -> Result<Self, KernelError> {
        let Some(Value::Uuid(person)) = r.get("person_id") else {
            return Err(KernelError::Db("crm row".into()));
        };
        Ok(Self {
            row,
            person: *person,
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

/// The agency's CRM, whichever it chose.
pub struct People<C>(C);

/// The worker's side: plans each tenant's round and sends what is due.
pub type CrmSync<C> = Round<People<C>>;

impl<C> Reports for People<C> {
    type Report = CrmReport;
}

impl<C: Crm> Link for People<C> {
    const QUEUE: &'static LeasedTable = &QUEUE;
    const GAVE_UP: &'static str = "crm.unavailable";
    type Held = Held;

    fn declared(k: &Kernel) -> bool {
        k.crm_list().is_some()
    }

    async fn plan_in(
        k: &Kernel,
        tx: &TenantTx,
        tenant: TenantId,
        now: DateTime<Utc>,
        _batch: i64,
    ) -> Result<(), KernelError> {
        k.crm_plan_in(tx, tenant, now).await.map(drop)
    }

    fn held(row: Row, record: &Record) -> Result<Held, KernelError> {
        Held::from_row(row, record)
    }

    async fn turn(
        round: &Round<Self>,
        ctx: &RequestCtx,
        h: &Held,
        _now: DateTime<Utc>,
        rep: &mut CrmReport,
    ) -> PortResult<()> {
        if round.turn(ctx, h).await? {
            rep.removed += 1;
        } else {
            rep.kept += 1;
        }
        Ok(())
    }

    fn failed(rep: &mut CrmReport, n: usize) {
        rep.failed += n;
    }
}

impl<C: Crm> CrmSync<C> {
    pub fn new(kernel: Arc<Kernel>, crm: C) -> Self {
        Self::of(kernel, People(crm))
    }

    /// Done for now, with what the CRM has as it was.
    async fn keep(&self, tenant: TenantId, h: &Held) -> Result<bool, KernelError> {
        let hash = h.hash.clone().map_or(Param::Null, Param::Text);
        self.write(tenant, SENT, h.row, vec![names_json(&h.names), hash])
            .await
    }

    /// One person's turn. `true`: removed.
    async fn turn(&self, ctx: &RequestCtx, h: &Held) -> PortResult<bool> {
        let k = &*self.kernel;
        let t = ctx.tenant;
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
                    self.link.0.remove(ctx, h.row.key).await?;
                }
                return Ok(self.write(t, GONE, h.row, vec![]).await?);
            }
        };
        let plan = self.link.0.plan(ctx).await?;
        let mut hash = Sha256::new();
        // The key makes equal people hash differently.
        hash.update(serde_json::json!([h.row.key, plan.stamp, fields]).to_string());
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
        if !self
            .write(t, STARTED, h.row, vec![names_json(&names)])
            .await?
        {
            return Ok(false);
        }
        let person = CrmPerson {
            key: h.row.key,
            fields,
            noted: names,
        };
        let sent = self.link.0.put(ctx, &person).await?;
        self.write(t, SENT, h.row, vec![names_json(&sent), Param::Text(hash)])
            .await?;
        Ok(false)
    }
}
