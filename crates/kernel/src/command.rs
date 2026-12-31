//! Command inputs, guards, `set` fields and field locks (ADR 015, 024; planning step 3a). Everything here is
//! declared in blueprints and checked by the manifest when the pack loads; this module applies it, in the unit of
//! work, before any write. Nothing here names an entity, a field or a state.
//!
//! Evaluation fails closed: a guard holds only when it gives `true`, a lock is open only when it gives `false`,
//! and an input is optional only when its `required_when` gives `false`. An error (a null read, a JSON field of
//! an unexpected shape) refuses the write.
use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::sync::Arc;

use cel_interpreter::{Context, Value as Cel};
use chrono::{DateTime, NaiveDate, Utc};
use kernel_api::targets::Targets;
use kernel_api::{Reason, Record, RequestCtx, Value};
use manifest::{ChoicesDecl, CommandDecl, FieldType, InputDecl, InputFormat, LockDecl};
use uuid::Uuid;

use crate::KernelError;
use crate::access::Residual;
use crate::catalog::{SqlType, Table};
use crate::db::tx::TenantTx;
use crate::tenant_fields::PREFIX;

pub(crate) fn cel_of(v: &Value) -> Cel {
    match v {
        Value::Null => Cel::Null,
        Value::Uuid(u) => Cel::String(Arc::new(u.to_string())),
        Value::Text(s) => Cel::String(Arc::new(s.clone())),
        Value::Int(i) => Cel::Int(*i),
        // Rules compare a decimal as a double (x-decimal-field); its canonical text parses.
        Value::Decimal(d) => Cel::Float(d.parse().unwrap_or_default()),
        Value::Bool(b) => Cel::Bool(*b),
        Value::Time(t) => Cel::Timestamp(t.fixed_offset()),
        Value::Date(d) => Cel::String(Arc::new(d.to_string())),
        Value::Json(j) => json_cel(j),
    }
}

pub(crate) fn json_cel(j: &serde_json::Value) -> Cel {
    match j {
        serde_json::Value::Null => Cel::Null,
        serde_json::Value::Bool(b) => Cel::Bool(*b),
        serde_json::Value::Number(n) => n
            .as_i64()
            .map(Cel::Int)
            .unwrap_or_else(|| Cel::Float(n.as_f64().unwrap_or(0.0))),
        serde_json::Value::String(s) => Cel::String(Arc::new(s.clone())),
        serde_json::Value::Array(a) => Cel::List(Arc::new(a.iter().map(json_cel).collect())),
        serde_json::Value::Object(o) => {
            let m: HashMap<String, Cel> = o.iter().map(|(k, v)| (k.clone(), json_cel(v))).collect();
            m.into()
        }
    }
}

fn cel_json(c: &Cel) -> serde_json::Value {
    match c {
        Cel::Null => serde_json::Value::Null,
        Cel::Bool(b) => (*b).into(),
        Cel::Int(i) => (*i).into(),
        Cel::UInt(u) => (*u).into(),
        Cel::Float(f) => {
            serde_json::Number::from_f64(*f).map_or(serde_json::Value::Null, Into::into)
        }
        Cel::String(s) => s.as_str().into(),
        Cel::List(l) => l.iter().map(cel_json).collect(),
        Cel::Map(m) => m
            .map
            .iter()
            .map(|(k, v)| (k.to_string(), cel_json(v)))
            .collect::<serde_json::Map<_, _>>()
            .into(),
        Cel::Timestamp(t) => t.to_rfc3339().into(),
        other => format!("{other:?}").into(),
    }
}

/// A record as a CEL map: every column of its table (the tenant column aside), null when absent. Under `x`, the fields
/// the agency added, where the record comes with them (`agency_fields`).
pub(crate) fn record_cel(t: &Table, r: &Record) -> Cel {
    let mut m: HashMap<String, Cel> = t
        .columns
        .iter()
        .filter(|c| c.name != t.tenant_column)
        .map(|c| (c.name.to_string(), r.get(c.name).map_or(Cel::Null, cel_of)))
        .collect();
    let own = r.iter().filter_map(|(f, v)| {
        let code = f.strip_prefix(PREFIX)?.strip_prefix('.')?;
        Some((code.to_string(), cel_of(v)))
    });
    let own: HashMap<String, Cel> = own.collect();
    if !own.is_empty() {
        m.insert(PREFIX.to_string(), own.into());
    }
    m.into()
}

/// A value for the trail's `inputs` column.
pub(crate) fn value_json(v: &Value) -> serde_json::Value {
    match v {
        Value::Null => serde_json::Value::Null,
        Value::Uuid(u) => u.to_string().into(),
        Value::Text(s) => s.as_str().into(),
        Value::Int(i) => (*i).into(),
        Value::Decimal(d) => d.as_str().into(),
        Value::Bool(b) => (*b).into(),
        Value::Time(t) => t
            .to_rfc3339_opts(chrono::SecondsFormat::AutoSi, true)
            .into(),
        Value::Date(d) => d.to_string().into(),
        Value::Json(j) => j.clone(),
    }
}

/// Variables of one evaluation.
#[derive(Default)]
pub(crate) struct Env {
    vars: Vec<(String, Cel)>,
    /// The instants with a value (see [`Env::with_instants`]).
    instants: BTreeSet<String>,
}

