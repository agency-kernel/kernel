//! A step that sends to the address its own record holds (`notify.address`: an invitation's email), because the person
//! has no contact point yet. The outbox never stores it: the record is read when the message is sent, so a corrected
//! address is followed and an erased one reaches nobody. The loader allows it for one person of the record only.
use chrono::{DateTime, Utc};
use kernel_api::messaging::Audience;
use kernel_api::{Reason, Record, TenantId, Value};
use uuid::Uuid;

use super::recipients::{Own, Request, Resolved, no_contact, opted_out};
use super::still::Still;
use crate::access::Residual;
use crate::db::{self, tx::TenantTx};
use crate::inbox::text_of;
use crate::{Kernel, KernelError, query};

/// When a message is still sent: the states its record must be in (none: any), and the field that says until when.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Due {
    pub while_in: Vec<String>,
    pub until: Option<String>,
    /// The variable that tells `until`: a message with a time that is no longer the record's is not sent.
    pub told: Option<String>,
    /// What the rows around its record must hold.
    pub still: Still,
    /// It goes to an address its record holds: nobody else tells that person, so staff learn that it ran out.
    pub address: bool,
}

impl Due {
    pub(crate) fn of(m: &manifest::Manifest, n: &manifest::Notify) -> Self {
        let tells = |f: &String| n.payload.iter().find(|(_, from)| *from == f);
        Self {
            while_in: n.while_in.clone(),
            until: n.until.clone(),
            still: Still::of(m, n),
            told: (n.until.as_ref().and_then(tells)).map(|(var, _)| var.clone()),
            address: n.address.is_some(),
        }
    }

    /// Why the message is not sent any more, if so. One to an address whose time ran out while its record stayed open
    /// has a reason of its own: its person was never told, and somebody must act (`GET /v1/messages/failed`).
    fn over(
        &self,
        r: Option<&Record>,
        state: Option<&str>,
        now: DateTime<Utc>,
        params: &serde_json::Value,
    ) -> Option<&'static str> {
        if self.holds(r, state, now, params) {
            return None;
        }
        // Its state alone: any end is still ahead at the first instant.
        let open = |r: &Record| self.still(r, state, DateTime::<Utc>::MIN_UTC);
        let ran_out = self.address && r.is_some_and(|r| open(r) && !self.in_time(r, now));
        Some(if ran_out {
            "messaging.ran_out"
        } else {
            "messaging.no_longer_due"
        })
    }

    /// Nothing is still worth saying about a record that is gone.
    fn holds(
        &self,
        r: Option<&Record>,
        state: Option<&str>,
        now: DateTime<Utc>,
        params: &serde_json::Value,
    ) -> bool {
        r.is_some_and(|r| self.still(r, state, now) && self.told_right(r, params))
    }

    /// Whether the message, queued with `params`, still tells the time its record has.
    fn told_right(&self, r: &Record, params: &serde_json::Value) -> bool {
        let (Some(var), Some(field)) = (&self.told, &self.until) else {
            return true;
        };
        let now = r.get(field).map(crate::automations::cel::param);
        now.as_ref() == params.get(var)
    }

    fn in_time(&self, r: &Record, now: DateTime<Utc>) -> bool {
        match self.until.as_ref().and_then(|f| r.get(f)) {
            Some(Value::Time(end)) => now < *end,
            _ => true,
        }
    }

    fn still(&self, r: &Record, state: Option<&str>, now: DateTime<Utc>) -> bool {
        let in_time = self.in_time(r, now);
        let state = text_of(state.and_then(|f| r.get(f)));
        in_time && (self.while_in.is_empty() || self.while_in.contains(&state))
    }
}

impl Kernel {
    /// Why the message about the record `id` of `table`, queued with `params`, is no longer worth sending; `None` while it
    /// is. An invitation withdrawn, used or expired is not; nor is a reminder held until the morning once its session is
    /// cancelled, has begun or has moved, nor one to join once `person` has. A record that is gone ends it.
    pub(super) async fn no_longer_due(
        &self,
        tx: &TenantTx,
        tenant: TenantId,
        (table, id): (&str, Uuid),
        person: Uuid,
        due: &Due,
        params: &serde_json::Value,
    ) -> Result<Option<Reason>, KernelError> {
        if !self.still_holds(tx, tenant, &due.still, id, person).await? {
            return Ok(Some(Reason::new("messaging.no_longer_due")));
        }
        if due.while_in.is_empty() && due.until.is_none() {
            return Ok(None);
        }
        let t = self.exposed(table)?;
        let q = query::select_by_id(t, tenant, id, &Residual::Always)?;
        let rows = tx.query(&q).await?;
        let r = rows.first().map(|r| db::decode(t, r)).transpose()?;
        let state = t.lifecycle.as_ref().map(|lc| lc.field.as_str());
        let why = due.over(r.as_ref(), state, self.clock.now(tenant), params);
        Ok(why.map(Reason::new))
    }

    /// The address in `field` of the record `id` of `table`. An opt-out of the person on the channel and purpose still
    /// wins, nobody else is reached instead, and an inbox channel, which has no address, reaches nobody.
    pub(super) async fn resolve_address(
        &self,
        tx: &TenantTx,
        tenant: TenantId,
        req: &Request<'_>,
        (table, id): (&str, Uuid),
        field: &str,
    ) -> Result<Result<Resolved, Reason>, KernelError> {
        if req.inbox.iter().any(|c| c == req.channel) {
            return Ok(Err(no_contact(req)));
        }
        let own = self
            .own_contact(tx, tenant, req.party, req.channel, req.purpose)
            .await?;
        if let Own::OptedOut = own {
            return Ok(Err(opted_out(req)));
        }
        let t = self.exposed(table)?;
        let rows = tx
            .query(&query::select_by_id(t, tenant, id, &Residual::Always)?)
            .await?;
        let rec = rows.first().map(|r| db::decode(t, r)).transpose()?;
        let address = match rec.as_ref().and_then(|r| r.get(field)) {
            Some(Value::Text(v)) if !v.trim().is_empty() => v.trim().to_string(),
            _ => return Ok(Err(no_contact(req))),
        };
        Ok(Ok(Resolved {
            reached: req.party,
            address: Some(address),
            audience: Audience::Recipient,
            record: rec,
        }))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    /// A record that is gone ends its message; one with no end yet does not, and its end is no longer in time.
    #[test]
    fn a_message_ends_with_its_record_or_its_time() {
        let due = Due {
            while_in: vec![],
            still: Still::default(),
            until: Some("ends_at".into()),
            told: None,
            address: false,
        };
        let now = DateTime::UNIX_EPOCH;
        let with = |v| Record::from([("ends_at".to_string(), v)]);
        let holds = |r: Option<&Record>| due.holds(r, None, now, &json!({}));
        assert!(!holds(None), "a record that is GONE");
        assert!(holds(Some(&with(Value::Null))), "a record with NO END");
        assert!(!holds(Some(&with(Value::Time(now)))), "its end has come");
        let later = now + chrono::TimeDelta::seconds(1);
        assert!(holds(Some(&with(Value::Time(later)))), "before its end");
    }
}
