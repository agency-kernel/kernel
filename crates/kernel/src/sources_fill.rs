//! What a choice writes beside its id (ADR 035, decision 5): copies of the chosen record, taken once, when it is
//! chosen. A later change of that record leaves them alone.
use kernel_api::{Reason, Record, RequestCtx, Value};
use manifest::form_rules::FormRules;
use manifest::{Blueprint, DISPLAY, FillDecl, SourceDecl};

use crate::catalog::Table;
use crate::form_rules::Ruled;
use crate::records::invalid_all;
use crate::refs::label_of;
use crate::{Kernel, KernelError, Session, db, query};

/// The fields `s` fills that no caller writes.
pub(crate) fn locked(b: &Blueprint, s: &SourceDecl) -> Vec<String> {
    s.fill
        .iter()
        .flat_map(FillDecl::to)
        .filter(|to| !manifest::writable(b, to))
        .map(str::to_string)
        .collect()
}

/// The value of `f`, or the display, of the chosen record.
fn read(tt: &Table, target: &Record, f: &str) -> Value {
    label_of(tt, (f != DISPLAY).then_some(f), target)
}

/// What `d` writes, from the chosen record (none: the choice was cleared).
fn values(tt: &Table, d: &FillDecl, target: Option<&Record>) -> Vec<Value> {
    let Some(target) = target else {
        return d.to().iter().map(|_| Value::Null).collect();
    };
    if let FillDecl::Pick { pick, map, .. } = d
        && map.is_empty()
    {
        return vec![read(tt, target, pick)];
    }
    let text = |f: &str| match read(tt, target, f) {
        Value::Text(v) => Some(v),
        Value::Int(v) => Some(v.to_string()),
        _ => None,
    };
    let texts = d.texts(&text).into_iter();
    texts.map(|v| v.map_or(Value::Null, Value::Text)).collect()
}

/// The form's refusal with those of values sent for a followed field (ADR 046): every 422 at once, otherwise every 409.
fn also_refused(form: Option<KernelError>, more: Vec<Reason>) -> Option<KernelError> {
    let mut all = match form {
        None => vec![],
        Some(KernelError::Refused(r)) => r.each(),
        other => return other,
    };
    for r in more {
        if !all.contains(&r) {
            all.push(r);
        }
    }
    Reason::gather(all).map(KernelError::Refused)
}

impl Kernel {
    /// What each choice brings is part of the write (ADR 035): the form rules (ADR 033, `form_rules` for the other
    /// arguments and the refusal handed back) judge the write with its copies. A choice they clear counts as cleared
    /// from the start: the copies are taken again without it, and the rules asked again, so none of what it brought
    /// is kept or meets a `required`. Every round clears one choice more, so it ends.
    pub(crate) async fn fill_and_rule(
        &self,
        s: &Session,
        ctx: &RequestCtx,
        (t, rules): (&Table, &FormRules),
        before: Option<&Record>,
        given: &Record,
        fields: &mut Record,
    ) -> Result<Ruled, KernelError> {
        loop {
            let mut w = fields.clone();
            let filled = self.fill(s, ctx, t, before, &w).await?;
            let bad = query::field_refusals(t, &filled, false);
            w.extend(filled);
            let taken = self.follow(s, ctx, t, before, given, &w).await?;
            w.extend(taken.fields);
            let asked = w.clone();
            let mut form = self
                .form_rules(s, ctx, (t, rules), before, given, &mut w)
                .await?;
            // A rule that empties what decides who follows: the copies are taken again without it.
            let mut undone = crate::follows::decided_by(t);
            undone.retain(|f| w.get(f) != asked.get(f));
            if !undone.is_empty() {
                fields.extend(
                    undone
                        .iter()
                        .filter_map(|f| Some((f.clone(), w.get(f)?.clone()))),
                );
                continue;
            }
            let null = |r: &Record, f: &str| r.get(f) == Some(&Value::Null);
            let sources = t.sources.iter().filter(|(_, src)| !src.fill.is_empty());
            let hidden: Vec<&str> = (sources.map(|(f, _)| *f))
                .filter(|f| null(&w, f) && !null(fields, f))
                .collect();
            if hidden.is_empty() {
                invalid_all(bad)?;
                *fields = w;
                form.refused = also_refused(form.refused, taken.refused);
                return Ok(form);
            }
            fields.extend(hidden.iter().map(|f| (f.to_string(), Value::Null)));
        }
    }

    /// What each choice this write changes copies from its target (`before`: the row as it is, none for
    /// a create). A locked field always takes the copy, cleared with the choice; one the caller may write takes it only
    /// when the write leaves it out, and keeps its value when the choice is cleared. The target is read as the writer
    /// sees it: a choice copied from a parent (`create.copy`) that they may not see is refused like one they send.
    async fn fill(
        &self,
        s: &Session,
        ctx: &RequestCtx,
        t: &Table,
        before: Option<&Record>,
        fields: &Record,
    ) -> Result<Record, KernelError> {
        let mut filled = Record::new();
        for (f, src) in t.sources.iter().filter(|(_, src)| !src.fill.is_empty()) {
            let Some(chosen) = fields.get(*f) else {
                continue;
            };
            if before.is_some_and(|b| b.get(*f) == Some(chosen)) {
                continue;
            }
            let tt = self.exposed(src.target)?;
            let target = match chosen {
                Value::Uuid(id) => {
                    let view = self.residual(s, ctx, tt, "view")?;
                    let q = query::select_by_id(tt, ctx.tenant, *id, &view)?;
                    // Held as the write lands: the copy is the target as it is then.
                    let q = if s.write { query::for_share(q) } else { q };
                    let rows = s.tx.query(&q).await?;
                    let unseen = || Reason::new("field.ref_not_found").with("field", *f);
                    let row = rows.first().ok_or_else(|| KernelError::Invalid(unseen()))?;
                    Some(db::decode(tt, row)?)
                }
                _ => None,
            };
            for d in &src.fill {
                for (to, v) in d.to().into_iter().zip(values(tt, d, target.as_ref())) {
                    let locked = src.locked.iter().any(|x| x == to);
                    if locked || (target.is_some() && !fields.contains_key(to)) {
                        filled.insert(to.to_string(), v);
                    }
                }
            }
        }
        Ok(filled)
    }
}