impl Env {
    /// `record`, `now`, `actor`, `subject`; add `inputs` and `related` with [`Env::with`].
    pub(crate) fn new(t: &Table, cur: &Record, ctx: &RequestCtx, now: DateTime<Utc>) -> Self {
        Self::default()
            .with("record", record_cel(t, cur))
            .with("now", Cel::Timestamp(now.fixed_offset()))
            .with("actor", Cel::String(Arc::new(ctx.actor.0.to_string())))
            .with("subject", Cel::String(Arc::new(ctx.subject.0.to_string())))
    }
    pub(crate) fn with(mut self, name: &str, v: Cel) -> Self {
        self.vars.push((name.to_string(), v));
        self
    }
    fn eval(&self, src: &str) -> Result<Cel, String> {
        let e = manifest::cel::parse(src)?;
        let mut c = Context::default();
        for (k, v) in &self.vars {
            c.add_variable_from_value(k.clone(), v.clone());
        }
        c.resolve(&e).map_err(|e| e.to_string())
    }
    /// The boolean `src` gives; anything else is an error.
    pub(crate) fn boolean(&self, src: &str) -> Result<bool, String> {
        match self.eval(src)? {
            Cel::Bool(b) => Ok(b),
            v => Err(format!("{src}: {v:?} is not a boolean")),
        }
    }
    /// True only when `src` gives `true`.
    pub(crate) fn holds(&self, src: &str) -> bool {
        matches!(self.eval(src), Ok(Cel::Bool(true)))
    }
    /// Does the guard `src` hold? One that names an instant the record has no value for never does, whatever the
    /// rest of it says.
    pub(crate) fn guard_holds(&self, src: &str) -> bool {
        let named = manifest::cel::selected(src, "instants");
        named.iter().all(|n| self.instants.contains(n)) && self.holds(src)
    }
    /// Adds `instants`: each instant of `t` that `offsets` (minutes by name, [`crate::Kernel::instant_offsets`])
    /// holds, computed on `cur`. One without a value is left out, so a guard that names it fails.
    pub(crate) fn with_instants(mut self, t: &Table, offsets: &Offsets, cur: &Record) -> Self {
        let mut all = HashMap::new();
        for i in &t.instants {
            if let (Some(Value::Time(at)), Some(v)) = (cur.get(&i.field), offsets.get(&i.name))
                && let Some(by) = chrono::TimeDelta::try_minutes(i.minutes(*v))
                && let Some(at) = at.checked_add_signed(by)
            {
                all.insert(i.name.clone(), Cel::Timestamp(at.fixed_offset()));
            }
        }
        self.instants = all.keys().cloned().collect();
        self.with("instants", all.into())
    }
    /// False only when `src` gives `false`.
    pub(crate) fn may_hold(&self, src: &str) -> bool {
        !matches!(self.eval(src), Ok(Cel::Bool(false)))
    }
    /// A form condition (ADR 033): an error counts as true.
    pub(crate) fn form_holds(&self, src: &str) -> bool {
        self.condition(src).unwrap_or(true)
    }
    /// The condition of a followed field (ADR 046): decided the same way, but an error counts as false.
    pub(crate) fn follow_holds(&self, src: &str) -> bool {
        self.condition(src).unwrap_or(false)
    }
    /// `&&` and `||` are decided here, as the renderer's engine decides them: a half that settles the answer wins over
    /// a failed one, on either side.
    fn condition(&self, src: &str) -> Option<bool> {
        let mut c = Context::default();
        for (k, v) in &self.vars {
            c.add_variable_from_value(k.clone(), v.clone());
        }
        form_value(&manifest::cel::parse(src).ok()?, &c)
    }
}

/// `None`: it fails, or gives no boolean.
fn form_value(e: &cel_parser::ast::IdedExpr, c: &Context) -> Option<bool> {
    if let cel_parser::ast::Expr::Call(call) = &e.expr {
        let half = |i: usize| form_value(&call.args[i], c);
        let settles = match (call.func_name.as_str(), call.args.len()) {
            ("_&&_", 2) => false,
            ("_||_", 2) => true,
            ("!_", 1) => return half(0).map(|b| !b),
            _ => return leaf(e, c),
        };
        return match (half(0), half(1)) {
            (a, b) if a == Some(settles) || b == Some(settles) => Some(settles),
            (Some(_), Some(_)) => Some(!settles),
            _ => None,
        };
    }
    leaf(e, c)
}

fn leaf(e: &cel_parser::ast::IdedExpr, c: &Context) -> Option<bool> {
    match Cel::resolve(e, c) {
        Ok(Cel::Bool(b)) => Some(b),
        _ => None,
    }
}

fn wrong_type(field: &str, ty: FieldType) -> KernelError {
    KernelError::Invalid(
        Reason::new("field.wrong_type")
            .with("field", field)
            .with("expected", format!("{ty:?}").to_lowercase()),
    )
}

/// One input as the declared type. JSON from the edge is read by the declared type; native values must match.
fn coerce(d: &InputDecl, v: &Value) -> Result<Value, KernelError> {
    use serde_json::Value as J;
    let bad = || wrong_type(&d.name, d.ty);
    Ok(match (d.ty, v) {
        (_, Value::Null) | (_, Value::Json(J::Null)) => Value::Null,
        (FieldType::Json, Value::Json(j)) => Value::Json(j.clone()),
        (FieldType::Text, Value::Text(s)) | (FieldType::Text, Value::Json(J::String(s))) => {
            Value::Text(s.clone())
        }
        (FieldType::Uuid, Value::Uuid(u)) => Value::Uuid(*u),
        (FieldType::Uuid, Value::Json(J::String(s))) => {
            Value::Uuid(Uuid::parse_str(s).map_err(|_| bad())?)
        }
        (FieldType::Int, Value::Int(i)) => Value::Int(*i),
        (FieldType::Int, Value::Json(J::Number(n))) => Value::Int(n.as_i64().ok_or_else(bad)?),
        (FieldType::Bool, Value::Bool(b)) | (FieldType::Bool, Value::Json(J::Bool(b))) => {
            Value::Bool(*b)
        }
        (FieldType::Timestamp, Value::Time(t)) => Value::Time(*t),
        (FieldType::Timestamp, Value::Json(J::String(s))) => Value::Time(
            DateTime::parse_from_rfc3339(s)
                .map_err(|_| bad())?
                .with_timezone(&Utc),
        ),
        (FieldType::Date, Value::Date(d)) => Value::Date(*d),
        (FieldType::Date, Value::Json(J::String(s))) => {
            Value::Date(NaiveDate::parse_from_str(s, "%Y-%m-%d").map_err(|_| bad())?)
        }
        _ => return Err(bad()),
    })
}

