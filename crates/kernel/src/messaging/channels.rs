//! How an agency sends: the name its messages come from (`messaging.sender_name`) and, per message, another channel
//! than the pack's (`messaging.channels`: `{ template: { the pack's channel: the agency's } }`). What is not in the
//! map keeps the pack's channel, so taking an entry out is the return to standard.
//!
//! The channel is chosen when the message is queued: quiet hours, the hourly limit, the contact point and the
//! agency's own text are then those of the channel it really goes out on.
use kernel_api::{ConfigKey, ListQuery, Op, Reason, RequestCtx, Value};
use serde_json::Value as J;
use uuid::Uuid;

use super::DELIVERIES;
use crate::access::Residual;
use crate::{Kernel, KernelError, Session, query};

const CHANNELS: ConfigKey = ConfigKey("messaging.channels");
pub(crate) const SENDER_NAME: ConfigKey = ConfigKey("messaging.sender_name");

impl Kernel {
    /// The channel the agency sends `template` on where the pack says `channel`.
    pub(crate) async fn channel_used(
        &self,
        s: &Session,
        ctx: &RequestCtx,
        template: &str,
        channel: &str,
    ) -> Result<String, KernelError> {
        let own = self.setting_in(&s.tx, ctx.tenant, CHANNELS).await?;
        let used = own[template][channel].as_str().unwrap_or(channel);
        Ok(used.to_string())
    }

    /// Was this step's message to this person queued for this occurrence on another channel than `channel`? The outbox
    /// key names the channel, so it cannot tell after the agency changed it. On the same channel the unique key alone
    /// decides (no code check stands in for it).
    pub(crate) async fn queued_elsewhere(
        &self,
        s: &Session,
        ctx: &RequestCtx,
        (flow, step, occurrence): (&str, &str, &str),
        channel: &str,
        recipient: Uuid,
        record: Uuid,
    ) -> Result<bool, KernelError> {
        let text = |v: &str| Value::Text(v.to_string());
        let t = self.internal(DELIVERIES)?;
        // A filter has no "is not": lower, then higher.
        for op in [Op::Lt, Op::Gt] {
            let q = ListQuery::default()
                .filter("flow", Op::Eq, text(flow))
                .filter("step", Op::Eq, text(step))
                .filter("channel", op, text(channel))
                .filter("occurrence_key", Op::Eq, text(occurrence))
                .filter("recipient_id", Op::Eq, Value::Uuid(recipient))
                .filter("record_id", Op::Eq, Value::Uuid(record))
                .limit(1);
            let q = query::select_list(t, ctx.tenant, &q, &Residual::Always, self.limits.list)?;
            if !s.tx.query(&q).await?.is_empty() {
                return Ok(true);
            }
        }
        Ok(false)
    }

    /// Refuses a value of `messaging.channels` that names a template or a channel nobody declared.
    pub(crate) fn check_message_channels(&self, value: &J) -> Result<(), KernelError> {
        let Some(decl) = self.config.as_ref().map(|c| &c.messaging) else {
            return Err(KernelError::Config("no manifest: messaging is off".into()));
        };
        for (template, channels) in value.as_object().into_iter().flatten() {
            let known = decl.templates.contains_key(template);
            for (from, to) in channels.as_object().into_iter().flatten() {
                let to = to.as_str().unwrap_or_default();
                if !known || !decl.wording.has_channel(from) || !decl.wording.has_channel(to) {
                    return Err(KernelError::Invalid(
                        Reason::new("messaging.channel_unknown")
                            .with("at", format!("{template}/{from}/{to}")),
                    ));
                }
            }
        }
        Ok(())
    }
}
