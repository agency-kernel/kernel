//! The platform operator (ADR 029): who runs the platform, and what they may do. Operators are accounts of their own
//! identity project, never a member of a tenant; their data is platform data, reached through [`tx::PlatformTx`],
//! which sets no tenant, so nothing here can read a tenant's records.
//!
//! [`Kernel::operator_sign_in`] is the only way to make an [`Operator`], and every other operation takes one and asks
//! the operator policies first. The caller verifies the token (the server's operator verifier, its own audience) and
//! passes only what it proved: issuer and subject.
mod access;
mod across;
pub mod audit;
pub mod connections;
pub mod create;
pub mod first_settings;
pub mod overview;
pub mod packs;
pub mod requests;
pub mod support;
pub mod tenants;
#[cfg(test)]
mod tests;
pub(crate) mod tx;
pub mod values;

use std::collections::BTreeMap;

use kernel_api::{PortResult, Utc};
use uuid::Uuid;

use crate::error::refused;
use crate::{DbResult, Kernel, KernelError};
use tx::PlatformTx;

/// The operators table: platform data (no `tenant_id`, no RLS; `crates/fitness/allow.yaml` `platform_tables`). Emitted
/// by `kernel::schema` next to `accounts`.
pub(crate) const OPERATORS_SQL: &str = r#"-- Platform operators (ADR 029): the people who run the platform, one row per subject of the operator identity
-- project. Platform data, never a tenant's: an operator is no member of any tenant and has no account link. The app
-- role only reads it: the first operator is added by the database owner (docs/deploy.md).
CREATE TABLE IF NOT EXISTS platform_operators (
  id uuid PRIMARY KEY,
  issuer text NOT NULL CHECK (issuer <> ''),
  subject text NOT NULL CHECK (subject <> ''),
  email text NOT NULL CHECK (email <> ''),
  role text NOT NULL CONSTRAINT platform_operators_role CHECK (role IN ('platform_admin', 'support', 'read_only')),
  removed_at timestamptz,
  created_at timestamptz NOT NULL DEFAULT now(),
  UNIQUE (issuer, subject)
);
REVOKE ALL ON platform_operators FROM kernel_app;
GRANT SELECT ON platform_operators TO kernel_app;
"#;

const SELECT_OPERATOR: &str = "SELECT id, email, role FROM public.platform_operators \
     WHERE issuer = $1 AND subject = $2 AND removed_at IS NULL";
const LIST_OPERATORS: &str = "SELECT id, email, role, created_at FROM public.platform_operators \
     WHERE removed_at IS NULL ORDER BY email, id";

/// The fixed SQL of this module (guardrails lint; `tests` checks that it names platform tables only).
pub(crate) fn static_sql() -> Vec<&'static str> {
    let mut v = vec![SELECT_OPERATOR, LIST_OPERATORS];
    v.extend(audit::static_sql());
    v.extend(tenants::static_sql());
    v.extend(create::static_sql());
    v.extend(values::static_sql());
    v.extend(support::static_sql());
    v.extend(requests::static_sql());
    v
}

/// A signed-in operator. Only [`Kernel::operator_sign_in`] makes one.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Operator {
    id: Uuid,
    email: String,
    role: String,
}

impl Operator {
    /// The same operator with another role, for tests of a role the policies do not know.
    #[cfg(test)]
    pub(crate) fn with_role(mut self, role: &str) -> Self {
        self.role = role.into();
        self
    }

    pub fn id(&self) -> Uuid {
        self.id
    }

    pub fn email(&self) -> &str {
        &self.email
    }

    pub fn role(&self) -> &str {
        &self.role
    }

    /// What the operator may do, per area: for showing or hiding controls. Each operation asks again.
    pub fn permits(&self) -> BTreeMap<String, Vec<String>> {
        access::permits(&self.id.to_string(), &self.role)
    }

    /// Refuses unless the operator policies clearly allow it.
    fn require(&self, action: &str, area: access::Area) -> Result<(), KernelError> {
        if access::allowed(&self.id.to_string(), &self.role, action, area) {
            Ok(())
        } else {
            Err(KernelError::Refused(refused("platform.not_allowed")))
        }
    }
}

/// An operator as the operators list shows it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OperatorItem {
    pub id: Uuid,
    pub email: String,
    pub role: String,
    pub created_at: chrono::DateTime<Utc>,
}

impl Kernel {
    /// The operator a verified subject of the operator project is. Read on every request, so a removed operator stops
    /// at the next one; someone removed and someone never added get the same answer (`platform.not_operator`).
    pub async fn operator_sign_in(&self, issuer: &str, subject: &str) -> PortResult<Operator> {
        let tx = PlatformTx::read(self.router.shared()).await?;
        let rows = tx.query(SELECT_OPERATOR, &[&issuer, &subject]).await?;
        tx.commit().await?;
        let r = rows
            .first()
            .ok_or_else(|| KernelError::Refused(refused("platform.not_operator")))?;
        Ok(Operator {
            id: r.try_get(0).db()?,
            email: r.try_get(1).db()?,
            role: r.try_get(2).db()?,
        })
    }

    /// The platform's operators, by email.
    pub async fn operators(&self, by: &Operator) -> PortResult<Vec<OperatorItem>> {
        by.require(access::VIEW, access::OPERATORS)?;
        let tx = PlatformTx::read(self.router.shared()).await?;
        let rows = tx.query(LIST_OPERATORS, &[]).await?;
        tx.commit().await?;
        let item = |r: &tokio_postgres::Row| {
            Ok(OperatorItem {
                id: r.try_get(0).db()?,
                email: r.try_get(1).db()?,
                role: r.try_get(2).db()?,
                created_at: r.try_get(3).db()?,
            })
        };
        Ok(rows.iter().map(item).collect::<Result<_, KernelError>>()?)
    }
}
