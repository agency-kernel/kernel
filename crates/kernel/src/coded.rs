//! A code read from another field (blueprint `coded`): a site's district from its postal code, by the table the
//! tenant's setting names. Nothing here names an entity, a field or a country.
//!
//! - **One place.** As for names kept short (kernel `shorten`): [`Kernel::insert_record`] and [`Kernel::apply`] are the
//!   only writers of a blueprint row, and both read the code first.
//! - **The table decides.** A write that sends another code than the one read is refused; one that sends back the
//!   stored code beside a new number, as a form does, gets the new number's.
//! - **No code read** (another country, a number no table knows, no table in use): the field is typed by hand. A stored
//!   code that the old number gave goes with it.
//! - **Only a write of these fields.** Turning the setting on changes no stored record: one without a code gets it the
//!   next time a write names what it is read from, sent back unchanged or not.
use std::borrow::Cow;

use kernel_api::{Reason, Record, RequestCtx, Value};
use manifest::CodedDecl;

use crate::catalog::Table;
use crate::{Kernel, KernelError, Session};

fn text<'a>(r: &'a Record, f: &str) -> Option<&'a str> {
    match r.get(f) {
        Some(Value::Text(s)) => Some(s),
        _ => None,
    }
}

/// The code `table` reads for the record, or `None`.
fn read<'a>(c: &'a CodedDecl, table: &str, r: &Record) -> Option<&'a str> {
    let applies = c.when.iter().all(|(f, values)| {
        let held = text(r, f).unwrap_or_default().trim().to_lowercase();
        held.is_empty() || values.iter().any(|v| v.to_lowercase() == held)
    });
    let number = text(r, &c.from).filter(|_| applies)?;
    c.tables.get(table)?.code(number)
}

impl Kernel {
    /// `fields` with every code this write reads. `cur`: the row an update changes (`None`: a create).
    pub(crate) async fn with_codes<'a>(
        &self,
        s: &Session,
        ctx: &RequestCtx,
        t: &Table,
        cur: Option<&Record>,
        fields: &'a Record,
    ) -> Result<Cow<'a, Record>, KernelError> {
        let mut out = Cow::Borrowed(fields);
        for c in &t.coded {
            let set = |f: &str| {
                let v = out.get(f);
                v.is_some_and(|v| cur.map_or(*v != Value::Null, |c| c.get(f) != Some(v)))
            };
            let sent = set(&c.field);
            // A row with no code yet takes it as soon as a write names what it is read from, new value or not.
            let empty = cur.is_some_and(|r| text(r, &c.field).is_none());
            let named = |f: &String| set(f) || (empty && out.contains_key(f));
            if !sent && !named(&c.from) && !c.when.keys().any(named) {
                continue;
            }
            let table = self.setting_in_str(&s.tx, ctx.tenant, &c.setting).await?;
            let Some(table) = table.as_str().filter(|v| *v != CodedDecl::NONE) else {
                continue;
            };
            let mut row = cur.cloned().unwrap_or_default();
            row.extend(out.iter().map(|(k, v)| (k.clone(), v.clone())));
            let held = text(&row, &c.field);
            let code = match read(c, table, &row) {
                Some(code)
                    if sent && held.is_some_and(|h| !h.trim().eq_ignore_ascii_case(code)) =>
                {
                    return Err(KernelError::Invalid(
                        Reason::new(&c.refused)
                            .with("field", c.field.as_str())
                            .with("expected", code),
                    ));
                }
                Some(code) => Value::Text(code.to_string()),
                // The code the old number gave says nothing of the new one.
                None if !sent
                    && held.is_some()
                    && cur.and_then(|cur| read(c, table, cur)) == held =>
                {
                    Value::Null
                }
                None => continue,
            };
            out.to_mut().insert(c.field.clone(), code);
        }
        Ok(out)
    }
}

/// The fields an update changed besides the ones it sent: the codes it read. Its event names them too, so what follows
/// such a field (an automation, a cascade) hears of it.
pub(crate) fn recoded<'a>(
    t: &'a Table,
    before: &'a Record,
    after: &'a Record,
) -> impl Iterator<Item = String> + 'a {
    let codes = t.coded.iter().map(|c| &c.field);
    codes.filter(|f| before.get(*f) != after.get(*f)).cloned()
}
