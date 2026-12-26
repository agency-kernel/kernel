//! Popups (ADR 036): which popup the caller gets at this moment, and their own marks on it (shown, closed, snoozed,
//! done), kept on the server.
//!
//! The walls:
//! - The audience is what the server knows: the resolved principal's roles, their own person record and counts. The
//!   client names its moment, its platform and what it just closed, which only choose among, or drop from, the popups
//!   already meant for the caller.
//! - Never more than the reader may read: the person record is the caller's own, in their full view, and a field
//!   hidden from them makes the popup absent; a count runs under their view of the entity, and an entity they may not
//!   view makes the popup absent, never a zero. A condition that fails counts as false.
//! - Own marks only: the account comes from the session. Someone acting for another person, and every cause but
//!   `user`, sees no popup and sets no mark. Cedar decides who has popups at all (kernel entity `Popup`, like
//!   `Inbox`).
//! - An unknown popup, one for others, one outside its dates and the kill switch answer alike: not found.
use std::cmp::Reverse;
use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::sync::Arc;

use cel_interpreter::Value as Cel;
use chrono::{DateTime, NaiveDate, Utc};
use kernel_api::targets::{Dimension, Targets};
use kernel_api::{Cause, ConfigKey, ListQuery, PortResult, Reason, Record, RequestCtx, Value};
use manifest::Manifest;
use manifest::popups::{Moment, Popup, PopupAction, Shape, Show, placeholders};
use serde_json::{Value as J, json};
use uuid::Uuid;

use crate::access::Residual;
use crate::catalog::Table;
use crate::command::{Env, record_cel, value_json};
use crate::error::refused;
use crate::filter::{self, Calendar};
use crate::popups_tenant::{PopupTexts, TenantPopups, text_in};
use crate::session::{CONTENDED_RETRIES, unit};
use crate::{Kernel, KernelError, Session, db, query};

const TABLE: &str = "popup_marks";
/// The `entity` of a `record.stale` refusal.
pub const POPUP_ENTITY: &str = "popup";
const ENABLED: ConfigKey = ConfigKey("popups.enabled");
/// Trail actions, written for a blocking popup only: first shown, and acknowledged.
const SHOWN: &str = "popup.shown";
const DONE: &str = "popup.done";
/// What a tenant's popup ids are answered with: a pack's id holds no dot, so the two never meet.
const TENANT_PREFIX: &str = "tenant.";

/// What a client asks: its moment, its platform (a presentation choice) and the popups it closed at this moment.
#[derive(Debug, Clone, PartialEq)]
pub struct PopupAsk {
    pub at: Moment,
    pub platform: Option<String>,
    pub seen: BTreeSet<String>,
}

/// One popup as the caller reads it: its text keys and the values of their placeholders.
#[derive(Debug, Clone, PartialEq)]
pub struct PopupView {
    pub popup: Popup,
    pub params: BTreeMap<String, J>,
    /// The caller may still put it off.
    pub snooze: bool,
    /// A tenant's own texts; `None`: the pack's.
    pub texts: Option<PopupTexts>,
}

impl PopupView {
    /// The answer, its texts in the language of `locale`, their placeholders left in place.
    pub fn json(&self, m: &Manifest, locale: Option<&str>) -> J {
        let p = &self.popup;
        // Checked at load or publish: every key has a text.
        let text = |k: &str| {
            let t = match &self.texts {
                Some(own) => text_in(own, k, locale),
                None => m.label_in(k, locale),
            };
            t.unwrap_or(k).to_string()
        };
        let actions: Vec<_> = p
            .actions
            .iter()
            .map(|a| PopupAction {
                label: a.label.as_deref().map(&text),
                ..a.clone()
            })
            .collect();
        json!({
            "id": p.id, "revision": p.revision, "as": p.shape, "blocking": p.blocking,
            "title": text(&p.title), "text": p.text.as_deref().map(&text), "params": self.params, "actions": actions,
            "snooze": self.snooze,
        })
    }
}

/// At most one dialog, sheet or screen, and the banners.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct PopupsNow {
    pub popup: Option<PopupView>,
    pub banners: Vec<PopupView>,
}

/// What a person does with a popup, named as the API names it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PopupMark {
    Shown,
    Close,
    Snooze,
    Done,
}

