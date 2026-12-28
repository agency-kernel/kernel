//! Names kept short (blueprint `shorten`): a text field of some records stored to a few letters, as the tenant's
//! settings say. Nothing here names an entity, a field, a mode or a number.
//!
//! - **One place.** [`Kernel::insert_record`] and [`Kernel::apply`] are the only writers of a blueprint row
//!   (`integrity::RecordWrite`), and both cut the field first: create, edit, self edit, import, preview, module and
//!   flow alike. An import's items are cut once more when they are stored on their job row.
//! - **Who.** A record matching `when` whose `by` values are all listed by the `values` setting. One that holds a
//!   listed value and another one follows the `mixed` setting. With no value in `by` a write of the field, `by` or a
//!   `when` field is refused: nothing says whether the text may be kept whole.
//! - **Only a new text.** A write that leaves the stored text as it is changes nothing, so turning the setting on
//!   shortens no stored name, added letters stay, and a changed mode acts on the next text written. A full text is
//!   never rebuilt from a short one.
//! - **Same name.** While the short text and the `with` fields equal those of another record the writer sees, one
//!   more letter is kept if the writer sends it. A record they cannot see never lends a letter: that would tell
//!   them it exists.
use std::borrow::Cow;
use std::collections::BTreeMap;

use kernel_api::{ListQuery, Op, PortResult, Reason, Record, RequestCtx, TenantId, Value};

use crate::access::Residual;
use crate::catalog::{Shorten, Table};
use crate::db::tx::TenantTx;
use crate::{Kernel, KernelError, Session, db, query};

/// The tenant's settings for one shortened field, the rule being on.
struct Policy {
    values: Vec<String>,
    letters: usize,
    /// A record that holds a listed value and another one is shortened too.
    mixed: bool,
}

/// What the rule says of one record.
#[derive(Debug, PartialEq, Eq)]
enum Verdict {
    Full,
    Short,
    /// No value in `by`.
    Undecided,
}

/// A text as a typed write holds it, or as an import's item does (raw JSON).
fn text<'a>(r: &'a Record, f: &str) -> Option<&'a str> {
    match r.get(f) {
        Some(Value::Text(s)) => Some(s),
        Some(Value::Json(j)) => j.as_str(),
        _ => None,
    }
}

/// The values of `by`: one text or a list of them.
fn held(sh: &Shorten, r: &Record) -> Vec<String> {
    if let Some(v) = text(r, sh.by) {
        return vec![v.to_string()];
    }
    match r.get(sh.by) {
        Some(Value::Json(j)) => j
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(|x| x.as_str().map(str::to_string))
            .collect(),
        None => sh.by_default.iter().cloned().collect(),
        Some(_) => vec![],
    }
}

fn applies(sh: &Shorten, r: &Record) -> bool {
    sh.when.iter().all(|(f, v)| text(r, f) == Some(v.as_str()))
}

fn verdict(p: &Policy, held: &[String]) -> Verdict {
    let listed = held.iter().filter(|v| p.values.contains(v)).count();
    match (held.len(), listed) {
        (0, _) => Verdict::Undecided,
        (_, 0) => Verdict::Full,
        (n, l) if n == l || p.mixed => Verdict::Short,
        _ => Verdict::Full,
    }
}

fn letters(s: &str) -> usize {
    s.chars().filter(|c| c.is_alphanumeric()).count()
}

/// `s` up to its `n`th letter, with the accents written after that letter as characters of their own. Marks and
/// spaces between letters stay and do not count (`O'B`, `D A`).
fn first_letters(s: &str, n: usize) -> &str {
    let mut seen = 0;
    for (i, c) in s.char_indices() {
        let accent = ('\u{300}'..='\u{36f}').contains(&c);
        if seen == n && !accent {
            return &s[..i];
        }
        if c.is_alphanumeric() {
            seen += 1;
        }
    }
    s
}

impl Kernel {
    /// The tenant's settings of `sh`, read in the write's transaction; `None` while no value shortens.
    async fn shorten_policy(
        &self,
        tx: &TenantTx,
        tenant: TenantId,
        sh: &Shorten,
    ) -> Result<Option<Policy>, KernelError> {
        let values: Vec<String> = self
            .setting_in_str(tx, tenant, &sh.values)
            .await?
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(|v| v.as_str().map(str::to_string))
            .collect();
        if values.is_empty() {
            return Ok(None);
        }
        let letters = self
            .setting_in_str(tx, tenant, &sh.letters)
            .await?
            .as_u64()
            .and_then(|n| usize::try_from(n).ok())
            .ok_or_else(|| KernelError::Config(format!("{}: not a count", sh.letters)))?;
        let mixed = match &sh.mixed {
            Some(k) => {
                self.setting_in_str(tx, tenant, k).await?.as_str() == Some(manifest::MIXED[1])
            }
            None => false,
        };
        Ok(Some(Policy {
            values,
            letters,
            mixed,
        }))
    }

