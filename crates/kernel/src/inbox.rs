//! The reader's inbox (back office D19, G34): the messages sent to the signed-in person on an inbox channel (config
//! `messaging.inbox_channels`), newest first, each with a read mark that only its owner sets.
//!
//! The walls, as for a post-it (owner-only, no reach):
//! - Own messages only: the rows whose reached Party is the caller (`deliveries.reached_id`). Another person's
//!   message is "not found", whether it exists or not, for a list, a read and a mark alike. Acting for someone never
//!   reads or marks their inbox (`access.forbidden`), and no system cause has one.
//! - Under the reader's view: a message is listed and marked only while the reader may view the record it is about
//!   (its step's entity, judged with that entity's view residual, as saved views judge their references). A message
//!   about a record the reader no longer sees is gone, as an unknown id; so is one whose step the pack dropped.
//! - Cedar decides who has an inbox at all: `view` (list) and `edit` (mark) on the kernel entity `Inbox`, whose
//!   `owner` is the caller (`AccessEngine::inbox_allowed`), so a pack writes `resource.owner == principal` like a
//!   post-it's owner rule. The mark is the only write, and it writes `read_at` of the caller's own row only.
//! - No reach: the inbox names no unit and adds no relation, so it widens nobody's view of anything.
use std::collections::{BTreeMap, BTreeSet};

use kernel_api::{Cause, PortResult, RequestCtx, Uuid, Value};
use serde_json::{Value as J, json};

use crate::access::Residual;
use crate::{Kernel, KernelError, Session, db, query};

const TABLE: &str = "deliveries";

/// One message as its owner reads it: the template key and its parameters (the step's payload as the outbox stored
/// it when the message was queued, not re-read for the reader; the client renders the template in the reader's
/// language), the record it is about, when it was sent and when its owner marked it read.
#[derive(Debug, Clone, PartialEq)]
pub struct InboxItem {
    pub id: Uuid,
    pub entity: String,
    pub record_id: Uuid,
    pub template: String,
    pub params: J,
    pub sent_at: Option<String>,
    pub read_at: Option<String>,
}

impl InboxItem {
    pub fn json(&self) -> J {
        json!({
            "id": self.id, "entity": self.entity, "record_id": self.record_id, "template": self.template,
            "params": self.params, "sent_at": self.sent_at, "read_at": self.read_at,
            "read": self.read_at.is_some(),
        })
    }
}

/// One read of the inbox: the readable messages, newest first, at most `messaging.inbox_max`, and whether a readable
/// message beyond that cap exists.
#[derive(Debug, Clone, PartialEq)]
pub struct InboxPage {
    pub items: Vec<InboxItem>,
    pub more: bool,
}

fn time_of(v: Option<&Value>) -> Option<String> {
    match v {
        Some(Value::Time(t)) => Some(t.to_rfc3339()),
        _ => None,
    }
}

fn uuid_of(v: Option<&Value>) -> Option<Uuid> {
    match v {
        Some(Value::Uuid(u)) => Some(*u),
        _ => None,
    }
}

fn text_of(v: Option<&Value>) -> String {
    match v {
        Some(Value::Text(t)) => t.clone(),
        _ => String::new(),
    }
}

impl Kernel {
    /// The caller's own inbox, or a refusal: only a person signed in as themself has one, and only if the policy set
    /// lets them `action` it.
    async fn inbox_session(
        &self,
        ctx: &RequestCtx,
        action: &str,
        write: bool,
    ) -> Result<(Session, Vec<String>), KernelError> {
        if ctx.cause != Cause::User || ctx.subject != ctx.actor {
            return Err(KernelError::Forbidden);
        }
        let channels: Vec<String> = self
            .k_setting(ctx, crate::messaging::INBOX_CHANNELS)
            .await?
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(|c| c.as_str().map(String::from))
            .collect();
        let s = self.open(ctx, write).await?;
        let allowed = s.engine.inbox_allowed(
            ctx.tenant,
            ctx.actor,
            &s.principal,
            action,
            self.clock.now(ctx.tenant).timestamp(),
        );
        if !allowed {
            let _ = s.tx.rollback().await;
            return Err(KernelError::Forbidden);
        }
        Ok((s, channels))
    }

