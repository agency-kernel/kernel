//! A guardian's children (f-guardian-child): the role a guardian's new child gets (`identity.child_role`), checked
//! at load. Empty, the default, means guardians add no children.
use kernel_api::ConfigKey;

use crate::reach::CHILDREN_ROLES;
use crate::{Kernel, KernelError};

/// The role a guardian's new child gets (registry: text, platform and pack; empty: guardians add no children).
pub(crate) const CHILD_ROLE: ConfigKey = ConfigKey("identity.child_role");

impl Kernel {
    /// Refuses at load a child role a guardian could not hand out: a role of `access.role_order` ranked below every
    /// role that carries guardian authority (`access.children_roles`). The kernel's own membership write skips the
    /// record rules, so a pack naming a staff or guardian role here would let any guardian mint one.
    pub(crate) fn check_child_role(&self) -> Result<(), KernelError> {
        let role = self.base_setting(CHILD_ROLE.0)?;
        let role = role.as_str().unwrap_or_default();
        if role.is_empty() {
            return Ok(());
        }
        let bad = |m: String| KernelError::Config(format!("{}: {m}", CHILD_ROLE.0));
        let Some(rank) = self.role_rank(role)? else {
            return Err(bad(format!("{role} is no role of access.role_order")));
        };
        let guardians = self.base_setting(CHILDREN_ROLES.0)?;
        for g in guardians
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(|r| r.as_str())
        {
            if !self.role_rank(g)?.is_some_and(|gr| rank < gr) {
                return Err(bad(format!(
                    "{role} does not rank below the guardian role {g}"
                )));
            }
        }
        Ok(())
    }
}
