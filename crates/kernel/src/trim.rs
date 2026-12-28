//! Texts stored without the spaces around them (`rules: { trim: true }` of a field), so one name is never kept two
//! ways. Applied where every blueprint row is written, [`crate::Kernel::insert_record`] and [`crate::Kernel::apply`], and
//! where what a caller sent is first checked ([`crate::query::field_refusals`]).
use std::borrow::Cow;

use kernel_api::{Record, Value};

use crate::catalog::Table;

pub(crate) fn trimmed<'a>(t: &Table, fields: &'a Record) -> Cow<'a, Record> {
    let mut out = Cow::Borrowed(fields);
    for (f, v) in fields {
        let Value::Text(sent) = v else { continue };
        let kept = sent.trim();
        if kept != sent && t.rules.get(f.as_str()).is_some_and(|r| r.trim) {
            let kept = Value::Text(kept.to_string());
            out.to_mut().insert(f.clone(), kept);
        }
    }
    out
}
