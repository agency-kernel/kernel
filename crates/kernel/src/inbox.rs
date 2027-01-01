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
//! - Kept for a while: a message older than the agency's `messaging.inbox_keep_days` is gone from the inbox, for a
//!   list, a read and a mark alike. The outbox row stays (it is the proof of sending and what stops a second send).
//! - No reach: the inbox names no unit and adds no relation, so it widens nobody's view of anything.
use std::collections::{BTreeMap, BTreeSet};

use chrono::{DateTime, TimeDelta, Utc};
use kernel_api::messaging::TextFormat;
use kernel_api::targets::Targets;
use kernel_api::{Cause, ConfigKey, PortResult, RequestCtx, Uuid, Value, settings};
use serde_json::{Value as J, json};

use crate::access::Residual;
use crate::messaging::links;
use crate::messaging::texts::{OwnTexts, fill};
use crate::targets::ReadIn;
use crate::{Kernel, KernelError, Session, db, query};

const TABLE: &str = "deliveries";
const KEEP_DAYS: ConfigKey = ConfigKey("messaging.inbox_keep_days");
const REFRESH_SECONDS: ConfigKey = ConfigKey("messaging.inbox_refresh_seconds");
const BADGE_MAX: ConfigKey = ConfigKey("messaging.inbox_badge_max");
/// The agency's zone: a message's instants read its wall time, as the channels send them (k-timezone-badge part C).
const TIME_ZONE: ConfigKey = ConfigKey("tenant.time_zone");

/// One message as its owner reads it: the template key and its parameters (the step's payload as the outbox stored
/// it when the message was queued, not re-read for the reader, but for its link, people's names and the agency's settings, made now; the client renders the template in the reader's
/// language), the record it is about, when it was sent and when its owner marked it read.
#[derive(Debug, Clone, PartialEq)]
pub struct InboxItem {
    pub id: Uuid,
    pub entity: String,
    pub record_id: Uuid,
    pub template: String,
    pub params: J,
    /// The step that sent it, as `(flow, step)`.
    pub(crate) step: (String, String),
    /// The agency's own words for it, finished, in the reader's language as it is now; `None`: the client words the
    /// template. Plain text, never markup.
    pub text: Option<String>,
    pub(crate) variant: String,
    pub(crate) channel: String,
    pub sent_at: Option<String>,
    pub read_at: Option<String>,
}

impl InboxItem {
    pub fn json(&self) -> J {
        json!({
            "id": self.id, "entity": self.entity, "record_id": self.record_id, "template": self.template,
            "params": self.params, "text": self.text, "sent_at": self.sent_at, "read_at": self.read_at,
            "read": self.read_at.is_some(),
        })
    }
}

/// One read of the inbox: the readable messages, newest first, at most `messaging.inbox_max`, and whether a readable
/// message beyond that cap exists. `refresh_seconds` is when an open client reads again (the agency's
/// `messaging.inbox_refresh_seconds`), so a new message shows without a reload; `badge_max` is the highest unread count
/// it writes out (`messaging.inbox_badge_max`), "n+" above it.
#[derive(Debug, Clone, PartialEq)]
pub struct InboxPage {
    pub items: Vec<InboxItem>,
    pub more: bool,
    pub refresh_seconds: i64,
    pub badge_max: i64,
}

/// What marking everything read did: how many messages it marked, and whether the scan stopped at its bound first.
#[derive(Debug, Clone, PartialEq)]
pub struct InboxMarked {
    pub marked: usize,
    pub more: bool,
}

/// The caller's open inbox: their session, the inbox channels and the oldest sending time still kept.
struct Reader {
    s: Session,
    channels: Vec<String>,
    since: DateTime<Utc>,
    texts: OwnTexts,
}

/// The keyset of a page's last row: its sent time and id.
fn last_of(rows: &[kernel_api::Record]) -> Option<(DateTime<Utc>, Uuid)> {
    let r = rows.last()?;
    match r.get("sent_at") {
        Some(Value::Time(at)) => Some((*at, uuid_of(r.get("id"))?)),
        _ => None,
    }
}

pub(crate) fn time_of(v: Option<&Value>) -> Option<String> {
    match v {
        Some(Value::Time(t)) => Some(t.to_rfc3339()),
        _ => None,
    }
}

pub(crate) fn uuid_of(v: Option<&Value>) -> Option<Uuid> {
    match v {
        Some(Value::Uuid(u)) => Some(*u),
        _ => None,
    }
}

