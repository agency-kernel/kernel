//! How an agency sends: the name its messages come from (`messaging.sender_name`) and, per message, another channel
//! or several than the pack's (`messaging.channels`: `{ template: { the pack's channel: the agency's, or a list } }`).
//! What is not in the map keeps the pack's channel, so taking an entry out is the return to standard. An empty list is
//! none in place of that channel, while the message still goes out on another.
//!
//! The channel is chosen when the message is queued: quiet hours, the hourly limit, the contact point and the
//! agency's own text are then those of the channel it really goes out on.
use std::collections::{BTreeMap, BTreeSet};

use kernel_api::messaging::DeliveryIntent;
use kernel_api::{ConfigKey, ListQuery, Op, Reason, RequestCtx, Value};
use manifest::{Action, AutomationDecl};
use serde_json::Value as J;

use super::{DELIVERIES, StepDecl};
use crate::access::Residual;
use crate::{Kernel, KernelError, Session, query};

pub(crate) const CHANNELS: ConfigKey = ConfigKey("messaging.channels");
pub(crate) const SENDER_NAME: ConfigKey = ConfigKey("messaging.sender_name");

/// What an agency sends on in place of one of the pack's channels.
#[derive(Debug, Clone, serde::Deserialize)]
#[serde(untagged)]
pub(crate) enum Instead {
    One(String),
    Several(Vec<String>),
}

impl Instead {
    fn all(&self) -> &[String] {
        match self {
            Instead::One(c) => std::slice::from_ref(c),
            Instead::Several(all) => all,
        }
    }
}

/// A value of `messaging.channels`: by template, the pack's channel to the agency's.
pub(crate) type Moved = BTreeMap<String, BTreeMap<String, Instead>>;

pub(crate) fn moved_in(value: J) -> Moved {
    serde_json::from_value(value).unwrap_or_default()
}

impl StepDecl {
    /// The channels its messages go out on for an agency that `moved` some, each once. A record's own email address
    /// stays on the pack's channel: another provider would be handed it. An agency's lists that leave none (the pack
    /// changed since) are not followed: a message is switched off in `messaging.off`, never by accident.
    pub(crate) fn channels_in(&self, moved: &Moved) -> BTreeSet<String> {
        let own = self.own_channels(moved);
        match own.is_empty() || self.address.is_some() {
            true => self.shipped().cloned().collect(),
            false => own,
        }
    }

    /// The channels it goes out on for an agency that chose nothing.
    fn shipped(&self) -> impl Iterator<Item = &String> {
        let all = std::iter::once(&self.channel).chain(&self.also);
        all.filter(|c| !self.offered.contains(c))
    }

    /// Would `moved` silence a message that goes out as shipped?
    fn silenced_by(&self, moved: &Moved) -> bool {
        self.shipped().next().is_some() && self.own_channels(moved).is_empty()
    }

    fn own_channels(&self, moved: &Moved) -> BTreeSet<String> {
        let own = moved.get(&self.template);
        std::iter::once(&self.channel)
            .chain(&self.also)
            .flat_map(|c| match own.and_then(|m| m.get(c)) {
                Some(i) => i.all(),
                None if self.offered.contains(c) => &[],
                None => std::slice::from_ref(c),
            })
            .cloned()
            .collect()
    }
}

impl Kernel {
    /// The channels this step's message to this person is queued on for this occurrence. The outbox key names the
    /// channel, so it cannot tell after the agency changed them.
    pub(super) async fn queued_on(
        &self,
        s: &Session,
        ctx: &RequestCtx,
        i: &DeliveryIntent,
    ) -> Result<BTreeSet<String>, KernelError> {
        let text = |v: &str| Value::Text(v.to_string());
        let q = ListQuery::default()
            .filter("flow", Op::Eq, text(&i.flow))
            .filter("step", Op::Eq, text(&i.step))
            .filter("occurrence_key", Op::Eq, text(&i.occurrence))
            .filter("recipient_id", Op::Eq, Value::Uuid(i.recipient))
            .filter("record_id", Op::Eq, Value::Uuid(i.record.0));
        let t = self.internal(DELIVERIES)?;
        let q = query::select_list(t, ctx.tenant, &q, &Residual::Always, self.limits.list)?;
        let rows = s.tx.query(&q).await?;
        let channel = |r| match crate::db::decode(t, r)?.remove("channel") {
            Some(Value::Text(c)) => Ok(c),
            _ => Err(KernelError::Db("a delivery without a channel".into())),
        };
        rows.iter().map(channel).collect()
    }

    /// Is this automation nothing but messages the pack only offers, none of which the agency asked for? It then leaves
    /// no line in the record's history: nothing happened that anyone could read of.
    pub(crate) async fn unasked(
        &self,
        s: &Session,
        ctx: &RequestCtx,
        spec: &AutomationDecl,
    ) -> Result<bool, KernelError> {
        let mut steps = vec![];
        for a in &spec.actions {
            let Action::Notify(n) = a else {
                return Ok(false);
            };
            let key = (spec.flow(), spec.step(&n.id));
            let step = self
                .config
                .as_ref()
                .and_then(|c| c.messaging.steps.get(&key));
            match step {
                Some(step) if step.shipped().next().is_none() => steps.push(step),
                _ => return Ok(false),
            }
        }
        if steps.is_empty() {
            return Ok(false);
        }
        let moved = moved_in(self.setting_in(&s.tx, ctx.tenant, CHANNELS).await?);
        Ok(steps.iter().all(|step| step.channels_in(&moved).is_empty()))
    }

    /// Refuses a value of `messaging.channels` that names a template or a channel nobody declared, or that would
    /// leave a message on no channel.
    pub(crate) fn check_message_channels(&self, value: &J) -> Result<(), KernelError> {
        let Some(decl) = self.config.as_ref().map(|c| &c.messaging) else {
            return Err(KernelError::Config("no manifest: messaging is off".into()));
        };
        let moved = moved_in(value.clone());
        for (template, channels) in &moved {
            let known = decl.templates.contains_key(template);
            for (from, to) in channels {
                let bad = |c: &&String| !decl.wording.has_channel(c);
                let to = to.all();
                if !known || bad(&from) || to.iter().any(|c| bad(&c)) {
                    return Err(KernelError::Invalid(
                        Reason::new("messaging.channel_unknown")
                            .with("at", format!("{template}/{from}/{}", to.join(","))),
                    ));
                }
            }
            let mut steps = decl.steps.values().filter(|s| &s.template == template);
            if steps.any(|s| s.silenced_by(&moved)) {
                return Err(KernelError::Invalid(
                    Reason::new("messaging.no_channel").with("template", template.as_str()),
                ));
            }
        }
        Ok(())
    }
}
