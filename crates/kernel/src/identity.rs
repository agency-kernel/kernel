//! Who signs in (ADR 006, 018): an identity-provider subject is an Account (global, `accounts`), linked in each
//! agency to one Party (`account_links`, a kernel tenant table under RLS), whose memberships make it a principal.
//!
//! - [`Kernel::sign_in`] maps a verified subject to the actor of one tenant: no account is
//!   `identity.unknown_account`; an account without a link in the tenant, a linked Party without a membership, and a
//!   tenant that does not exist are all `identity.not_member` (the answer never says which tenants exist).
//! - [`Kernel::accept_invitation`] links the account on first sign-in. It runs the invitation table's one module-only
//!   command (the `invitations` core contract; the pack names it) as the sign-in callback
//!   (`system_webhook`), so the pack's lifecycle makes an invitation single-use (`identity.invitation_not_open`)
//!   and its guard makes it expire (`identity.invitation_expired`). In the same unit of work it checks the
//!   identity provider's verified email against the invitation's (`identity.invitation_email_mismatch`) and adds
//!   the link; a person or an account already linked in the tenant is `identity.already_linked`. Any refusal
//!   leaves the invitation open and no link.
//!
//! The caller verifies the token first (the server's OIDC verifier) and passes only what it proved: issuer,
//! subject, and an email only when the provider says it is verified.
use kernel_api::{
    ActorId, Cause, ListQuery, Op, Record, RecordId, RequestCtx, SYSTEM_ACTOR, TenantId, Value,
};
use uuid::Uuid;

use crate::access::Residual;
use crate::catalog::Table;
use crate::db::Param;
use crate::db::tx::TenantTx;
use crate::error::{DbResult, refused};
use crate::principal::{DELEGATIONS, MEMBERSHIPS, uuids};
use crate::query::Built;
use crate::session::{CONTENDED_RETRIES, Session, unit};
use crate::{Kernel, KernelError, db, query, text_of};

pub(crate) mod codes;
pub(crate) mod ends;
pub(crate) use ends::ends_at_unchanged;
mod children;
mod people;
pub(crate) use people::name_people;
mod family;
mod invite;
mod shown;
mod signup;
mod signup_open;

pub use codes::IssuedCode;
pub(crate) use codes::{CODE_CHANNELS, CODE_TEMPLATE};
pub use invite::PersonInvite;
use manifest::SYSTEM_ROLE_PREFIX;
pub use shown::InvitationShown;
pub use signup::SignupStatus;

/// The invitation blueprint's table (core contract) and the columns the kernel reads.
pub(crate) const INVITATIONS: &str = "invitations";
pub(crate) const INVITATION_COLUMNS: [&str; 4] = ["actor_id", "org_unit_id", "email", "expires_at"];
/// The input of the redeeming command that takes the round of the link opened.
const ROUND: &str = "round";
const LINKS: &str = "account_links";

/// The accounts table: platform data, not a tenant table (no `tenant_id`, no RLS; allow-listed in
/// `crates/fitness/allow.yaml` `platform_tables`). Emitted by `kernel::schema` at the top of the generated tenant schema
/// (`generated/tenant_tables.sql`), so a change to it is a new migration like any schema change.
pub(crate) const ACCOUNTS_SQL: &str = r#"-- Accounts (ADR 006, 018): one global sign-in per identity-provider subject. Platform data, not a tenant table: an
-- account is linked to one Party per agency in that agency's `account_links` (a kernel tenant table, under RLS), so
-- this table says only that the subject exists, never where. The app role reads it and adds an account when a
-- subject is first linked to a person; it never changes or removes one.
CREATE TABLE IF NOT EXISTS accounts (
  id uuid PRIMARY KEY,
  issuer text NOT NULL CHECK (issuer <> ''),
  subject text NOT NULL CHECK (subject <> ''),
  created_at timestamptz NOT NULL DEFAULT now(),
  UNIQUE (issuer, subject)
);
REVOKE ALL ON accounts FROM kernel_app;
GRANT SELECT, INSERT ON accounts TO kernel_app;
"#;

