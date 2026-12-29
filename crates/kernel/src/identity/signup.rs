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
//! - Terms consent: the requester names the terms version they accepted (`terms_version`); it must be the agency's
//!   current one (config `identity.terms_version`), else `identity.signup_terms_outdated`, and the kernel stamps
//!   `terms_accepted_at`. An agency with no terms version takes no requests (`identity.not_member`): a request is never
//!   filed without a consent to a known text. One with a version but no address of its text (`identity.terms_url`)
//!   takes none either (`identity.signup_terms_unpublished`, kmob #147): the person must be able to read what they
//!   accept, and an old client that shows no link cannot get round it. The consent is never updatable.
//! - [`Kernel::signup_status`] answers the screen a requester sees before and after asking (k-signup-screen): the
//!   agency's current terms version, the address of its text (none when unpublished: the form then says sign-up is not
//!   open yet and posts nothing) and the subject's own open request, if any. It closes exactly like a request
//!   (`identity.not_member` for an agency that does not exist, takes no sign-ups, has no single top unit or no terms
//!   version; `identity.already_linked` for a subject linked there) and says nothing else about the agency.
//! - [`Kernel::accept_signup`] runs the table's one module-only command as the caller (their access rules, the
//!   lifecycle: an open request only), then checks the chosen person exactly as an invitation's, without a unit
//!   (`check_invitee`: every membership in one membership's reach of the caller, a tenant-wide admin only by one, nobody
//!   holding a delegation), then links the requester's account to that person in the same unit of work. Any refusal
//!   leaves the request open, no link and no account. Accepting gives no more than an invitation the same
//!   coordinator could send to the request's email.
use kernel_api::{
    ActorId, Cause, ConfigKey, ListQuery, Op, PortError, PortResult, Reason, Record, RecordId,
    RequestCtx, TenantId, Value,
};
use uuid::Uuid;

use super::{refusal, text_of, uuid_of};
use crate::access::Residual;
use crate::catalog::Table;
use crate::db::Param;
use crate::db::tx::TenantTx;
use crate::query::Built;
use crate::records::invalid_all;
use crate::session::{CONTENDED_RETRIES, unit};
use crate::{Kernel, KernelError, db, query};

/// The sign-up blueprint's table (core contract) and the columns the kernel sets and reads.
pub(crate) const SIGNUP_TABLE: &str = "signups";
/// Set by the kernel only: a requester naming one is refused (`field.not_creatable`).
const KERNEL_SET: [&str; 6] = [
    "org_unit_id",
    "issuer",
    "subject",
    "email",
    "actor_id",
    "terms_accepted_at",
];
/// The terms version the requester accepted: theirs to give, checked against the agency's, never updatable.
const TERMS: &str = "terms_version";
/// The agency's current terms version (registry: text, empty by default; no version = no requests).
pub(crate) const TERMS_VERSION: ConfigKey = ConfigKey("identity.terms_version");
/// The address of the agency's terms text (registry: https_url, tenant only, empty by default; none = no requests).
pub(crate) const TERMS_URL: ConfigKey = ConfigKey("identity.terms_url");
/// Whether an agency takes sign-ups (registry: bool, off by default; pack and tenant may turn it on).
pub(crate) const SELF_SIGNUP: ConfigKey = ConfigKey("identity.self_signup");
/// The agency's top org units: those with no ancestor but themself in the closure (one only takes requests).
pub(crate) const TOP_UNITS: &str = "SELECT descendant FROM org_closure WHERE tenant_id = $1 \
     GROUP BY descendant HAVING count(*) = 1";

/// The screen's answer before and after asking to join (`Kernel::signup_status`): the agency's current terms version
/// (what the requester consents to) and the id of the subject's own open request, if any.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SignupStatus {
    pub terms_version: String,
    /// The terms text's address; `None` while the agency has published none (no request is taken then).
    pub terms_url: Option<String>,
    pub open_request: Option<Uuid>,
}

impl Kernel {
    /// Checks the sign-up contract when the pack has the table (a pack without it takes no sign-ups): the kernel's
    /// columns, a create no generic path offers, updates that cannot touch the kernel's columns, and exactly one
    /// module-only command with an `actor_id` input (the accept).
    pub(crate) fn check_signups(&self) -> Result<(), KernelError> {
        let Some(t) = self.catalog.table(SIGNUP_TABLE) else {
            return Ok(());
        };
        let bad = |m: &str| KernelError::Config(format!("the sign-up table: {m}"));
        for c in KERNEL_SET.into_iter().chain([TERMS]) {
            t.column(c)
                .ok_or_else(|| bad(&format!("{c} is required")))?;
        }
        if !t.create_module_only {
            return Err(bad(
                "create must be module_only (only the kernel files a request)",
            ));
        }
        match &t.update_fields {
            Some(f)
                if !f
                    .iter()
                    .any(|f| KERNEL_SET.contains(&f.as_str()) || f == TERMS) => {}
            _ => {
                return Err(bad(
                    "update.fields must be listed and leave out the kernel's columns",
                ));
            }
        }
        self.accept_command(t)?;
        // The code's message (`identity::codes`): the variable `code`, as text, and nothing else; no agency can switch
        // it off, as nobody could ask to join then.
        let template = self
            .config
            .as_ref()
            .and_then(|c| c.messaging.templates.get(super::CODE_TEMPLATE));
        if !template.is_some_and(|tp| {
            tp.variables.len() == 1
                && tp.variables.get("code") == Some(&manifest::VarType::Text)
                && tp.shows == ["code"]
                && tp.required
        }) {
            return Err(bad(&format!(
                "the template {} must declare one variable, `code: text`, show it (`shows: [code]`) and be `required`",
                super::CODE_TEMPLATE
            )));
        }
        Ok(())
    }

