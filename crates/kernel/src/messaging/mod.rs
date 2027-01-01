//! Messaging guarantees (docs/messaging.md): a transactional outbox with exactly-once keys, recipient resolution
//! from contact points, the environment rule for adapter modes, typed templates with variants, quiet hours and
//! rate limits from config.
//!
//! - **Enqueue** ([`Write::Deliver`](kernel_api::Write::Deliver)): a declared flow step's message becomes one
//!   `deliveries` row in the transaction of the command that causes it. The key
//!   `(tenant, flow, step, recipient, channel, record, occurrence)` is a unique index; a duplicate inserts nothing
//!   (`ON CONFLICT DO NOTHING`), so replaying a command or event sends nothing new (GM2).
//! - **Dispatch** ([`Dispatcher`]): claims due rows with a lease (`FOR UPDATE SKIP LOCKED`), resolves the
//!   recipient, picks adapter or capture by the tenant's environment, holds back for quiet hours and rate limits,
//!   sends with the row's idempotency key, then marks the row. A crash between send and mark leaves the lease to
//!   expire; the next claim sends again with the same key and the provider keeps one (at least once to the
//!   provider, once in effect).
mod address;
pub(crate) mod channels;
mod dispatch;
pub(crate) mod failed;
pub(crate) mod held;
pub(crate) mod links;
mod names;
pub(crate) mod once;
pub(crate) mod policy;
pub(crate) mod recipient_sets;
pub(crate) mod recipients;
pub(crate) mod still;
pub(crate) mod switch;
pub(crate) mod texts;
mod unsent;

use std::collections::BTreeMap;

use kernel_api::messaging::{DeliveryIntent, Targets};
use kernel_api::{Reason, Record, RequestCtx, SYSTEM_ACTOR, Value};
use manifest::targets::{Dimension, Vocabulary};
use manifest::{Fallback, FieldType, Manifest, TemplateDecl};
use uuid::Uuid;

pub use dispatch::{Claimed, DispatchReport, Dispatcher, Outcome};
pub(crate) use dispatch::{INBOX_CHANNELS, TEST_RECIPIENTS};
pub use failed::{FailedMessage, FailedPage};

use crate::{Kernel, KernelError, Session, query};

/// Outbox table (kernel catalog).
pub(crate) const DELIVERIES: &str = "deliveries";
/// Contact point table (kernel catalog).
pub(crate) const CONTACT_POINTS: &str = "contact_points";

/// Fixed statements of the messaging code (lint test).
pub(crate) fn static_sql() -> Vec<&'static str> {
    let mut v = dispatch::static_sql();
    v.extend(recipients::static_sql());
    v.extend(held::static_sql());
    v.extend(recipient_sets::static_sql());
    v
}

/// One declared sending step.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct StepDecl {
    pub channel: String,
    /// The pack's other channels for it.
    pub also: Vec<String>,
    /// Those of them it goes out on only for an agency that asks.
    pub offered: Vec<String>,
    pub template: String,
    pub purpose: String,
    pub fallback: Fallback,
    /// Variable to type, from the step's payload and its blueprint's fields.
    pub payload: BTreeMap<String, FieldType>,
    /// The blueprint whose record the step is about (an inbox item is read under the reader's view of it).
    pub entity: String,
    /// Its table (the catalog's key).
    pub table: String,
    /// The people it reaches, worked out from the record when an automation queues it.
    pub recipients: Vec<recipient_sets::Source>,
    /// Who is left out of them: they did what the step asks.
    pub unless: Vec<recipient_sets::Done>,
    /// The recipient's own choice it honours: who turned it off is left out too.
    pub honours: Option<recipient_sets::Choice>,
    /// The field of its record that holds the address, instead of the person's contact points.
    pub address: Option<String>,
    /// When its message is still sent.
    pub due: address::Due,
    /// An automation's step: whoever it reaches must be able to view its record when it is sent.
    pub viewers_only: bool,
    /// A step of an `internal` automation: they must also be able to see the record's internal fields, which the message
    /// tells of.
    pub internal: bool,
    /// Whose address replies go to.
    pub reply_to: Option<recipient_sets::Source>,
    /// The page its link opens.
    pub link: Option<manifest::AppLink>,
    /// The people its text names, by the label of its record that holds each.
    pub names: names::Names,
    /// The agency's settings its text shows, by variable.
    pub settings: BTreeMap<String, String>,
}

