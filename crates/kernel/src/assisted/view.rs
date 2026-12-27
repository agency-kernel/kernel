//! The look itself: records as the person sees them, read by the member they said yes to.
//!
//! - **Asked at every request**: the request is the caller's own and live, and the rules that allowed it still hold (role
//!   listed, person in reach, an adult, no admin, their own access open). Whatever is missing gives one answer, `assisted.no_look`.
//! - **Logged before it is read**: a row naming both people and the page, committed first.
//! - **The person's view, never more**: the policies are asked with the person's memberships and as the person, in a
//!   read-only transaction. The person signs nothing and no token of theirs is made: the context is built here, used for
//!   one read, and the log names the member who looks.
//! - **Less than the person sees**: only the tables the pack lists (`assisted.tables`), every action but reading is `Never`
//!   (`Kernel::residual`), and so is what only the person themself or a guardian may read (`view_self`, internal fields).
use std::collections::BTreeSet;

use kernel_api::{ActorId, ConfigKey, DateTime, PortResult, Record, RecordId, RequestCtx, Utc};
use uuid::Uuid;

use super::{built, no};
use crate::browse::{Browse, Page};
use crate::db::Param;
use crate::db::tx::TenantTx;
use crate::platform::audit::{Change, Why};
use crate::session::Session;
use crate::{DbResult, Kernel, KernelError};

/// The tables a look shows; the pack's, none by default.
const TABLES: ConfigKey = ConfigKey("assisted.tables");

/// What a look may do on them. Everything else is refused, whatever a policy says.
const LOOKS: [&str; 2] = ["view", "view_summary"];

/// The caller's own request while it is live: whose view it opens, and why.
const LIVE: &str = "SELECT person_id, reason FROM assisted_requests WHERE tenant_id = $1 AND id = $2 AND helper_id = $3 \
     AND accepted AND ends_at > now() AND ended_at IS NULL";
/// What was looked at under one request, newest first. `at` only spares reading older rows: the request decides.
const READS: &str = "SELECT at, object FROM public.audit_log WHERE tenant_id = $1 AND action = 'assisted.read' \
     AND at >= $2 AND to_value ->> 'request' = $3::uuid::text ORDER BY at DESC, id DESC LIMIT $4";

pub(super) const SQL: [&str; 2] = [LIVE, READS];

/// One page read under a request.
#[derive(Debug, Clone, PartialEq)]
pub struct AssistedRead {
    pub at: DateTime<Utc>,
    pub route: String,
}

impl Session {
    /// Whether a look may ask for `action` on `table`; any other session: yes.
    pub(crate) fn within_look(&self, table: &str, action: &str) -> bool {
        self.look
            .as_ref()
            .is_none_or(|t| LOOKS.contains(&action) && t.contains(table))
    }
}

impl Kernel {
    fn looked_at(&self) -> Result<BTreeSet<String>, KernelError> {
        let v = self.base_setting(TABLES.0)?;
        let l = v.as_array().into_iter().flatten();
        Ok(l.filter_map(|t| t.as_str().map(String::from)).collect())
    }

    /// The pack lists real tables, checked when the kernel is built.
    pub(crate) fn check_looked_at(&self) -> Result<(), KernelError> {
        for t in self.looked_at()? {
            self.exposed(&t)
                .map_err(|_| KernelError::Config(format!("{}: no table {t}", TABLES.0)))?;
        }
        Ok(())
    }

    /// Whose view request `id` opens to the caller now, and the reason they gave: it is theirs and live, the rules that
    /// allowed it still hold, and the person still has a role of their own.
    async fn opens(
        &self,
        tx: &TenantTx,
        ctx: &RequestCtx,
        id: Uuid,
    ) -> Result<(Uuid, String), KernelError> {
        let closed = || no("assisted.no_look");
        let args = vec![Param::Uuid(id), Param::Uuid(ctx.actor.0)];
        let rows = tx.query(&built(LIVE, ctx.tenant, args)).await?;
        let r = rows.first().ok_or_else(closed)?;
        let (person, reason): (Uuid, String) = (r.try_get(0).db()?, r.try_get(1).db()?);
        self.assisted_as(tx, ctx.tenant, ctx.actor.0, person)
            .await?
            .ok_or_else(closed)?;
        // Suspended or archived, the person sees nothing: there is no view to open, and none to log.
        if self
            .memberships_of(tx, ctx.tenant, person)
            .await?
            .is_empty()
        {
            return Err(closed());
        }
        Ok((person, reason))
    }

    /// A read session with the person's view, after the audit row of this request is committed.
    pub(crate) async fn look(
        &self,
        ctx: &RequestCtx,
        id: Uuid,
        route: &str,
    ) -> Result<(Session, RequestCtx), KernelError> {
        let log = self.assisted_session(ctx, Some("view"), true).await?;
        let logged = async {
            let (person, reason) = self.opens(&log.tx, ctx, id).await?;
            let c = Change {
                action: "assisted.read",
                object: route,
                from: None,
                to: Some(serde_json::json!({
                    "request": id, "helper": ctx.actor.0, "person": person,
                })),
                why: &Why::typed(&reason)?,
            };
            self.audit(&log, ctx, c).await
        }
        .await;
        self.finish(log, logged).await?;

        let tx = self.begin(ctx.tenant, false).await?;
        // Asked again where the records are read: what ended or changed while the row was written opens nothing.
        let person = match self.opens(&tx, ctx, id).await {
            Ok((person, _)) => person,
            Err(e) => {
                let _ = tx.rollback().await;
                return Err(e);
            }
        };
        let theirs = RequestCtx::user(ctx.tenant, ActorId(person));
        let mut s = self.session_on(tx, &theirs, false).await?;
        s.look = Some(self.looked_at()?);
        Ok((s, theirs))
    }

    /// A list of `entity` as the person of request `id` sees it. `route` is what the audit log names.
    pub async fn assisted_list(
        &self,
        ctx: &RequestCtx,
        id: Uuid,
        route: &str,
        entity: &str,
        b: Browse,
    ) -> PortResult<Page> {
        let (s, theirs) = self.look(ctx, id, route).await?;
        Ok(self.browse_on(Some(s), &theirs, entity, b).await?)
    }

    /// One record as the person of request `id` sees it.
    pub async fn assisted_get(
        &self,
        ctx: &RequestCtx,
        id: Uuid,
        route: &str,
        entity: &str,
        record: RecordId,
    ) -> PortResult<Record> {
        let (s, theirs) = self.look(ctx, id, route).await?;
        let r = self.s_detail(&s, &theirs, entity, record, false).await;
        Ok(self.finish(s, r).await?)
    }

    /// What was looked at under request `id`, newest first, for its two people.
    pub async fn assisted_reads(
        &self,
        ctx: &RequestCtx,
        id: Uuid,
    ) -> PortResult<Vec<AssistedRead>> {
        let s = self.assisted_session(ctx, Some("view"), false).await?;
        let r = async {
            let asked = self.own_request(&s, ctx, id).await?;
            let args = vec![
                Param::Time(asked.asked_at),
                Param::Uuid(id),
                Param::Int8(i64::from(self.limits.list.max)),
            ];
            let rows = s.tx.query(&built(READS, ctx.tenant, args)).await?;
            rows.iter()
                .map(|r| {
                    Ok(AssistedRead {
                        at: r.try_get(0).db()?,
                        route: r.try_get(1).db()?,
                    })
                })
                .collect()
        }
        .await;
        Ok(self.finish(s, r).await?)
    }
}
