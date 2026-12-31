//! Archiving a person who is still expected somewhere (`access.person_status.open`): refused, as their erase is, while
//! a session they give, stand in for, receive or take part in is under way or to come. It is asked as the kernel, so
//! a session out of the writer's sight refuses too, and the answer names none.
use kernel_api::{Record, RequestCtx, Uuid, Value};

use crate::catalog::Table;
use crate::erase::close::ahead;
use crate::error::refused;
use crate::{Kernel, KernelError, Session};

impl Kernel {
    /// When this write leaves the person in the state an erase does, `rec` being the row of `t` as stored and `cur` the
    /// one before it, if any. Who is asked about: whoever the row names now, and whoever it named when the state is new
    /// (a write may archive and unlink at once). A row already in that state is asked only of someone it names since.
    pub(crate) async fn check_nothing_ahead(
        &self,
        s: &Session,
        ctx: &RequestCtx,
        t: &Table,
        cur: Option<&Record>,
        rec: &Record,
    ) -> Result<(), KernelError> {
        let Some(ps) = &t.person_status else {
            return Ok(());
        };
        let left =
            |r: &Record| matches!(r.get(ps.field), Some(Value::Text(v)) if *v == ps.erase_to);
        if !left(rec) {
            return Ok(());
        }
        let named = |r: &Record| -> Vec<Uuid> {
            let id = |f: &&str| match r.get(*f) {
                Some(Value::Uuid(id)) => Some(*id),
                _ => None,
            };
            [t.id_column, ps.by].iter().filter_map(id).collect()
        };
        let mut ids = named(rec);
        if let Some(cur) = cur {
            let before = named(cur);
            if left(cur) {
                ids.retain(|id| !before.contains(id));
            } else {
                ids.extend(before);
            }
        }
        if ids.is_empty() {
            return Ok(());
        }
        for c in &ps.open {
            let q = ahead(c, ctx.tenant, &ids, self.clock.now(ctx.tenant));
            if !s.tx.query(&q).await?.is_empty() {
                return Err(KernelError::Refused(refused(c.refused)));
            }
        }
        Ok(())
    }
}
