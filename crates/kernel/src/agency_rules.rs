//! The form rules an agency writes, on a write (ADR 033 decisions 14 to 20): read once in its transaction, joined to
//! the pack's, and binding only a person who can answer. What a rule may say is `manifest::form_rules_agency`; one that no
//! longer passes is left out, so whatever is stored, the pack's rules apply and records stay writable.
use std::collections::{BTreeMap, BTreeSet};
use std::sync::atomic::Ordering;
use std::sync::{Arc, Mutex};

use kernel_api::{Cause, ConfigKey, Reason, Record, RequestCtx, TenantId, Value};
use manifest::form_rules::{FormRule, FormRules, WhenHidden};
use manifest::form_rules_agency::{self as agency, AgencyRule, Joined, Refusal, Why};
use manifest::{CommandDecl, Manifest};
use uuid::Uuid;

use crate::access::Residual;
use crate::agency_fields::{OwnFields, OwnWrite, is_own};
use crate::catalog::Table;
use crate::self_edit::SelfWrite;
use crate::tenant_fields::Sent;
use crate::{Kernel, KernelError, Session};

pub(crate) const KEY: ConfigKey = ConfigKey("forms.agency_rules");

/// The joined rules of each entity that has any, by its table, and the agency's fields that they may name.
pub(crate) struct Held {
    on: BTreeMap<String, Joined>,
    pub(crate) own: OwnFields,
}

pub(crate) type Rules = Arc<Held>;

/// The pack, to check and join with, and what was last joined for each agency.
pub(crate) struct Source {
    m: Manifest,
    joined: Mutex<BTreeMap<TenantId, Arc<(serde_json::Value, Rules)>>>,
}

impl Source {
    pub(crate) fn of(m: &Manifest) -> Option<Self> {
        let open = m.blueprints.iter().any(|b| b.agency_rules.is_some());
        open.then(|| Source {
            m: m.clone(),
            joined: Default::default(),
        })
    }
}

/// The reason a refused save answers.
fn code(why: Why) -> &'static str {
    match why {
        Why::Format => "config.form_rule_format",
        Why::Limit => "config.form_rule_limit",
        Why::NotOpen => "config.form_rule_not_open",
        Why::Unknown => "config.form_rule_unknown",
        Why::Reads => "config.form_rule_reads",
        Why::Fate => "config.form_rule_fate",
        Why::Blocks => "config.form_rule_blocks",
        Why::Tie => "config.form_rule_tie",
        Why::Never => "config.form_rule_never",
        Why::Loop => "config.form_rule_loop",
        Why::Unseen => "config.form_rule_unseen",
    }
}

/// Is this a person's own write? An agency's rules are for the questions a person answers: they stop, ask and clear
/// nothing of a timer, a webhook, an automation, or what a cascade writes on its way (decision 16).
fn by_a_person(s: &Session, ctx: &RequestCtx) -> bool {
    ctx.cause == Cause::User && !s.cascading.load(Ordering::SeqCst)
}

/// The write a rule is asked of, by the closed list of fields it goes through.
#[derive(Clone, Copy)]
pub(crate) enum Sends<'a> {
    Create,
    Update(Uuid),
    Command(Uuid, &'a CommandDecl),
}

impl Kernel {
    /// The refusal of a set on its way in, each rule at fault with its reason.
    pub(crate) fn check_agency_rules(
        &self,
        set: &serde_json::Value,
        own: &OwnFields,
    ) -> Result<(), KernelError> {
        let (refused, _) = self.agency_refusals(set, own)?;
        Reason::gather(refused).map_or(Ok(()), |r| Err(KernelError::Invalid(r)))
    }

    /// Each rule at fault with its reason, and how long a condition of it may be to be drawn: none is of a
    /// pack that takes no rules, or of a set past its size.
    pub(crate) fn agency_refusals(
        &self,
        set: &serde_json::Value,
        own: &OwnFields,
    ) -> Result<(Vec<Reason>, Option<usize>), KernelError> {
        let source = self.config.as_ref().and_then(|c| c.agency_rules.as_ref());
        let refused = match source {
            Some(src) => match agency::parse(&src.m, set) {
                Err(found) => found,
                Ok(rules) => {
                    let mut found = agency::check(&src.m, &rules, &own.seen);
                    found.extend(self.tells(&rules)?);
                    found
                }
            },
            None if set.as_array().is_some_and(Vec::is_empty) => vec![],
            None => vec![Refusal {
                why: Why::NotOpen,
                rule: String::new(),
                field: None,
                detail: String::new(),
            }],
        };
        let chars = source.and_then(|src| agency::readable(&src.m, set));
        let each = refused.into_iter().map(|r| {
            let of = Reason::new(code(r.why)).with("rule", r.rule);
            of.with("field", r.field)
        });
        Ok((each.collect(), chars))
    }

