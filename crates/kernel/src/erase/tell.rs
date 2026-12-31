//! What a pack does when an erase is asked (the trigger `erase_asked`): tell the person, with the day.
use std::collections::BTreeMap;

use kernel_api::{Record, TenantId, Value};
use manifest::{AutomationDecl, Trigger};
use uuid::Uuid;

use super::request::Erasure;
use crate::automations::{EventKind, JobEvent, JobKind, NewJob};
use crate::catalog::Table;
use crate::db::Param;
use crate::query::Built;
use crate::session::Session;
use crate::{Kernel, KernelError};

/// The messages of one request that no worker holds yet.
const UNTELL: &str = "DELETE FROM deliveries WHERE tenant_id = $1 AND flow = ANY($2) AND record_id = ANY($3) \
     AND state = 'pending' RETURNING id";
/// Held until the job commits: a request called off meanwhile waits, then takes back the messages the job wrote.
const STILL: &str = "SELECT id FROM erasures WHERE tenant_id = $1 AND person_id = ANY($2) AND ended_at IS NULL \
     FOR SHARE";
pub(super) const SQL: [&str; 2] = [UNTELL, STILL];

impl Kernel {
    /// The outbox flows that tell somebody their erase was asked, each with the table of their record. What is left of
    /// them, in a record's history or among the messages staff read, says so too: shown to who may erase the person only
    /// ([`Kernel::is_told_of_erase`]).
    pub(crate) fn erase_flows(&self) -> BTreeMap<String, String> {
        let mut out = BTreeMap::new();
        for (t, list) in self
            .automation_decls()
            .into_iter()
            .flat_map(|d| &d.by_table)
        {
            let asked = |a: &&AutomationDecl| matches!(a.trigger, Trigger::EraseAsked { .. });
            out.extend(list.iter().filter(asked).map(|a| (a.flow(), t.clone())));
        }
        out
    }

    /// Plans the automations of the request `e` about `who`, in its transaction. The job is keyed by both: who asks again
    /// tells nobody again, and a person whose record had no account when it was asked is told once it has one.
    pub(super) async fn erase_tell(
        &self,
        s: &Session,
        tenant: TenantId,
        t: &Table,
        record: Uuid,
        who: Uuid,
        e: &Erasure,
    ) -> Result<(), KernelError> {
        let (Some(d), Some((by, at)), Some(due)) = (self.automation_decls(), e.asked, e.due_at)
        else {
            return Ok(());
        };
        let of_table = d.by_table.get(t.name).into_iter().flatten();
        for a in of_table.filter(|a| matches!(a.trigger, Trigger::EraseAsked { .. })) {
            let job = NewJob {
                kind: JobKind::Run,
                spec: a,
                key: format!("ev/{}/{}/{who}", a.id, e.id),
                table: t.name,
                record: Some(record),
                event: JobEvent {
                    actor: Some(by),
                    at: Some(due.to_rfc3339()),
                    ..JobEvent::of(EventKind::EraseAsked)
                },
                depth: s.job_depth(),
                next_at: crate::automations::asap(),
                planned_at: at,
                dead: None,
            };
            self.insert_job(&s.tx, tenant, job).await?;
        }
        Ok(())
    }

    /// A write that linked the record of a person to an account: an erase asked before that is told to them now.
    pub(crate) async fn erase_tell_linked(
        &self,
        s: &Session,
        tenant: TenantId,
        t: &Table,
        before: &Record,
        rec: &Record,
    ) -> Result<(), KernelError> {
        let Some(ps) = &t.person_status else {
            return Ok(());
        };
        let (Some(Value::Uuid(who)), Some(Value::Uuid(id))) =
            (rec.get(ps.by), rec.get(t.id_column))
        else {
            return Ok(());
        };
        if before.get(ps.by) == rec.get(ps.by) {
            return Ok(());
        }
        let ids = self.everyone_they_are(s, tenant, *who).await?;
        let last = self.erase_last(s, tenant, &ids).await?;
        match last.filter(|e| e.ended_at.is_none()) {
            Some(e) => self.erase_tell(s, tenant, t, *id, *who, &e).await,
            None => Ok(()),
        }
    }

    /// Takes back what still waits to be sent of a request that was called off. What has left, has left.
    pub(super) async fn erase_untell(
        &self,
        s: &Session,
        tenant: TenantId,
        person: Uuid,
    ) -> Result<(), KernelError> {
        let ids = self.everyone_they_are(s, tenant, person).await?;
        let params = vec![
            Param::Uuid(tenant.0),
            Param::TextArray(self.erase_flows().into_keys().collect()),
            Param::UuidArray(ids),
        ];
        let sql = UNTELL.to_string();
        s.tx.query(&Built { sql, params }).await.map(drop)
    }

    /// Whether the request a job was planned for still waits: one called off is nothing to tell. And whether it was planned
    /// for the account the record has now: another job tells the one linked since.
    pub(crate) async fn erase_still_asked(
        &self,
        s: &Session,
        tenant: TenantId,
        t: &Table,
        rec: &Record,
        (key, ev): (&str, &JobEvent),
    ) -> Result<bool, KernelError> {
        let of = |field: &str| match rec.get(field) {
            Some(Value::Uuid(id)) => Some(*id),
            _ => None,
        };
        let who = t.person_status.as_ref().and_then(|p| of(p.by));
        let Some(who) = who.or_else(|| of(t.id_column)) else {
            return Ok(false);
        };
        if !key.ends_with(&who.to_string()) {
            return Ok(false);
        }
        let ids = self.everyone_they_are(s, tenant, who).await?;
        let params = vec![Param::Uuid(tenant.0), Param::UuidArray(ids.clone())];
        let sql = STILL.to_string();
        s.tx.query(&Built { sql, params }).await?;
        let last = self.erase_last(s, tenant, &ids).await?;
        let waits = last.filter(|e| e.ended_at.is_none() && e.started_at.is_none());
        Ok(waits.and_then(|e| e.due_at).map(|d| d.to_rfc3339()) == ev.at)
    }
}