#[derive(Debug, Clone, Default)]
struct Mark {
    shown: Option<DateTime<Utc>>,
    closed: Option<DateTime<Utc>>,
    snoozed_until: Option<DateTime<Utc>>,
    snoozes: i64,
    done: Option<DateTime<Utc>>,
}

impl Mark {
    fn of(r: &Record) -> Self {
        let time = |k: &str| match r.get(k) {
            Some(Value::Time(t)) => Some(*t),
            _ => None,
        };
        Self {
            shown: time("shown_at"),
            closed: time("closed_at"),
            snoozed_until: time("snoozed_until"),
            snoozes: match r.get("snoozes") {
                Some(Value::Int(n)) => *n,
                _ => 0,
            },
            done: time("done_at"),
        }
    }
}

fn day(cal: &Calendar, at: DateTime<Utc>) -> NaiveDate {
    at.with_timezone(&cal.zone).date_naive()
}

/// Whether `show` and the caller's own mark let `p` come back now.
fn due(p: &Popup, m: &Mark, cal: &Calendar) -> bool {
    if m.snoozed_until.is_some_and(|t| t > cal.now) {
        return false;
    }
    match p.show {
        Show::EveryTime => true,
        Show::Once => m.closed.is_none() && m.done.is_none(),
        Show::UntilDone => m.done.is_none(),
        Show::Daily => {
            let today = day(cal, cal.now);
            [m.closed, m.done]
                .iter()
                .flatten()
                .all(|t| day(cal, *t) != today)
        }
    }
}

fn in_dates(p: &Popup, today: NaiveDate) -> bool {
    p.from.is_none_or(|d| d <= today) && p.until.is_none_or(|d| today <= d)
}

/// Whether `p` is for someone with `roles`. `platform` is the client's word: `None` (a mark) takes any.
fn meant_for(p: &Popup, roles: &[String], platform: Option<&str>) -> bool {
    p.audience.iter().any(|w| {
        let mut t = Targets {
            audience: roles.iter().cloned().collect(),
            ..Targets::default()
        };
        if let Some(x) = platform.or(w.get(Dimension::Platform)) {
            t.set(Dimension::Platform, x);
        }
        w.matches(&t)
    })
}

/// A popup that may be shown, from the pack or from the tenant's live document.
#[derive(Clone, Copy)]
struct Offer<'a> {
    p: &'a Popup,
    /// A tenant's own texts; `None`: the pack's.
    texts: Option<&'a PopupTexts>,
}

impl Offer<'_> {
    /// The id the caller reads and names: a tenant's are apart from the pack's.
    fn id(&self) -> String {
        match self.texts {
            Some(_) => format!("{TENANT_PREFIX}{}", self.p.id),
            None => self.p.id.clone(),
        }
    }

    /// The names its texts hold, in any language.
    fn names(&self, m: &Manifest) -> BTreeSet<String> {
        let langs: Vec<_> = match self.texts {
            Some(own) => own.values().collect(),
            None => std::iter::once(&m.labels)
                .chain(m.translations.values())
                .collect(),
        };
        manifest::popups::keys(self.p)
            .flat_map(|k| langs.iter().filter_map(move |l| l.get(k)))
            .flat_map(|t| placeholders(t))
            .collect()
    }
}

/// The pack's popups the tenant leaves on, then the tenant's own.
fn offers<'a>(m: &'a Manifest, own: &'a TenantPopups) -> impl Iterator<Item = Offer<'a>> {
    let pack = m.popups.popups.iter().filter(|p| !own.switches_off(p));
    pack.map(|p| Offer { p, texts: None })
        .chain(own.popups().iter().map(|p| Offer {
            p,
            texts: Some(own.texts()),
        }))
}

/// What one answer reads once, whichever popups read it: the caller's own person record, and the org units they
/// belong to with every unit above.
#[derive(Default)]
struct Reads {
    person: Option<Option<Record>>,
    units: Option<HashMap<Uuid, BTreeSet<Uuid>>>,
}

impl Kernel {
    /// Only a person signed in as themself has popups, and only if the policy set lets them `action` their own.
    /// (The tutoring pack's policy `no-system-popups` refuses a system cause too; this holds under any policy set.)
    fn popups_allowed(&self, s: &Session, ctx: &RequestCtx, action: &str) -> bool {
        ctx.cause == Cause::User
            && ctx.subject == ctx.actor
            && s.engine.own_allowed(
                crate::access::POPUP,
                ctx.tenant,
                ctx.actor,
                &s.principal,
                action,
                self.clock.now(ctx.tenant).timestamp(),
            )
    }

