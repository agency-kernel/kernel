//! Form rules on a write (ADR 033): the blueprint's `form_rules`, applied to the record as the write leaves it, after
//! the reference check and before the locks and the edit check. A hidden field is cleared, kept or refused for every
//! writer; `required` and `read_only` ask a person, so they are checked for the cause `user` only. An expression that
//! fails counts as true. The declaration, its load checks and its resolution are `manifest::form_rules`.
use std::collections::{BTreeMap, BTreeSet};

use cel_interpreter::Value as Cel;
use kernel_api::{Cause, Reason, Record, RequestCtx, Value};
use manifest::form_rules::{FieldForm, FormRules, WhenHidden};
use manifest::form_rules_agency::Joined;
use manifest::form_rules_inputs::resolve_inputs;
use manifest::{Blueprint, CommandDecl, FieldType};

use crate::access::Residual;
use crate::agency_fields::is_own;
use crate::catalog::Table;
use crate::command::{self, Env};
use crate::filter::Calendar;
use crate::{Kernel, KernelError, Session, db, query};

pub const HIDDEN: &str = "form.field_hidden";
pub const REQUIRED: &str = "form.field_required";
pub const READ_ONLY: &str = "form.field_read_only";

/// An entity's form rules, and what each field with a default holds when nobody gave it a value.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Form {
    pub rules: FormRules,
    defaults: BTreeMap<String, (FieldType, serde_json::Value)>,
    /// Timestamps that default to the request's time.
    now: BTreeSet<String>,
}

/// What a form needs to evaluate its entity's rules itself (`Kernel::field_forms`).
#[derive(Debug, Clone, Default)]
pub struct EntityForms {
    pub fields: BTreeMap<String, FieldForm>,
    /// By command, then input.
    pub inputs: BTreeMap<String, BTreeMap<String, FieldForm>>,
    /// The default of each field with a rule or read by one (`"now"`: the time of the write).
    pub defaults: BTreeMap<String, serde_json::Value>,
    /// The tenant's time zone, which decides `today`. None without rules.
    pub time_zone: Option<String>,
    /// The tenant's value of each setting those conditions read, by the name they read it under.
    pub settings: BTreeMap<String, serde_json::Value>,
    /// The fields that follow another record (ADR 046), by the field that holds the copy.
    pub follows: BTreeMap<String, crate::follows::Shown>,
}

impl Form {
    pub(crate) fn of(b: &Blueprint) -> Self {
        use serde_yaml_ng::Value as Y;
        let mut out = Form {
            rules: FormRules::of(b),
            ..Default::default()
        };
        if out.rules.is_empty() && b.follows.is_empty() {
            return out;
        }
        for f in &b.fields {
            let v = match (f.ty, &f.default) {
                (FieldType::Timestamp, Some(_)) => {
                    out.now.insert(f.name.clone());
                    continue;
                }
                // A JSON default is written as text (checked at load).
                (FieldType::Json, Some(Y::String(s))) => serde_json::from_str(s).ok(),
                (_, Some(d)) => serde_json::to_value(d).ok(),
                (_, None) => None,
            };
            let Some(v) = v else { continue };
            out.defaults.insert(f.name.clone(), (f.ty, v));
        }
        out
    }

    /// The record before its create: every field at its default.
    pub(crate) fn blank(&self, t: &Table, now: chrono::DateTime<chrono::Utc>) -> Record {
        let cols = t.columns.iter();
        cols.map(|c| (c.name.to_string(), self.empty(c.name, now)))
            .collect()
    }

    /// What `field` holds when nobody gave it a value.
    fn empty(&self, field: &str, now: chrono::DateTime<chrono::Utc>) -> Value {
        use serde_json::Value as J;
        if self.now.contains(field) {
            return Value::Time(now);
        }
        match self.defaults.get(field) {
            Some((FieldType::Json, j)) => Value::Json(j.clone()),
            Some((_, J::Bool(b))) => Value::Bool(*b),
            Some((_, J::Number(n))) => n.as_i64().map_or(Value::Null, Value::Int),
            Some((_, J::String(s))) => Value::Text(s.clone()),
            _ => Value::Null,
        }
    }
}