fn blank(v: Option<&Value>) -> bool {
    match v {
        None | Some(Value::Null) => true,
        Some(Value::Text(s)) => s.trim().is_empty(),
        _ => false,
    }
}

fn format_ok(f: InputFormat, s: &str) -> bool {
    match f {
        InputFormat::Email => {
            let mut parts = s.split('@');
            match (parts.next(), parts.next(), parts.next()) {
                (Some(local), Some(domain), None) => {
                    !local.is_empty()
                        && domain.contains('.')
                        && !domain.starts_with('.')
                        && !domain.ends_with('.')
                        && !s.chars().any(char::is_whitespace)
                }
                _ => false,
            }
        }
        InputFormat::Phone => s
            .strip_prefix('+')
            .is_some_and(|d| (8..=15).contains(&d.len()) && d.chars().all(|c| c.is_ascii_digit())),
    }
}

/// Checks a command's inputs against its declaration: unknown ones, types, required ones (`required` and
/// `required_when`), then each input's rules. Returns the typed inputs (absent and null ones left out), or every
/// refusal at once (planning step 5). The kernel's command path gathers these with its field refusals
/// (`input_refusals`); this is the inputs alone.
#[cfg(test)]
pub(crate) fn check_inputs(
    command: &str,
    c: &CommandDecl,
    given: &Record,
) -> Result<Record, KernelError> {
    let (typed, refusals) = input_refusals(command, c, given);
    match Reason::gather(refusals) {
        Some(r) => Err(KernelError::Invalid(r)),
        None => Ok(typed),
    }
}

/// The typed inputs and every refusal of `given`, in check order. An input of the wrong type is left out of the
/// typed inputs (so `required_when` reads it as not given) and is not checked further.
pub(crate) fn input_refusals(
    command: &str,
    c: &CommandDecl,
    given: &Record,
) -> (Record, Vec<Reason>) {
    let mut out = vec![];
    for k in given
        .keys()
        .filter(|k| !c.inputs.iter().any(|d| &d.name == *k))
    {
        out.push(
            Reason::new("command.input_unknown")
                .with("command", command)
                .with("input", k.as_str()),
        );
    }
    let mut typed = Record::new();
    let mut mistyped = BTreeSet::new();
    for d in &c.inputs {
        if let Some(v) = given.get(&d.name) {
            match coerce(d, v) {
                Ok(Value::Null) => {}
                Ok(v) => {
                    typed.insert(d.name.clone(), v);
                }
                Err(KernelError::Invalid(r)) => {
                    mistyped.insert(d.name.as_str());
                    out.push(r);
                }
                Err(e) => out.push(Reason::new("field.wrong_type").with("detail", e.to_string())),
            }
        }
    }
    let env = Env::default().with("inputs", inputs_cel(c, &typed));
    for d in &c.inputs {
        let required = d.required || d.required_when.as_deref().is_some_and(|w| env.may_hold(w));
        if required && blank(typed.get(&d.name)) && !mistyped.contains(d.name.as_str()) {
            out.push(
                Reason::new("command.input_required")
                    .with("command", command)
                    .with("input", d.name.as_str()),
            );
        }
    }
    for d in &c.inputs {
        let Some(v) = typed.get(&d.name) else {
            continue;
        };
        let field = d.name.as_str();
        match v {
            Value::Text(s) => {
                if !d.options.is_empty() && !d.options.contains(s) {
                    out.push(
                        Reason::new("field.not_an_option")
                            .with("field", field)
                            .with("options", d.options.clone()),
                    );
                    continue;
                }
                let len = s.chars().count() as i64;
                if let Some(min) = d.min.filter(|m| len < *m) {
                    out.push(
                        Reason::new("field.too_short")
                            .with("field", field)
                            .with("min", min),
                    );
                } else if let Some(max) = d.max.filter(|m| len > *m) {
                    out.push(
                        Reason::new("field.too_long")
                            .with("field", field)
                            .with("max", max),
                    );
                } else if let Some(f) = d.format.filter(|f| !format_ok(*f, s)) {
                    out.push(
                        Reason::new("field.bad_format")
                            .with("field", field)
                            .with("format", f.as_str()),
                    );
                }
            }
            Value::Int(i) => {
                if let Some(min) = d.min.filter(|m| i < m) {
                    out.push(
                        Reason::new("field.below_min")
                            .with("field", field)
                            .with("min", min),
                    );
                } else if let Some(max) = d.max.filter(|m| i > m) {
                    out.push(
                        Reason::new("field.above_max")
                            .with("field", field)
                            .with("max", max),
                    );
                }
            }
            _ => {}
        }
    }
    (typed, out)
}

/// The list of a `choices` input for the `by` value `v` (G66): the key's value targeted by that value (the pack's
/// list for it), narrowed by the tenant's own value when it has one, within the input's `options` and in their
/// order. No value (or one outside the vocabulary) has no list.
pub(crate) async fn choice_list(
    k: &crate::Kernel,
    tx: &TenantTx,
    tenant: kernel_api::TenantId,
    d: &InputDecl,
    ch: &ChoicesDecl,
    v: Option<&str>,
) -> Result<Vec<String>, KernelError> {
    let (Some(v), Some(dim)) = (v, ch.dim()) else {
        return Ok(vec![]);
    };
    let mut t = Targets::default();
    t.set(dim, v);
    let strings = |j: &serde_json::Value| -> Vec<String> {
        j.as_array()
            .into_iter()
            .flatten()
            .filter_map(|x| x.as_str().map(str::to_string))
            .collect()
    };
    let base = match k.base_setting_for(&ch.setting, &t) {
        Ok(j) => strings(&j),
        Err(KernelError::Invalid(_)) => return Ok(vec![]),
        Err(e) => return Err(e),
    };
    let tenant_list = k
        .tenant_value(tx, tenant, &ch.setting)
        .await?
        .map(|(_, j)| strings(&j));
    Ok(d.options
        .iter()
        .filter(|o| base.contains(o) && tenant_list.as_ref().is_none_or(|l| l.contains(o)))
        .cloned()
        .collect())
}