/// The pack's messaging declarations, compiled once per manifest.
#[derive(Debug, Clone, Default)]
pub(crate) struct Declarations {
    pub steps: BTreeMap<(String, String), StepDecl>,
    pub templates: BTreeMap<String, TemplateDecl>,
    pub targets: Vocabulary,
    /// What an agency's own text may name.
    pub wording: texts::Wording,
    /// Where a reached Party's language is read (x-locale-per-person): table, party field, locale field.
    pub locale: Option<LocaleSource>,
    /// Where a reached Party's own time zone is read (k-reader-time-zone): the same shape as the language's.
    pub zone: Option<LocaleSource>,
    /// What a message says for a person it may not name.
    pub unnamed: names::Unnamed,
    /// Each language's date pattern for a message's instants (`format.message_date`).
    pub dates: policy::DateFormats,
    /// The purposes a push device carries: every purpose of the pack, when it declares the channel `push`; `None`:
    /// no device registers (ADR 045).
    pub push: Option<Vec<String>>,
}

/// The pack's `recipient_locale`, resolved to its table.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct LocaleSource {
    pub table: String,
    pub party: String,
    pub field: String,
}

impl Declarations {
    pub(crate) fn from_manifest(m: &Manifest) -> Self {
        let internal: std::collections::BTreeSet<String> = (m.automations.automations.iter())
            .filter(|a| a.internal)
            .map(|a| a.flow())
            .collect();
        let steps = m
            .flow_steps()
            .iter()
            .map(|s| {
                (
                    (s.flow().to_string(), s.step()),
                    StepDecl {
                        channel: s.notify.channel.clone(),
                        also: s.notify.also.clone(),
                        offered: s.notify.offered.clone(),
                        template: s.notify.template.clone(),
                        purpose: s.notify.purpose.clone(),
                        fallback: s.notify.fallback,
                        payload: s.payload_types(m),
                        entity: s.blueprint.entity.clone(),
                        table: s.blueprint.table.clone(),
                        recipients: recipient_sets::sources(m, s.blueprint, s.notify),
                        unless: recipient_sets::unless(m, s.notify),
                        honours: recipient_sets::honours(m, s.notify),
                        reply_to: s
                            .notify
                            .reply_to
                            .as_ref()
                            .and_then(|r| recipient_sets::source(m, s.blueprint, r)),
                        link: s.notify.link.clone(),
                        address: s.notify.address.clone(),
                        due: address::Due::of(m, s.notify),
                        names: s.notify.names.clone(),
                        settings: s.notify.settings.clone(),
                        internal: internal.contains(s.flow()),
                        // A person written to at the record's own address (an invited one) has no access yet. Whose erase
                        // was asked may have none left, and their guardian never sees their record: the message holds
                        // the day alone, checked when the pack loads.
                        viewers_only: s.notify.address.is_none()
                            && m.automations.automations.iter().any(|a| {
                                a.flow() == s.flow
                                    && !matches!(a.trigger, manifest::Trigger::EraseAsked { .. })
                            }),
                    },
                )
            })
            .collect();
        Self {
            steps,
            templates: m
                .messaging
                .templates
                .iter()
                .map(|t| (t.key.clone(), t.clone()))
                .collect(),
            targets: m.targets.clone(),
            unnamed: names::Unnamed::from_manifest(m),
            dates: policy::DateFormats::from_manifest(m),
            wording: texts::Wording::from_manifest(m),
            locale: source(m, m.messaging.recipient_locale.as_ref()),
            zone: source(m, m.messaging.recipient_time_zone.as_ref()),
            push: m
                .messaging
                .channels
                .iter()
                .any(|c| c == crate::push_devices::PUSH)
                .then(|| m.messaging.purposes.clone()),
        }
    }
}

/// A pack's `recipient_locale` or `recipient_time_zone`, resolved to its table.
fn source(m: &Manifest, rl: Option<&manifest::RecipientLocale>) -> Option<LocaleSource> {
    let rl = rl?;
    m.blueprint(&rl.entity).map(|b| LocaleSource {
        table: b.table.clone(),
        party: rl.party.clone(),
        field: rl.field.clone(),
    })
}

fn bad_payload(var: &str) -> KernelError {
    KernelError::Invalid(Reason::new("messaging.payload_invalid").with("variable", var))
}