/// What the rules make of one write.
#[derive(Default)]
pub(crate) struct Ruled {
    pub refused: Option<KernelError>,
    /// The fields it asked about and found hidden (of a create, every hidden one).
    pub hidden: Vec<String>,
}

/// What the conditions of one write read besides the record: the time, and each related record once.
struct Reads<'a> {
    k: &'a Kernel,
    s: &'a Session,
    ctx: &'a RequestCtx,
    t: &'a Table,
    cal: Calendar,
    related: BTreeMap<String, (Vec<Option<Value>>, Cel)>,
    settings: BTreeMap<String, Cel>,
}

impl Reads<'_> {
    /// The single record `name` reaches from `row`, read under the caller's own view: null when there is none, when
    /// they cannot see it (the same answer) or when its module is off.
    async fn related(&mut self, name: &str, row: &Record) -> Result<Cel, KernelError> {
        let (k, s, ctx, t) = (self.k, self.s, self.ctx, self.t);
        let rel = t
            .relations
            .get(name)
            .ok_or_else(|| KernelError::Config(format!("{}: no relation {name}", t.name)))?;
        let key: Vec<Option<Value>> = std::iter::once(rel.on)
            .chain(rel.also.iter().map(|(_, own)| *own))
            .map(|c| row.get(c).cloned())
            .collect();
        if let Some((at, v)) = self.related.get(name)
            && *at == key
        {
            return Ok(v.clone());
        }
        let target = k.internal(rel.table)?;
        let view = match &target.access {
            Some(_) => k.residual(s, ctx, target, "view")?,
            None => Residual::Never,
        };
        let mut v = Cel::Null;
        if view != Residual::Never
            && k.relation_on(s, ctx, rel).await?
            && let Some(q) = rel.lookup(row)
        {
            let built = query::select_list(target, ctx.tenant, &q.limit(1), &view, k.limits.list)?;
            // A write locks the row its checks read, as guards do.
            let built = if s.write {
                query::for_share(built)
            } else {
                built
            };
            if let Some(r) = s.tx.query(&built).await?.first() {
                v = command::record_cel(target, &db::decode(target, r)?);
            }
        }
        self.related.insert(name.to_string(), (key, v.clone()));
        Ok(v)
    }

    /// The tenant's value a condition reads as `settings.<name>`: in the write's transaction, so a value just saved
    /// counts at once.
    async fn setting(&mut self, name: &str) -> Result<Cel, KernelError> {
        if let Some(v) = self.settings.get(name) {
            return Ok(v.clone());
        }
        let v = self.k.form_setting(self.s, self.ctx, self.t, name).await?;
        let v = command::cel_of(&Value::Json(v));
        self.settings.insert(name.to_string(), v.clone());
        Ok(v)
    }

    /// Does the condition hold on `row`? An error counts as true (decision 11).
    async fn holds(&mut self, src: &str, row: &Record) -> Result<bool, KernelError> {
        self.holds_with(src, row, None).await
    }

    /// `inputs`: a command's, as CEL reads them.
    async fn holds_with(
        &mut self,
        src: &str,
        row: &Record,
        inputs: Option<Cel>,
    ) -> Result<bool, KernelError> {
        let mut related = std::collections::HashMap::new();
        for name in manifest::cel::selected(src, "related") {
            let v = self.related(&name, row).await?;
            related.insert(name, v);
        }
        let mut settings = std::collections::HashMap::new();
        for name in manifest::cel::selected(src, "settings") {
            let v = self.setting(&name).await?;
            settings.insert(name, v);
        }
        let today = self.cal.now.with_timezone(&self.cal.zone).date_naive();
        let env = match inputs {
            Some(i) => Env::default().with("inputs", i),
            None => Env::default(),
        };
        Ok(env
            .with("record", command::record_cel(self.t, row))
            .with("related", related.into())
            .with("settings", settings.into())
            .with("now", Cel::Timestamp(self.cal.now.fixed_offset()))
            .with("today", Cel::String(today.to_string().into()))
            .form_holds(src))
    }
}

