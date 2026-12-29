//! A sign-up opened at once (f-self-signup): an agency that lists a request's type in `identity.signup_opens` lets the
//! requester in without a coordinator's accept, as the sign-up blueprint's `open` block declares.
//!
//! In the request's own unit of work (`Kernel::request_signup`), after the request is filed: the kernel mints the
//! requester's user id, gives them a membership at the request's org unit in the type's role (the kernel's own write,
//! as a guardian's child gets one), creates their own record (the pack's access rules, rules and references decide it
//! as for any create; the kernel sets its actor field) and links their sign-in. Last, the pack's accept command runs,
//! so the request reads as approved for that person. Any refusal rolls everything back, the request with it: nobody is
//! left half in (only an own-database tenant's shared account row stays, written first on its own connection).
//!
//! The opening runs as the pack's declared principal (`open.run_as`), so its policies name that role alone and not the
//! identity callback, which other webhooks share.
//!
//! The role of every type is checked when the pack loads and again on every open, as the role order and the admin roles
//! keep a platform level: one the pack lists in `identity.signup_roles` (pack only: the roles nobody's accept may grant)
//! and ranked below every role of `admin.roles`.
use kernel_api::{ConfigKey, Record, RecordId, RequestCtx, Value};
use uuid::Uuid;

use super::signup::SIGNUP_TABLE;
use crate::catalog::Table;
use crate::config::ADMIN_ROLES;
use crate::db::Param;
use crate::principal::MEMBERSHIPS;
use crate::query::Built;
use crate::session::Session;
use crate::{Kernel, KernelError};

/// The request types an agency opens at once (registry: text_list, empty by default: every request waits).
pub(crate) const SIGNUP_OPENS: ConfigKey = ConfigKey("identity.signup_opens");
/// The roles an opened request may get (registry: text_list, pack only, empty by default: no type opens).
pub(crate) const SIGNUP_ROLES: ConfigKey = ConfigKey("identity.signup_roles");

/// The requester's membership: the kernel's own write, at the request's org unit, with no scope and no children (the
/// same row as a guardian's child gets).
use super::children::INSERT_CHILD as INSERT_MEMBER;

impl Kernel {
    /// Refuses an `open` block on any table but the sign-up table, and a type role the pack does not list in
    /// `identity.signup_roles`, that is no role of the role order or that does not rank below every admin role. The
    /// membership is the kernel's own write and skips the record rules, so such a role would let anyone in as staff.
    pub(crate) fn check_signup_open(&self) -> Result<(), KernelError> {
        for t in self.catalog.tables() {
            let Some((o, _)) = &t.open else { continue };
            let bad = |m: String| KernelError::Config(format!("{}: let in at once: {m}", t.name));
            if t.name != SIGNUP_TABLE {
                return Err(bad(format!(
                    "only the {SIGNUP_TABLE} table lets a request in at once"
                )));
            }
            let admins = self.base_setting(ADMIN_ROLES.0)?;
            let admins: Vec<&str> = admins
                .as_array()
                .into_iter()
                .flatten()
                .filter_map(|r| r.as_str())
                .collect();
            let granted = self.base_setting(SIGNUP_ROLES.0)?;
            for (name, ty) in &o.types {
                let listed = (granted.as_array().into_iter().flatten())
                    .any(|r| r.as_str() == Some(&ty.role));
                if !listed {
                    return Err(bad(format!(
                        "{name}: {} is not a role sign-ups may grant ({})",
                        ty.role, SIGNUP_ROLES.0
                    )));
                }
                let Some(rank) = self.role_rank(&ty.role)? else {
                    return Err(bad(format!(
                        "{name}: {} is no role of access.role_order",
                        ty.role
                    )));
                };
                for a in &admins {
                    if !self.role_rank(a)?.is_some_and(|ar| rank < ar) {
                        return Err(bad(format!(
                            "{name}: {} does not rank below the admin role {a}",
                            ty.role
                        )));
                    }
                }
            }
        }
        Ok(())
    }

