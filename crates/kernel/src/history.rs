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
//!   a detail, a new slot). Nothing here knows an entity, a command or an input name: they come from the trail.
use std::collections::BTreeMap;

use chrono::{DateTime, Utc};
use kernel_api::{PortResult, RecordId, RequestCtx, Uuid, Value};

use crate::access::Residual;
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
}

#[derive(Debug, Clone, PartialEq, Default)]
pub struct History {
    pub entries: Vec<HistoryEntry>,
    /// More rows exist than were read.
    pub truncated: bool,
}

impl Kernel {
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
            let hidden = if inputs_shown {
                Default::default()
            } else {
                crate::masks::actions_setting_internal(t)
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
                let hidden_at: std::collections::BTreeSet<DateTime<Utc>> = all
                    .iter()
                    .filter(|e| hidden.contains(e.action.as_str()))
                    .map(|e| e.at)
                    .collect();
                // With more rows unread, the oldest time read may have more entries of its transaction there.
                let cut = if more { all.last().map(|e| e.at) } else { None };
                let seen: Vec<HistoryEntry> = all
                    .into_iter()
                    .filter(|e| !hidden_at.contains(&e.at))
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
                entries.push(e);
            }
            Ok(History { entries, truncated })
        }
        .await;
        self.finish(s, r).await
    }

    /// The inputs the reader may see: an id is kept only for a reference field whose target the reader can view.
    async fn visible_inputs(
        &self,
        s: &Session,
        ctx: &RequestCtx,
        t: &crate::catalog::Table,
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

/// The table a reference field points at; `None` for any other name (its id input is then left out).
fn ref_target<'a>(t: &'a crate::catalog::Table, field: &str) -> Option<&'a str> {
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
    })
}