impl Kernel {
    /// The form rules of `table` as its forms evaluate them (`/v1/meta`): each field's conditions for the caller's own
    /// roles, and what they read besides the values. A field the caller never sees is left out.
    pub async fn field_forms(
        &self,
        ctx: &RequestCtx,
        table: &str,
    ) -> kernel_api::PortResult<EntityForms> {
        let t = self.exposed(table)?;
        let asks = |c: &CommandDecl| !c.form_rules.is_empty();
        let packs_inputs = t.commands.values().any(asks);
        let bare = t.form.rules.is_empty() && !packs_inputs && t.follows.is_empty();
        if bare && t.agency_rules.is_none() {
            return Ok(EntityForms::default());
        }
        let s = self.open(ctx, false).await?;
        let r = async {
            let roles: BTreeSet<String> = s.principal.roles.iter().cloned().collect();
            let agency = self.agency_rules(&s, ctx, t).await?;
            self.forms_in(&s, ctx, t, agency, &roles).await
        }
        .await;
        Ok(self.finish(s, r).await?)
    }

    /// The forms of `t` for `roles` with these rules of an agency, of what the caller reads.
    pub(crate) async fn forms_in(
        &self,
        s: &Session,
        ctx: &RequestCtx,
        t: &Table,
        agency: Option<&Joined>,
        roles: &BTreeSet<String>,
    ) -> Result<EntityForms, KernelError> {
        let packs_inputs = t.commands.values().any(|c| !c.form_rules.is_empty());
        let rules = agency.map_or(&t.form.rules, |j| &j.fields);
        let of_command = |name: &str| agency.and_then(|j| j.commands.get(name));
        let asks_inputs = packs_inputs || agency.is_some_and(|j| !j.commands.is_empty());
        if rules.is_empty() && !asks_inputs && t.follows.is_empty() {
            return Ok(EntityForms::default());
        }
        let mut fields = rules.resolve(roles).map_err(KernelError::Config)?;
        let mut follows = crate::follows::shown(t);
        if !t.internal.is_empty() && self.residual(s, ctx, t, "view_internal")? == Residual::Never {
            fields.retain(|f, _| !t.internal.contains(&f.as_str()));
            follows.retain(|f, _| !t.internal.contains(&f.as_str()));
        }
        if fields.keys().any(|f| is_own(f)) {
            let read = self.own_read(s, ctx, t, None).await?;
            fields.retain(|f, _| !is_own(f) || read.contains(f));
        }
        let mut read: BTreeSet<String> = fields
            .iter()
            .flat_map(|(f, form)| {
                std::iter::once(f.clone()).chain(form.exprs().flat_map(|e| rules.reads(e)))
            })
            .collect();
        if !follows.is_empty() {
            read.extend(follows.keys().cloned());
            read.extend(crate::follows::decided_by(t));
        }
        let mut inputs = BTreeMap::new();
        for (name, c) in &t.commands {
            let agency = of_command(name).map_or(&[][..], Vec::as_slice);
            if c.form_rules.is_empty() && agency.is_empty() {
                continue;
            }
            let forms = resolve_inputs(c, agency, roles).map_err(KernelError::Config)?;
            inputs.insert(name.clone(), forms.into_iter().collect());
        }
        // Only what the caller's own conditions read: a setting decides, it is not published. Every command writes
        // the record, so whoever may never edit one runs none of them, and is told nothing its inputs read.
        let runs = asks_inputs && self.residual(s, ctx, t, "edit")? != Residual::Never;
        let named: BTreeSet<String> = fields
            .values()
            .chain(inputs.values().filter(|_| runs).flat_map(BTreeMap::values))
            .flat_map(FieldForm::exprs)
            .flat_map(|e| manifest::cel::selected(e, "settings"))
            .collect();
        let mut settings = BTreeMap::new();
        for name in named {
            let v = self.form_setting(s, ctx, t, &name).await?;
            settings.insert(name, v);
        }
        let given = t.form.defaults.iter().map(|(f, (_, v))| (f, v.clone()));
        let now = t.form.now.iter().map(|f| (f, "now".into()));
        Ok(EntityForms {
            defaults: given
                .chain(now)
                .filter(|(f, _)| read.contains(*f))
                .map(|(f, v)| (f.clone(), v))
                .collect(),
            time_zone: Some(
                self.calendar(&s.tx, ctx.tenant)
                    .await?
                    .zone
                    .name()
                    .to_string(),
            ),
            fields,
            inputs,
            settings,
            follows,
        })
    }