pub(crate) fn text_of(v: Option<&Value>) -> String {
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
    ) -> Result<Reader, KernelError> {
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
        let now = self.clock.now(ctx.tenant);
        let keep = self.k_setting(ctx, KEEP_DAYS).await?;
        let since = keep
            .as_i64()
            .and_then(TimeDelta::try_days)
            .and_then(|d| now.checked_sub_signed(d))
            .ok_or_else(|| KernelError::Config(format!("{}: {keep}", KEEP_DAYS.0)))?;
        let texts = self.own_texts(ctx).await?;
        let s = self.open(ctx, write).await?;
        let allowed =
            s.engine
                .inbox_allowed(ctx.tenant, ctx.actor, &s.principal, action, now.timestamp());
        if !allowed {
            let _ = s.tx.rollback().await;
            return Err(KernelError::Forbidden);
        }
        Ok(Reader {
            s,
            channels,
            since,
            texts,
        })
    }

    /// The names each message shows, as the reader may read them now.
    async fn put_inbox_names(
        &self,
        s: &Session,
        ctx: &RequestCtx,
        items: &mut [InboxItem],
    ) -> Result<(), KernelError> {
        let Some(decl) = self.config.as_ref().map(|c| &c.messaging) else {
            return Ok(());
        };
        let mut locale = None;
        for i in items {
            let Some(step) = decl.steps.get(&i.step) else {
                continue;
            };
            self.put_settings(&s.tx, ctx.tenant, &step.settings, &mut i.params)
                .await?;
            if step.names.is_empty() {
                continue;
            }
            if locale.is_none() {
                let src = decl.locale.as_ref();
                let own = self.party_locale(&s.tx, ctx.tenant, src, ctx.actor.0);
                locale = Some(own.await?);
            }
            let l = locale.as_ref().and_then(|l| l.as_deref());
            let of = (step.table.as_str(), i.record_id);
            self.put_names(Some(s), ctx, of, &step.names, l, &mut i.params)
                .await?;
        }
        Ok(())
    }

    /// Puts the agency's own words on the reader's messages, as the dispatcher does on another channel (after the
    /// names, which they may show).
    async fn worded(
        &self,
        s: &Session,
        ctx: &RequestCtx,
        texts: &OwnTexts,
        items: &mut [InboxItem],
    ) -> Result<(), KernelError> {
        let Some(decl) = self.config.as_ref().map(|c| &c.messaging) else {
            return Ok(());
        };
        if texts.is_empty() || items.is_empty() {
            return Ok(());
        }
        let locale = self
            .party_locale(&s.tx, ctx.tenant, decl.locale.as_ref(), ctx.actor.0)
            .await?;
        for i in items {
            let of = (i.template.as_str(), i.variant.as_str());
            let own = decl.wording.own(texts, of, &i.channel, locale.as_deref());
            i.text = own.and_then(|t| fill(TextFormat::Plain, t, &i.params));
        }
        Ok(())
    }

    /// Rows the reader may still read: each message's record must be in the reader's view of its step's entity.
    pub(crate) async fn under_view(
        &self,
        s: &Session,
        ctx: &RequestCtx,
        rows: Vec<kernel_api::Record>,
    ) -> Result<Vec<InboxItem>, KernelError> {
        let decl = &self
            .config
            .as_ref()
            .ok_or_else(|| KernelError::Config("no manifest: messaging is off".into()))?
            .messaging;
        let steps = &decl.steps;
        // The platform's own address, so no agency's value is looked up.
        let app = self.base_setting(links::APP_URL.0)?;
        let app = links::base(app.as_str().unwrap_or_default());
        // A zone that does not parse leaves the stored values (validated at write time; never a broken inbox).
        let on = ReadIn {
            tx: &s.tx,
            roles: &s.principal.roles,
        };
        let zone = self
            .k_setting_traced(ctx, TIME_ZONE.0, &Targets::default(), Some(on))
            .await?
            .value
            .as_str()
            .and_then(|z| z.parse::<chrono_tz::Tz>().ok());
        // the reader's own zone (k-reader-time-zone): each instant also reads their time where it differs
        let own_zone = self
            .party_zone(&s.tx, ctx.tenant, decl.zone.as_ref(), ctx.actor.0)
            .await?;
        // and their language's date pattern (rev1 kmob #114 NIT 2)
        let own_locale = self
            .party_locale(&s.tx, ctx.tenant, decl.locale.as_ref(), ctx.actor.0)
            .await?;
        let date = decl.dates.for_reader(own_locale.as_deref());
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
            let template = text_of(r.get("template"));
            let mut params = match r.get("params") {
                Some(Value::Json(j)) => j.clone(),
                _ => J::Null,
            };
            if let (Some(l), Some(t)) = (&step.link, decl.templates.get(&template)) {
                links::put(
                    &mut params,
                    t,
                    l,
                    app.as_deref(),
                    (ctx.tenant, record_id),
                    None,
                );
            }
            // the agency's wall time and zone of each instant (k-timezone-badge part C), over what the reader gets
            if let (Some(tz), false) = (zone, params.is_null()) {
                params = crate::messaging::policy::local_times(
                    params,
                    &step.payload,
                    tz,
                    own_zone,
                    date,
                );
            }
            items.push(InboxItem {
                id,
                step: key,
                entity: step.entity.clone(),
                record_id,
                template,
                params,
                text: None,
                variant: text_of(r.get("variant")),
                channel: text_of(r.get("channel")),
                sent_at: time_of(r.get("sent_at")),
                read_at: time_of(r.get("read_at")),
            });
        }
        let mut by_entity: BTreeMap<&str, Vec<Uuid>> = BTreeMap::new();
        for i in &items {
            by_entity.entry(&i.entity).or_default().push(i.record_id);
        }
        let mut visible: BTreeSet<(String, Uuid)> = BTreeSet::new();
        // Of those, the records whose internal fields the reader may see: a step of an `internal` automation tells one.
        let mut whole: BTreeSet<(String, Uuid)> = BTreeSet::new();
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
            let shown = self.internal_shown_of(s, ctx, t, &ids).await?;
            whole.extend(shown.into_iter().map(|id| (entity.to_string(), id)));
        }
        items.retain(|i| visible.contains(&(i.entity.clone(), i.record_id)));
        items.retain(|i| {
            let tells = steps.get(&i.step).is_some_and(|s| s.internal);
            !tells || whole.contains(&(i.entity.clone(), i.record_id))
        });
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
        self.inbox_before(ctx, unread, None).await
    }

    /// The messages older than `before` (the sent time and id of the last one the reader was shown), else as
    /// [`Kernel::inbox`]: the same walls, cap and bound.
    pub async fn inbox_before(
        &self,
        ctx: &RequestCtx,
        unread: bool,
        before: Option<(DateTime<Utc>, Uuid)>,
    ) -> PortResult<InboxPage> {
        let refresh_seconds = settings::int(self, ctx, REFRESH_SECONDS).await?;
        let badge_max = settings::int(self, ctx, BADGE_MAX).await?;
        let Reader {
            s,
            channels,
            since,
            texts,
        } = self.inbox_session(ctx, "view", false).await?;
        let cap = self.limits.inbox as usize;
        let r = async {
            let t = self.internal(TABLE)?;
            // One readable message more than the cap tells whether there is more.
            let want = self.limits.inbox.saturating_add(1);
            let mut left = self.limits.inbox_scan;
            let mut items = vec![];
            let mut after = before;
            let mut cut = false;
            loop {
                let page = want.min(left);
                let q = query::select_inbox(
                    t,
                    ctx.tenant,
                    ctx.actor.0,
                    &channels,
                    since,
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
                after = last_of(&rows);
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
            self.put_inbox_names(&s, ctx, &mut items).await?;
            self.worded(&s, ctx, &texts, &mut items).await?;
            Ok(InboxPage {
                items,
                more,
                refresh_seconds,
                badge_max,
            })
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
        let Reader {
            s,
            channels,
            since,
            texts,
        } = self.inbox_session(ctx, "edit", true).await?;
        let r = async {
            let t = self.internal(TABLE)?;
            let q = query::select_inbox(
                t,
                ctx.tenant,
                ctx.actor.0,
                &channels,
                since,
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
            let mut found = self.under_view(&s, ctx, vec![row]).await?;
            self.put_inbox_names(&s, ctx, &mut found).await?;
            let mut item = found.pop().ok_or(KernelError::NotFound)?;
            let at = read.then(|| self.clock.now(ctx.tenant));
            s.tx.query(&query::set_read_at(t, ctx.tenant, ctx.actor.0, &[id], at)?)
                .await?;
            item.read_at = at.map(|t| t.to_rfc3339());
            self.worded(&s, ctx, &texts, std::slice::from_mut(&mut item))
                .await?;
            Ok(item)
        }
        .await;
        Ok(self.finish(s, r).await?)
    }

    /// `POST /v1/inbox/read-all`: marks read the caller's own unread messages sent at or before `until` (the newest
    /// one they were shown, so one that arrives meanwhile stays unread; none given: all). Only messages the caller may
    /// read are marked: one about a record they no longer see keeps no trace of this call. One call reads at most
    /// `messaging.inbox_scan_max` rows; `more` says it stopped there.
    pub async fn read_inbox(
        &self,
        ctx: &RequestCtx,
        until: Option<DateTime<Utc>>,
    ) -> PortResult<InboxMarked> {
        let Reader {
            s, channels, since, ..
        } = self.inbox_session(ctx, "edit", true).await?;
        let r = async {
            let t = self.internal(TABLE)?;
            let at = self.clock.now(ctx.tenant);
            let mut left = self.limits.inbox_scan;
            let mut marked = 0;
            // The keyset is exclusive: the highest id at `until` keeps every message sent at that instant.
            let mut after = until.map(|u| (u, Uuid::max()));
            loop {
                let page = self.limits.inbox.min(left);
                let q = query::select_inbox(
                    t,
                    ctx.tenant,
                    ctx.actor.0,
                    &channels,
                    since,
                    true,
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
                after = last_of(&rows);
                let ids: Vec<Uuid> = self
                    .under_view(&s, ctx, rows)
                    .await?
                    .iter()
                    .map(|i| i.id)
                    .collect();
                if !ids.is_empty() {
                    s.tx.query(&query::set_read_at(
                        t,
                        ctx.tenant,
                        ctx.actor.0,
                        &ids,
                        Some(at),
                    )?)
                    .await?;
                    marked += ids.len();
                }
                let rest = full && after.is_some();
                if !rest || left == 0 {
                    return Ok(InboxMarked { marked, more: rest });
                }
            }
        }
        .await;
        Ok(self.finish(s, r).await?)
    }
}