/// The intent's parameters are exactly the step's payload, each of its declared type.
pub(crate) fn check_params(
    payload: &BTreeMap<String, FieldType>,
    params: &serde_json::Value,
) -> Result<(), KernelError> {
    let empty = serde_json::Map::new();
    let obj = match params {
        serde_json::Value::Object(o) => o,
        serde_json::Value::Null => &empty,
        _ => return Err(bad_payload("params")),
    };
    if let Some(extra) = obj.keys().find(|k| !payload.contains_key(*k)) {
        return Err(bad_payload(extra));
    }
    for (var, ty) in payload {
        let v = obj.get(var).ok_or_else(|| bad_payload(var))?;
        let s = v.as_str();
        let ok = match ty {
            FieldType::Text => v.is_string(),
            FieldType::Int => v.is_i64(),
            // A decimal travels as its canonical text (x-decimal-field).
            FieldType::Decimal => s.is_some_and(|s| super::db::numeric::canonical(s, 6).is_ok()),
            FieldType::Bool => v.is_boolean(),
            FieldType::Json => true,
            // A file never travels in a message payload (refused at load).
            FieldType::File => false,
            FieldType::Uuid => s.is_some_and(|s| Uuid::parse_str(s).is_ok()),
            FieldType::Timestamp => {
                s.is_some_and(|s| chrono::DateTime::parse_from_rfc3339(s).is_ok())
            }
            FieldType::Date => s.is_some_and(|s| s.parse::<chrono::NaiveDate>().is_ok()),
        };
        if !ok {
            return Err(bad_payload(var));
        }
    }
    Ok(())
}

/// Target values come from the pack's declared vocabulary (`targets.yaml`, one vocabulary for config, UI and
/// messages). The audience is the dispatcher's, never the enqueuer's.
pub(crate) fn check_targets(v: &Vocabulary, t: &Targets) -> Result<(), KernelError> {
    v.check_targets(t)
        .map_err(|(d, value)| unknown_target(d, &value))
}

pub(crate) fn unknown_target(d: Dimension, value: &str) -> KernelError {
    KernelError::Invalid(
        Reason::new("config.unknown_target")
            .with("dimension", d.as_str())
            .with("value", value),
    )
}

pub(crate) fn targets_json(t: &Targets) -> serde_json::Value {
    let mut m = serde_json::Map::new();
    for (d, v) in t.pairs() {
        m.insert(d.as_str().into(), serde_json::Value::String(v.to_string()));
    }
    serde_json::Value::Object(m)
}

/// The targets stored with an outbox row (written by [`targets_json`]).
pub(crate) fn targets_of(j: &serde_json::Value) -> Targets {
    let mut t = Targets::default();
    if let Some(o) = j.as_object() {
        for (k, v) in o {
            if let (Some(d), Some(v)) = (Dimension::parse(k), v.as_str()) {
                t.set(d, v);
            }
        }
    }
    t
}

impl Kernel {
    /// Writes one outbox row in the session's transaction. Only system principals (timer, flow, webhook, a
    /// declared automation principal; the session already checked its cause) send:
    /// a user command that should notify does it through a flow step, so no request can message anyone it likes.
    pub(crate) async fn s_deliver(
        &self,
        s: &Session,
        ctx: &RequestCtx,
        intent: DeliveryIntent,
    ) -> Result<Record, KernelError> {
        if ctx.actor != SYSTEM_ACTOR && self.automation_role(ctx.actor).is_none() {
            return Err(KernelError::Forbidden);
        }
        let decl = &self
            .config
            .as_ref()
            .ok_or_else(|| KernelError::Config("no manifest: messaging is off".into()))?
            .messaging;
        let step = decl
            .steps
            .get(&(intent.flow.clone(), intent.step.clone()))
            .ok_or_else(|| {
                KernelError::Invalid(
                    Reason::new("messaging.unknown_step")
                        .with("flow", intent.flow.as_str())
                        .with("step", intent.step.as_str()),
                )
            })?;
        check_params(&step.payload, &intent.params)?;
        check_targets(&decl.targets, &intent.targets)?;
        let own = self
            .setting_in(&s.tx, ctx.tenant, channels::CHANNELS)
            .await?;
        let on = step.channels_in(&channels::moved_in(own));
        let queued = self.queued_on(s, ctx, &intent).await?;
        let mut first = None;
        for channel in &on {
            // Queued for this occurrence on another channel already (a replay after the agency changed them): nothing
            // new. On the same channel the unique key alone decides.
            if queued.iter().any(|c| c != channel) {
                continue;
            }
            let id = self.queue_on(s, ctx, step, &intent, channel).await?;
            first = first.or(id);
        }
        Ok(Record::from([
            ("id".to_string(), first.map_or(Value::Null, Value::Uuid)),
            ("duplicate".to_string(), Value::Bool(first.is_none())),
        ]))
    }

