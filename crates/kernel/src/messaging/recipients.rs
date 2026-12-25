//! Recipient resolution (ADR 006 amendment 2, GM8, S17): addresses come only from verified contact points with the
//! step's purpose, the preferred one first. An opt-out on any point of the channel and purpose (verified or not)
//! wins: the Party is not reached, not even through a guardian. A Party without one is reached through a guardian with
//! legal authority when the step says so, or not at all, with a reason code. Login identifiers are never read here
//! (fitness test `messaging_reads_no_login_identifiers`).
use kernel_api::messaging::Audience;
use kernel_api::{Dir, ListQuery, Op, Reason, Record, TenantId, Value};
use manifest::Fallback;
use uuid::Uuid;

use crate::access::Residual;
use crate::db::tx::TenantTx;
use crate::db::{self, Param};
use crate::query::{self, Binder};
use crate::{Kernel, KernelError};

use super::CONTACT_POINTS;

/// Guardians of a Party: members whose `children` (legal authority, the core `memberships` contract) list it.
/// The one query that chooses guardians: live memberships only (k-access-end), at the kernel clock ($4).
pub(crate) const GUARDIANS: &str = concat!(
    "SELECT m.actor_id FROM memberships m WHERE m.tenant_id = $1 AND m.children @> $2 AND ",
    crate::principal::live!("m", "$4"),
    " GROUP BY m.actor_id ORDER BY m.actor_id LIMIT $3"
);

#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Resolved {
    /// The Party reached: the recipient, or their guardian.
    pub reached: Uuid,
    /// Contact point value; `None` on inbox channels.
    pub address: Option<String>,
    pub audience: Audience,
    /// The step's record as it is now, when the address was read from it.
    pub record: Option<Record>,
}

/// What one Party offers on a channel for a purpose.
pub(super) enum Own {
    Usable(String),
    OptedOut,
    Nothing,
}

pub(crate) struct Request<'a> {
    pub party: Uuid,
    pub channel: &'a str,
    pub purpose: &'a str,
    pub fallback: Fallback,
    /// Channels addressed to the Party itself (config `messaging.inbox_channels`).
    pub inbox: &'a [String],
}

impl Kernel {
    pub(super) async fn own_contact(
        &self,
        tx: &TenantTx,
        tenant: TenantId,
        party: Uuid,
        channel: &str,
        purpose: &str,
    ) -> Result<Own, KernelError> {
        // A push device serves its person only while they hold a live membership of the tenant (ADR 045): a role
        // can end at a set time, with no command to delete the device then.
        if channel == crate::push_devices::PUSH && !self.live_member(tx, tenant, party).await? {
            return Ok(Own::Nothing);
        }
        let t = self.internal(CONTACT_POINTS)?;
        let q = ListQuery::default()
            .filter("party_id", Op::Eq, Value::Uuid(party))
            .filter("channel", Op::Eq, Value::Text(channel.to_string()))
            .limit(self.limits.list.max);
        let rows = tx
            .query(&query::select_list(
                t,
                tenant,
                &q,
                &Residual::Always,
                self.limits.list,
            )?)
            .await?;
        let mut usable = vec![];
        let mut opted_out = false;
        for row in &rows {
            let r = db::decode(t, row)?;
            let for_purpose = matches!(r.get("purposes"),
                Some(Value::Json(serde_json::Value::Array(a))) if a.iter().any(|p| p.as_str() == Some(purpose)));
            if !for_purpose {
                continue;
            }
            // An opt-out wins over every point of the channel and purpose, verified or not.
            if r.get("opted_out") == Some(&Value::Bool(true)) {
                opted_out = true;
                continue;
            }
            if r.get("verified") != Some(&Value::Bool(true)) {
                continue;
            }
            let preferred = r.get("preferred") == Some(&Value::Bool(true));
            if let Some(Value::Text(v)) = r.get("value") {
                usable.push((!preferred, v.clone()));
            }
        }
        // Rows come in id order; a stable sort keeps it among equally preferred points.
        usable.sort_by_key(|(not_preferred, _)| *not_preferred);
        Ok(match usable.into_iter().next() {
            _ if opted_out => Own::OptedOut,
            Some((_, v)) => Own::Usable(v),
            None => Own::Nothing,
        })
    }

    /// Whether `party` holds a live membership of the tenant now.
    async fn live_member(
        &self,
        tx: &TenantTx,
        tenant: TenantId,
        party: Uuid,
    ) -> Result<bool, KernelError> {
        if self.catalog.table(crate::MEMBERSHIPS).is_none() {
            return Ok(false);
        }
        let mut b = Binder::new(tenant);
        b.bind(Param::Uuid(party));
        b.bind(Param::Time(self.clock.now(tenant)));
        Ok(!tx
            .query(&b.finish(LIVE_MEMBER.to_string()))
            .await?
            .is_empty())
    }