    /// `fields` as they are stored: a new text of a shortened field cut to what the tenant keeps. `cur`: the row an
    /// update changes (`None`: a create).
    pub(crate) async fn shortened<'a>(
        &self,
        s: &Session,
        ctx: &RequestCtx,
        t: &Table,
        cur: Option<&Record>,
        fields: &'a Record,
    ) -> Result<Cow<'a, Record>, KernelError> {
        let mut out = Cow::Borrowed(fields);
        for sh in &t.shorten {
            let set = |f: &str| match cur {
                None => true,
                Some(c) => fields.get(f).is_some_and(|v| c.get(f) != Some(v)),
            };
            if !set(sh.field) && !set(sh.by) && !sh.when.iter().any(|(f, _)| set(f)) {
                continue;
            }
            let mut row = cur.cloned().unwrap_or_default();
            row.extend(fields.iter().map(|(k, v)| (k.clone(), v.clone())));
            if !applies(sh, &row) {
                continue;
            }
            let Some(p) = self.shorten_policy(&s.tx, ctx.tenant, sh).await? else {
                continue;
            };
            match verdict(&p, &held(sh, &row)) {
                Verdict::Full => {}
                Verdict::Undecided => {
                    return Err(KernelError::Invalid(
                        Reason::new(&sh.refused).with("field", sh.by),
                    ));
                }
                Verdict::Short if set(sh.field) => {
                    if let Some(sent) = text(&row, sh.field) {
                        let stored = cur.and_then(|c| text(c, sh.field));
                        let kept = self
                            .kept(s, ctx, t, sh, p.letters, &row, stored, sent)
                            .await?;
                        if kept != sent {
                            let kept = Value::Text(kept.to_string());
                            out.to_mut().insert(sh.field.to_string(), kept);
                        }
                    }
                }
                Verdict::Short => {}
            }
        }
        Ok(out)
    }

    /// What is stored of `sent`: its first `n` letters, plus one for each shorter form another record the writer
    /// sees already shows with the same `with` fields, when the writer sends no more than that. Longer (a whole
    /// name): the letters already added stay if they start it, else the first `n`.
    #[allow(clippy::too_many_arguments)]
    async fn kept<'a>(
        &self,
        s: &Session,
        ctx: &RequestCtx,
        t: &Table,
        sh: &Shorten,
        n: usize,
        row: &Record,
        stored: Option<&'a str>,
        sent: &'a str,
    ) -> Result<&'a str, KernelError> {
        let len = letters(sent);
        let mut may = n;
        while may < len
            && self
                .shown_by_another(s, ctx, t, sh, row, first_letters(sent, may))
                .await?
        {
            may += 1;
        }
        if len <= may {
            // Nothing after the last letter: a mark is no letter, so it would slip past the count.
            return Ok(first_letters(sent, len.max(1)));
        }
        Ok(match stored {
            Some(x) if sent.starts_with(x) && (n..=may).contains(&letters(x)) => x,
            _ => first_letters(sent, n),
        })
    }

    /// Whether another record the writer sees, of those the rule applies to, shows `short` with `row`'s `with`
    /// fields.
    async fn shown_by_another(
        &self,
        s: &Session,
        ctx: &RequestCtx,
        t: &Table,
        sh: &Shorten,
        row: &Record,
        short: &str,
    ) -> Result<bool, KernelError> {
        let view = self.residual(s, ctx, t, "view")?;
        if view == Residual::Never {
            return Ok(false);
        }
        let mut q = ListQuery::default().filter(sh.field, Op::Eq, Value::Text(short.to_string()));
        for f in &sh.with {
            let Some(v) = text(row, f) else {
                return Ok(false);
            };
            q = q.filter(f, Op::Eq, Value::Text(v.to_string()));
        }
        for (f, v) in &sh.when {
            q = q.filter(f, Op::Eq, Value::Text(v.clone()));
        }
        // At least two rows: one of them may be the record itself.
        let q = q.limit(self.limits.related + 1);
        let rows =
            s.tx.query(&query::select_list(
                t,
                ctx.tenant,
                &q,
                &view,
                self.limits.list,
            )?)
            .await?;
        for r in &rows {
            if db::decode(t, r)?.get(t.id_column) != row.get(t.id_column) {
                return Ok(true);
            }
        }
        Ok(false)
    }

    /// An import's items as their job row keeps them: a shortened field cut to the tenant's count, unless the item says
    /// it is kept whole: a missing or unknown value says nothing, and its row is refused later. No letter is added here (staff add one on the record), so the same file sent again is the same
    /// request whatever was created in between.
    pub(crate) async fn shorten_items(
        &self,
        tx: &TenantTx,
        tenant: TenantId,
        t: &Table,
        items: &mut [&mut serde_json::Map<String, serde_json::Value>],
    ) -> Result<(), KernelError> {
        for sh in &t.shorten {
            let Some(p) = self.shorten_policy(tx, tenant, sh).await? else {
                continue;
            };
            for item in items.iter_mut() {
                let row: Record = item
                    .iter()
                    .map(|(k, v)| (k.clone(), Value::Json(v.clone())))
                    .collect();
                let known = |f: &str, v: &str| {
                    let options = sh.options.get(f);
                    options.is_some_and(|o| o.iter().any(|x| x == v))
                };
                let another = |(f, v): &(&'static str, String)| {
                    text(&row, f).is_some_and(|x| x != v && known(f, x))
                };
                // One value that is no option is enough: the row is refused, and what it meant is not known.
                let is_option = |v: &serde_json::Value| v.as_str().is_some_and(|x| known(sh.by, x));
                let unknown = match item.get(sh.by) {
                    None | Some(serde_json::Value::Null) => false,
                    Some(serde_json::Value::Array(vs)) => !vs.iter().all(is_option),
                    Some(v) => !is_option(v),
                };
                if !sh.when.iter().any(another)
                    && (unknown || verdict(&p, &held(sh, &row)) != Verdict::Full)
                    && let Some(sent) = text(&row, sh.field)
                {
                    let kept = first_letters(sent, p.letters).to_string();
                    item.insert(sh.field.to_string(), kept.into());
                }
            }
        }
        Ok(())
    }

    /// The fields of `t` a new text of which the tenant stores short on the record `r`, read in the write's transaction.
    pub(crate) async fn stored_short(
        &self,
        tx: &TenantTx,
        tenant: TenantId,
        t: &Table,
        r: &Record,
    ) -> Result<Vec<&'static str>, KernelError> {
        let mut short = vec![];
        for sh in t.shorten.iter().filter(|sh| applies(sh, r)) {
            if let Some(p) = self.shorten_policy(tx, tenant, sh).await?
                && verdict(&p, &held(sh, r)) != Verdict::Full
            {
                short.push(sh.field);
            }
        }
        Ok(short)
    }

    /// The fields of `t` the tenant keeps short now (their rule on), read in the write's transaction.
    pub(crate) async fn shortened_now(
        &self,
        tx: &TenantTx,
        tenant: TenantId,
        t: &Table,
    ) -> Result<Vec<&'static str>, KernelError> {
        let mut on = vec![];
        for sh in &t.shorten {
            if self.shorten_policy(tx, tenant, sh).await?.is_some() {
                on.push(sh.field);
            }
        }
        Ok(on)
    }

    /// The shortened fields of `entity` with the caller's tenant's values, by field: what the entity metadata serves,
    /// so a form shows the limit the write applies. A field whose rule is off is not there.
    pub async fn shortened_fields(
        &self,
        ctx: &RequestCtx,
        entity: &str,
    ) -> PortResult<BTreeMap<String, serde_json::Value>> {
        let t = self.exposed(entity)?;
        let mut out = BTreeMap::new();
        if t.shorten.is_empty() {
            return Ok(out);
        }
        let tx = self.begin(ctx.tenant, false).await?;
        let mut r = Ok(());
        for sh in &t.shorten {
            match self.shorten_policy(&tx, ctx.tenant, sh).await {
                Ok(Some(p)) => {
                    let when: BTreeMap<_, _> = sh.when.iter().cloned().collect();
                    out.insert(
                        sh.field.to_string(),
                        serde_json::json!({ "when": when, "by": sh.by, "by_default": sh.by_default, "values": p.values,
                            "letters": p.letters, "mixed": p.mixed, "with": sh.with }),
                    );
                }
                Ok(None) => {}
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn letters_are_counted_and_marks_between_them_stay() {
        for (name, n, kept) in [
            ("Dupont", 2, "Du"),
            ("O'Brien", 2, "O'B"),
            ("D Artagnan", 2, "D A"),
            ("Éluard", 2, "Él"),
            ("E\u{301}luard", 1, "E\u{301}"),
            ("Li", 3, "Li"),
        ] {
            assert_eq!(first_letters(name, n), kept, "{name} to {n}");
        }
    }
}
