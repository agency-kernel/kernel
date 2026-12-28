//! A platform admin adds a tenant (ADR 029 item 2): its row, its root org unit, its first settings and an invitation
//! for its first administrator, with the operator's audit row, in one transaction. All of it or nothing.
//!
//! Who mints that administrator (tier 1): only this path, only in a tenant made by the same transaction, for one
//! address. The operator gets no access: they are no member, and the invitation signs in only the person whose
//! provider-verified email is the invited one (`identity`). The invitation is written by the ordinary record paths
//! as the new administrator, whose own membership vouches for it: the redeem has no exception for it.
use std::collections::BTreeMap;
use std::time::Duration;

use kernel_api::messaging::Environment;
use kernel_api::{
    ActorId, Cause, PortResult, Reason, Record, RecordId, RequestCtx, TenantId, Value,
};
use tokio_postgres::types::ToSql;
use uuid::Uuid;

use super::audit::Why;
use super::tenants::TenantItem;
use super::{Operator, access};
use crate::access::Residual;
use crate::catalog::Table;
use crate::config::ADMIN_ROLES;
use crate::db::tx::TenantTx;
use crate::error::refused;
use crate::identity::INVITATIONS;
use crate::principal::MEMBERSHIPS;
use crate::query::field_refusals;
use crate::records::invalid_all;
use crate::session::Session;
use crate::settings::Confirmed;
use crate::{Kernel, KernelError, tree};

/// Emitted by `kernel::schema` after the suspension's columns; the same text as the migration.
pub(crate) const CREATE_SQL: &str = r#"-- A platform admin adds a tenant (ADR 029 item 2): a name and an environment only. Where a tenant lives stays the
-- database owner's, so a new one is always in the shared tables.
GRANT INSERT (id, name, environment) ON tenants TO kernel_app;
"#;

/// Two operators, or one who clicks twice, add one tenant: names are compared one at a time.
const LOCK_NAMES: &str = "SELECT pg_catalog.pg_advisory_xact_lock(pg_catalog.hashtextextended('platform.tenant_names', 0))";
const INSERT_TENANT: &str = "INSERT INTO public.tenants (id, name, environment) SELECT $1, $2, $3 \
     WHERE NOT EXISTS (SELECT 1 FROM public.tenants WHERE lower(name) = lower($2)) RETURNING id";

pub(super) fn static_sql() -> [&'static str; 2] {
    [LOCK_NAMES, INSERT_TENANT]
}

/// What an operator gives for a new tenant.
#[derive(Debug, Clone, Default)]
pub struct NewTenant {
    /// Also the name of its root org unit.
    pub name: String,
    /// `production`, `staging` or `test`.
    pub environment: String,
    /// Who is invited as its first administrator.
    pub admin_email: String,
    /// Tenant settings by declared key (time zone, week start, modules...); the rest keep their defaults.
    pub settings: BTreeMap<String, serde_json::Value>,
    pub reason: String,
}

/// The tenant as created, with the invitation to hand to its first administrator.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CreatedTenant {
    pub tenant: TenantItem,
    pub invitation: Uuid,
    pub expires_at: Option<chrono::DateTime<kernel_api::Utc>>,
}

fn text(v: &str) -> Value {
    Value::Text(v.to_string())
}

impl Kernel {
    /// Adds a tenant. Every refusal leaves nothing behind.
    pub async fn create_tenant(&self, by: &Operator, new: &NewTenant) -> PortResult<CreatedTenant> {
        by.require(access::CREATE, access::TENANTS)?;
        let why = Why::typed(&new.reason)?;
        // Checked against the values that hold now, whatever this server read last.
        self.refresh_platform_values(Duration::ZERO).await?;
        let name = new.name.trim();
        let tenant = TenantId(Uuid::new_v4());
        let mut bad = vec![];
        if Environment::parse(&new.environment).is_none() {
            bad.push(Reason::new("field.not_an_option").with("field", "environment"));
        }
        for (k, v) in &new.settings {
            bad.extend(self.tenant_value_refusal(k, v)?);
        }
        let units = self.internal(tree::UNITS)?;
        let root = Record::from([
            ("kind".to_string(), text(tree::ROOT_KIND)),
            ("name".to_string(), text(name)),
        ]);
        bad.extend(field_refusals(units, &root, true));
        invalid_all(bad)?;

        let args: [&(dyn ToSql + Sync); 3] = [&tenant.0, &name, &new.environment];
        let tx = TenantTx::begin_new(
            self.router.shared(),
            tenant,
            LOCK_NAMES,
            INSERT_TENANT,
            &args,
        )
        .await?
        .ok_or_else(|| KernelError::Refused(refused("platform.tenant_exists")))?;
        let sys = RequestCtx::system(tenant, Cause::Webhook);
        let s = self.session_on(tx, &sys, true).await?;
        let r = self.first_admin(&s, &sys, units, &root).await;
        let admin = match r {
            Ok(a) => a,
            Err(e) => return Err(self.finish::<()>(s, Err(e)).await.unwrap_err().into()),
        };
        let r = async {
            // The operator confirms nothing for the agency: a key declared `confirm` stays empty (ADR 041).
            let said = Confirmed::new();
            let given = new.settings.iter();
            let given = given.map(|(k, v)| (k.clone(), Some(v.clone()))).collect();
            self.member_check(&s.tx, tenant, &given).await?;
            for (k, v) in &new.settings {
                self.put_tenant_value(&s, &sys, k, Some(v.clone()), &why, &said)
                    .await?;
            }
            if !new.settings.is_empty() {
                self.bump_settings_version(&s.tx, tenant).await?;
            }
            // The keys only: each value has its own row, which hides a secret one. Not the invited email: this log
            // can never let a person go (ADR 048), the invitation can.
            let keys: Vec<&String> = new.settings.keys().collect();
            let to = serde_json::json!({
                "name": name, "environment": new.environment, "settings": keys,
            });
            s.tx.query(&super::audit::operator_row(
                by,
                tenant,
                "tenant.create",
                "tenant",
                serde_json::Value::Null,
                to,
                &why,
            ))
            .await?;
            Ok(())
        }
        .await;
        if let Err(e) = r {
            return Err(self.finish::<()>(s, Err(e)).await.unwrap_err().into());
        }
        // From here as the new administrator: their membership, and nothing else, vouches for the invitation.
        let ctx = RequestCtx::user(tenant, admin.actor);
        let s = self.session_on(s.tx, &ctx, true).await?;
        let r = self
            .invite_first(&s, &ctx, admin.unit, new.admin_email.trim())
            .await;
        let (invitation, expires_at) = self.finish(s, r).await?;
        self.router.refresh().await?;
        let tenant = self.tenant_item(tenant).await?;
        Ok(CreatedTenant {
            tenant,
            invitation,
            expires_at,
        })
    }