    async fn guardians(
        &self,
        tx: &TenantTx,
        tenant: TenantId,
        party: Uuid,
    ) -> Result<Vec<Uuid>, KernelError> {
        // A pack without memberships has no guardians.
        if self.catalog.table(crate::MEMBERSHIPS).is_none() {
            return Ok(vec![]);
        }
        let mut b = Binder::new(tenant);
        b.bind(Param::Json(serde_json::json!([party.to_string()])));
        b.bind(Param::Int8(i64::from(self.limits.list.max)));
        // A guardian whose membership has ended is told nothing (k-access-end).
        b.bind(Param::Time(self.clock.now(tenant)));
        let rows = tx.query(&b.finish(GUARDIANS.to_string())).await?;
        rows.iter()
            .map(|r| {
                r.try_get::<_, Uuid>(0)
                    .map_err(|e| KernelError::Db(e.to_string()))
            })
            .collect()
    }

    /// The reached Party's language (x-locale-per-person): the first record of the declared source (id order) whose
    /// party field is the Party and whose locale field holds a valid tag, canonical. `None` reads the pack default.
    pub(crate) async fn party_locale(
        &self,
        tx: &TenantTx,
        tenant: TenantId,
        src: Option<&super::LocaleSource>,
        party: Uuid,
    ) -> Result<Option<String>, KernelError> {
        self.party_value(tx, tenant, src, party, manifest::i18n::canonical_tag)
            .await
    }

    /// The reached Party's own time zone (k-reader-time-zone), read like their language: the first record whose zone
    /// field names a known IANA zone. `None` (no source, no record, an empty or unknown zone): the agency's time only.
    pub(crate) async fn party_zone(
        &self,
        tx: &TenantTx,
        tenant: TenantId,
        src: Option<&super::LocaleSource>,
        party: Uuid,
    ) -> Result<Option<chrono_tz::Tz>, KernelError> {
        self.party_value(tx, tenant, src, party, |v| v.parse::<chrono_tz::Tz>().ok())
            .await
    }

    /// The first value `accept` takes from the Party's records of the declared source, in id order.
    async fn party_value<T>(
        &self,
        tx: &TenantTx,
        tenant: TenantId,
        src: Option<&super::LocaleSource>,
        party: Uuid,
        accept: impl Fn(&str) -> Option<T>,
    ) -> Result<Option<T>, KernelError> {
        let Some(src) = src else { return Ok(None) };
        let Some(t) = self.catalog.table(&src.table) else {
            return Ok(None);
        };
        let q = ListQuery::default()
            .filter(&src.party, Op::Eq, Value::Uuid(party))
            .order("id", Dir::Asc)
            .limit(self.limits.list.max);
        let rows = tx
            .query(&query::select_list(
                t,
                tenant,
                &q,
                &Residual::Always,
                self.limits.list,
            )?)
            .await?;
        for row in &rows {
            if let Some(Value::Text(v)) = db::decode(t, row)?.get(&src.field)
                && let Some(x) = accept(v.trim())
            {
                return Ok(Some(x));
            }
        }
        Ok(None)
    }

    /// Resolves who receives a message and where. `Ok(Err(reason))` is a refusal (the delivery is refused with the
    /// reason); `Err` is a failure to decide (retried).
    pub(crate) async fn resolve_recipient(
        &self,
        tx: &TenantTx,
        tenant: TenantId,
        req: &Request<'_>,
    ) -> Result<Result<Resolved, Reason>, KernelError> {
        if req.inbox.iter().any(|c| c == req.channel) {
            return Ok(Ok(Resolved {
                reached: req.party,
                address: None,
                audience: Audience::Recipient,
                record: None,
            }));
        }
        let mut opted_out = false;
        match self
            .own_contact(tx, tenant, req.party, req.channel, req.purpose)
            .await?
        {
            Own::Usable(v) => {
                return Ok(Ok(Resolved {
                    reached: req.party,
                    address: Some(v),
                    audience: Audience::Recipient,
                    record: None,
                }));
            }
            Own::OptedOut => opted_out = true,
            Own::Nothing => {}
        }
        // Someone who opted out is not messaged through their guardian instead.
        if !opted_out && req.fallback == Fallback::Guardian {
            for g in self.guardians(tx, tenant, req.party).await? {
                if let Own::Usable(v) = self
                    .own_contact(tx, tenant, g, req.channel, req.purpose)
                    .await?
                {
                    return Ok(Ok(Resolved {
                        reached: g,
                        address: Some(v),
                        audience: Audience::Guardian,
                        record: None,
                    }));
                }
            }
        }
        Ok(Err(if opted_out {
            self::opted_out(req)
        } else {
            no_contact(req)
        }))
    }
}

pub(super) fn opted_out(req: &Request) -> Reason {
    Reason::new("messaging.opted_out")
        .with("party", req.party.to_string())
        .with("channel", req.channel)
}

pub(super) fn no_contact(req: &Request) -> Reason {
    Reason::new("messaging.no_contact_point")
        .with("party", req.party.to_string())
        .with("channel", req.channel)
        .with("purpose", req.purpose)
}

/// For the lint test: the statement text as the kernel sends it.
/// A live membership of the party `$2` at `$3`.
pub(crate) const LIVE_MEMBER: &str = concat!(
    "SELECT 1 FROM memberships m WHERE m.tenant_id = $1 AND m.actor_id = $2 AND ",
    crate::principal::live!("m", "$3"),
    " LIMIT 1"
);

pub(crate) fn static_sql() -> Vec<&'static str> {
    vec![GUARDIANS, LIVE_MEMBER]
}