    /// The tenant's value of the setting the form rules of `t` read as `settings.<name>`.
    async fn form_setting(
        &self,
        s: &Session,
        ctx: &RequestCtx,
        t: &Table,
        name: &str,
    ) -> Result<serde_json::Value, KernelError> {
        let key = t.form.rules.settings.get(name).ok_or_else(|| {
            KernelError::Config(format!("{}: no setting {name} in its form rules", t.name))
        })?;
        self.setting_in_str(&s.tx, ctx.tenant, key).await
    }

    /// Applies the form rules of `t` to a write: `cur` the stored row (`None` for a create), `given` the caller's own
    /// values, `fields` everything the write sets (copies, a command's `set` and state included), where a cleared
    /// field is changed. The refusal comes back as a value, so a create can hold it until its field mask is decided:
    /// every 422 at once, otherwise every 409.
    pub(crate) async fn form_rules(
        &self,
        s: &Session,
        ctx: &RequestCtx,
        (t, rules): (&Table, &FormRules),
        cur: Option<&Record>,
        given: &Record,
        fields: &mut Record,
    ) -> Result<Ruled, KernelError> {
        if rules.is_empty() {
            return Ok(Ruled::default());
        }
        let roles: BTreeSet<String> = s.principal.roles.iter().cloned().collect();
        let forms = rules.resolve(&roles).map_err(KernelError::Config)?;
        let packs = t.form.rules.resolve(&roles).map_err(KernelError::Config)?;
        let cal = self.calendar(&s.tx, ctx.tenant).await?;
        let empty = |f: &str| t.form.empty(f, cal.now);
        // The record before the write (a create's: every field at its default), then as the write leaves it.
        let base: Record = match cur {
            Some(c) => c.clone(),
            None => t.form.blank(t, cal.now),
        };
        let mut row = base.clone();
        row.extend(fields.iter().map(|(k, v)| (k.clone(), v.clone())));
        let mut written: BTreeSet<String> = fields.keys().cloned().collect();
        let differs = |a: Option<&Value>, b: Option<&Value>| {
            a.unwrap_or(&Value::Null) != b.unwrap_or(&Value::Null)
        };
        let mut reads = Reads {
            k: self,
            s,
            ctx,
            t,
            cal,
            related: BTreeMap::new(),
            settings: BTreeMap::new(),
        };
        let reads_written = |src: &Option<String>, written: &BTreeSet<String>| {
            src.as_deref()
                .is_some_and(|e| rules.reads(e).iter().any(|f| written.contains(f)))
        };
        let mut invalid = vec![];
        let refusal = |code: &str, f: &str| Reason::new(code).with("field", f);
        // Hidden values first, each field after those its `visible` reads: what follows reads them as the write
        // leaves them.
        let mut hidden: BTreeMap<&str, bool> = BTreeMap::new();
        for (f, form) in in_order(rules, &forms) {
            let Some(visible) = &form.visible else {
                continue;
            };
            if cur.is_some() && !written.contains(f) && !reads_written(&form.visible, &written) {
                continue;
            }
            let shown = reads.holds(visible, &row).await?;
            hidden.insert(f, !shown);
            if shown {
                continue;
            }
            let none = empty(f);
            match form.when_hidden {
                WhenHidden::Clear => {
                    if differs(row.get(f), Some(&none)) {
                        row.insert(f.to_string(), none.clone());
                        fields.insert(f.to_string(), none);
                        written.insert(f.to_string());
                    }
                }
                // What the agency alone hides and keeps is refused to who sent it: it hides a question, and stops no
                // command that writes the field.
                WhenHidden::Keep => {
                    let packs = || packs.get(f).and_then(|p| p.visible.as_deref());
                    let refused = differs(row.get(f), base.get(f))
                        && (given.contains_key(f)
                            || match packs() {
                                Some(v) => !reads.holds(v, &row).await?,
                                None => false,
                            });
                    if refused {
                        invalid.push(refusal(HIDDEN, f));
                    }
                }
                WhenHidden::Refuse => {
                    if command::present(row.get(f)) && differs(row.get(f), Some(&none)) {
                        invalid.push(refusal(HIDDEN, f));
                    }
                }
            }
        }
        let mut refused = vec![];
        if ctx.cause == Cause::User {
            for (f, form) in in_order(rules, &forms) {
                let set = cur.is_none() || written.contains(f);
                let asked = set
                    || reads_written(&form.visible, &written)
                    || reads_written(&form.required, &written);
                let changed = given.contains_key(f) && differs(given.get(f), base.get(f));
                if !asked && !changed {
                    continue;
                }
                let is_hidden = match (hidden.get(f), &form.visible) {
                    (Some(h), _) => *h,
                    (None, Some(v)) => !reads.holds(v, &row).await?,
                    (None, None) => false,
                };
                if is_hidden {
                    continue;
                }
                if let Some(req) = &form.required
                    && asked
                    && !command::present(row.get(f))
                    && reads.holds(req, &row).await?
                {
                    invalid.push(refusal(REQUIRED, f));
                }
                if let Some(ro) = &form.read_only
                    && changed
                    && reads.holds(ro, &row).await?
                {
                    refused.push(refusal(READ_ONLY, f));
                } else if let Some(ro) = &form.read_only_once_filled
                    && changed
                    && command::present(base.get(f))
                    && reads.holds(ro, &row).await?
                {
                    refused.push(refusal(READ_ONLY, f));
                }
            }
        }
        let hidden = hidden.into_iter().filter(|(_, h)| *h);
        Ok(Ruled {
            hidden: hidden.map(|(f, _)| f.to_string()).collect(),
            refused: Reason::gather(invalid)
                .map(KernelError::Invalid)
                .or_else(|| Reason::gather(refused).map(KernelError::Refused)),
        })
    }
}

