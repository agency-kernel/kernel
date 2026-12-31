//! The history of one record: its trail rows (who changed it, how, why), read by anyone who may see the record.
//!
//! - The record is read first under the caller's own view (module wall, access residual): a record the caller
//!   cannot see is "not found", exactly like one that does not exist, and no trail row of it is read.
//! - Rows come newest first, at most the caller's page size (the edge's clamp, never above the kernel's list
//!   maximum); `truncated` says more exist.
//! - Rows are served as the reader may see them: no actor id (only whether the reader acted, `by_me`), and an input
//!   holding a record id only when it names a reference field and the reader can see its target; every other id
//!   input is left out (fail closed: an input declares no target entity).
//! - Each row carries the state change (`from_state`, `to_state`) and the command's other inputs as given (a reason,
//!   a detail, a new slot).
//! - A blueprint may keep the old and the new value of some fields (`history`). They are read by the roles the tenant
//!   lists, each on the records that role itself reaches, and only for the fields it sees there; a reference shows only
//!   when the reader can see what it named, before and after. Nothing here knows an entity, a command or an input name: they come from the trail.
use std::collections::{BTreeMap, BTreeSet};

use chrono::{DateTime, Utc};
use kernel_api::{PortResult, Record, RecordId, RequestCtx, TenantId, Uuid, Value};
use serde_json::Value as J;

use crate::access::Residual;
use crate::catalog::Table;
use crate::command::value_json;
use crate::db::{Param, tx::TenantTx};
use crate::query::Built;
use crate::session::Session;
use crate::{Kernel, KernelError, db, query};

/// One trail row as a reader sees it.
#[derive(Debug, Clone, PartialEq)]
pub struct HistoryEntry {
    pub id: Uuid,
    pub at: DateTime<Utc>,
    /// `create`, `update`, a command name, or a kernel action (`view.save`...).
    pub action: String,
    /// The acting principal is the reader (the actor's id is never served: GA17).
    pub by_me: bool,
    /// `user`, `flow`, `timer`... (ADR 018).
    pub cause: String,
    pub from_state: Option<String>,
    pub to_state: Option<String>,
    /// The command's declared inputs as given, each as text (a timestamp in RFC 3339, a number in decimal); a nested
    /// value (an object, a list, an automation's shadow log) is left out; `None` for plain writes. Labels come from the command's declared inputs. An id input
    /// is kept only when it names a reference field whose target the reader can see.
    pub inputs: Option<BTreeMap<String, String>>,
    /// The kept fields this change moved, for a reader the tenant lists (blueprint `history`); empty otherwise.
    pub changes: Vec<FieldChange>,
}

/// A kept field's value before and after a change, as a record serves it (JSON null: it had none).
#[derive(Debug, Clone, PartialEq)]
pub struct FieldChange {
    pub field: String,
    pub from: Value,
    pub to: Value,
}

impl FieldChange {
    /// The change as the API serves it: `{ field, from, to }`.
    pub fn json(&self) -> serde_json::Value {
        serde_json::json!({ "field": self.field, "from": value_json(&self.from), "to": value_json(&self.to) })
    }
}

/// A value as the trail kept it.
fn kept(v: &J) -> Value {
    if v.is_null() {
        Value::Null
    } else {
        Value::Json(v.clone())
    }
}

/// The kept fields of `t` (blueprint `history`) that differ between the two rows: `{field: [old, new]}`.
pub(crate) fn changes(
    t: &Table,
    before: &Record,
    after: &Record,
) -> Option<serde_json::Map<String, J>> {
    let value = |r: &Record, f: &String| r.get(f).map_or(J::Null, value_json);
    let moved: serde_json::Map<String, J> = (t.history.iter())
        .flat_map(|h| &h.fields)
        .map(|f| (f, value(before, f), value(after, f)))
        .filter(|(_, old, new)| old != new)
        .map(|(f, old, new)| (f.clone(), J::Array(vec![old, new])))
        .collect();
    (!moved.is_empty()).then_some(moved)
}

#[derive(Debug, Clone, PartialEq, Default)]
pub struct History {
    pub entries: Vec<HistoryEntry>,
    /// More rows exist than were read.
    pub truncated: bool,
}

/// Takes one kept field out of a record's earlier entries.
const FORGET: &str = "UPDATE trail SET changes = NULLIF(changes - $4::text, '{}'::jsonb) \
     WHERE tenant_id = $1 AND entity = $2 AND record_id = $3 AND changes ? $4::text RETURNING id";

/// The fixed SQL of this module (guardrails lint).
pub(crate) fn static_sql() -> Vec<&'static str> {
    vec![FORGET]
}

