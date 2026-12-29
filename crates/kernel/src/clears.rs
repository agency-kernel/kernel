//! Fields a change empties (blueprint `clears`): a person who comes back has no exit date or reason any more. Nothing
//! here names an entity or a field.
//!
//! - **One place.** [`Kernel::apply`] is the only update of a blueprint row (plain updates and commands, whoever
//!   writes), and it empties them in the same statement. A create has nothing to come back from.
//! - **What is sent for them is dropped.** A form sends back the values it showed: the change wins.
//! - **The writer learns nothing.** A field hidden from them is emptied as any other; its old value is in the record's
//!   history where the blueprint keeps it, for those who read that.
use std::borrow::Cow;

use kernel_api::{Record, RequestCtx, Value};

use crate::catalog::Table;
use crate::{Kernel, command};

impl Kernel {
    /// `fields`, a write over `cur`, with every field it empties.
    pub(crate) fn with_clears<'a>(
        &self,
        ctx: &RequestCtx,
        t: &Table,
        cur: &Record,
        fields: &'a Record,
    ) -> Cow<'a, Record> {
        let mut out = Cow::Borrowed(fields);
        if t.clears.is_empty() {
            return out;
        }
        let mut row = cur.clone();
        row.extend(fields.iter().map(|(k, v)| (k.clone(), v.clone())));
        let env = command::Env::new(t, &row, ctx, self.clock.now(ctx.tenant))
            .with("before", command::record_cel(t, cur));
        for c in t.clears.iter().filter(|c| env.holds(&c.when)) {
            let empty = c.fields.iter().map(|f| (f.clone(), Value::Null));
            out.to_mut().extend(empty);
        }
        out
    }
}

/// The fields an update emptied besides the ones it sent. Its event names them too, so what follows such a field (an
/// automation, a cascade) hears of it.
pub(crate) fn emptied<'a>(
    t: &'a Table,
    before: &'a Record,
    after: &'a Record,
) -> impl Iterator<Item = String> + 'a {
    let fields = t.clears.iter().flat_map(|c| &c.fields);
    fields
        .filter(|f| after.get(*f) == Some(&Value::Null) && before.get(*f) != after.get(*f))
        .cloned()
}