impl Kernel {
    /// Applies the form rules of command `cmd` to its typed `inputs`, `row` being the record before the command with
    /// the caller's fields. A hidden input is dropped, so nothing after this reads it, or refused; one asked and
    /// not given is refused to a person. Every refusal at once.
    pub(crate) async fn input_rules(
        &self,
        s: &Session,
        ctx: &RequestCtx,
        t: &Table,
        (name, cmd): (&str, &CommandDecl),
        row: &Record,
        mut inputs: Record,
    ) -> Result<Record, KernelError> {
        let agency = self.input_rules_of(s, ctx, t, name).await?;
        if cmd.form_rules.is_empty() && agency.is_empty() {
            return Ok(inputs);
        }
        let roles: BTreeSet<String> = s.principal.roles.iter().cloned().collect();
        let forms = resolve_inputs(cmd, agency, &roles).map_err(KernelError::Config)?;
        let mut reads = Reads {
            k: self,
            s,
            ctx,
            t,
            cal: self.calendar(&s.tx, ctx.tenant).await?,
            related: BTreeMap::new(),
            settings: BTreeMap::new(),
        };
        let mut invalid = vec![];
        let mut hidden = BTreeSet::new();
        for (i, form) in &forms {
            let Some(visible) = &form.visible else {
                continue;
            };
            let now = Some(command::inputs_cel(cmd, &inputs));
            if reads.holds_with(visible, row, now).await? {
                continue;
            }
            hidden.insert(i);
            if inputs.remove(i).is_some() && form.when_hidden == WhenHidden::Refuse {
                invalid.push(Reason::new(HIDDEN).with("field", i.as_str()));
            }
        }
        if ctx.cause == Cause::User {
            for (i, form) in forms.iter().filter(|(i, _)| !hidden.contains(i)) {
                let Some(required) = &form.required else {
                    continue;
                };
                let now = Some(command::inputs_cel(cmd, &inputs));
                if !command::present(inputs.get(i)) && reads.holds_with(required, row, now).await? {
                    invalid.push(Reason::new(REQUIRED).with("field", i.as_str()));
                }
            }
        }
        match Reason::gather(invalid) {
            Some(r) => Err(KernelError::Invalid(r)),
            None => Ok(inputs),
        }
    }
}

fn in_order<'a>(
    rules: &'a FormRules,
    forms: &'a BTreeMap<String, FieldForm>,
) -> impl Iterator<Item = (&'a str, &'a FieldForm)> {
    rules
        .order
        .iter()
        .filter_map(|f| forms.get(f).map(|form| (f.as_str(), form)))
}
