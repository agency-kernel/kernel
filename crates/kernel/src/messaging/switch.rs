//! The messages an agency switched off (`messaging.off`, template keys). Judged when a message is sent, so what was
//! queued before the switch does not go either; the row stays, refused with `messaging.switched_off`, and is not sent
//! later when the message is switched on again.
//!
//! A template declared `required` (one people cannot do without: the sign-up code) is always sent: switching it off is
//! refused, and a value stored before the pack declared it so counts for nothing.
use std::collections::BTreeSet;

use kernel_api::{ConfigKey, Reason, RequestCtx};
use serde_json::Value as J;

use super::Declarations;
use crate::{Kernel, KernelError};

pub(crate) const OFF: ConfigKey = ConfigKey("messaging.off");

/// The templates `off`, a value of `messaging.off`, keeps from being sent.
pub(crate) fn off_in(decl: &Declarations, off: &J) -> BTreeSet<String> {
    let keys = off.as_array().into_iter().flatten().filter_map(J::as_str);
    let optional = |k: &&str| decl.templates.get(*k).is_none_or(|t| !t.required);
    keys.filter(optional).map(String::from).collect()
}

impl Kernel {
    /// The templates this agency does not send.
    pub(crate) async fn switched_off(
        &self,
        ctx: &RequestCtx,
        decl: &Declarations,
    ) -> Result<BTreeSet<String>, KernelError> {
        Ok(off_in(decl, &self.k_setting(ctx, OFF).await?))
    }

    /// Refuses a value of `messaging.off` that names an undeclared message or one that is always sent.
    pub(crate) fn check_message_set(&self, value: &J) -> Result<(), KernelError> {
        let Some(decl) = self.config.as_ref().map(|c| &c.messaging) else {
            return Err(KernelError::Config("no manifest: messaging is off".into()));
        };
        for key in value.as_array().into_iter().flatten() {
            let key = key.as_str().unwrap_or_default();
            let code = match decl.templates.get(key) {
                None => "messaging.template_unknown",
                Some(t) if t.required => "messaging.always_sent",
                Some(_) => continue,
            };
            return Err(KernelError::Invalid(
                Reason::new(code).with("template", key),
            ));
        }
        Ok(())
    }
}