    /// Rows the reader may still read: each message's record must be in the reader's view of its step's entity.
    async fn under_view(
        &self,
        s: &Session,
        ctx: &RequestCtx,
        rows: Vec<kernel_api::Record>,
    ) -> Result<Vec<InboxItem>, KernelError> {
        let steps = &self
            .config
            .as_ref()
            .ok_or_else(|| KernelError::Config("no manifest: messaging is off".into()))?
            .messaging
            .steps;
        let mut items = vec![];
        let mut tables: BTreeMap<String, &str> = BTreeMap::new();
        for r in rows {
            let key = (text_of(r.get("flow")), text_of(r.get("step")));
            let (Some(id), Some(record_id), Some(step)) = (
                uuid_of(r.get("id")),
                uuid_of(r.get("record_id")),
                steps.get(&key),
            ) else {
                continue;
            };
            tables.insert(step.entity.clone(), &step.table);
            items.push(InboxItem {
                id,
                entity: step.entity.clone(),
                record_id,
                template: text_of(r.get("template")),
                params: match r.get("params") {
                    Some(Value::Json(j)) => j.clone(),
                    _ => J::Null,
                },
                sent_at: time_of(r.get("sent_at")),
                read_at: time_of(r.get("read_at")),
            });
        }
        let mut by_entity: BTreeMap<&str, Vec<Uuid>> = BTreeMap::new();
        for i in &items {
            by_entity.entry(&i.entity).or_default().push(i.record_id);
        }
        let mut visible: BTreeSet<(String, Uuid)> = BTreeSet::new();
        for (entity, ids) in by_entity {
            let Ok(t) = self.exposed(tables[entity]) else {
                continue;
            };
            let view = self.residual(s, ctx, t, "view")?;
            if view == Residual::Never {
                continue;
            }
            for row in
                s.tx.query(&query::ids_matching(t, ctx.tenant, &ids, &view)?)
                    .await?
            {
                visible.insert((entity.to_string(), row.get::<_, Uuid>(0)));
            }
        }
        items.retain(|i| visible.contains(&(i.entity.clone(), i.record_id)));
        Ok(items)
    }

    /// `GET /v1/inbox`: the caller's own messages, newest first, at most `messaging.inbox_max` (the inbox is a
    /// notification list, not an archive); `unread` keeps those not marked read. The cap counts messages the reader
    /// may read: the rows are read page by page (keyset on sent time and id, both descending, so rows sent in one
    /// dispatch round at one instant page by id) and filtered under the reader's view until the list is full or the
    /// rows run out, so newer messages about records the reader no longer sees never push their readable ones out
    /// (S1). The scan is bounded: at most `messaging.inbox_scan_max` rows per read. `more` is true when a readable
    /// message beyond the cap exists, or when the scan stopped at its bound before the reader's rows ran out (then
    /// it tells only that the reader has that many messages of their own, readable or not).
    pub async fn inbox(&self, ctx: &RequestCtx, unread: bool) -> PortResult<InboxPage> {
        let (s, channels) = self.inbox_session(ctx, "view", false).await?;
        let cap = self.limits.inbox as usize;
        let r = async {
            let t = self.internal(TABLE)?;
            // One readable message more than the cap tells whether there is more.
            let want = self.limits.inbox.saturating_add(1);
            let mut left = self.limits.inbox_scan;
            let mut items = vec![];
            let mut after = None;
            let mut cut = false;
            loop {
                let page = want.min(left);
                let q = query::select_inbox(
                    t,
                    ctx.tenant,
                    ctx.actor.0,
                    &channels,
                    unread,
                    None,
                    after,
                    page,
                )?;
                let mut rows = vec![];
                for row in s.tx.query(&q).await? {
                    rows.push(db::decode(t, &row)?);
                }
                left = left.saturating_sub(rows.len() as u32);
                let full = rows.len() == page as usize;
                after = rows.last().and_then(|r| {
                    let at = match r.get("sent_at") {
                        Some(Value::Time(at)) => Some(*at),
                        _ => None,
                    };
                    Some((at?, uuid_of(r.get("id"))?))
                });
                items.extend(self.under_view(&s, ctx, rows).await?);
                if items.len() > cap || !full || after.is_none() {
                    break;
                }
                if left == 0 {
                    cut = true;
                    break;
                }
            }
            let more = items.len() > cap || cut;
            items.truncate(cap);
            Ok(InboxPage { items, more })
        }
        .await;
        Ok(self.finish(s, r).await?)
    }

    /// `POST /v1/inbox/{id}/read` (`read`) and `/unread`: the owner's mark on one of their own messages. Any other id,
    /// another person's message or one about a record the caller no longer sees, is not found.
    pub async fn mark_inbox(
        &self,
        ctx: &RequestCtx,
        id: Uuid,
        read: bool,
    ) -> PortResult<InboxItem> {
        let (s, channels) = self.inbox_session(ctx, "edit", true).await?;
        let r = async {
            let t = self.internal(TABLE)?;
            let q = query::select_inbox(
                t,
                ctx.tenant,
                ctx.actor.0,
                &channels,
                false,
                Some(id),
                None,
                1,
            )?;
            let rows = s.tx.query(&q).await?;
            let row = rows
                .first()
                .map(|r| db::decode(t, r))
                .transpose()?
                .ok_or(KernelError::NotFound)?;
            let mut item = self
                .under_view(&s, ctx, vec![row])
                .await?
                .pop()
                .ok_or(KernelError::NotFound)?;
            let at = read.then(|| self.clock.now(ctx.tenant));
            s.tx.query(&query::set_read_at(t, ctx.tenant, ctx.actor.0, id, at)?)
                .await?;
            item.read_at = at.map(|t| t.to_rfc3339());
            Ok(item)
        }
        .await;
        Ok(self.finish(s, r).await?)
    }
}