    /// The root unit and the membership over all of it, in the pack's first administrator role.
    async fn first_admin(
        &self,
        s: &Session,
        sys: &RequestCtx,
        units: &Table,
        root: &Record,
    ) -> Result<FirstAdmin, KernelError> {
        let unit = Uuid::now_v7();
        tree::add_root(s, sys, units, unit, root).await?;
        self.trail(&s.tx, sys, units, unit, "create", None, None, None)
            .await?;
        let role = self
            .base_setting(ADMIN_ROLES.0)?
            .as_array()
            .and_then(|l| l.first())
            .and_then(|r| r.as_str().map(String::from))
            .ok_or_else(|| KernelError::Config("no administrator role".into()))?;
        let actor = ActorId(Uuid::new_v4());
        let t = self.exposed(MEMBERSHIPS)?;
        let m = Record::from([
            ("actor_id".to_string(), Value::Uuid(actor.0)),
            ("org_unit_id".to_string(), Value::Uuid(unit)),
            ("role".to_string(), Value::Text(role)),
            ("scope".to_string(), Value::Json(serde_json::json!([unit]))),
        ]);
        let (m, id) = self.insert_record(s, sys, t, &m, &Residual::Always).await?;
        self.trail(&s.tx, sys, t, id, "create", None, None, None)
            .await?;
        // A role the pack does not list for administrators would lock the tenant's people out of it.
        if !self.tenant_wide_admin(&s.tx, sys.tenant, &m).await? {
            return Err(KernelError::Config(
                "the first member is no administrator".into(),
            ));
        }
        Ok(FirstAdmin { actor, unit })
    }

    /// The invitation, created and sent by the pack's own command, valid as long as the pack lets one be.
    async fn invite_first(
        &self,
        s: &Session,
        ctx: &RequestCtx,
        unit: Uuid,
        email: &str,
    ) -> Result<(Uuid, Option<chrono::DateTime<kernel_api::Utc>>), KernelError> {
        let (send, inputs) = self.send_command(self.exposed(INVITATIONS)?)?;
        let fields = Record::from([
            ("org_unit_id".to_string(), Value::Uuid(unit)),
            ("actor_id".to_string(), Value::Uuid(ctx.actor.0)),
            ("email".to_string(), text(email)),
        ]);
        let made = self.s_create(s, ctx, INVITATIONS, fields).await?;
        let Some(Value::Uuid(id)) = made.get("id").cloned() else {
            return Err(KernelError::Config(
                "the first administrator's row has no id".into(),
            ));
        };
        let sent = self
            .s_command(
                s,
                ctx,
                INVITATIONS,
                RecordId(id),
                &send,
                inputs,
                Record::new(),
            )
            .await?;
        let until = match sent.get("expires_at") {
            Some(Value::Time(t)) => Some(*t),
            _ => None,
        };
        Ok((id, until))
    }

    /// The one command a person runs that makes a new invitation redeemable (sending it again is another), with the most its inputs allow. Its names
    /// are the pack's, never the kernel's.
    pub(crate) fn send_command(&self, t: &Table) -> Result<(String, Record), KernelError> {
        let redeem = self.redeem_command(t)?;
        let ready = &t.commands[redeem].from;
        let mut found = t.commands.iter().filter(|(_, c)| {
            !c.module_only
                && t.lifecycle
                    .as_ref()
                    .is_some_and(|l| c.from.contains(&l.initial))
                && c.by.contains(&crate::lifecycle::cause_name(Cause::User))
                && c.to.as_ref().is_some_and(|to| ready.contains(to))
        });
        let (Some((name, c)), None) = (found.next(), found.next()) else {
            return Err(KernelError::Config(format!(
                "{} needs exactly one command that sends it",
                t.name
            )));
        };
        let inputs = c
            .inputs
            .iter()
            .filter(|i| i.required)
            .map(|i| match i.max {
                Some(m) => Ok((i.name.clone(), Value::Int(m))),
                None => Err(KernelError::Config(format!(
                    "{}: the input {} of {name} needs a max",
                    t.name, i.name
                ))),
            })
            .collect::<Result<Record, _>>()?;
        Ok((name.clone(), inputs))
    }
}

struct FirstAdmin {
    actor: ActorId,
    unit: Uuid,
}