/// Live memberships of the person that sit inside the invitation's org unit (closure self links included).
const INVITEE_INSIDE: &str = concat!(
    "SELECT count(*) FROM memberships m, org_closure c \
     WHERE m.tenant_id = $1 AND c.tenant_id = $1 AND m.actor_id = $2 AND c.descendant = m.org_unit_id \
     AND c.ancestor = $3 AND ",
    crate::principal::live!("m", "$4")
);
/// Who created the invitation (its trail entry for the invitation table).
const INVITATION_CREATOR: &str = "SELECT actor_id, subject_id FROM trail WHERE tenant_id = $1 AND record_id = $2 \
     AND entity = $3 AND action = 'create' ORDER BY at LIMIT 1";
/// The account added in the redeem's own transaction, when the tenant's rows live in the shared database (shared
/// or own-schema placement): a refused or lost redeem then leaves no account behind.
const INSERT_ACCOUNT_IN_TX: &str = "INSERT INTO public.accounts (id, issuer, subject) VALUES ($1, $2, $3) \
     ON CONFLICT (issuer, subject) DO NOTHING";
const SELECT_ACCOUNT_IN_TX: &str =
    "SELECT id FROM public.accounts WHERE issuer = $1 AND subject = $2";

const SELECT_ACCOUNT: &str = "SELECT id FROM accounts WHERE issuer = $1 AND subject = $2";
const INSERT_ACCOUNT: &str = "INSERT INTO accounts (id, issuer, subject) VALUES ($1, $2, $3) \
     ON CONFLICT (issuer, subject) DO NOTHING";

/// The fixed SQL of this module (guardrails lint).
pub(crate) fn static_sql() -> Vec<&'static str> {
    vec![
        SELECT_ACCOUNT,
        INSERT_ACCOUNT,
        INVITEE_INSIDE,
        INVITATION_CREATOR,
        INSERT_ACCOUNT_IN_TX,
        SELECT_ACCOUNT_IN_TX,
        children::INSERT_CHILD,
        children::LIST_CHILD,
        invite::PERSON_LOCK,
        signup::TOP_UNITS,
        codes::SEND_LOCK,
        codes::RECENT_SENDS,
        codes::INSERT_CODE,
        codes::OPEN_CODES,
        codes::COUNT_ATTEMPT,
        codes::USE_CODE,
        ends::END_MEMBERSHIP,
        ends::ADMIN_END_LOCK,
    ]
}

fn fixed(tenant: TenantId, sql: &str, rest: Vec<Param>) -> Built {
    let mut params = vec![Param::Uuid(tenant.0)];
    params.extend(rest);
    Built {
        sql: sql.to_string(),
        params,
    }
}

pub(crate) fn refusal(code: &str) -> KernelError {
    KernelError::Refused(refused(code))
}

fn uuid_of(r: &Record, f: &str) -> Option<Uuid> {
    match r.get(f) {
        Some(Value::Uuid(u)) => Some(*u),
        _ => None,
    }
}

/// Emails compare without surrounding space and without case (the provider normalises neither the same way).
fn same_email(a: &str, b: &str) -> bool {
    let (a, b) = (a.trim(), b.trim());
    !a.is_empty() && a.eq_ignore_ascii_case(b)
}

impl Kernel {
    /// Checks the invitation contract when the pack has the table (a pack without it has no invitations).
    pub(crate) fn check_invitations(&self) -> Result<(), KernelError> {
        let Some(t) = self.catalog.table(INVITATIONS) else {
            return Ok(());
        };
        for c in INVITATION_COLUMNS {
            t.column(c)
                .ok_or_else(|| KernelError::Config(format!("{INVITATIONS}.{c} is required")))?;
        }
        self.redeem_command(t)?;
        Ok(())
    }

