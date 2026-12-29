//! A person proves a contact of their own record with a code (blueprint `unique_contacts.proven`, k-contact-unique). Part
//! of [`crate::contacts`]; the codes are the sign-up's (`identity::codes`): same table, settings, template and answers.
//! Nothing here names an entity, a field or a role.
//!
//! - **Only the person.** The caller sees the record and is the one it is about, acting as themself; anyone else is
//!   refused (403), and a record they do not see is not found.
//! - **The stored contact.** The code goes to what the record holds now, and counts for that record and that contact:
//!   a contact changed since has no code, and no proof (`contacts::unproved`).
//! - **One holder.** Where the agency keeps the contact to one person, a contact someone else has proved is not proved
//!   again, their family aside. The answer is the one of a wrong code, whoever holds it and whatever the caller sees.
//! - **Not a way to write to strangers.** One record asks for at most `identity.code_sends_per_hour` codes an hour, all
//!   addresses together, beside the hourly count of each address.
use kernel_api::{PortResult, Reason, Record, RecordId, RequestCtx, Value};
use manifest::ContactKind;

use crate::access::Residual;
use crate::catalog::{Table, UniqueContacts};
use crate::db::Param;
use crate::identity::codes::{self, IssuedCode};
use crate::integrity::Current;
use crate::query::Built;
use crate::session::{CONTENDED_RETRIES, unit};
use crate::{Kernel, KernelError, Session, automations};

pub(crate) const RECORD_SENDS: &str = "SELECT count(*) FROM signup_codes WHERE tenant_id = $1 AND account = $2 \
     AND sent_at > $3";

/// The contact a caller proves: their own row, locked, and where a code goes.
struct Own<'a> {
    t: &'a Table,
    u: &'a UniqueContacts,
    field: &'static str,
    kind: ContactKind,
    /// The timestamp of its proof.
    at: &'static str,
    cur: Current,
    value: String,
    channel: &'static str,
    address: String,
    /// Whose codes these are: this record's, never a sign-up's.
    account: String,
}

/// What the codes for a record's own contacts are kept under.
pub(crate) fn account(table: &str, id: uuid::Uuid) -> String {
    codes::digest(&["record", table, &id.to_string()])
}

