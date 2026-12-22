//! Self sign-up (f-self-signup): a person signed in with the identity provider asks to join an agency on their own,
//! and a coordinator accepts the request for a person of their reach, which links the sign-in.
//!
//! - [`Kernel::request_signup`] files a request (the `signups` core contract; the pack names its commands) as the
//!   identity callback (`system_webhook`). An agency that does not exist, one whose `identity.self_signup` is off,
//!   one without a single top org unit and a pack without the table all answer `identity.not_member`, like sign-in:
//!   the answer never says which agencies exist or allow it. Then a sign-in without a verified email is
//!   `identity.signup_email_unverified`, one already linked in the agency `identity.already_linked`, and a second
//!   open request of the same subject `identity.signup_pending` (a partial unique index, so two at once cannot
//!   both pass). The requester gives only the create fields the kernel does not own (`field.not_creatable`
//!   otherwise): the agency, provider subject and verified email are the kernel's, never the caller's.
//! - Accepting a request (the table's one module-only command, which links the sign-in) is the kernel's accept, in a
//!   later change; until then a request is filed, listed, read and declined only.
use kernel_api::{Cause, ConfigKey, Reason, Record, RecordId, RequestCtx, TenantId, Value};
use uuid::Uuid;

use super::{refusal, uuid_of};
use crate::catalog::Table;
use crate::db::Param;
use crate::query::Built;
use crate::records::invalid_all;
use crate::session::{CONTENDED_RETRIES, unit};
use crate::{Kernel, KernelError};

/// The sign-up blueprint's table (core contract) and the columns the kernel sets and reads.
pub(crate) const SIGNUP_TABLE: &str = "signups";
/// Set by the kernel only: a requester naming one is refused (`field.not_creatable`).
const KERNEL_SET: [&str; 5] = ["org_unit_id", "issuer", "subject", "email", "actor_id"];
/// Whether an agency takes sign-ups (registry: bool, off by default; pack and tenant may turn it on).
pub(crate) const SELF_SIGNUP: ConfigKey = ConfigKey("identity.self_signup");
/// The agency's top org units: those with no ancestor but themself in the closure (one only takes requests).
pub(crate) const TOP_UNITS: &str = "SELECT descendant FROM org_closure WHERE tenant_id = $1 \
     GROUP BY descendant HAVING count(*) = 1";

impl Kernel {
    /// Checks the sign-up contract when the pack has the table (a pack without it takes no sign-ups): the kernel's
    /// columns, a create no generic path offers, updates that cannot touch the kernel's columns, and exactly one
    /// module-only command with an `actor_id` input (the accept).
    pub(crate) fn check_signups(&self) -> Result<(), KernelError> {
        let Some(t) = self.catalog.table(SIGNUP_TABLE) else {
            return Ok(());
        };
        let bad = |m: &str| KernelError::Config(format!("the sign-up table: {m}"));
        for c in KERNEL_SET {
            t.column(c)
                .ok_or_else(|| bad(&format!("{c} is required")))?;
        }
        if !t.create_module_only {
            return Err(bad(
                "create must be module_only (only the kernel files a request)",
            ));
        }
        match &t.update_fields {
            Some(f) if !f.iter().any(|f| KERNEL_SET.contains(&f.as_str())) => {}
            _ => {
                return Err(bad(
                    "update.fields must be listed and leave out the kernel's columns",
                ));
            }
        }
        self.accept_command(t)?;
        Ok(())
    }

    /// The command that accepts a request: the table's one module-only command, with an `actor_id` input.
    fn accept_command<'t>(&self, t: &'t Table) -> Result<&'t str, KernelError> {
        let mut only = t.commands.iter().filter(|(_, c)| c.module_only);
        match (only.next(), only.next()) {
            (Some((n, c)), None) if c.inputs.iter().any(|i| i.name == "actor_id") => Ok(n),
            _ => Err(KernelError::Config(
                "the sign-up table needs exactly one module-only command, with an actor_id input (the one that links)".into(),
            )),
        }
    }

    /// Files a sign-up request of a verified subject in `tenant`; returns its id. `verified_email` is the provider's
    /// email, passed only when the provider marks it verified; `inputs` are the requester's own fields.
    pub async fn request_signup(
        &self,
        tenant: TenantId,
        issuer: &str,
        subject: &str,
        verified_email: Option<&str>,
        inputs: Record,
    ) -> Result<RecordId, KernelError> {
        if issuer.trim().is_empty() || subject.trim().is_empty() {
            return Err(refusal("identity.unknown_account"));
        }
        let closed = || refusal("identity.not_member");
        let Some(t) = self.catalog.table(SIGNUP_TABLE).filter(|t| t.exposed) else {
            return Err(closed());
        };
        // The requester's own fields only: never the agency's unit, the subject, the email or the person.
        let allowed = t.create_fields.as_deref().unwrap_or_default();
        invalid_all(
            inputs
                .keys()
                .filter(|f| KERNEL_SET.contains(&f.as_str()) || !allowed.contains(f))
                .map(|f| Reason::new("field.not_creatable").with("field", f.as_str()))
                .collect(),
        )?;
        let existing = self.account_of(issuer, subject).await?;
        let sys = RequestCtx::system(tenant, Cause::Webhook);
        let r = async {
            unit!(self, &sys, true, |s| {
                async {
                    if self.setting_in(&s.tx, tenant, SELF_SIGNUP).await? != serde_json::json!(true)
                    {
                        return Err(closed());
                    }
                    let tops =
                        s.tx.query(&Built {
                            sql: TOP_UNITS.to_string(),
                            params: vec![Param::Uuid(tenant.0)],
                        })
                        .await?;
                    let [top] = tops.as_slice() else {
                        return Err(closed());
                    };
                    let top: Uuid = top.get(0);
                    let email = verified_email
                        .map(str::trim)
                        .filter(|e| !e.is_empty())
                        .ok_or_else(|| refusal("identity.signup_email_unverified"))?;
                    if self.linked_in(&s.tx, tenant, existing).await? {
                        return Err(refusal("identity.already_linked"));
                    }
                    let mut fields = inputs.clone();
                    fields.extend([
                        ("org_unit_id".to_string(), Value::Uuid(top)),
                        ("issuer".to_string(), Value::Text(issuer.to_string())),
                        ("subject".to_string(), Value::Text(subject.to_string())),
                        ("email".to_string(), Value::Text(email.to_string())),
                    ]);
                    let rec = self.s_create(s, &sys, SIGNUP_TABLE, fields).await?;
                    uuid_of(&rec, t.id_column)
                        .map(RecordId)
                        .ok_or_else(|| KernelError::Db("a request without id".into()))
                }
                .await
            })
        }
        .await;
        match r {
            Err(KernelError::UnknownTenant) => Err(closed()),
            r => r,
        }
    }
}