/// The choices of each input with `choices` for the record `cur` (before the command).
pub(crate) async fn choices_for(
    k: &crate::Kernel,
    tx: &TenantTx,
    tenant: kernel_api::TenantId,
    c: &CommandDecl,
    cur: &Record,
) -> Result<Vec<(String, Vec<String>)>, KernelError> {
    let mut out = vec![];
    for d in &c.inputs {
        let Some(ch) = &d.choices else { continue };
        let v = match cur.get(&ch.by) {
            Some(Value::Text(v)) => Some(v.as_str()),
            _ => None,
        };
        out.push((d.name.clone(), choice_list(k, tx, tenant, d, ch, v).await?));
    }
    Ok(out)
}

impl crate::Kernel {
    /// The list of a `choices` input for each value of its `by` field, as the caller's tenant holds them: what the
    /// entity metadata serves, so a form offers the record's list. The command checks the same list when it runs.
    pub async fn choice_lists(
        &self,
        ctx: &kernel_api::RequestCtx,
        d: &InputDecl,
        values: &[String],
    ) -> kernel_api::PortResult<std::collections::BTreeMap<String, Vec<String>>> {
        let Some(ch) = &d.choices else {
            return Ok(Default::default());
        };
        let tx = self.begin(ctx.tenant, false).await?;
        let mut out = std::collections::BTreeMap::new();
        let mut r = Ok(());
        for v in values {
            match choice_list(self, &tx, ctx.tenant, d, ch, Some(v)).await {
                Ok(l) => {
                    out.insert(v.clone(), l);
                }
                Err(e) => {
                    r = Err(e);
                    break;
                }
            }
        }
        let _ = tx.commit().await;
        r?;
        Ok(out)
    }
}

/// A given value outside its input's choices for this record: `field.not_an_option` with the record's list (the
/// same answer as a value outside `options`), every input at once.
pub(crate) fn check_choices(
    choices: &[(String, Vec<String>)],
    typed: &Record,
) -> Result<(), KernelError> {
    let bad = choices
        .iter()
        .filter_map(|(name, list)| match typed.get(name) {
            Some(Value::Text(v)) if !list.contains(v) => Some(
                Reason::new("field.not_an_option")
                    .with("field", name.as_str())
                    .with("options", list.clone()),
            ),
            _ => None,
        });
    match Reason::gather(bad) {
        Some(r) => Err(KernelError::Invalid(r)),
        None => Ok(()),
    }
}

/// `inputs`: every declared input, null when not given. A blank text is not given, as for a required input.
pub(crate) fn inputs_cel(c: &CommandDecl, typed: &Record) -> Cel {
    let given = |d: &str| typed.get(d).filter(|v| !blank(Some(*v)));
    let m: HashMap<String, Cel> = c
        .inputs
        .iter()
        .map(|d| (d.name.clone(), given(&d.name).map_or(Cel::Null, cel_of)))
        .collect();
    m.into()
}

/// Every guard that does not hold refuses the command (409, each with its declared code, all in one answer).
pub(crate) fn check_guards(command: &str, c: &CommandDecl, env: &Env) -> Result<(), KernelError> {
    let failed = c
        .guards
        .iter()
        .filter(|g| !env.guard_holds(&g.require))
        .map(|g| Reason::new(&g.refused).with("command", command));
    match Reason::gather(failed) {
        Some(r) => Err(KernelError::Refused(r)),
        None => Ok(()),
    }
}

/// Has the command's pause (`not_again`) passed on `row` at `now`? `offsets` holds its setting, in minutes; without a
/// readable one, a record it ran on is never due again.
pub(crate) fn rested(c: &CommandDecl, row: &Record, offsets: &Offsets, now: DateTime<Utc>) -> bool {
    let Some(p) = &c.not_again else { return true };
    let Some(Value::Time(ran)) = row.get(&p.since) else {
        return true;
    };
    offsets
        .get(&p.within_key)
        .and_then(|v| chrono::TimeDelta::try_minutes(*v))
        .and_then(|pause| ran.checked_add_signed(pause))
        .is_some_and(|due| now >= due)
}

/// Whether `v` holds a value for `requires`: not null, not an empty (or blank) text, not an empty list or object.
pub(crate) fn present(v: Option<&Value>) -> bool {
    match v {
        None | Some(Value::Null) => false,
        Some(Value::Text(s)) => !s.trim().is_empty(),
        Some(Value::Json(j)) => match j {
            serde_json::Value::Null => false,
            serde_json::Value::Array(a) => !a.is_empty(),
            serde_json::Value::Object(o) => !o.is_empty(),
            serde_json::Value::String(s) => !s.trim().is_empty(),
            _ => true,
        },
        Some(_) => true,
    }
}

/// Whether `rec` holds one of `listed` in `field` (`None`: no value, an empty list included). A value that is no text
/// matches no listed text.
fn holds_one_of(rec: &Record, field: &str, listed: &[Option<String>]) -> bool {
    let v = match rec.get(field) {
        None | Some(Value::Null) => None,
        Some(Value::Text(s)) => Some(s.as_str()),
        v if !present(v) => None,
        Some(_) => return false,
    };
    listed.iter().any(|l| l.as_deref() == v)
}

