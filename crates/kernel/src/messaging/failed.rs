//! `GET /v1/messages/failed`: the messages that will not be sent (`refused`, `dead`), for the staff who may see the
//! agency's settings, newest first. A read of the outbox, nothing is written.
//!
//! Walls: Cedar `view` on the tenant's `Settings` first, then each row under the reader's own view of the record it
//! is about, so a coordinator reads only their sites' failures. The answer never carries an address, the message's
//! parameters or a free text of a provider: of a reason, its code and the parameters in `SHOWN` only. A person the
//! same message already reached (`messaging.already_reached`) is not a failure and is left out.
//! A row whose step is no longer in the manifest names no entity to check, so it is not listed (fail closed).
use std::collections::BTreeMap;

use kernel_api::{PortResult, Record, RequestCtx, Uuid, Value};
use serde_json::{Value as J, json};

use super::DELIVERIES;
use crate::inbox::{InboxItem, text_of, time_of, uuid_of};
use crate::{Kernel, KernelError, Session, db, query};

/// The reason parameters staff read; anything else a reason carries (a provider's own words) stays in the outbox.
const SHOWN: [&str; 5] = ["attempts", "last", "channel", "purpose", "template"];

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

fn shown(reason: Option<&Value>) -> J {
    let Some(Value::Json(r)) = reason else {
        return J::Null;
    };
    let params: serde_json::Map<String, J> = r["params"]
        .as_object()
        .into_iter()
        .flatten()
        .filter(|(k, _)| SHOWN.contains(&k.as_str()))
        .map(|(k, v)| (k.clone(), v.clone()))
        .collect();
    json!({ "code": r["code"], "params": params })
}

fn failed(seen: InboxItem, r: &Record) -> Option<FailedMessage> {
    Some(FailedMessage {
        id: seen.id,
        entity: seen.entity,
        record_id: seen.record_id,
        recipient_id: uuid_of(r.get("recipient_id"))?,
        channel: text_of(r.get("channel")),
        template: seen.template,
        state: text_of(r.get("state")),
        reason: shown(r.get("reason")),
        failed_at: time_of(r.get("next_at")),
    })
}

impl Kernel {
    pub async fn failed_messages(&self, ctx: &RequestCtx) -> PortResult<FailedPage> {
        let s = self.open(ctx, false).await?;
        let r = self.k_failed_messages(&s, ctx).await;
        Ok(self.finish(s, r).await?)
    }

    /// Page by page until the list is full, the rows run out or `messaging.inbox_scan_max` rows were read (the
    /// inbox's bound: the same scan under a reader's view).
    async fn k_failed_messages(
        &self,
        s: &Session,
        ctx: &RequestCtx,
    ) -> Result<FailedPage, KernelError> {
        if !self.settings_allowed(s, ctx, "view")? {
            return Err(KernelError::Forbidden);
        }
        let t = self.internal(DELIVERIES)?;
        let cap = self.limits.failed as usize;
        let want = self.limits.failed.saturating_add(1);
        let mut left = self.limits.inbox_scan;
        let (mut items, mut after, mut cut) = (vec![], None, false);
        loop {
            let page = want.min(left);
            let mut rows = vec![];
            for row in
                s.tx.query(&query::select_failed(t, ctx.tenant, after, page)?)
                    .await?
            {
                rows.push(db::decode(t, &row)?);
            }
            left = left.saturating_sub(rows.len() as u32);
            let full = rows.len() == page as usize;
            after = rows.last().and_then(|r| match r.get("next_at") {
                Some(Value::Time(at)) => Some((*at, uuid_of(r.get("id"))?)),
                _ => None,
            });
            let by_id: BTreeMap<Uuid, Record> = rows
                .iter()
                .filter_map(|r| Some((uuid_of(r.get("id"))?, r.clone())))
                .collect();
            for seen in self.under_view(s, ctx, rows).await? {
                items.extend(by_id.get(&seen.id).and_then(|r| failed(seen, r)));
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
        Ok(FailedPage { items, more })
    }
}
