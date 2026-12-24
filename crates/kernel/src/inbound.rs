//! Genuine messages from outside providers, handled once (k-inbound-signed). The signature is checked before
//! (`adapter-inbound`); here the message's id is kept in the transaction of what the message does, so the two commit
//! together or not at all: a refused or failed message leaves no id and the provider's next try runs again, and a
//! message sent twice, or twice at once, acts once (the unique index makes the second wait for the first).
use kernel_api::inbound::{InboundHandler, InboundMessage, Received};
use kernel_api::{Cause, PortError, PortResult, Record, RequestCtx, Uuid, Value, settings};

use crate::automations::{JobUnit, from_port};
use crate::replay::{KEY_MAX, check_key};
use crate::session::{CONTENDED_RETRIES, unit};
use crate::{Kernel, KernelError, query};

const TABLE: &str = "inbound_messages";

impl Kernel {
    /// Runs `handler` on `message` once per tenant, provider and message id, as the tenant's system webhook principal
    /// (any other caller is refused). A kind the handler does not act on is `Ignored` and leaves nothing.
    pub async fn receive_inbound<H: InboundHandler>(
        &self,
        ctx: &RequestCtx,
        provider: &str,
        message: &InboundMessage,
        handler: &H,
    ) -> PortResult<Received> {
        if *ctx != RequestCtx::system(ctx.tenant, Cause::Webhook) {
            return Err(KernelError::Forbidden.into());
        }
        if !handler.handles(&message.kind) {
            return Ok(Received::Ignored);
        }
        let id_max = settings::int(self, ctx, KEY_MAX).await?;
        check_key(&message.id, id_max).map_err(|_| PortError::invalid("inbound.malformed"))?;
        Ok(unit!(self, ctx, true, |s| async {
            let row = Record::from([
                ("id".to_string(), Value::Uuid(Uuid::now_v7())),
                ("source".to_string(), Value::Text(provider.to_string())),
                ("message_id".to_string(), Value::Text(message.id.clone())),
                ("kind".to_string(), Value::Text(message.kind.clone())),
                (
                    "received_at".to_string(),
                    Value::Time(self.clock.now(ctx.tenant)),
                ),
            ]);
            let (insert, _) = query::insert(self.internal(TABLE)?, ctx.tenant, &row)?;
            let new = s.tx.query(&query::ignoring_duplicates(insert)).await?;
            if new.is_empty() {
                return Ok(Received::Repeated);
            }
            let work = JobUnit {
                kernel: self,
                session: s,
                ctx: *ctx,
            };
            handler.run(&work, ctx, message).await.map_err(from_port)?;
            Ok(Received::Handled)
        }
        .await)?)
    }
}