    async fn popups_on(&self, s: &Session, ctx: &RequestCtx) -> Result<bool, KernelError> {
        Ok(self.setting_in(&s.tx, ctx.tenant, ENABLED).await? == J::Bool(true))
    }

    /// The caller's own marks on `popups`, by popup and revision.
    async fn own_marks(
        &self,
        s: &Session,
        ctx: &RequestCtx,
        popups: &[Offer<'_>],
    ) -> Result<HashMap<(String, i64), Mark>, KernelError> {
        let t = self.internal(TABLE)?;
        let ids: Vec<String> = popups.iter().map(Offer::id).collect();
        let mut out = HashMap::new();
        for row in
            s.tx.query(&query::select_popup_marks(
                t,
                ctx.tenant,
                ctx.actor.0,
                &ids,
                None,
            )?)
            .await?
        {
            let r = db::decode(t, &row)?;
            if let (Some(Value::Text(p)), Some(Value::Int(v))) = (r.get("popup"), r.get("revision"))
            {
                out.insert((p.clone(), *v), Mark::of(&r));
            }
        }
        Ok(out)
    }

    /// The caller's own person record in their full view (a row they read as a summary only is none), with
    /// the fields hidden from them left out. Two such records are nobody's: none.
    async fn own_person(
        &self,
        s: &Session,
        ctx: &RequestCtx,
        t: &Table,
    ) -> Result<Option<Record>, KernelError> {
        if !self.module_on(&s.tx, ctx.tenant, t).await? {
            return Ok(None);
        }
        let own = crate::self_edit::mine(t, ctx, self.residual(s, ctx, t, "view")?)?;
        if own == Residual::Never {
            return Ok(None);
        }
        let rows =
            s.tx.query(&query::select_list(
                t,
                ctx.tenant,
                &ListQuery::default().limit(2),
                &own,
                self.limits.list,
            )?)
            .await?;
        let [row] = rows.as_slice() else {
            return Ok(None);
        };
        let mut r = db::decode(t, row)?;
        let Some(Value::Uuid(id)) = r.get(t.id_column).cloned() else {
            return Ok(None);
        };
        // As every read masks them: an internal field shows under `view_internal`, or, for the `self_view` fields,
        // under `view_self` (the row is already the caller's own).
        if !self.internal_shown(s, ctx, t, id).await? {
            let own = match (&t.self_view, self.residual(s, ctx, t, "view_self")?) {
                (None, _) | (_, Residual::Never) => vec![],
                (Some((_, fields)), view) => {
                    let row = query::ids_matching(t, ctx.tenant, &[id], &view)?;
                    if s.tx.query(&row).await?.is_empty() {
                        vec![]
                    } else {
                        fields.clone()
                    }
                }
            };
            r.retain(|k, _| !t.internal.contains(&k.as_str()) || own.contains(&k.as_str()));
        }
        Ok(Some(r))
    }

    /// The records of `c` the caller may view, or `None` when the entity is not theirs to view at all. A row they
    /// read as a summary only is not counted.
    async fn popup_count(
        &self,
        s: &Session,
        ctx: &RequestCtx,
        m: &Manifest,
        c: &manifest::popups::CountDecl,
    ) -> Result<Option<i64>, KernelError> {
        let t = self.exposed(count_table(m, c)?)?;
        if !self.module_on(&s.tx, ctx.tenant, t).await? {
            return Ok(None);
        }
        let view = self.residual(s, ctx, t, "view")?;
        if view == Residual::Never {
            return Ok(None);
        }
        let parts = count_filter(c)?;
        let compiled = match filter::check_all(t, &parts, &self.limits.filter)? {
            Some(p) => Some(self.compile_filter(s, ctx, t, p).await?),
            None => None,
        };
        let counts = self.read_counts(s, ctx, t).await?;
        let masks = self.label_masks(s, ctx, t)?;
        let rows =
            s.tx.query(&query::count_list_of(
                t,
                ctx.tenant,
                &ListQuery::default(),
                compiled.as_ref(),
                &view,
                &counts,
                &masks,
                None,
            )?)
            .await?;
        Ok(rows.first().map(|r| r.get(0)))
    }

    /// Whether the caller is among the units and people a tenant's popup names (none named: everyone `for` holds). A
    /// unit counts for the roles `for` names: a coordinator of one unit who teaches in another is no coordinator there.
    async fn among(
        &self,
        s: &Session,
        ctx: &RequestCtx,
        p: &Popup,
        platform: Option<&str>,
        reads: &mut Reads,
    ) -> Result<bool, KernelError> {
        if !p.people.is_empty() && !p.people.contains(&ctx.actor.0) {
            return Ok(false);
        }
        if p.units.is_empty() {
            return Ok(true);
        }
        if reads.units.is_none() {
            reads.units = Some(self.units_above(s, ctx).await?);
        }
        let above = reads.units.as_ref();
        let named = |role: &str| {
            let here = |w: &&manifest::targets::AppliesWhen| {
                let on = w.get(Dimension::Platform);
                on.is_none() || platform.is_none() || on == platform
            };
            let mut asked = (p.audience.iter().filter(here)).flat_map(|w| w.conditions());
            asked.any(|(d, v)| d == Dimension::Audience && v == role)
        };
        let mut mine = (s.principal.units.iter())
            .filter(|(role, _)| named(role))
            .flat_map(|(_, units)| units)
            .filter_map(|u| above?.get(u));
        Ok(mine.any(|a| p.units.iter().any(|u| a.contains(u))))
    }

    /// A tenant's document was checked against the pack it was published on: one the pack no longer fits is absent.
    fn still_fits(&self, m: &Manifest, o: &Offer<'_>) -> bool {
        o.texts.is_none() || self.tenant_popup_fits(m, o.p).is_ok()
    }

    /// `p` as the caller reads it, or `None` where its condition does not hold or something it shows or reads is
    /// not theirs to read. The person is read before any count (the cheaper first).
    async fn popup_view(
        &self,
        s: &Session,
        ctx: &RequestCtx,
        m: &Manifest,
        o: Offer<'_>,
        cal: &Calendar,
        reads: &mut Reads,
    ) -> Result<Option<PopupView>, KernelError> {
        let p = o.p;
        if !self.still_fits(m, &o) {
            return Ok(None);
        }
        let names = o.names(m);
        let mut fields = p.person_reads();
        fields.extend(names.iter().filter(|n| !p.counts.contains_key(*n)).cloned());
        let mut env = Env::default()
            .with("now", Cel::Timestamp(cal.now.fixed_offset()))
            .with(
                "today",
                Cel::String(Arc::new(day(cal, cal.now).to_string())),
            );
        let mut params = BTreeMap::new();
        if !fields.is_empty() {
            let Some(b) = m.popups.person.as_deref().and_then(|e| m.blueprint(e)) else {
                return Ok(None);
            };
            let t = self.exposed(&b.table)?;
            if reads.person.is_none() {
                reads.person = Some(self.own_person(s, ctx, t).await?);
            }
            let Some(Some(r)) = &reads.person else {
                return Ok(None);
            };
            if fields.iter().any(|f| !r.contains_key(f)) {
                return Ok(None);
            }
            for n in names.iter().filter(|n| !p.counts.contains_key(*n)) {
                params.insert(n.clone(), r.get(n).map_or(J::Null, value_json));
            }
            env = env.with("person", record_cel(t, r));
        }
        let mut counts: HashMap<String, Cel> = HashMap::new();
        for (name, c) in &p.counts {
            let Some(n) = self.popup_count(s, ctx, m, c).await? else {
                return Ok(None);
            };
            if names.contains(name) {
                params.insert(name.clone(), n.into());
            }
            counts.insert(name.clone(), Cel::Int(n));
        }
        env = env.with("counts", counts.into());
        if p.when.as_deref().is_some_and(|w| !env.holds(w)) {
            return Ok(None);
        }
        Ok(Some(PopupView {
            popup: Popup {
                id: o.id(),
                ..p.clone()
            },
            params,
            snooze: false,
            texts: o.texts.cloned(),
        }))
    }

    /// `GET /v1/popups/now`: at most one dialog, sheet or screen (a locked one, a blocking one, priority, id) and
    /// at most `popups.banner_max` banners. It writes nothing. The cheap checks come first: moment, dates, audience,
    /// the caller's marks, then the person, then the counts.
    pub async fn popups_now(
        &self,
        ctx: &RequestCtx,
        m: &Manifest,
        ask: &PopupAsk,
    ) -> PortResult<PopupsNow> {
        let page = match &ask.at {
            Moment::Page(p) => Some(p.as_str()),
            _ => None,
        };
        let s = self.open(ctx, false).await?;
        let r = async {
            let mut out = PopupsNow::default();
            if !self.popups_allowed(&s, ctx, "view") || !self.popups_on(&s, ctx).await? {
                return Ok(out);
            }
            let own = self.live_popups(&s, ctx).await?;
            let mut found: Vec<Offer<'_>> = offers(m, &own)
                .filter(|o| o.p.on.contains(&ask.at))
                .filter(|o| o.p.blocking || !ask.seen.contains(&o.id()))
                .filter(|o| !(o.p.blocking && page.is_some_and(|r| o.p.leads_to(r))))
                .collect();
            if found.is_empty() {
                return Ok(out);
            }
            let cal = self.calendar(&s.tx, ctx.tenant).await?;
            let today = day(&cal, cal.now);
            found.retain(|o| {
                in_dates(o.p, today) && meant_for(o.p, &s.principal.roles, ask.platform.as_deref())
            });
            if found.is_empty() {
                return Ok(out);
            }
            let marks = self.own_marks(&s, ctx, &found).await?;
            found.sort_by(|a, b| {
                // What the pack locks comes first: no priority an agency gives keeps it from being shown.
                let key = |o: &Offer<'_>| {
                    let p = o.p;
                    (
                        Reverse(p.locked),
                        Reverse(p.blocking),
                        Reverse(p.priority),
                        o.id(),
                    )
                };
                key(a).cmp(&key(b))
            });
            let banners = self.limits.popup_banners as usize;
            let mut reads = Reads::default();
            for o in found {
                let p = o.p;
                let banner = p.shape == Shape::Banner;
                if (banner && out.banners.len() >= banners) || (!banner && out.popup.is_some()) {
                    continue;
                }
                let mark = marks
                    .get(&(o.id(), p.revision.into()))
                    .cloned()
                    .unwrap_or_default();
                if !due(p, &mark, &cal)
                    || !self
                        .among(&s, ctx, p, ask.platform.as_deref(), &mut reads)
                        .await?
                {
                    continue;
                }
                let Some(mut v) = self.popup_view(&s, ctx, m, o, &cal, &mut reads).await? else {
                    continue;
                };
                v.snooze = p.snooze.is_some_and(|z| mark.snoozes < z.max.into());
                if banner {
                    out.banners.push(v);
                } else {
                    out.popup = Some(v);
                }
            }
            Ok(out)
        }
        .await;
        Ok(self.finish(s, r).await?)
    }