    /// The command that accepts a request: the table's one module-only command, with an `actor_id` input.
    pub(super) fn accept_command<'t>(&self, t: &'t Table) -> Result<&'t str, KernelError> {
        let mut only = t.commands.iter().filter(|(_, c)| c.module_only);
        match (only.next(), only.next()) {
            (Some((n, c)), None) if c.inputs.iter().any(|i| i.name == "actor_id") => Ok(n),
            _ => Err(KernelError::Config(
                "the sign-up table needs exactly one module-only command, with an actor_id input (the one that links)".into(),
            )),
        }
    }

    /// The requester's fields from a request body (a JSON object), typed by the sign-up table; a pack without the
    /// table answers like an agency that takes no requests (`identity.not_member`).
    pub fn signup_fields(&self, body: &serde_json::Value) -> PortResult<Record> {
        let Some(t) = self.catalog.table(SIGNUP_TABLE).filter(|t| t.exposed) else {
            return Err(refusal("identity.not_member").into());
        };
        let Some(obj) = body.as_object() else {
            return Err(PortError::Invalid(
                Reason::new("field.wrong_type").with("field", "body"),
            ));
        };
        obj.iter()
            .map(|(k, v)| Ok((k.clone(), self.value_of(t.name, k, v)?)))
            .collect()
    }

    /// Whether the agency takes sign-ups, in the caller's transaction: `identity.self_signup` on, a single top org
    /// unit (where requests are filed) and a terms version; else `identity.not_member`, whichever is missing.
    /// Returns that unit and version.
    pub(crate) async fn takes_signups(
        &self,
        tx: &TenantTx,
        tenant: TenantId,
    ) -> Result<(Uuid, String), KernelError> {
        let closed = || refusal("identity.not_member");
        if self.setting_in(tx, tenant, SELF_SIGNUP).await? != serde_json::json!(true) {
            return Err(closed());
        }
        let tops = tx
            .query(&Built {
                sql: TOP_UNITS.to_string(),
                params: vec![Param::Uuid(tenant.0)],
            })
            .await?;
        let [top] = tops.as_slice() else {
            return Err(closed());
        };
        let top: Uuid = top.get(0);
        let terms = self.setting_in(tx, tenant, TERMS_VERSION).await?;
        let Some(terms) = terms.as_str().map(str::trim).filter(|v| !v.is_empty()) else {
            return Err(closed());
        };
        Ok((top, terms.to_string()))
    }

    /// Files a sign-up request of a verified subject in `tenant`; returns its id and whether it opened at once (the
    /// requester is in: `signup_open`). `verified_email` is the provider's email, passed only when the provider marks
    /// it verified; `inputs` are the requester's own fields.
    pub async fn request_signup(
        &self,
        tenant: TenantId,
        issuer: &str,
        subject: &str,
        verified_email: Option<&str>,
        inputs: Record,
    ) -> Result<(RecordId, bool), KernelError> {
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
        let shared_db = self.shared_db(tenant).await?;
        let sys = RequestCtx::system(tenant, Cause::Webhook);
        let r = async {
            unit!(self, &sys, true, |s| {
                async {
                    let (top, terms) = self.takes_signups(&s.tx, tenant).await?;
                    let terms = terms.as_str();
                    if self.terms_url_in(&s.tx, tenant).await?.is_none() {
                        return Err(refusal("identity.signup_terms_unpublished"));
                    }
                    if !matches!(inputs.get(TERMS), Some(Value::Text(v)) if v.trim() == terms) {
                        return Err(refusal("identity.signup_terms_outdated"));
                    }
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
                        (TERMS.to_string(), Value::Text(terms.to_string())),
                        (
                            "terms_accepted_at".to_string(),
                            Value::Time(self.clock.now(tenant)),
                        ),
                    ]);
                    let rec = self.s_create(s, &sys, SIGNUP_TABLE, fields.clone()).await?;
                    let id = uuid_of(&rec, t.id_column)
                        .ok_or_else(|| KernelError::Db("a request without id".into()))?;
                    // A type the agency opens at once lets the requester in now (`signup_open`).
                    let opened = self
                        .open_signup(
                            s, &sys, t, id, &fields, issuer, subject, existing, shared_db,
                        )
                        .await?;
                    Ok((RecordId(id), opened.is_some()))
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

    /// What a subject may know before and after asking to join `tenant`: the agency's terms version and their own
    /// open request. Read as the identity callback in a unit that keeps nothing; closes like [`Self::request_signup`].
    pub async fn signup_status(
        &self,
        tenant: TenantId,
        issuer: &str,
        subject: &str,
    ) -> Result<SignupStatus, KernelError> {
        if issuer.trim().is_empty() || subject.trim().is_empty() {
            return Err(refusal("identity.unknown_account"));
        }
        let closed = || refusal("identity.not_member");
        let Some(t) = self.catalog.table(SIGNUP_TABLE).filter(|t| t.exposed) else {
            return Err(closed());
        };
        let existing = self.account_of(issuer, subject).await?;
        let sys = RequestCtx::system(tenant, Cause::Webhook);
        let r = async {
            unit!(self, &sys, false, |s| {
                async {
                    let takes = self.setting_in(&s.tx, tenant, SELF_SIGNUP).await?;
                    if takes.as_bool() != Some(true) {
                        return Err(closed());
                    }
                    let tops =
                        s.tx.query(&Built {
                            sql: TOP_UNITS.to_string(),
                            params: vec![Param::Uuid(tenant.0)],
                        })
                        .await?;
                    if tops.len() != 1 {
                        return Err(closed());
                    }
                    let terms = self.setting_in(&s.tx, tenant, TERMS_VERSION).await?;
                    let version = match terms.as_str().map(str::trim) {
                        Some(v) if !v.is_empty() => v,
                        _ => return Err(closed()),
                    };
                    let linked = self.linked_in(&s.tx, tenant, existing).await?;
                    if linked {
                        return Err(refusal("identity.already_linked"));
                    }
                    let text = |v: &str| Value::Text(v.to_string());
                    let mut q = ListQuery::default()
                        .filter("issuer", Op::Eq, text(issuer))
                        .filter("subject", Op::Eq, text(subject))
                        .limit(1);
                    // Open: still in the lifecycle's first state (the pack names it; an answered one has left it).
                    if let Some(l) = &t.lifecycle {
                        q = q.filter(&l.field, Op::Eq, text(&l.initial));
                    }
                    let rows =
                        s.tx.query(&query::select_list(
                            t,
                            tenant,
                            &q,
                            &Residual::Always,
                            self.limits.list,
                        )?)
                        .await?;
                    let open = match rows.first() {
                        Some(r) => uuid_of(&db::decode(t, r)?, t.id_column),
                        None => None,
                    };
                    Ok(SignupStatus {
                        terms_version: version.to_string(),
                        terms_url: self.terms_url_in(&s.tx, tenant).await?,
                        open_request: open,
                    })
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

    /// The address of the agency's terms text, `None` when empty (the registry checks its shape when it is set).
    async fn terms_url_in(
        &self,
        tx: &crate::db::tx::TenantTx,
        tenant: TenantId,
    ) -> Result<Option<String>, KernelError> {
        let v = self.setting_in(tx, tenant, TERMS_URL).await?;
        Ok(v.as_str()
            .map(str::trim)
            .filter(|u| !u.is_empty())
            .map(str::to_string))
    }

    /// Accepts a pending sign-up request as `ctx` and links its requester to `actor`; returns that person.
    ///
    /// Order (each refusal leaves the request open, no link and no new account): the pack's accept command as the
    /// caller (a request they cannot see is not found, one they may not change forbidden, one already answered
    /// `identity.signup_not_pending`); then the person against the caller's reach (`identity.invitee_out_of_scope`);
    /// then the link (`identity.already_linked`); the account is added last.
    pub async fn accept_signup(
        &self,
        ctx: &RequestCtx,
        signup: Uuid,
        actor: Uuid,
    ) -> Result<ActorId, KernelError> {
        let t = self.exposed(SIGNUP_TABLE)?;
        let accept = self.accept_command(t)?;
        let shared_db = self.shared_db(ctx.tenant).await?;
        unit!(self, ctx, true, |s| {
            async {
                self.s_command(
                    s,
                    ctx,
                    SIGNUP_TABLE,
                    RecordId(signup),
                    accept,
                    Record::from([("actor_id".to_string(), Value::Uuid(actor))]),
                    Record::new(),
                )
                .await?;
                self.check_invitee(
                    &s.tx,
                    ctx.tenant,
                    ctx.actor.0,
                    ctx.actor != ctx.subject,
                    None,
                    actor,
                )
                .await?;
                // The command's answer is masked for the caller: the requester's subject is read from the row.
                let rows =
                    s.tx.query(&query::select_by_id(
                        t,
                        ctx.tenant,
                        signup,
                        &Residual::Always,
                    )?)
                    .await?;
                let row = db::decode(t, rows.first().ok_or(KernelError::NotFound)?)?;
                let missing =
                    |c: &str| KernelError::Config(format!("{SIGNUP_TABLE}: a row without {c}"));
                let issuer = text_of(&row, "issuer").ok_or_else(|| missing("issuer"))?;
                let subject = text_of(&row, "subject").ok_or_else(|| missing("subject"))?;
                let existing = self.account_of(&issuer, &subject).await?;
                self.link_account(s, ctx.tenant, &issuer, &subject, actor, existing, shared_db)
                    .await?;
                Ok(ActorId(actor))
            }
            .await
        })
    }
}