    /// The command that redeems an invitation: the table's one module-only command, whatever the pack calls it (a
    /// command name is the pack's, never the kernel's).
    pub(crate) fn redeem_command<'t>(&self, t: &'t Table) -> Result<&'t str, KernelError> {
        let mut only = t
            .commands
            .iter()
            .filter(|(_, c)| c.module_only)
            .map(|(n, _)| n.as_str());
        match (only.next(), only.next()) {
            (Some(n), None) => Ok(n),
            _ => Err(KernelError::Config(format!(
                "{INVITATIONS} needs exactly one module-only command (the one sign-in runs)"
            ))),
        }
    }

    /// The account of a subject, if one was ever linked.
    pub async fn account_of(
        &self,
        issuer: &str,
        subject: &str,
    ) -> Result<Option<Uuid>, KernelError> {
        let c = self
            .router
            .shared()
            .get()
            .await
            .map_err(|e| KernelError::Db(format!("pool: {e}")))?;
        let rows = c.query(SELECT_ACCOUNT, &[&issuer, &subject]).await.db()?;
        Ok(rows.first().map(|r| r.get::<_, Uuid>(0)))
    }

    /// The subject's account, added on first use (two first sign-ins at once get the same one).
    async fn account_for(&self, issuer: &str, subject: &str) -> Result<Uuid, KernelError> {
        if issuer.trim().is_empty() || subject.trim().is_empty() {
            return Err(refusal("identity.unknown_account"));
        }
        if let Some(a) = self.account_of(issuer, subject).await? {
            return Ok(a);
        }
        let c = self
            .router
            .shared()
            .get()
            .await
            .map_err(|e| KernelError::Db(format!("pool: {e}")))?;
        c.execute(INSERT_ACCOUNT, &[&Uuid::new_v4(), &issuer, &subject])
            .await
            .db()?;
        self.account_of(issuer, subject)
            .await?
            .ok_or_else(|| KernelError::Db("account not stored".into()))
    }

    async fn rows_where(
        &self,
        tx: &TenantTx,
        t: &Table,
        tenant: TenantId,
        field: &str,
        id: Uuid,
    ) -> Result<Vec<Record>, KernelError> {
        let q = ListQuery::default()
            .filter(field, Op::Eq, Value::Uuid(id))
            .limit(self.limits.memberships);
        let rows = tx
            .query(&query::select_list(
                t,
                tenant,
                &q,
                &Residual::Always,
                self.limits.list,
            )?)
            .await?;
        rows.iter().map(|r| db::decode(t, r)).collect()
    }

    /// The actor a verified subject signs in as in `tenant`.
    pub async fn sign_in(
        &self,
        tenant: TenantId,
        issuer: &str,
        subject: &str,
    ) -> Result<ActorId, KernelError> {
        let account = self
            .account_of(issuer, subject)
            .await?
            .ok_or_else(|| refusal("identity.unknown_account"))?;
        let tx = match self.begin(tenant, false).await {
            Err(KernelError::UnknownTenant) => return Err(refusal("identity.not_member")),
            r => r?,
        };
        let r = async {
            let links = self
                .rows_where(&tx, self.internal(LINKS)?, tenant, "account_id", account)
                .await?;
            let actor = links
                .first()
                .and_then(|l| uuid_of(l, "actor_id"))
                .ok_or_else(|| refusal("identity.not_member"))?;
            if actor == SYSTEM_ACTOR.0 || self.automation_role(ActorId(actor)).is_some() {
                return Err(refusal("identity.not_member"));
            }
            // Live memberships only: a person whose roles have all ended signs in as nobody (lesson id-4).
            let members = self
                .live_memberships(
                    &tx,
                    tenant,
                    actor,
                    &crate::access::Residual::Always,
                    self.limits.memberships,
                )
                .await?;
            // System roles belong to system principals only: a person holding nothing else is nobody.
            if !members
                .iter()
                .any(|m| text_of(m, "role").is_some_and(|r| !r.starts_with(SYSTEM_ROLE_PREFIX)))
            {
                return Err(refusal("identity.not_member"));
            }
            Ok(ActorId(actor))
        }
        .await;
        let _ = tx.rollback().await;
        r
    }

    /// Refuses an invitation for a person the inviter may not hand a sign-in to: the person must hold a membership
    /// inside the invitation's org unit (or below it), and every membership they hold must be within the inviter's
    /// reach (kernel `reach`: one single membership of the inviter ranks at least as high and manages its unit and
    /// scope).
    /// Checked when the invitation is created and again when it is redeemed, so an invitation naming someone else
    /// (a director, wherever seated; a person of another site) never links.
    /// A sign-up accept (`signup`) checks the same with no unit (`org_unit` `None`): the reach rules alone.
    pub(crate) async fn check_invitee(
        &self,
        tx: &TenantTx,
        tenant: TenantId,
        inviter: Uuid,
        // The inviter acts for someone else (`actor != subject`): never tenant administration, as for
        // `require_tenant_wide`.
        acting_for: bool,
        org_unit: Option<Uuid>,
        actor: Uuid,
    ) -> Result<(), KernelError> {
        let out = || refusal("identity.invitee_out_of_scope");
        // The system principal and automation principals are never people (lesson id-9).
        if actor == SYSTEM_ACTOR.0 || self.automation_role(ActorId(actor)).is_some() {
            return Err(out());
        }
        // An invitation's person sits inside its unit; a sign-up accept names no unit (`None`): only the reach counts.
        let inside = match org_unit {
            Some(org_unit) => tx
                .query(&fixed(
                    tenant,
                    INVITEE_INSIDE,
                    vec![
                        Param::Uuid(actor),
                        Param::Uuid(org_unit),
                        Param::Time(self.clock.now(tenant)),
                    ],
                ))
                .await?
                .first()
                .map_or(0, |r| r.get::<_, i64>(0)),
            None => 1,
        };
        let rows = self
            .rows_where(tx, self.internal(MEMBERSHIPS)?, tenant, "actor_id", actor)
            .await?;
        // Every membership is checked: a person with more than the read cap cannot be vouched for.
        if inside == 0 || rows.is_empty() || rows.len() as u64 >= u64::from(self.limits.memberships)
        {
            return Err(out());
        }
        // One single membership of the inviter must reach every membership of the person (children and the records
        // naming them included) and every record naming the person (provider, author, beneficiary...).
        let mut vouched = false;
        let unlimited = self.unit_unlimited_roles(tx, tenant).await?;
        for g in self.memberships_of(tx, tenant, inviter).await? {
            let mut all = self
                .records_inside(tx, tenant, &[actor], &uuids(g.get("scope")))
                .await?;
            for m in &rows {
                if !all {
                    break;
                }
                all = self.reaches_via(tx, tenant, &unlimited, &g, m).await?;
            }
            if all {
                vouched = true;
                break;
            }
        }
        if !vouched {
            return Err(out());
        }
        // A person who is a tenant-wide admin (an admin role over every unit) is invited by a tenant-wide admin only,
        // as only one makes one (`membership.admin_grant`): otherwise a manager would invite an unlinked network
        // admin with an address they control and sign in as them (review of lane KD4's memberships edge).
        let mut admin_invitee = false;
        for m in &rows {
            if self.tenant_wide_admin(tx, tenant, m).await? {
                admin_invitee = true;
                break;
            }
        }
        if admin_invitee {
            if acting_for {
                return Err(out());
            }
            let mut admin_inviter = false;
            for g in self.memberships_of(tx, tenant, inviter).await? {
                if self.tenant_wide_admin(tx, tenant, &g).await? {
                    admin_inviter = true;
                    break;
                }
            }
            if !admin_inviter {
                return Err(out());
            }
        }
        // A delegation lets its holder act for its subject (`check_acting_for`), an authority no membership shows:
        // a person holding any is not invited this way (an administrator links them).
        if let Some(dt) = self.catalog.table(DELEGATIONS)
            && !self
                .rows_where(tx, dt, tenant, "actor_id", actor)
                .await?
                .is_empty()
        {
            return Err(out());
        }
        Ok(())
    }

    /// A new invitation (the records create path): its person must be in the caller's reach (`check_invitee`).
    pub(crate) async fn check_new_invitation(
        &self,
        s: &Session,
        ctx: &RequestCtx,
        t: &Table,
        fields: &Record,
    ) -> Result<(), KernelError> {
        if t.name != INVITATIONS {
            return Ok(());
        }
        let (Some(unit), Some(actor)) =
            (uuid_of(fields, "org_unit_id"), uuid_of(fields, "actor_id"))
        else {
            return Err(refusal("identity.invitee_out_of_scope"));
        };
        self.check_invitee(
            &s.tx,
            ctx.tenant,
            ctx.actor.0,
            ctx.actor != ctx.subject,
            Some(unit),
            actor,
        )
        .await
    }

    /// Whether an invitation exists in `tenant` (visible to the sign-in callback): checked before the identity
    /// provider is asked anything about the caller, so a stream of made-up invitation ids costs the provider nothing.
    /// Missing, not visible, or no such tenant all answer `identity.not_member`, like an unknown tenant. Its state is
    /// not read here: it is judged after the email, so only the invitee learns whether it is still open.
    pub async fn invitation_exists(
        &self,
        tenant: TenantId,
        invitation: Uuid,
    ) -> Result<(), KernelError> {
        let t = self.exposed(INVITATIONS)?;
        let tx = match self.begin(tenant, false).await {
            Err(KernelError::UnknownTenant) => return Err(refusal("identity.not_member")),
            r => r?,
        };
        let r = async {
            let rows = tx
                .query(&query::select_by_id(
                    t,
                    tenant,
                    invitation,
                    &Residual::Always,
                )?)
                .await?;
            if rows.is_empty() {
                Err(refusal("identity.not_member"))
            } else {
                Ok(())
            }
        }
        .await;
        let _ = tx.rollback().await;
        r
    }

    /// Links the subject's account to the person an open invitation names, and closes the invitation.
    /// `verified_email` is the provider's email of the subject, passed only when the provider marks it verified.
    ///
    /// Order (each refusal leaves the invitation open, no link and no new account): an invitation that does not
    /// exist or is not visible answers exactly like a tenant that does not exist (`identity.not_member`); the
    /// email comes next, so someone who is not the invitee learns nothing about the invitation's state; then the
    /// invitee's scope against the inviter's (the invitation's creator, now); then the pack's `redeem` command
    /// (single use, expiry); then the links; the account is added last, only when everything else passed.
    ///
    /// `accept_invitation` is the first link sent (round 1); an app that names no round means it.
    pub async fn accept_invitation(
        &self,
        tenant: TenantId,
        invitation: Uuid,
        issuer: &str,
        subject: &str,
        verified_email: Option<&str>,
    ) -> Result<ActorId, KernelError> {
        let of = (tenant, invitation, 1);
        self.accept_invitation_round(of, issuer, subject, verified_email)
            .await
    }

    /// [`Kernel::accept_invitation`] through the link sent in `round`. The pack's command judges it when it declares
    /// the input `round`: an invitation sent again leaves only its newest link working.
    pub async fn accept_invitation_round(
        &self,
        (tenant, invitation, round): (TenantId, Uuid, i64),
        issuer: &str,
        subject: &str,
        verified_email: Option<&str>,
    ) -> Result<ActorId, KernelError> {
        if issuer.trim().is_empty() || subject.trim().is_empty() {
            return Err(refusal("identity.unknown_account"));
        }
        let by = Some((issuer, subject, verified_email));
        let (actor, _) = self.redeemed((tenant, invitation, round), by).await?;
        Ok(actor)
    }

    /// The redeem in one unit of work, `by` a subject (issuer, subject, verified email). With nobody, someone signed out
    /// only looks (`shown`): no address is asked, nothing is linked and the whole unit is rolled back.
    async fn redeemed(
        &self,
        (tenant, invitation, round): (TenantId, Uuid, i64),
        by: Option<(&str, &str, Option<&str>)>,
    ) -> Result<(ActorId, Option<InvitationShown>), KernelError> {
        let looking = by.is_none();
        let (issuer, subject, verified_email) = by.unwrap_or_default();
        let sys = RequestCtx::system(tenant, Cause::Webhook);
        let t = self.exposed(INVITATIONS)?;
        let redeem = self.redeem_command(t)?;
        let judged = t.commands[redeem].inputs.iter().any(|i| i.name == ROUND);
        let inputs: Record = judged
            .then(|| (ROUND.to_string(), Value::Int(round)))
            .into_iter()
            .collect();
        let existing = match looking {
            true => None,
            false => self.account_of(issuer, subject).await?,
        };
        let shared_db = self.shared_db(tenant).await?;
        // A block of its own: `unit!` returns early on a failed open (an unknown tenant), which maps below.
        let r = async {
            unit!(self, &sys, !looking, |s| {
                async {
                    let rows =
                        s.tx.query(&query::select_by_id(
                            t,
                            tenant,
                            invitation,
                            &Residual::Always,
                        )?)
                        .await?;
                    let rec = match rows.first() {
                        Some(row) => db::decode(t, row)?,
                        None => return Err(refusal("identity.not_member")),
                    };
                    if !verified_email
                        .zip(text_of(&rec, "email"))
                        .is_some_and(|(given, invited)| same_email(&invited, given))
                        && !looking
                    {
                        return Err(refusal("identity.invitation_email_mismatch"));
                    }
                    let missing =
                        |c: &str| KernelError::Config(format!("{INVITATIONS}: a row without {c}"));
                    let actor = uuid_of(&rec, "actor_id").ok_or_else(|| missing("actor_id"))?;
                    let unit =
                        Some(uuid_of(&rec, "org_unit_id").ok_or_else(|| missing("org_unit_id"))?);
                    let (creator, created_for) =
                        s.tx.query(&fixed(
                            tenant,
                            INVITATION_CREATOR,
                            vec![Param::Uuid(invitation), Param::Text(t.name.to_string())],
                        ))
                        .await?
                        .first()
                        .map(|r| (r.get::<_, Uuid>(0), r.get::<_, Uuid>(1)))
                        .ok_or_else(|| refusal("identity.invitee_out_of_scope"))?;
                    // The creator's memberships today: one who left, or whose reach shrank, no longer vouches.
                    // Judged as the creator acted when they created it: acting for someone else (the trail's subject)
                    // never vouches for a tenant-wide admin, at create or at redeem.
                    self.check_invitee(&s.tx, tenant, creator, creator != created_for, unit, actor)
                        .await?;
                    self.s_command(
                        s,
                        &sys,
                        INVITATIONS,
                        RecordId(invitation),
                        redeem,
                        inputs.clone(),
                        Record::new(),
                    )
                    .await?;
                    if looking {
                        let shown = self.shown(s, tenant, invitation, (actor, unit)).await?;
                        return Ok((ActorId(actor), Some(shown)));
                    }
                    self.link_account(s, tenant, issuer, subject, actor, existing, shared_db)
                        .await?;
                    Ok((ActorId(actor), None))
                }
                .await
            })
        }
        .await;
        match r {
            // An invitation that is missing or not visible, and a tenant that does not exist, answer alike.
            Err(KernelError::UnknownTenant | KernelError::NotFound) => {
                Err(refusal("identity.not_member"))
            }
            r => r,
        }
    }

    /// Whether the tenant's rows live in the shared database (shared or own-schema placement), where an account can be
    /// added in the tenant's own transaction. An unknown tenant answers `identity.not_member`.
    async fn shared_db(&self, tenant: TenantId) -> Result<bool, KernelError> {
        match self.router.route(tenant).await {
            Ok((_, place)) => Ok(!matches!(
                place.location,
                crate::placement::Location::Database { .. }
            )),
            Err(KernelError::UnknownTenant) => Err(refusal("identity.not_member")),
            Err(e) => Err(e),
        }
    }

    /// Links the subject's account (`existing`, or one added now) to `actor` in the session's tenant: one person per
    /// account and one account per person (unique indexes), else `identity.already_linked`. In a shared-database
    /// tenant the account is added in the same unit of work, so a refusal anywhere in it leaves no account behind.
    #[allow(clippy::too_many_arguments)]
    pub(crate) async fn link_account(
        &self,
        s: &Session,
        tenant: TenantId,
        issuer: &str,
        subject: &str,
        actor: Uuid,
        existing: Option<Uuid>,
        shared_db: bool,
    ) -> Result<(), KernelError> {
        let account = match existing {
            Some(a) => a,
            None if shared_db => {
                // Platform data, not a tenant table, written inside this unit of work.
                let (iss, sub) = (issuer.to_string(), subject.to_string());
                s.tx.query_platform(INSERT_ACCOUNT_IN_TX, &[&Uuid::new_v4(), &iss, &sub])
                    .await?;
                s.tx.query_platform(SELECT_ACCOUNT_IN_TX, &[&iss, &sub])
                    .await?
                    .first()
                    .map(|r| r.get::<_, Uuid>(0))
                    .ok_or_else(|| KernelError::Db("account not stored".into()))?
            }
            // An own-database tenant: the account goes to the shared database first (lesson id-5).
            None => self.account_for(issuer, subject).await?,
        };
        self.none_erased(s, tenant, vec![actor]).await?;
        let link = Record::from([
            ("account_id".to_string(), Value::Uuid(account)),
            ("actor_id".to_string(), Value::Uuid(actor)),
        ]);
        let (insert, _) = query::insert(self.internal(LINKS)?, tenant, &link)?;
        // A refusal rolls the whole unit back, the account row with it (shared-database tenants).
        if s.tx
            .query(&query::ignoring_duplicates(insert))
            .await?
            .is_empty()
        {
            return Err(refusal("identity.already_linked"));
        }
        Ok(())
    }

    /// Whether the subject's account is already linked to someone in the tenant (inside the caller's transaction).
    pub(crate) async fn linked_in(
        &self,
        tx: &TenantTx,
        tenant: TenantId,
        account: Option<Uuid>,
    ) -> Result<bool, KernelError> {
        let Some(account) = account else {
            return Ok(false);
        };
        Ok(!self
            .rows_where(tx, self.internal(LINKS)?, tenant, "account_id", account)
            .await?
            .is_empty())
    }
}
