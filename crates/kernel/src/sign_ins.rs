//! Sign-ins (k-person-history): when a member used the agency's apps, for the staff the agency lists.
//!
//! - The server notes the caller's request, whoever they act for (`Kernel::note_sign_in`) at most once every `people.sign_in_every_minutes`,
//!   and only for the roles the agency lists (`people.sign_in_roles`): a line holds the time and the kind of device,
//!   system and browser, each one of a few words. No address and no page.
//! - Kept `people.sign_in_days`, then deleted (`Kernel::purge_sign_ins`, once an hour, a list page at a time); with 0 none
//!   is kept.
//! - Read from the person's record (blueprint `history.sign_ins`: the field naming the person) by whoever reads the
//!   values of their changes: the roles of `history.roles_key`, on the people that role itself reaches,
//!   while the person still belongs where that record sits: a line is of the person's use of the agency, not of a site.
use chrono::{DateTime, TimeDelta, Utc};
use kernel_api::{Cause, ConfigKey, PortResult, RecordId, RequestCtx, TenantId, Uuid, Value};

use crate::db::Param;
use crate::query::Built;
use crate::session::{CONTENDED_RETRIES, unit};
use crate::{Kernel, KernelError};

/// The fixed SQL of this module (guardrails lint).
pub(crate) fn static_sql() -> Vec<&'static str> {
    vec![LOCK, RECENT, INSERT, BELONGS, LIST, PURGE]
}

const ROLES: ConfigKey = ConfigKey("people.sign_in_roles");
const EVERY: ConfigKey = ConfigKey("people.sign_in_every_minutes");
const DAYS: ConfigKey = ConfigKey("people.sign_in_days");

/// One line at a time for one person: requests sent together leave one.
const LOCK: &str = "SELECT pg_advisory_xact_lock(hashtextextended($1::uuid::text || $2::uuid::text || '/sign_ins', 0))";
const INSERT: &str = "INSERT INTO sign_ins (tenant_id, id, actor_id, at, device, os, browser) \
     VALUES ($1, $2, $3, $4, $5, $6, $7)";
/// Whether the person has a line after a time.
const RECENT: &str =
    "SELECT 1 FROM sign_ins WHERE tenant_id = $1 AND actor_id = $2 AND at > $3 LIMIT 1";
const LIST: &str = "SELECT at, device, os, browser FROM sign_ins WHERE tenant_id = $1 AND actor_id = $2 AND at > $3 \
     ORDER BY at DESC, id DESC LIMIT $4";
/// Whether the person `$2` holds a live membership at the unit `$3`, above it or inside it.
const BELONGS: &str = concat!(
    "SELECT 1 FROM memberships m JOIN org_closure c ON \
     ((c.descendant = $3 AND c.ancestor = m.org_unit_id) OR (c.ancestor = $3 AND c.descendant = m.org_unit_id)) \
     WHERE c.tenant_id = $1 AND m.tenant_id = $1 AND m.actor_id = $2 AND ",
    crate::principal::live!("m", "$4"),
    " LIMIT 1"
);
const PURGE: &str = "DELETE FROM sign_ins WHERE tenant_id = $1 AND id IN \
     (SELECT id FROM sign_ins WHERE tenant_id = $1 AND at <= $2 ORDER BY at LIMIT $3) RETURNING id";

/// What a member used, as a few words the server chose, never what the client sent.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Used {
    pub device: &'static str,
    pub os: &'static str,
    pub browser: &'static str,
}

/// One line of a person's sign-ins.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SignIn {
    pub at: DateTime<Utc>,
    pub device: String,
    pub os: String,
    pub browser: String,
}

/// A person's newest sign-ins, and whether older ones are past the limit.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct SignIns {
    pub items: Vec<SignIn>,
    pub truncated: bool,
}

impl Kernel {
    async fn number(
        &self,
        s: &crate::Session,
        t: TenantId,
        k: ConfigKey,
    ) -> Result<i64, KernelError> {
        self.setting_in(&s.tx, t, k)
            .await?
            .as_i64()
            .ok_or_else(|| KernelError::Config(format!("{} is not a number", k.0)))
    }

    async fn k_note_sign_in(&self, ctx: &RequestCtx, used: Used) -> Result<bool, KernelError> {
        unit!(self, ctx, true, |s| {
            async move {
                let roles = self.setting_in(&s.tx, ctx.tenant, ROLES).await?;
                let listed =
                    |r: &String| roles.as_array().is_some_and(|l| l.iter().any(|x| x == r));
                let kept = s.principal.roles.iter().any(listed);
                if !kept || self.number(s, ctx.tenant, DAYS).await? == 0 {
                    return Ok(false);
                }
                let every = self.number(s, ctx.tenant, EVERY).await?;
                let (tenant, actor) = (Param::Uuid(ctx.tenant.0), Param::Uuid(ctx.actor.0));
                s.tx.query(&Built {
                    sql: LOCK.to_string(),
                    params: vec![tenant.clone(), actor.clone()],
                })
                .await?;
                let now = self.clock.now(ctx.tenant);
                let recent = Built {
                    sql: RECENT.to_string(),
                    params: vec![
                        tenant.clone(),
                        actor.clone(),
                        Param::Time(now - TimeDelta::minutes(every)),
                    ],
                };
                if !s.tx.query(&recent).await?.is_empty() {
                    return Ok(false);
                }
                s.tx.query(&Built {
                    sql: INSERT.to_string(),
                    params: vec![
                        tenant,
                        Param::Uuid(Uuid::now_v7()),
                        actor,
                        Param::Time(now),
                        Param::Text(used.device.into()),
                        Param::Text(used.os.into()),
                        Param::Text(used.browser.into()),
                    ],
                })
                .await?;
                Ok(true)
            }
            .await
        })
    }