/// What each `fields_key` and `roles_key` of a command lists for the caller's tenant.
pub(crate) type Asked = std::collections::BTreeMap<String, Vec<String>>;

/// Adds to `asked` the lists command `c` names that it does not hold yet (a page of rows reads each once).
pub(crate) async fn ask_fields(
    k: &crate::Kernel,
    tx: &TenantTx,
    tenant: kernel_api::TenantId,
    c: &CommandDecl,
    asked: &mut Asked,
) -> Result<(), KernelError> {
    let forms = c.requires_when.iter().filter_map(|w| w.fields_key.as_ref());
    for key in forms.chain(&c.roles_key) {
        if asked.contains_key(key) {
            continue;
        }
        let v = k.setting_in_str(tx, tenant, key).await?;
        let list = serde_json::from_value(v)
            .map_err(|e| KernelError::Config(format!("{key}: not a list: {e}")))?;
        asked.insert(key.clone(), list);
    }
    Ok(())
}

impl crate::Kernel {
    /// `edit`, the caller's right to edit a record of `t`, held to the roles command `c` lists (`roles_key`, read into
    /// `asked`): what a listed role of theirs reaches itself. One they hold at another site opens nothing here, and
    /// without a listed role nothing is left. A command without a list keeps `edit`.
    pub(crate) fn edit_by_listed(
        &self,
        s: &crate::Session,
        ctx: &RequestCtx,
        t: &Table,
        c: &CommandDecl,
        asked: &Asked,
        edit: Residual,
    ) -> Result<Residual, KernelError> {
        let Some(key) = &c.roles_key else {
            return Ok(edit);
        };
        let listed = asked.get(key).map_or(&[][..], Vec::as_slice);
        if !listed.iter().any(|r| s.principal.roles.contains(r)) {
            return Ok(Residual::Never);
        }
        let theirs = self.residual_as(s, ctx, t, Some(listed), "edit")?;
        Ok(crate::access::both(edit, theirs))
    }
}

/// The conditions of a command's `requires_when` entries (`only_if`).
pub(crate) fn only_ifs(c: &CommandDecl) -> impl Iterator<Item = &str> {
    c.requires_when.iter().filter_map(|w| w.only_if.as_deref())
}

/// The fields command `c` requires of `rec`: its `requires`, then the fields of each `requires_when` entry whose
/// `when` fields all hold one of their listed values and whose `only_if` may hold in `env`, narrowed to what the
/// entry's setting asks for (`asked`). Without an `env`, the entries that need none.
pub(crate) fn required<'a>(
    c: &'a CommandDecl,
    asked: &Asked,
    rec: &Record,
    env: Option<&Env>,
) -> Vec<&'a str> {
    let mut out: Vec<&str> = c.requires.iter().map(String::as_str).collect();
    for w in &c.requires_when {
        let only = match &w.only_if {
            Some(src) => env.is_some_and(|e| e.may_hold(src)),
            None => true,
        };
        if only && w.when_in.iter().all(|(f, l)| holds_one_of(rec, f, l)) {
            out.extend(
                w.fields
                    .iter()
                    .map(String::as_str)
                    .filter(|f| !out.contains(f))
                    .filter(|f| match &w.fields_key {
                        Some(k) => asked.get(k).is_some_and(|l| l.iter().any(|x| x == f)),
                        None => true,
                    })
                    .collect::<Vec<_>>(),
            );
        }
    }
    out.retain(|f| !c.given_by.get(*f).is_some_and(|o| present(rec.get(o))));
    out
}

/// The fields a command requires (`required`) that `rec` (the record with the caller's fields) leaves empty: one
/// `command.field_required` per field, in one answer.
pub(crate) fn check_requires(
    command: &str,
    c: &CommandDecl,
    asked: &Asked,
    rec: &Record,
    env: &Env,
) -> Result<(), KernelError> {
    let missing = required(c, asked, rec, Some(env))
        .into_iter()
        .filter(|f| !present(rec.get(*f)))
        .map(|f| {
            Reason::new("command.field_required")
                .with("command", command)
                .with("field", f)
        });
    match Reason::gather(missing) {
        Some(r) => Err(KernelError::Refused(r)),
        None => Ok(()),
    }
}

/// The values of a command's `set` fields, typed by their columns.
pub(crate) fn set_fields(t: &Table, c: &CommandDecl, env: &Env) -> Result<Record, KernelError> {
    let mut out = Record::new();
    for (field, src) in &c.set {
        let col = t
            .column(field)
            .ok_or_else(|| KernelError::Config(format!("set: no column {field}")))?;
        let v = env
            .eval(src)
            .map_err(|e| KernelError::Config(format!("set {field}: {e}")))?;
        let bad = || KernelError::Config(format!("set {field}: {v:?} does not fit {:?}", col.ty));
        let value = match (col.ty, &v) {
            (_, Cel::Null) => Value::Null,
            (SqlType::Bool, Cel::Bool(b)) => Value::Bool(*b),
            (SqlType::Int8, Cel::Int(i)) => Value::Int(*i),
            (SqlType::Text, Cel::String(s)) => Value::Text(s.to_string()),
            (SqlType::Uuid, Cel::String(s)) => Value::Uuid(Uuid::parse_str(s).map_err(|_| bad())?),
            (SqlType::Date, Cel::String(s)) => {
                Value::Date(NaiveDate::parse_from_str(s, "%Y-%m-%d").map_err(|_| bad())?)
            }
            (SqlType::Timestamptz, Cel::Timestamp(ts)) => Value::Time(ts.with_timezone(&Utc)),
            (SqlType::Jsonb, other) => Value::Json(cel_json(other)),
            _ => return Err(bad()),
        };
        out.insert(field.clone(), value);
    }
    Ok(out)
}