impl Kernel {
    async fn contact_of_self(
        &self,
        s: &Session,
        ctx: &RequestCtx,
        entity: &str,
        id: RecordId,
        field: &str,
    ) -> Result<Own<'_>, KernelError> {
        let t = self.exposed(entity)?;
        self.module_gate(&s.tx, ctx.tenant, t).await?;
        let unknown = || KernelError::Invalid(Reason::new("field.unknown").with("field", field));
        let u = t.unique_contacts.as_ref().ok_or_else(unknown)?;
        let (field, kind) = *(u.fields.iter().find(|(f, _)| *f == field)).ok_or_else(unknown)?;
        let at = *u.proven.get(field).ok_or_else(unknown)?;
        let cur = self.current(s, ctx, t, id.0, None).await?;
        if !crate::self_edit::is_own_person(t, ctx, &cur) {
            return Err(KernelError::Forbidden);
        }
        let value = match cur.get(field) {
            Some(Value::Text(v)) => v.clone(),
            _ => String::new(),
        };
        let (channel, address) = match kind {
            ContactKind::Email => ("email", codes::address_of("email", &value)?),
            // `00` at the start is the `+` of a number, as uniqueness reads it.
            ContactKind::Phone => {
                let v = value.trim();
                let v = v.strip_prefix("00").map_or(v.into(), |r| format!("+{r}"));
                ("sms", codes::address_of("sms", &v)?)
            }
        };
        Ok(Own {
            account: account(t.name, id.0),
            t,
            u,
            field,
            kind,
            at,
            cur,
            value,
            channel,
            address,
        })
    }

    /// Makes a code for the contact `field` of the caller's own record, to send once.
    pub(crate) async fn issue_contact_code(
        &self,
        ctx: &RequestCtx,
        entity: &str,
        id: RecordId,
        field: &str,
    ) -> Result<IssuedCode, KernelError> {
        unit!(self, ctx, true, |s| {
            async {
                let own = self.contact_of_self(s, ctx, entity, id, field).await?;
                // The row's lock keeps two requests of one record from both reading the same count.
                let hour = self.clock.now(ctx.tenant) - chrono::Duration::hours(1);
                let sent: i64 =
                    s.tx.query(&Built {
                        sql: RECORD_SENDS.to_string(),
                        params: vec![
                            Param::Uuid(ctx.tenant.0),
                            Param::Text(own.account.clone()),
                            Param::Time(hour),
                        ],
                    })
                    .await?
                    .first()
                    .map_or(0, |r| r.get(0));
                if sent >= self.code_sends(s, ctx.tenant).await? {
                    return Err(crate::identity::refusal("identity.code_limit"));
                }
                self.issue_in(s, ctx.tenant, &own.account, own.channel, own.address)
                    .await
            }
            .await
        })
    }

    /// Checks `code` for the contact `field` of the caller's own record; a right one marks the contact proved.
    pub async fn check_contact_code(
        &self,
        ctx: &RequestCtx,
        entity: &str,
        id: RecordId,
        field: &str,
        code: &str,
    ) -> Result<(), KernelError> {
        // A refused try commits its count (the unit answers `Ok(Err)`), then answers.
        let r: Result<Result<(), KernelError>, KernelError> = unit!(self, ctx, true, |s| {
            async {
                let own = self.contact_of_self(s, ctx, entity, id, field).await?;
                let (account, channel) = (&own.account, own.channel);
                let checked = self
                    .check_in(s, ctx.tenant, account, channel, own.address.clone(), code)
                    .await?;
                if let Err(no) = checked {
                    return Ok(Err(no));
                }
                if self.proved_by_another(s, ctx, &own, id).await? {
                    return Ok(Err(crate::identity::refusal("identity.code_invalid")));
                }
                self.mark_proved(s, ctx, &own, id).await.map(Ok)
            }
            .await
        });
        r.and_then(|checked| checked)
    }

    async fn proved_by_another(
        &self,
        s: &Session,
        ctx: &RequestCtx,
        own: &Own<'_>,
        id: RecordId,
    ) -> Result<bool, KernelError> {
        if !self.unique_now(s, ctx, own.u, own.field).await? {
            return Ok(false);
        }
        let contact = (own.field, own.kind, own.value.as_str());
        let held = self
            .contact_holders(s, ctx, own.t, own.u, contact, &own.cur, id.0, true)
            .await?;
        Ok(!held.is_empty())
    }

    /// The proof's time, written by the kernel alone, with the trail and the event of any update.
    async fn mark_proved(
        &self,
        s: &Session,
        ctx: &RequestCtx,
        own: &Own<'_>,
        id: RecordId,
    ) -> Result<(), KernelError> {
        let now = Value::Time(self.clock.now(ctx.tenant));
        let proof = Record::from([(own.at.to_string(), now)]);
        let rec = self
            .apply(
                s,
                ctx,
                own.t,
                &own.cur,
                &Record::new(),
                &proof,
                false,
                &Residual::Always,
            )
            .await?;
        self.trail(&s.tx, ctx, own.t, id.0, "update", None, None, None)
            .await?;
        let ev = automations::WriteEvent {
            created: false,
            fields: [own.at.to_string()].into(),
            from: None,
            to: None,
            command: None,
        };
        self.plan_on_write(s, ctx, own.t, &ev, &rec).await
    }
}

impl crate::Dispatcher {
    /// Sends the caller a code to a contact of their own record: the kernel makes it, or refuses.
    pub async fn send_contact_code(
        &self,
        ctx: &RequestCtx,
        entity: &str,
        id: RecordId,
        field: &str,
    ) -> PortResult<()> {
        let issued = self
            .kernel()
            .issue_contact_code(ctx, entity, id, field)
            .await?;
        self.send_code(ctx.tenant, issued).await
    }
}
