//! `GET /v1/messages/failed`: the messages that will not be sent (`refused`, `dead`), for the staff who may see the
//! agency's settings, newest first. A read of the outbox, nothing is written.
//!
//! Walls: Cedar `view` on the tenant's `Settings` first, then each row under the reader's own view of the record it
//! is about, so a coordinator reads only their sites' failures. The answer never carries an address, the message's
//! parameters or a free text of a provider: of a reason, its code and the parameters in `SHOWN` only. A person the
//! same message already reached (`messaging.already_reached`) is not a failure and is left out, as is a message the
//! agency switched off (`messaging.switched_off`) or one no longer true when its turn came (`messaging.no_longer_due`).
//! A row whose step is no longer in the manifest names no entity to check, so it is not listed (fail closed).
use std::collections::BTreeMap;

use kernel_api::{PortResult, Reason, Record, RecordId, RequestCtx, Uuid, Value};
use serde_json::{Value as J, json};

use super::DELIVERIES;
use crate::inbox::{InboxItem, text_of, time_of, uuid_of};
use crate::query::Outbox;
use crate::{Kernel, KernelError, Session, db, query};

/// The reason parameters staff read; anything else a reason carries (a provider's own words) stays in the outbox.
/// `key` is the setting that is empty, `why` the state of a provider's connection (`off`, `untested`, `expired`).
const SHOWN: [&str; 7] = [
    "attempts", "last", "channel", "purpose", "template", "key", "why",
];

/// One message that was not sent.
#[derive(Debug, Clone, PartialEq)]
pub struct FailedMessage {
    pub id: Uuid,
    pub entity: String,
    pub record_id: Uuid,
    pub recipient_id: Uuid,
    pub channel: String,
    pub template: String,
    /// `refused` (nobody to send to) or `dead` (the send failed for good).
    pub state: String,
    pub reason: J,
    pub failed_at: Option<String>,
}

impl FailedMessage {
    pub fn json(&self) -> J {
        json!({
            "id": self.id, "entity": self.entity, "record_id": self.record_id, "recipient_id": self.recipient_id,
            "channel": self.channel, "template": self.template, "state": self.state, "reason": self.reason,
            "failed_at": self.failed_at,
        })
    }
}

/// One read: at most `messaging.failed_max`, and whether more may exist.
#[derive(Debug, Clone, PartialEq)]
pub struct FailedPage {
    pub items: Vec<FailedMessage>,
    pub more: bool,
}

/// What staff may read of a stored reason: its code and the parameters in [`SHOWN`]; `None` when there is none.
pub(crate) fn shown(reason: Option<&Value>) -> Option<Reason> {
    let Some(Value::Json(r)) = reason else {
        return None;
    };
    let mut out = Reason::new(r["code"].as_str()?);
    out.params = r["params"]
        .as_object()
        .into_iter()
        .flatten()
        .filter(|(k, _)| SHOWN.contains(&k.as_str()))
        .map(|(k, v)| (k.clone(), v.clone()))
        .collect();
    Some(out)
}

pub(crate) fn reason_json(r: Option<&Reason>) -> J {
    r.map_or(J::Null, |r| json!({ "code": r.code, "params": r.params }))
}

fn failed((seen, r): (InboxItem, Record)) -> Option<FailedMessage> {
    Some(FailedMessage {
        id: seen.id,
        entity: seen.entity,
        record_id: seen.record_id,
        recipient_id: uuid_of(r.get("recipient_id"))?,
        channel: text_of(r.get("channel")),
        template: seen.template,
        state: text_of(r.get("state")),
        reason: reason_json(shown(r.get("reason")).as_ref()),
        failed_at: time_of(r.get("next_at")),
    })
}

impl Kernel {
    pub async fn failed_messages(&self, ctx: &RequestCtx) -> PortResult<FailedPage> {
        let s = self.open(ctx, false).await?;
        let r = self
            .outbox(&s, ctx, Outbox::Failed, self.limits.failed)
            .await;
        let (rows, more) = self.finish(s, r).await?;
        let items = rows.into_iter().filter_map(failed).collect();
        Ok(FailedPage { items, more })
    }

    /// At most `max` rows of the outbox, newest first, that the reader may see, and whether more may exist.
    /// Page by page until the list is full, the rows run out or `messaging.inbox_scan_max` rows were read (the
    /// inbox's bound: the same scan under a reader's view).
    pub(crate) async fn outbox(
        &self,
        s: &Session,
        ctx: &RequestCtx,
        which: Outbox<'_>,
        max: u32,
    ) -> Result<(Vec<(InboxItem, Record)>, bool), KernelError> {
        if !self.settings_allowed(s, ctx, "view")? {
            return Err(KernelError::Forbidden);
        }
        let t = self.internal(DELIVERIES)?;
        let cap = max as usize;
        let want = max.saturating_add(1);
        let erase = self.erase_flows();
        let mut left = self.limits.inbox_scan;
        let (mut items, mut after, mut cut) = (vec![], None, false);
        loop {
            let page = want.min(left);
            let mut rows = vec![];
            for row in
                s.tx.query(&query::select_outbox(t, ctx.tenant, which, after, page)?)
                    .await?
            {
                rows.push(db::decode(t, &row)?);
            }
            left = left.saturating_sub(rows.len() as u32);
            let full = rows.len() == page as usize;
            after = rows.last().and_then(|r| match r.get(which.at()) {
                Some(Value::Time(at)) => Some((*at, uuid_of(r.get("id"))?)),
                _ => None,
            });
            let mut by_id: BTreeMap<Uuid, Record> = rows
                .iter()
                .filter_map(|r| Some((uuid_of(r.get("id"))?, r.clone())))
                .collect();
            for seen in self.under_view(s, ctx, rows).await? {
                // That somebody is to be erased is read by who may erase them (ADR 048).
                if let Some(table) = erase.get(&seen.step.0) {
                    let id = RecordId(seen.record_id);
                    if !self.is_told_of_erase(s, ctx, table, id).await? {
                        continue;
                    }
                }
                items.extend(by_id.remove(&seen.id).map(|r| (seen, r)));
            }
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
        Ok((items, more))
    }
}