    /// The rules that would clear a field on which a check of an internal one depends: the write that clears it would
    /// tell its writer what they may not see (ADR 004), so the value is kept.
    fn tells(&self, rules: &[AgencyRule]) -> Result<Vec<Refusal>, KernelError> {
        let mut out = vec![];
        for r in rules.iter().filter(|r| r.command.is_none()) {
            let on = self
                .catalog
                .tables()
                .find(|t| t.agency_rules == Some(&r.entity));
            let clears = r.visible.is_some() && r.when_hidden == Some(WhenHidden::Clear);
            let Some(t) = on.filter(|_| clears) else {
                continue;
            };
            let none = kernel_api::Record::new();
            let always = crate::masks::update_touches(t, &none);
            for f in r.fields.iter().filter(|f| !is_own(f)) {
                let one = kernel_api::Record::from([(f.clone(), kernel_api::Value::Null)]);
                let mut told = crate::masks::update_touches(t, &one);
                told.extend(self.dependent_reads(t, &BTreeSet::from([f.as_str()]))?);
                told.retain(|x| x != f && !always.contains(x));
                if !told.is_empty() {
                    out.push(Refusal {
                        why: Why::Fate,
                        rule: r.id.clone(),
                        field: Some(f.clone()),
                        detail: format!("{told:?} depend on it"),
                    });
                }
            }
        }
        Ok(out)
    }