    /// `POST /v1/popups/{id}/shown | close | snooze | done`: the caller's own mark on the revision they saw. A
    /// revision raised since is `record.stale`, so nobody agrees to a text they did not read.
    pub async fn mark_popup(
        &self,
        ctx: &RequestCtx,
        m: &Manifest,
        id: &str,
        revision: u32,
        mark: PopupMark,
    ) -> PortResult<()> {
        Ok(unit!(self, ctx, true, |s| self
            .s_mark_popup(s, ctx, m, id, revision, mark)
            .await)?)
    }

    async fn s_mark_popup(
        &self,
        s: &Session,
        ctx: &RequestCtx,
        m: &Manifest,
        id: &str,
        revision: u32,
        mark: PopupMark,
    ) -> Result<(), KernelError> {
        if !self.popups_allowed(s, ctx, "edit") {
            return Err(KernelError::Forbidden);
        }
        let cal = self.calendar(&s.tx, ctx.tenant).await?;
        let today = day(&cal, cal.now);
        let on = self.popups_on(s, ctx).await?;
        let own = self.live_popups(s, ctx).await?;
        let p = offers(m, &own)
            .find(|o| o.id() == id && self.still_fits(m, o))
            .map(|o| o.p)
            .filter(|p| on && in_dates(p, today) && meant_for(p, &s.principal.roles, None))
            .ok_or(KernelError::NotFound)?;
        if !self.among(s, ctx, p, None, &mut Reads::default()).await? {
            return Err(KernelError::NotFound);
        }
        if p.revision != revision {
            return Err(KernelError::Refused(
                refused("record.stale")
                    .with("entity", POPUP_ENTITY)
                    .with("expected", revision)
                    .with("current", p.revision),
            ));
        }
        let refuse = |code: &str| Err(KernelError::Refused(Reason::new(code)));
        match mark {
            PopupMark::Close if p.blocking => return refuse("popup.blocking"),
            PopupMark::Done if !p.actions.iter().any(|a| a.acknowledge) => {
                return refuse("popup.no_acknowledge");
            }
            _ => {}
        }
        let t = self.internal(TABLE)?;
        let new = Record::from([
            ("actor_id".to_string(), Value::Uuid(ctx.actor.0)),
            ("popup".to_string(), Value::Text(id.to_string())),
            ("revision".to_string(), Value::Int(revision.into())),
            ("snoozes".to_string(), Value::Int(0)),
        ]);
        s.tx.query(&query::ignoring_duplicates(
            query::insert(t, ctx.tenant, &new)?.0,
        ))
        .await?;
        let rows =
            s.tx.query(&query::select_popup_marks(
                t,
                ctx.tenant,
                ctx.actor.0,
                &[id.to_string()],
                Some(revision),
            )?)
            .await?;
        let row = rows
            .first()
            .map(|r| db::decode(t, r))
            .transpose()?
            .ok_or_else(|| KernelError::Db(format!("{TABLE}: row")))?;
        let Some(Value::Uuid(row_id)) = row.get("id").cloned() else {
            return Err(KernelError::Db(format!("{TABLE}: id")));
        };
        let cur = Mark::of(&row);
        let now = Value::Time(cal.now);
        // The first `shown` and `done` stay: they say when the person was asked, and when they agreed.
        let (set, trail) = match mark {
            PopupMark::Shown if cur.shown.is_some() => return Ok(()),
            PopupMark::Done if cur.done.is_some() => return Ok(()),
            PopupMark::Shown => (vec![("shown_at", now)], Some(SHOWN)),
            PopupMark::Done => (vec![("done_at", now)], Some(DONE)),
            PopupMark::Close => (vec![("closed_at", now)], None),
            PopupMark::Snooze => {
                let Some(z) = p.snooze.filter(|z| cur.snoozes < z.max.into()) else {
                    return refuse("popup.snooze_not_allowed");
                };
                let until = cal.now + chrono::Duration::hours(z.hours.into());
                (
                    vec![
                        ("snoozed_until", Value::Time(until)),
                        ("snoozes", Value::Int(cur.snoozes + 1)),
                    ],
                    None,
                )
            }
        };
        let set: Record = set.into_iter().map(|(k, v)| (k.to_string(), v)).collect();
        s.tx.query(&query::update(
            t,
            ctx.tenant,
            row_id,
            &set,
            &Residual::Always,
        )?)
        .await?;
        if let Some(action) = trail.filter(|_| p.blocking) {
            let said = Record::from([
                ("popup".to_string(), Value::Text(id.to_string())),
                ("revision".to_string(), Value::Int(revision.into())),
            ]);
            self.trail(&s.tx, ctx, t, row_id, action, None, None, Some(&said))
                .await?;
        }
        Ok(())
    }

    /// The count filters of the pack's popups against the filter contract and its limits (host start): a filter that
    /// could never run would only show as a popup nobody ever sees.
    pub(crate) fn check_popups(&self, m: &Manifest) -> Result<(), KernelError> {
        m.popups
            .popups
            .iter()
            .try_for_each(|p| self.check_popup_counts(m, p))
    }

    pub(crate) fn check_popup_counts(&self, m: &Manifest, p: &Popup) -> Result<(), KernelError> {
        for c in p.counts.values() {
            let t = self.exposed(count_table(m, c)?)?;
            filter::check_all(t, &count_filter(c)?, &self.limits.filter)?;
        }
        Ok(())
    }
}

fn count_table<'a>(
    m: &'a Manifest,
    c: &manifest::popups::CountDecl,
) -> Result<&'a str, KernelError> {
    m.blueprint(&c.entity)
        .map(|b| b.table.as_str())
        .ok_or_else(|| KernelError::Config(format!("popup count of {}", c.entity)))
}

fn count_filter(c: &manifest::popups::CountDecl) -> Result<Vec<filter::Filter>, KernelError> {
    c.filter.iter().map(filter::parse).collect()
}