    /// Writes the row of one channel; `None` when it is there already.
    async fn queue_on(
        &self,
        s: &Session,
        ctx: &RequestCtx,
        step: &StepDecl,
        intent: &DeliveryIntent,
        channel: &str,
    ) -> Result<Option<Uuid>, KernelError> {
        let t = self.internal(DELIVERIES)?;
        let text = |v: &str| Value::Text(v.to_string());
        let params = match &intent.params {
            serde_json::Value::Null => serde_json::json!({}),
            p => p.clone(),
        };
        let rec = Record::from([
            ("flow".to_string(), text(&intent.flow)),
            ("step".to_string(), text(&intent.step)),
            ("recipient_id".to_string(), Value::Uuid(intent.recipient)),
            ("channel".to_string(), text(channel)),
            ("record_id".to_string(), Value::Uuid(intent.record.0)),
            ("occurrence_key".to_string(), text(&intent.occurrence)),
            ("template".to_string(), text(&step.template)),
            ("params".to_string(), Value::Json(params)),
            (
                "targets".to_string(),
                Value::Json(targets_json(&intent.targets)),
            ),
            (
                "next_at".to_string(),
                Value::Time(self.clock.now(ctx.tenant)),
            ),
        ]);
        let (built, id) = query::insert(t, ctx.tenant, &rec)?;
        let rows = s.tx.query(&query::ignoring_duplicates(built)).await?;
        Ok((!rows.is_empty()).then_some(id))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn params_follow_the_step_payload() {
        let p = BTreeMap::from([
            ("title".to_string(), FieldType::Text),
            ("starts_at".to_string(), FieldType::Timestamp),
        ]);
        let ok = serde_json::json!({ "title": "Maths", "starts_at": "2026-12-01T16:00:00Z" });
        assert!(check_params(&p, &ok).is_ok());
        let code = |v: serde_json::Value| match check_params(&p, &v) {
            Err(KernelError::Invalid(r)) => (r.code, r.params["variable"].clone()),
            other => panic!("{other:?}"),
        };
        assert_eq!(
            code(serde_json::json!({ "title": "Maths" })),
            ("messaging.payload_invalid".into(), "starts_at".into())
        );
        assert_eq!(
            code(serde_json::json!({ "title": 3, "starts_at": "2026-12-01T16:00:00Z" })).1,
            "title"
        );
        assert_eq!(
            code(serde_json::json!({ "title": "x", "starts_at": "tomorrow" })).1,
            "starts_at"
        );
        assert_eq!(
            code(serde_json::json!({ "title": "x", "starts_at": "2026-12-01T16:00:00Z", "phone": "+1" }))
                .1,
            "phone",
            "no variable the step does not declare"
        );
    }

    #[test]
    fn targets_come_from_the_vocabulary() {
        let v = manifest::tutoring().targets.clone();
        let with = |d: Dimension, x: &str| {
            let mut t = Targets::default();
            t.set(d, x);
            t
        };
        assert!(check_targets(&v, &with(Dimension::Mode, "remote")).is_ok());
        for (d, x) in [
            (Dimension::Platform, "watch"),
            (Dimension::OrgUnit, "anything"),
            // The audience is set by the dispatcher from how the Party was reached, never by the enqueuer.
            (Dimension::Audience, "guardian"),
            (Dimension::Audience, "coordinator"),
        ] {
            let e = check_targets(&v, &with(d, x)).unwrap_err();
            assert!(
                matches!(&e, KernelError::Invalid(r) if r.code == "config.unknown_target"),
                "{e:?}"
            );
        }
        let t = with(Dimension::Programme, "mentoring");
        assert_eq!(targets_of(&targets_json(&t)), t);
    }
}