/// Fields of `fields` whose value differs from `cur`.
pub(crate) fn changed<'a>(cur: &Record, fields: &'a Record) -> BTreeSet<&'a str> {
    fields
        .iter()
        .filter(|(k, v)| cur.get(k.as_str()) != Some(*v))
        .map(|(k, _)| k.as_str())
        .collect()
}

/// The changed fields whose new value is later than the stored one (both set, same type: a date, a timestamp or an
/// int), which a lock with `later` lets through.
pub(crate) fn later<'a>(cur: &Record, fields: &'a Record) -> BTreeSet<&'a str> {
    fields
        .iter()
        .filter(|(k, v)| match (cur.get(k.as_str()), v) {
            (Some(Value::Date(a)), Value::Date(b)) => b > a,
            (Some(Value::Time(a)), Value::Time(b)) => b > a,
            (Some(Value::Int(a)), Value::Int(b)) => b > a,
            _ => false,
        })
        .map(|(k, _)| k.as_str())
        .collect()
}

/// A lock that covers a changed field and may hold refuses the write (409), for every such field; a `later` lock
/// lets through the fields in `later` (moved later).
pub(crate) fn check_locks<'a>(
    locks: impl IntoIterator<Item = &'a LockDecl>,
    changed: &BTreeSet<&str>,
    later: &BTreeSet<&str>,
    env: &Env,
) -> Result<(), KernelError> {
    let mut out = vec![];
    for l in locks {
        let covered = |f: &&str| !(l.later && later.contains(f));
        let hit: Vec<&str> = if l.fields.is_empty() {
            changed.iter().copied().filter(covered).collect()
        } else {
            l.fields
                .iter()
                .map(String::as_str)
                .filter(|f| changed.contains(f))
                .filter(covered)
                .collect()
        };
        if !hit.is_empty() && env.may_hold(&l.when) {
            let code = l.refused.as_deref().unwrap_or(manifest::LOCKED);
            out.extend(hit.into_iter().map(|f| Reason::new(code).with("field", f)));
        }
    }
    // Every locked field the write changes, each with its lock's code (one answer, planning step 5).
    match Reason::gather(out) {
        Some(r) => Err(KernelError::Refused(r)),
        None => Ok(()),
    }
}

/// The settings' values, in minutes: of the instants guards name, by instant, and of a command's pause, by its key.
pub(crate) type Offsets = BTreeMap<String, i64>;