impl Kernel {
    /// A name the tenant now stores short (kernel `shorten`) stays whole nowhere: its change leaves no value in
    /// `changes`, and those of the record's earlier entries go.
    pub(crate) async fn short_names_leave_none(
        &self,
        tx: &TenantTx,
        tenant: TenantId,
        t: &Table,
        id: Uuid,
        after: &Record,
        changes: &mut serde_json::Map<String, J>,
    ) -> Result<(), KernelError> {
        if changes.is_empty() {
            return Ok(());
        }
        for f in self.stored_short(tx, tenant, t, after).await? {
            if changes.remove(f).is_none() {
                continue;
            }
            tx.query(&Built {
                sql: FORGET.to_string(),
                params: vec![
                    Param::Uuid(tenant.0),
                    Param::Text(t.name.to_string()),
                    Param::Uuid(id),
                    Param::Text(f.to_string()),
                ],
            })
            .await?;
        }
        Ok(())
    }

    /// The trail of one record the caller may see, newest first, at most `limit` rows (and the list maximum).
    pub async fn history(
        &self,
        ctx: &RequestCtx,
        entity: &str,
        id: RecordId,
        limit: u32,
    ) -> PortResult<History> {
        Ok(self.k_history(ctx, entity, id, limit).await?)
    }

    async fn k_history(
        &self,
        ctx: &RequestCtx,
        entity: &str,
        id: RecordId,
        limit: u32,
    ) -> Result<History, KernelError> {
        let s = self.open(ctx, false).await?;
        let r = async {
            // The record's own read: module wall, view residual, 404 when hidden (mutation `history-scope`).
            self.s_get(&s, ctx, entity, id).await?;
            let t = self.exposed(entity)?;
            // A record read as a summary only (G41) has no history for the reader: its entries tell other fields.
            self.read_in_full(&s, ctx, t, id.0).await?;
            let tt = self.internal("trail")?;
            let max = limit.clamp(1, self.limits.list.max);
            // A reader who may not see the record's internal fields (ADR 004 field masks) sees no command inputs
            // either: a return's reason and detail are the internal review those fields hold.
            let inputs_shown = self.internal_shown(&s, ctx, t, id.0).await?;
            // Nor the entries of writes that may set an internal field (a return's time is the hidden
            // `returned_at`, a reopening tells the hidden reason), nor any entry written in the same transaction
            // as one (it carries the same time: an automation's run entry after its command, for one).
            let mut hidden = if inputs_shown {
                Default::default()
            } else {
                crate::masks::actions_setting_internal(t)
            };
            // ... nor the runs that follow one: they come later, in a transaction of their own.
            let declared = self.config.as_ref().map(|c| &c.automations.after);
            let mut after: Vec<String> = (declared.into_iter().flatten())
                .filter(|(_, table, cmds)| {
                    *table == t.name && cmds.iter().any(|c| hidden.contains(c.as_str()))
                })
                .map(|(flow, _, _)| format!("{flow}@"))
                .collect();
            // Nor that an automation judged an internal field: its run is there only when the field said so. Whether
            // a version the pack no longer lists did is not known any more, so its runs are left out too.
            let told = |action: &str| {
                let flows = self.config.as_ref().map(|c| &c.automations);
                let flow = action.split_once('@').map_or(action, |(f, _)| f);
                let version = action.strip_suffix(".shadow").unwrap_or(action);
                let retired = |a: &crate::automations::Declarations| {
                    flow.starts_with("automation.") && !a.listed.contains(version)
                };
                !inputs_shown && flows.is_some_and(|a| a.internal.contains(flow) || retired(a))
            };
            // Nor that somebody asked to erase the person or stopped it, unless the reader may erase them.
            // The runs of the automations that told them say so too, shadow ones as well: `<flow>@v<n>`.
            if t.person_status.is_some() && !self.is_told_of_erase(&s, ctx, t.name, id).await? {
                hidden.extend(crate::erase::TOLD);
                after.extend(
                    self.erase_flows()
                        .into_keys()
                        .map(|flow| format!("{flow}@")),
                );
            }
            let is_hidden = |action: &str| {
                hidden.contains(action) || after.iter().any(|f| action.starts_with(f))
            };
            // The page and `truncated` count the entries the reader sees: read more rows until the page fills.
            let cap = self.limits.list.max.saturating_mul(16).max(max + 1);
            let mut fetch = max.saturating_add(1);
            let (rows, more) = loop {
                let q = query::select_trail(tt, ctx.tenant, t.name, id.0, fetch)?;
                let raw = s.tx.query(&q).await?;
                let more = raw.len() >= fetch as usize;
                let mut all = vec![];
                for row in &raw {
                    all.push(entry(&db::decode(tt, row)?, ctx.actor.0)?);
                }
                let hidden_at: BTreeSet<DateTime<Utc>> = all
                    .iter()
                    .filter(|e| is_hidden(&e.action))
                    .map(|e| e.at)
                    .collect();
                // With more rows unread, the oldest time read may have more entries of its transaction there.
                let cut = if more { all.last().map(|e| e.at) } else { None };
                let seen: Vec<HistoryEntry> = all
                    .into_iter()
                    .filter(|e| !hidden_at.contains(&e.at))
                    .filter(|e| !told(&e.action))
                    .filter(|e| hidden.is_empty() || Some(e.at) != cut)
                    .collect();
                if seen.len() > max as usize || !more || fetch >= cap {
                    break (seen, more);
                }
                fetch = fetch.saturating_mul(4).min(cap);
            };
            let truncated = rows.len() > max as usize || more;
            // A tenant's fields have a reader rule of their own (ADR 038): their entries name them to who reads them.
            let x = self.tenant_fields_read(&s, ctx, t, id.0).await?;
            let named = |k: &str| {
                k.split_once('.')
                    .is_some_and(|(p, _)| p == crate::tenant_fields::PREFIX)
            };
            let kept = self.kept_fields(&s, ctx, t, id.0).await?;
            let mut seen = Seen::new();
            let mut entries = vec![];
            for mut e in rows.into_iter().take(max as usize) {
                if let Some(inputs) = e.inputs.take() {
                    let (mut own, rest): (BTreeMap<_, _>, BTreeMap<_, _>) =
                        inputs.into_iter().partition(|(k, _)| named(k));
                    own.retain(|k, _| x.contains(k));
                    if inputs_shown {
                        own.extend(self.visible_inputs(&s, ctx, t, rest).await?);
                    }
                    e.inputs = (inputs_shown || !own.is_empty()).then_some(own);
                }
                let mut changes = vec![];
                for c in std::mem::take(&mut e.changes) {
                    if kept.contains(&c.field) && self.names_seen(&s, ctx, t, &c, &mut seen).await?
                    {
                        changes.push(c);
                    }
                }
                e.changes = changes;
                entries.push(e);
            }
            Ok(History { entries, truncated })
        }
        .await;
        self.finish(s, r).await
    }