    /// The agency's rules on `t` with the pack's: None when it takes none or has none.
    pub(crate) async fn agency_rules<'s>(
        &self,
        s: &'s Session,
        ctx: &RequestCtx,
        t: &Table,
    ) -> Result<Option<&'s Joined>, KernelError> {
        let source = self.config.as_ref().and_then(|c| c.agency_rules.as_ref());
        let (Some(src), Some(_)) = (source, t.agency_rules) else {
            return Ok(None);
        };
        let all = s.agency_rules.get_or_try_init(async || {
            let set = self.setting_in(&s.tx, ctx.tenant, KEY).await?;
            let own = self.own_fields(s, ctx, &set).await?;
            self.join_agency(src, ctx.tenant, set, own)
        });
        Ok(all.await?.on.get(t.name))
    }

    fn join_agency(
        &self,
        src: &Source,
        tenant: TenantId,
        set: serde_json::Value,
        own: OwnFields,
    ) -> Result<Rules, KernelError> {
        // A map of plain values: what a panicked holder left is whole.
        let last = src
            .joined
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .get(&tenant)
            .cloned();
        let same = |(of, rules): &&(serde_json::Value, Rules)| *of == set && rules.own == own;
        if let Some((_, rules)) = last.as_deref().filter(same) {
            return Ok(rules.clone());
        }
        // What is left out is told by the console's own check of the set.
        let out = Arc::new(Held {
            on: self.joined(src, &set, &own)?,
            own,
        });
        let mut all = src.joined.lock().unwrap_or_else(|e| e.into_inner());
        all.insert(tenant, Arc::new((set, out.clone())));
        Ok(out)
    }

    /// The rules of `t` were `set` in force, None on an entity that takes none.
    pub(crate) fn would_join(
        &self,
        t: &Table,
        set: &serde_json::Value,
        own: &OwnFields,
    ) -> Result<Option<Joined>, KernelError> {
        let source = self.config.as_ref().and_then(|c| c.agency_rules.as_ref());
        match source {
            Some(src) => Ok(self.joined(src, set, own)?.remove(t.name)),
            None => Ok(None),
        }
    }

    /// What of `set` can hold, joined to the pack's, by table.
    fn joined(
        &self,
        src: &Source,
        set: &serde_json::Value,
        own: &OwnFields,
    ) -> Result<BTreeMap<String, Joined>, KernelError> {
        let (mut rules, _) = agency::read(&src.m, set);
        let told = self.tells(&rules)?;
        rules.retain(|r| told.iter().all(|x| x.rule != r.id));
        let mut out = BTreeMap::new();
        for b in &src.m.blueprints {
            let t = self.catalog.table(&b.table);
            let Some(t) = t.filter(|_| rules.iter().any(|r| r.entity == b.entity)) else {
                continue;
            };
            let pack = &t.form.rules;
            let one = agency::live(&src.m, b, pack, &rules, &own.seen, own.asked(t.name));
            out.insert(b.table.clone(), one);
        }
        Ok(out)
    }

    /// The form rules a write obeys: the pack's, and the agency's on each field its writer reads on that row and could
    /// send with this write (decision 17). For anyone else a rule of an agency asks, refuses and clears nothing.
    pub(crate) async fn rules_of(
        &self,
        s: &Session,
        ctx: &RequestCtx,
        t: &Table,
        write: Sends<'_>,
    ) -> Result<FormRules, KernelError> {
        let all = match by_a_person(s, ctx) {
            true => self.agency_rules(s, ctx, t).await?,
            false => None,
        };
        let Some(all) = all else {
            return Ok(t.form.rules.clone());
        };
        let has = |l: &[String], f: &str| l.iter().any(|x| x == f);
        let mut binds = BTreeSet::new();
        let own = match write {
            Sends::Update(id) => self.own_edit(s, ctx, t, id, &all.fields.agencys()).await?,
            _ => None,
        };
        for f in all.fields.agencys() {
            let sends = match write {
                // Beside the closed lists (ADR 038): with whoever may edit the row and, where the field is theirs to
                // answer, its own person; never a command.
                Sends::Create if is_own(f) => true,
                Sends::Create => t.create_fields.as_ref().is_none_or(|l| has(l, f)),
                Sends::Update(_) => match &own {
                    Some(own) => own.contains(f),
                    None => is_own(f) || t.update_fields.as_ref().is_none_or(|l| has(l, f)),
                },
                Sends::Command(_, c) => has(&c.fields, f),
            };
            if sends {
                binds.insert(f);
            }
        }
        let binds = self.read_of(s, ctx, t, write, binds).await?;
        let rules = all.fields.binding(|f| binds.contains(f));
        // Whoever may `edit` a row reads the whole of it; a guardian may read their child's as a summary only.
        match (write, own) {
            (Sends::Update(id), Some(_)) if !rules.agencys().is_empty() => {
                let hidden = self.unread_in_summary(s, ctx, t, id).await?;
                Ok(rules.without_reading(&hidden))
            }
            _ => Ok(rules),
        }
    }

    /// Those of `wanted` that a writer without `edit` on this row may send: as its own person (`self_update`), or as a
    /// guardian of that person (`guardian_update`), each until the row is closed (`until`). None: they may `edit` it.
    async fn own_edit<'f>(
        &self,
        s: &Session,
        ctx: &RequestCtx,
        t: &Table,
        id: Uuid,
        wanted: &BTreeSet<&'f str>,
    ) -> Result<Option<BTreeSet<&'f str>>, KernelError> {
        if t.self_update.is_none() && t.guardian_update.is_none() {
            return Ok(None);
        }
        let edit = self.residual(s, ctx, t, "edit")?;
        match self.may_edit(s, ctx, t, id, &edit).await {
            Ok(()) => return Ok(None),
            Err(KernelError::Forbidden) => {}
            Err(e) => return Err(e),
        }
        let (added, wanted): (BTreeSet<&str>, BTreeSet<&str>) =
            wanted.iter().copied().partition(|f| is_own(f));
        // Fields that the same grants hold alike are one question, which the update itself would ask.
        let open = self.open_answers(s, ctx, t).await?;
        let until = t.self_update_until.as_ref();
        let mut alike: BTreeMap<_, Vec<&str>> = BTreeMap::new();
        for f in wanted {
            let person = t.self_update.as_ref().is_some_and(|(_, l)| l.contains(&f));
            let guardian = t.guardian_update.as_ref();
            let guardian = guardian.is_some_and(|(_, l)| l.contains(&f));
            let closes = until.is_some_and(|u| u.fields.contains(&f));
            let grants = (person, guardian, closes, open.contains(&f));
            alike.entry(grants).or_default().push(f);
        }
        let mut own = BTreeSet::new();
        if !added.is_empty() {
            let theirs = self.own_person_rows(s, ctx, t)?;
            match self.may_edit(s, ctx, t, id, &theirs).await {
                Ok(()) => {
                    let defs = self.tenant_defs(s, ctx, t).await?;
                    let theirs = crate::tenant_fields::answered(&defs);
                    own.extend(added.into_iter().filter(|f| theirs.contains(*f)));
                }
                Err(KernelError::Forbidden) => {}
                Err(e) => return Err(e),
            }
        }
        for asked in alike.into_values() {
            let sent = asked.iter().map(|f| (f.to_string(), Value::Null));
            let how = SelfWrite::Plain {
                cleared: &[],
                outgrown: &[],
            };
            let theirs = self
                .update_residual(s, ctx, t, &sent.collect(), how, Residual::Never)
                .await?;
            match self.may_edit(s, ctx, t, id, &theirs).await {
                Ok(()) => own.extend(asked),
                Err(KernelError::Forbidden) => {}
                Err(e) => return Err(e),
            }
        }
        Ok(Some(own))
    }

    /// Those of `fields` the writer reads on the row. A new row is not there yet: whoever may on some row, and
    /// [`Kernel::heard`] judges again once it is.
    async fn read_of<'f>(
        &self,
        s: &Session,
        ctx: &RequestCtx,
        t: &Table,
        write: Sends<'_>,
        mut fields: BTreeSet<&'f str>,
    ) -> Result<BTreeSet<&'f str>, KernelError> {
        if fields.iter().any(|f| is_own(f)) {
            let id = match write {
                Sends::Create => None,
                Sends::Update(id) | Sends::Command(id, _) => Some(id),
            };
            let read = self.own_read(s, ctx, t, id).await?;
            fields.retain(|f| !is_own(f) || read.contains(*f));
        }
        if !fields.iter().any(|f| t.internal.contains(f)) {
            return Ok(fields);
        }
        // One question for all of them: whoever reads the internal fields of the row reads each.
        let id = match write {
            Sends::Create => {
                let views = self.internal_views(s, ctx, t)?;
                fields.retain(|f| views.of(t, f) != Residual::Never);
                return Ok(fields);
            }
            Sends::Update(id) | Sends::Command(id, _) => id,
        };
        if self.internal_shown(s, ctx, t, id).await? {
            return Ok(fields);
        }
        // Then one for those that the same views hold.
        let mut known: BTreeMap<(bool, bool), bool> = BTreeMap::new();
        for f in &t.internal {
            if !fields.contains(f) {
                continue;
            }
            let has =
                |v: &Option<(&str, Vec<&str>)>| v.as_ref().is_some_and(|(_, l)| l.contains(f));
            let views = (has(&t.self_view), has(&t.guardian_view));
            let shown = match known.get(&views) {
                Some(shown) => *shown,
                None => self.own_fields_shown(s, ctx, t, id, &[f]).await?,
            };
            known.insert(views, shown);
            if !shown {
                fields.remove(f);
            }
        }
        Ok(fields)
    }

    /// Does what `rules` refuse a create wait for its row? Where one of the agency is on an internal field, and for whoever
    /// may read a row as a summary only: [`Kernel::heard`] then says what they may be told.
    pub(crate) fn heard_later(
        &self,
        s: &Session,
        ctx: &RequestCtx,
        t: &Table,
        rules: &FormRules,
    ) -> Result<bool, KernelError> {
        let on = rules.agencys();
        if on.iter().any(|f| t.internal.contains(f) || is_own(f)) {
            return Ok(true);
        }
        let summary = !on.is_empty() && !t.summary.is_empty();
        Ok(summary && self.residual(s, ctx, t, "view_summary")? != Residual::Never)
    }

    /// A create that `rules` refused, judged again now that its row is there, by what its writer reads on it: nobody
    /// learns from a refusal that a rule of the agency is on such a field, or what one they do not read holds. `sent`: what they gave, and the row before any
    /// rule. The pack's own rules are all asked again: what they refuse stands, whoever writes.
    pub(crate) async fn heard(
        &self,
        s: &Session,
        ctx: &RequestCtx,
        (t, rules): (&Table, &FormRules),
        id: Uuid,
        (given, (mut fields, mut x)): (&Record, (Record, Option<Sent>)),
    ) -> Result<(), KernelError> {
        let on = rules.agencys();
        let read = self.read_of(s, ctx, t, Sends::Update(id), on).await?;
        let mut hidden = self.unread_in_summary(s, ctx, t, id).await?;
        hidden.retain(|f| !given.contains_key(*f));
        let rules = rules.binding(|f| read.contains(f) && !hidden.contains(f));
        let rules = rules.without_reading(&hidden);
        let x = OwnWrite::Create(x.as_mut());
        self.rule_write(s, ctx, (t, &rules), None, given, &mut fields, x)
            .await?
            .map_or(Ok(()), Err)
    }

    /// The agency's rules on the inputs of command `c`, when a person runs it.
    pub(crate) async fn input_rules_of<'s>(
        &self,
        s: &'s Session,
        ctx: &RequestCtx,
        t: &Table,
        c: &str,
    ) -> Result<&'s [FormRule], KernelError> {
        if !by_a_person(s, ctx) {
            return Ok(&[]);
        }
        let all = self.agency_rules(s, ctx, t).await?;
        Ok(all
            .and_then(|j| j.commands.get(c))
            .map_or(&[], Vec::as_slice))
    }
}