    async fn k_sign_ins(
        &self,
        ctx: &RequestCtx,
        entity: &str,
        id: RecordId,
        limit: u32,
    ) -> Result<SignIns, KernelError> {
        let s = self.open(ctx, false).await?;
        let r = async {
            let t = self.exposed(entity)?;
            let Some(field) = t.history.as_ref().and_then(|h| h.sign_ins.as_ref()) else {
                return Err(KernelError::NotFound);
            };
            // The record's own read first: one the caller cannot see is not found, whatever their roles.
            let rec = self.s_get(&s, ctx, entity, id).await?;
            let Some(_) = self.history_roles(&s, ctx, t, id.0).await? else {
                return Err(KernelError::Forbidden);
            };
            let Some(Value::Uuid(person)) = rec.get(field) else {
                return Ok(SignIns::default());
            };
            let sits = (t.access.iter())
                .flat_map(|a| &a.closures)
                .find(|c| c.table == "org_closure")
                .and_then(|c| rec.get(c.column));
            let Some(Value::Uuid(unit)) = sits else {
                return Ok(SignIns::default());
            };
            let belongs = Built {
                sql: BELONGS.to_string(),
                params: vec![
                    Param::Uuid(ctx.tenant.0),
                    Param::Uuid(*person),
                    Param::Uuid(*unit),
                    Param::Time(self.clock.now(ctx.tenant)),
                ],
            };
            if s.tx.query(&belongs).await?.is_empty() {
                return Ok(SignIns::default());
            }
            let days = self.number(&s, ctx.tenant, DAYS).await?;
            let max = limit.clamp(1, self.limits.list.max);
            let rows = (s.tx)
                .query(&Built {
                    sql: LIST.to_string(),
                    params: vec![
                        Param::Uuid(ctx.tenant.0),
                        Param::Uuid(*person),
                        // A shorter time to keep them counts at once, before the next purge.
                        Param::Time(self.clock.now(ctx.tenant) - TimeDelta::days(days)),
                        Param::Int8(i64::from(max) + 1),
                    ],
                })
                .await?;
            Ok(SignIns {
                truncated: rows.len() > max as usize,
                items: (rows.iter().take(max as usize))
                    .map(|r| SignIn {
                        at: r.get(0),
                        device: r.get(1),
                        os: r.get(2),
                        browser: r.get(3),
                    })
                    .collect(),
            })
        }
        .await;
        self.finish(s, r).await
    }

    /// One transaction for each list page of lines, so that a shorter time to keep them holds no long lock.
    async fn k_purge_sign_ins(&self, tenant: TenantId) -> Result<u64, KernelError> {
        let sys = RequestCtx::system(tenant, Cause::Timer);
        let page = self.limits.list.max;
        let mut gone = 0;
        loop {
            let n: Result<usize, KernelError> = unit!(self, &sys, true, |s| {
                async move {
                    let days = self.number(s, tenant, DAYS).await?;
                    let before = self.clock.now(tenant) - TimeDelta::days(days);
                    let purge = Built {
                        sql: PURGE.to_string(),
                        params: vec![
                            Param::Uuid(tenant.0),
                            Param::Time(before),
                            Param::Int8(i64::from(page)),
                        ],
                    };
                    Ok(s.tx.query(&purge).await?.len())
                }
                .await
            });
            let n = n?;
            gone += n as u64;
            if n < page as usize {
                return Ok(gone);
            }
        }
    }

    /// Notes that `ctx`'s member uses the agency's apps now (module docs); `false` when no line was due.
    pub async fn note_sign_in(&self, ctx: &RequestCtx, used: Used) -> PortResult<bool> {
        Ok(self.k_note_sign_in(ctx, used).await?)
    }

    /// The sign-ins of the person of record `id`, newest first, at most `limit` (and the list maximum).
    pub async fn sign_ins(
        &self,
        ctx: &RequestCtx,
        entity: &str,
        id: RecordId,
        limit: u32,
    ) -> PortResult<SignIns> {
        Ok(self.k_sign_ins(ctx, entity, id, limit).await?)
    }

    /// Deletes `tenant`'s sign-ins older than it keeps them; returns how many went.
    pub async fn purge_sign_ins(&self, tenant: TenantId) -> PortResult<u64> {
        Ok(self.k_purge_sign_ins(tenant).await?)
    }
}