    /// The kept fields whose values the caller reads on this record: none without a role the tenant lists that reaches
    /// it, and an internal field only where such a role sees it there.
    async fn kept_fields(
        &self,
        s: &Session,
        ctx: &RequestCtx,
        t: &Table,
        id: Uuid,
    ) -> Result<BTreeSet<String>, KernelError> {
        let (Some(h), Some(listed)) = (&t.history, self.history_roles(s, ctx, t, id).await?) else {
            return Ok(BTreeSet::new());
        };
        let internal = !h.fields.iter().any(|f| t.internal.contains(&f.as_str()))
            || self
                .reached_as(s, ctx, t, id, &listed, "view_internal")
                .await?;
        Ok((h.fields.iter())
            .filter(|f| internal || !t.internal.contains(&f.as_str()))
            .cloned()
            .collect())
    }

    /// The roles the tenant lists for the history of `t`'s records, when the caller holds one that reaches this record.
    pub(crate) async fn history_roles(
        &self,
        s: &Session,
        ctx: &RequestCtx,
        t: &Table,
        id: Uuid,
    ) -> Result<Option<Vec<String>>, KernelError> {
        let Some(h) = &t.history else {
            return Ok(None);
        };
        let v = self.setting_in_str(&s.tx, ctx.tenant, &h.roles_key).await?;
        let listed: Vec<String> = serde_json::from_value(v)
            .map_err(|e| KernelError::Config(format!("{}: not a list: {e}", h.roles_key)))?;
        let there = self.reached_as(s, ctx, t, id, &listed, "view").await?;
        Ok(there.then_some(listed))
    }

    /// Whether the caller's roles among `listed` may do `action` on the record `id` by themselves.
    async fn reached_as(
        &self,
        s: &Session,
        ctx: &RequestCtx,
        t: &Table,
        id: Uuid,
        listed: &[String],
        action: &str,
    ) -> Result<bool, KernelError> {
        Ok(
            match self.residual_held(s, ctx, t, Some(listed), false, action)? {
                Residual::Always => true,
                Residual::Never => false,
                r => !(s.tx)
                    .query(&query::exists_by_id(t, ctx.tenant, id, &r)?)
                    .await?
                    .is_empty(),
            },
        )
    }

