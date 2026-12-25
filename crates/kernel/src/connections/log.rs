//! The delivery log of a connection (`GET /v1/settings/connections/{kind}/deliveries`): the newest messages of a kind
//! that sends to people, whatever became of each. The walls are those of the messages that were not sent
//! (`messaging::failed`): Cedar `view` on the tenant's `Settings`, then each row under the reader's own view of the
//! record it is about. It says less than that list: no recipient at all, and never an address, the message's
//! parameters or a provider's words.
use kernel_api::{PortResult, Reason, RequestCtx, Uuid, Value};
use serde_json::{Value as J, json};

use crate::inbox::{text_of, time_of};
use crate::messaging::failed::{reason_json, shown};
use crate::query::Outbox;
use crate::{Kernel, KernelError, Session};

/// One message of the log.
#[derive(Debug, Clone, PartialEq)]
pub struct LoggedMessage {
    pub id: Uuid,
    pub entity: String,
    pub record_id: Uuid,
    pub template: String,
    pub state: String,
    pub attempts: i64,
    /// Why it is not sent: the code and the parameters staff may read.
    pub reason: Option<Reason>,
    pub created_at: Option<String>,
    pub sent_at: Option<String>,
}

impl LoggedMessage {
    pub fn json(&self) -> J {
        json!({
            "id": self.id, "entity": self.entity, "record_id": self.record_id, "template": self.template,
            "state": self.state, "attempts": self.attempts, "reason": reason_json(self.reason.as_ref()),
            "created_at": self.created_at, "sent_at": self.sent_at,
        })
    }
}

/// One read: at most `connections.log_max`, and whether more may exist.
#[derive(Debug, Clone, PartialEq)]
pub struct LogPage {
    pub items: Vec<LoggedMessage>,
    pub more: bool,
}

impl Kernel {
    pub async fn connection_log(&self, ctx: &RequestCtx, kind: &str) -> PortResult<LogPage> {
        let s = self.open(ctx, false).await?;
        let r = self.k_connection_log(&s, ctx, kind).await;
        Ok(self.finish(s, r).await?)
    }

    async fn k_connection_log(
        &self,
        s: &Session,
        ctx: &RequestCtx,
        kind: &str,
    ) -> Result<LogPage, KernelError> {
        // The access check is in the read: a kind is named to nobody before it.
        let max = self.limits.log;
        let (rows, more) = self.outbox(s, ctx, Outbox::Channel(kind), max).await?;
        if !self.known_kind(kind)?.recipients {
            return Err(KernelError::Refused(
                Reason::new("connection.no_log").with("kind", kind),
            ));
        }
        let items = rows
            .into_iter()
            .map(|(seen, r)| LoggedMessage {
                id: seen.id,
                entity: seen.entity,
                record_id: seen.record_id,
                template: seen.template,
                state: text_of(r.get("state")),
                attempts: match r.get("attempts") {
                    Some(Value::Int(n)) => *n,
                    _ => 0,
                },
                reason: shown(r.get("reason")),
                created_at: time_of(r.get("created_at")),
                sent_at: seen.sent_at,
            })
            .collect();
        Ok(LogPage { items, more })
    }
}