/// Relations the given expressions read (`related.<name>`).
pub(crate) fn relations_read<'a>(srcs: impl Iterator<Item = &'a str>) -> BTreeSet<String> {
    srcs.flat_map(|s| manifest::cel::selected(s, "related"))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use kernel_api::{ActorId, TenantId};

    /// A pause (`not_again`) is over from the very instant its minutes have passed; when they cannot be read, a record
    /// the command ran on is not due again, and one it never ran on is free.
    #[test]
    fn a_pause_ends_at_its_minute_and_never_without_a_setting() {
        let c: CommandDecl = serde_yaml_ng::from_str(
            "label: x\nfrom: [draft]\nto: draft\nby: [user]\nnot_again: { since: at, within_key: k, refused: r }\n",
        )
        .unwrap();
        let ran: DateTime<Utc> = "2026-11-04T17:00:00Z".parse().unwrap();
        let row = Record::from([("at".to_string(), Value::Time(ran))]);
        let after = |s: i64| ran + chrono::TimeDelta::seconds(s);
        let hour = Offsets::from([("k".to_string(), 60)]);
        assert!(!rested(&c, &row, &hour, after(3599)), "TOO SOON");
        assert!(rested(&c, &row, &hour, after(3600)), "DUE AT ITS MINUTE");
        assert!(
            !rested(&c, &row, &Offsets::new(), after(1 << 30)),
            "NO SETTING"
        );
        assert!(rested(&c, &Record::new(), &hour, ran), "NEVER RAN");
    }

    /// `requires_when` (G67): the fields a command requires by the record's declared values, on top of `requires`;
    /// `null` lists no value; a value of another type matches no listed text.
    #[test]
    fn required_follows_the_declared_values() {
        let c: CommandDecl = serde_yaml_ng::from_str(
            "label: x\nfrom: [draft]\nto: done\nby: [user]\nrequires: [a]\nrequires_when:\n  - { when: { mode: [in_person] }, fields: [b, c] }\n  - { when: { mode: [remote, null], kind: [tutorial] }, fields: [d] }\n",
        )
        .unwrap();
        let rec = |mode: Option<Value>, kind: &str| {
            let mut r = Record::from([("kind".to_string(), Value::Text(kind.into()))]);
            if let Some(m) = mode {
                r.insert("mode".into(), m);
            }
            r
        };
        let text = |s: &str| Some(Value::Text(s.into()));
        assert_eq!(
            required(&c, &Asked::new(), &rec(text("remote"), "meeting"), None),
            ["a"],
            "REQUIRES WHEN ALL: every `when` field must match"
        );
        assert_eq!(
            required(&c, &Asked::new(), &rec(text("in_person"), "tutorial"), None),
            ["a", "b", "c"],
            "REQUIRES WHEN: a matching entry adds its fields"
        );
        assert_eq!(
            required(&c, &Asked::new(), &rec(text("remote"), "tutorial"), None),
            ["a", "d"]
        );
        assert_eq!(
            required(&c, &Asked::new(), &rec(Some(Value::Null), "tutorial"), None),
            ["a", "d"],
            "REQUIRES WHEN NULL: a null value matches a listed null"
        );
        assert_eq!(
            required(&c, &Asked::new(), &rec(None, "tutorial"), None),
            ["a", "d"],
            "an absent field is no value"
        );
        assert_eq!(
            required(
                &c,
                &Asked::new(),
                &rec(Some(Value::Int(1)), "tutorial"),
                None
            ),
            ["a"]
        );
    }

    /// `given_by`: the other field answers for a required one while it holds a value; an empty list holds none.
    #[test]
    fn a_required_field_may_be_given_by_another() {
        let c: CommandDecl = serde_yaml_ng::from_str(
            "label: x\nfrom: [draft]\nto: done\nby: [user]\nrequires: [a, b]\ngiven_by: { a: a_ids }\n",
        )
        .unwrap();
        let with = |v: serde_json::Value| Record::from([("a_ids".to_string(), Value::Json(v))]);
        let left = |r: &Record| required(&c, &Asked::new(), r, None).join(" ");
        assert_eq!(left(&with(serde_json::json!(["x"]))), "b", "GIVEN BY");
        assert_eq!(left(&with(serde_json::json!([]))), "a b", "an empty list");
        assert_eq!(left(&Record::new()), "a b");
    }

    /// An entry's `only_if`: it asks while its condition holds, and also when that cannot be told.
    #[test]
    fn an_entry_asks_in_its_state_or_when_it_cannot_be_told() {
        let c: CommandDecl = serde_yaml_ng::from_str(
            "label: x\nfrom: [draft]\nto: done\nby: [user]\nrequires_when:\n  - { when: { kind: [k] }, fields: [a] }\n  - { when: { kind: [k] }, fields: [b], only_if: \"related.o.status != 'absent'\" }\n",
        )
        .unwrap();
        let rec = Record::from([("kind".to_string(), Value::Text("k".into()))]);
        let env = |o: serde_json::Value| {
            Env::default().with(
                "related",
                cel_of(&Value::Json(serde_json::json!({ "o": o }))),
            )
        };
        let asked = |env: Option<&Env>| required(&c, &Asked::new(), &rec, env);
        let state = |s: &str| env(serde_json::json!({ "status": s }));
        assert_eq!(asked(Some(&state("done"))), ["a", "b"]);
        assert_eq!(asked(Some(&state("absent"))), ["a"], "ONLY IF");
        let none = env(serde_json::Value::Null);
        assert_eq!(asked(Some(&none)), ["a", "b"], "CANNOT TELL: it asks");
        assert_eq!(asked(None), ["a"], "what needs no condition");
    }

    fn cancel() -> CommandDecl {
        manifest::tutoring()
            .blueprint("occurrence")
            .unwrap()
            .commands["cancel"]
            .clone()
    }

    fn text(s: &str) -> Value {
        Value::Json(serde_json::Value::String(s.into()))
    }

    fn code(e: KernelError) -> (String, serde_json::Value) {
        match e {
            KernelError::Invalid(r) | KernelError::Refused(r) => {
                (r.code.clone(), serde_json::json!(r.params))
            }
            other => panic!("{other:?}"),
        }
    }

    #[test]
    fn inputs_unknown_missing_conditional_and_invalid() {
        let c = cancel();
        let ok = |r: Record| check_inputs("cancel", &c, &r);
        let typed = ok(Record::from([("reason".into(), text("site_closed"))])).unwrap();
        assert_eq!(typed["reason"], Value::Text("site_closed".into()));
        let (k, p) = code(ok(Record::from([("why".into(), text("x"))])).unwrap_err());
        assert_eq!(
            (k.as_str(), &p["input"]),
            ("command.input_unknown", &serde_json::json!("why"))
        );
        let (k, p) = code(ok(Record::new()).unwrap_err());
        assert_eq!(
            (k.as_str(), &p["input"]),
            ("command.input_required", &serde_json::json!("reason"))
        );
        // The detail is required for "other" only; blank text counts as missing.
        let (k, p) = code(ok(Record::from([("reason".into(), text("other"))])).unwrap_err());
        assert_eq!(
            (k.as_str(), &p["input"]),
            ("command.input_required", &serde_json::json!("detail"))
        );
        let blank = Record::from([
            ("reason".into(), text("other")),
            ("detail".into(), text("  ")),
        ]);
        assert_eq!(code(ok(blank).unwrap_err()).0, "command.input_required");
        let full = Record::from([
            ("reason".into(), text("other")),
            ("detail".into(), text("flood")),
        ]);
        assert!(ok(full).is_ok());
        let (k, _) = code(ok(Record::from([("reason".into(), text("weather"))])).unwrap_err());
        assert_eq!(k, "field.not_an_option");
        let long = Record::from([
            ("reason".into(), text("other")),
            ("detail".into(), text(&"x".repeat(501))),
        ]);
        let (k, p) = code(ok(long).unwrap_err());
        assert_eq!(
            (k.as_str(), &p["max"]),
            ("field.too_long", &serde_json::json!(500))
        );
        let (k, _) = code(
            ok(Record::from([(
                "reason".into(),
                Value::Json(serde_json::json!(3)),
            )]))
            .unwrap_err(),
        );
        assert_eq!(k, "field.wrong_type");
    }

    #[test]
    fn input_types_rules_and_formats() {
        let c: CommandDecl = serde_yaml_ng::from_str(
            "label: x\nfrom: [a]\nto: b\nby: [user]\ninputs:\n\
             - { name: n, type: int, min: 1, max: 3, label: x }\n\
             - { name: at, type: timestamp, label: x }\n\
             - { name: mail, type: text, format: email, min: 3, label: x }\n\
             - { name: tel, type: text, format: phone, label: x }\n",
        )
        .unwrap();
        let one = |k: &str, v: Value| check_inputs("c", &c, &Record::from([(k.to_string(), v)]));
        let j = |v: serde_json::Value| Value::Json(v);
        assert_eq!(
            code(one("n", j(serde_json::json!(0))).unwrap_err()).0,
            "field.below_min"
        );
        assert_eq!(
            code(one("n", j(serde_json::json!(4))).unwrap_err()).0,
            "field.above_max"
        );
        assert!(one("n", j(serde_json::json!(2))).is_ok());
        assert!(one("at", text("2026-11-26T10:00:00Z")).is_ok());
        assert_eq!(
            code(one("at", text("tomorrow")).unwrap_err()).0,
            "field.wrong_type"
        );
        assert!(one("mail", text("a@b.example")).is_ok());
        for bad in ["a@b", "ab.example", "a b@c.example", "@b.example"] {
            assert_eq!(
                code(one("mail", text(bad)).unwrap_err()).0,
                "field.bad_format",
                "{bad}"
            );
        }
        assert!(one("tel", text("+33612345678")).is_ok());
        assert_eq!(
            code(one("tel", text("0612345678")).unwrap_err()).0,
            "field.bad_format"
        );
    }

    #[test]
    fn guards_locks_and_set_fail_closed() {
        let m = manifest::tutoring();
        let cat = crate::Catalog::from_manifest(m);
        let t = cat.table("occurrences").unwrap();
        let c = cancel();
        let start = DateTime::from_timestamp(1_800_000_000, 0).unwrap();
        let cur = Record::from([
            ("starts_at".into(), Value::Time(start)),
            (
                "ends_at".into(),
                Value::Time(start + chrono::TimeDelta::hours(1)),
            ),
            ("status".into(), Value::Text("in_progress".into())),
        ]);
        let ctx = RequestCtx::user(TenantId(Uuid::nil()), ActorId(Uuid::nil()));
        let env = |now| Env::new(t, &cur, &ctx, now).with("inputs", inputs_cel(&c, &Record::new()));
        let hour = chrono::TimeDelta::hours(1);
        assert!(check_guards("cancel", &c, &env(start - hour)).is_ok());
        let (k, _) = code(check_guards("cancel", &c, &env(start)).unwrap_err());
        assert_eq!(k, "occurrence.already_started");
        let (k, _) = code(check_guards("cancel", &c, &env(start + hour)).unwrap_err());
        assert_eq!(k, "occurrence.already_ended");
        assert_eq!(
            set_fields(t, &c, &env(start)).unwrap(),
            Record::from([
                ("overridden".into(), Value::Bool(true)),
                ("cancel_counted_at".into(), Value::Time(start)),
                ("cancel_reason_id".into(), Value::Null),
                ("cancel_explained".into(), Value::Null),
            ])
        );
        // A guard that errors (a null read) does not hold; a lock that errors is locked.
        let e = env(start);
        assert!(!e.holds("record.substitute_id.size() > 0"));
        assert!(e.may_hold("record.substitute_id.size() > 0"));
        let lock: LockDecl = serde_yaml_ng::from_str(
            "{ fields: [title], when: \"record.status == 'in_progress'\" }",
        )
        .unwrap();
        let title = BTreeSet::from(["title"]);
        let (k, p) = code(
            check_locks(std::slice::from_ref(&lock), &title, &BTreeSet::new(), &e).unwrap_err(),
        );
        assert_eq!(
            (k.as_str(), &p["field"]),
            ("field.locked", &serde_json::json!("title"))
        );
        assert!(check_locks(&[lock], &BTreeSet::from(["data"]), &BTreeSet::new(), &e).is_ok());
    }

    #[test]
    fn related_read_limit_stays_below_the_query_cap() {
        let cap = crate::Limits::declared().list.max;
        assert_eq!(crate::related_max(50, cap), Ok(50));
        assert_eq!(crate::related_max(cap - 1, cap), Ok(cap - 1));
        for bad in [cap, cap + 1, 0] {
            assert!(crate::related_max(bad, cap).is_err(), "{bad}");
        }
    }

    /// A guard that names an instant holds only when the instant has a value, whatever else it says: no date on the
    /// record, no usable setting or a date out of range each refuse the command.
    #[test]
    fn a_guard_on_an_instant_without_a_value_fails() {
        let cat = crate::Catalog::from_manifest(manifest::tutoring());
        let t = cat.table("occurrences").unwrap();
        let end = DateTime::from_timestamp(1_800_000_000, 0).unwrap();
        let ctx = RequestCtx::user(TenantId(Uuid::nil()), ActorId(Uuid::nil()));
        let holds = |ends_at: Value, offsets: &[(&str, i64)], now, guard: &str| {
            let cur = Record::from([("ends_at".into(), ends_at)]);
            let offsets = offsets.iter().map(|(k, v)| (k.to_string(), *v)).collect();
            Env::new(t, &cur, &ctx, now)
                .with_instants(t, &offsets, &cur)
                .guard_holds(guard)
        };
        let (window, by) = ("now <= instants.justify_until", chrono::TimeDelta::minutes);
        let set: &[(&str, i64)] = &[("justify_until", 60)];
        assert!(holds(Value::Time(end), set, end + by(60), window));
        assert!(!holds(Value::Time(end), set, end + by(61), window));
        for guard in [window, "true || now <= instants.justify_until"] {
            for (what, ends_at, offsets) in [
                ("no date", Value::Null, set),
                ("no setting", Value::Time(end), &[]),
                (
                    "a date out of range",
                    Value::Time(DateTime::<Utc>::MAX_UTC),
                    set,
                ),
            ] {
                assert!(
                    !holds(ends_at, offsets, end, guard),
                    "`{guard}` holds with {what}"
                );
            }
        }
    }

    #[test]
    fn relations_read_by_expressions() {
        let r = relations_read(
            [
                "related.report.status == 'x'",
                "related.parts.exists(p, p.x == related.y.z)",
                "now > record.a",
            ]
            .into_iter(),
        );
        assert_eq!(
            r,
            BTreeSet::from(["parts".into(), "report".into(), "y".into()])
        );
    }
}