    /// Opens the request `request` (filed from `fields`, as stored) at once when the agency lists its type, in the
    /// request's unit `s`; returns the requester's new user id, or `None` for a request that waits. `sys` is the
    /// identity callback's context, which files the request; the opening runs as `open.run_as`. See the module documentation for the order.
    #[allow(clippy::too_many_arguments)]
    pub(super) async fn open_signup(
        &self,
        s: &Session,
        sys: &RequestCtx,
        t: &Table,
        request: Uuid,
        fields: &Record,
        issuer: &str,
        subject: &str,
        existing: Option<Uuid>,
        shared_db: bool,
    ) -> Result<Option<Uuid>, KernelError> {
        let Some((o, table)) = &t.open else {
            return Ok(None);
        };
        let Some(Value::Text(kind)) = fields.get(&o.by) else {
            return Ok(None);
        };
        let opened = self.setting_in(&s.tx, sys.tenant, SIGNUP_OPENS).await?;
        let listed = opened
            .as_array()
            .into_iter()
            .flatten()
            .any(|v| v.as_str() == Some(kind));
        let Some(ty) = o.types.get(kind).filter(|_| listed) else {
            return Ok(None);
        };
        // The role order and the admin roles keep a platform level: checked again, as an operator may move them.
        self.check_signup_open()?;
        let Some(Value::Uuid(unit)) = fields.get("org_unit_id") else {
            return Err(KernelError::Db(format!(
                "{SIGNUP_TABLE}: a request without org_unit_id"
            )));
        };
        // Judged as the pack's opening principal, in the request's session (as a cascade's `run_as`).
        let me = &crate::automations::principal_ctx(sys.tenant, &o.run_as);
        let actor = Uuid::now_v7();
        let target = self.exposed(table)?;
        let mut record = Record::new();
        for (to, from) in &o.fields {
            let v = fields.get(from).cloned().unwrap_or(Value::Null);
            // A text into a list field is a list of one.
            let listed = target.rules.get(to.as_str()).is_some_and(|r| r.multiple);
            let v = match v {
                Value::Text(x) if listed => Value::Json(serde_json::json!([x])),
                v => v,
            };
            record.insert(to.clone(), v);
        }
        for (f, v) in o.set.iter().chain(&ty.set) {
            record.insert(f.clone(), Value::Text(v.clone()));
        }
        record.insert(o.actor.clone(), Value::Uuid(actor));
        // Someone the agency has on file with one of these contacts waits for a coordinator, who links the request to
        // them: never refused (nobody would hear of the request) nor made twice. Asked whatever the agency keeps unique,
        // under the contact's lock, so of two requests at once the second sees the first's link and answers so.
        if self.on_file(s, sys, target, &record).await? {
            // Read in this unit (one connection): a shared-database tenant's accounts are in it; an own-database
            // tenant's are not, so there only an account known before counts and the other request waits too.
            let account = match existing {
                Some(a) => Some(a),
                None if shared_db => {
                    let (iss, sub) = (issuer.to_string(), subject.to_string());
                    (s.tx
                        .query_platform(super::SELECT_ACCOUNT_IN_TX, &[&iss, &sub])
                        .await?)
                        .first()
                        .map(|r| r.get::<_, Uuid>(0))
                }
                None => None,
            };
            if self.linked_in(&s.tx, sys.tenant, account).await? {
                return Err(super::refusal("identity.already_linked"));
            }
            return Ok(None);
        }
        let members = self
            .catalog
            .table(MEMBERSHIPS)
            .ok_or(KernelError::NotFound)?;
        let id = Uuid::new_v4();
        s.tx.query(&Built {
            sql: INSERT_MEMBER.to_string(),
            params: vec![
                Param::Uuid(sys.tenant.0),
                Param::Uuid(id),
                Param::Uuid(actor),
                Param::Uuid(*unit),
                Param::Text(ty.role.clone()),
            ],
        })
        .await?;
        self.trail(&s.tx, me, members, id, "create", None, None, None)
            .await?;
        // The record once its person is a member: the pack's rules hold a person's user to one (`actor_not_member`).
        self.s_create(s, me, target.name, record).await?;
        self.link_account(s, sys.tenant, issuer, subject, actor, existing, shared_db)
            .await?;
        let accept = self.accept_command(t)?;
        self.s_command(
            s,
            me,
            SIGNUP_TABLE,
            RecordId(request),
            accept,
            Record::from([("actor_id".to_string(), Value::Uuid(actor))]),
            Record::new(),
        )
        .await?;
        Ok(Some(actor))
    }
}

impl Kernel {
    /// Whether another person holds one of the contacts `record` (a new row of `t`) gives, whoever sees them.
    async fn on_file(
        &self,
        s: &Session,
        sys: &RequestCtx,
        t: &Table,
        record: &Record,
    ) -> Result<bool, KernelError> {
        let Some(u) = &t.unique_contacts else {
            return Ok(false);
        };
        let mut held = false;
        for (field, kind) in &u.fields {
            let Some(Value::Text(v)) = record.get(*field) else {
                continue;
            };
            let who = self
                .contact_holders(s, sys, t, u, (field, *kind, v), record, Uuid::nil(), false)
                .await?;
            held |= !who.is_empty();
        }
        Ok(held)
    }
}