    /// Whether every record a changed reference named, before and after, is one the caller can see. A field that is no
    /// reference names none.
    async fn names_seen(
        &self,
        s: &Session,
        ctx: &RequestCtx,
        t: &Table,
        c: &FieldChange,
        seen: &mut Seen,
    ) -> Result<bool, KernelError> {
        let list = t.ref_lists.get(c.field.as_str());
        let Some(target) = ref_target(t, &c.field).or(list.map(|l| l.target.as_str())) else {
            return Ok(true);
        };
        let tt = self.exposed(target)?;
        let view = self.residual(s, ctx, tt, "view")?;
        for id in named(&c.from).chain(named(&c.to)) {
            let Some(id) = id else { return Ok(false) };
            let key = (target.to_string(), id);
            if !seen.contains_key(&key) {
                let there = view != Residual::Never
                    && !(s.tx)
                        .query(&query::exists_by_id(tt, ctx.tenant, id, &view)?)
                        .await?
                        .is_empty();
                seen.insert(key.clone(), there);
            }
            if !seen[&key] {
                return Ok(false);
            }
        }
        Ok(true)
    }

    /// The inputs the reader may see: an id is kept only for a reference field whose target the reader can view.
    async fn visible_inputs(
        &self,
        s: &Session,
        ctx: &RequestCtx,
        t: &Table,
        inputs: BTreeMap<String, String>,
    ) -> Result<BTreeMap<String, String>, KernelError> {
        let mut out = BTreeMap::new();
        for (k, v) in inputs {
            let Ok(id) = Uuid::parse_str(&v) else {
                out.insert(k, v);
                continue;
            };
            let Some(target) = ref_target(t, &k) else {
                continue;
            };
            let tt = self.exposed(target)?;
            let view = self.residual(s, ctx, tt, "view")?;
            if view != Residual::Never
                && !s
                    .tx
                    .query(&query::exists_by_id(tt, ctx.tenant, id, &view)?)
                    .await?
                    .is_empty()
            {
                out.insert(k, v);
            }
        }
        Ok(out)
    }
}

/// The records looked up for one answer, by table and id, and whether the caller sees them.
type Seen = BTreeMap<(String, Uuid), bool>;

/// The ids a reference value holds, one or a list; `None` for anything else in it (then nothing of it is shown).
fn named(v: &Value) -> impl Iterator<Item = Option<Uuid>> + '_ {
    let one = |v: &J| v.as_str().and_then(|s| Uuid::parse_str(s).ok());
    let all: Vec<Option<Uuid>> = match v {
        Value::Json(J::Array(l)) => l.iter().map(one).collect(),
        Value::Json(v) => vec![one(v)],
        Value::Null => vec![],
        _ => vec![None],
    };
    all.into_iter()
}

/// The table a reference field points at; `None` for any other name (its id input is then left out).
fn ref_target<'a>(t: &'a Table, field: &str) -> Option<&'a str> {
    t.refs.get(field).map(String::as_str)
}

fn entry(r: &kernel_api::Record, me: Uuid) -> Result<HistoryEntry, KernelError> {
    let text = |k: &str| match r.get(k) {
        Some(Value::Text(s)) => Some(s.clone()),
        _ => None,
    };
    let uuid = |k: &str| match r.get(k) {
        Some(Value::Uuid(u)) => Ok(*u),
        _ => Err(KernelError::Config(format!("trail.{k} is not a uuid"))),
    };
    let actor_id = uuid("actor_id")?;
    Ok(HistoryEntry {
        id: uuid("id")?,
        at: match r.get("at") {
            Some(Value::Time(t)) => *t,
            _ => return Err(KernelError::Config("trail.at is not a time".into())),
        },
        action: text("action").unwrap_or_default(),
        by_me: actor_id == me,
        cause: text("cause").unwrap_or_default(),
        from_state: text("from_state"),
        to_state: text("to_state"),
        inputs: match r.get("inputs") {
            Some(Value::Json(serde_json::Value::Object(o))) => Some(
                // Scalars only (fail closed): a nested value (an automation's shadow log, `{"would": [...]}`) may
                // hold ids of records the reader cannot see, and nothing here can check them; it is left out.
                o.iter()
                    .filter_map(|(k, v)| {
                        let text = match v {
                            serde_json::Value::String(s) => s.clone(),
                            serde_json::Value::Number(n) => n.to_string(),
                            serde_json::Value::Bool(b) => b.to_string(),
                            _ => return None,
                        };
                        Some((k.clone(), text))
                    })
                    .collect(),
            ),
            _ => None,
        },
        changes: match r.get("changes") {
            Some(Value::Json(J::Object(o))) => (o.iter())
                .filter_map(|(f, v)| {
                    let [from, to] = v.as_array()?.as_slice() else {
                        return None;
                    };
                    Some(FieldChange {
                        field: f.clone(),
                        from: kept(from),
                        to: kept(to),
                    })
                })
                .collect(),
            _ => vec![],
        },
    })
}
