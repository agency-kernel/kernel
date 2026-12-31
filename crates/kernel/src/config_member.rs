//! `member_of` (ADR 024): a key whose value must be one of another key's list while that list is set (an agency's
//! default language is one of the languages it offers). Checked on every tenant write, over the values the change
//! leaves: the changed value, else the tenant's stored one, else the platform and pack value. An empty list allows
//! any value of the key's own type. And `below` (RULE-SES-036): a key whose value stays strictly below another's (a
//! second reminder goes after the first), over the same values.

use std::collections::BTreeMap;

use kernel_api::{Reason, TenantId};
use serde_json::Value as J;

use crate::db::tx::TenantTx;
use crate::{Kernel, KernelError};

impl Kernel {
    /// Refuses a set of tenant changes (key → value, `None` to remove the tenant value) that leaves a `member_of`
    /// key outside its list: `config.not_member` with the key, the list key and the value, all at once. And one that
    /// names a picture the tenant has not (`brand`), or that leaves a `below` key at or above its other key
    /// (`config.order`): every writer of tenant values asks here.
    pub(crate) async fn member_check(
        &self,
        tx: &TenantTx,
        tenant: TenantId,
        changes: &BTreeMap<String, Option<J>>,
    ) -> Result<(), KernelError> {
        let Some(cfg) = self.config.as_ref() else {
            return Ok(());
        };
        self.check_pictures(tx, tenant, changes).await?;
        let mut refusals = vec![];
        for d in &cfg.registry {
            let Some(list) = d.member_of.as_deref() else {
                continue;
            };
            if !changes.contains_key(&d.key) && !changes.contains_key(list) {
                continue;
            }
            let value = self.value_after(tx, tenant, changes, &d.key).await?;
            let offered = self.value_after(tx, tenant, changes, list).await?;
            let offered = offered.as_array().map(Vec::as_slice).unwrap_or_default();
            if !offered.is_empty() && !offered.contains(&value) {
                refusals.push(
                    Reason::new("config.not_member")
                        .with("key", d.key.as_str())
                        .with("list", list)
                        .with("value", value.as_str().unwrap_or_default()),
                );
            }
        }
        for d in &cfg.registry {
            let Some(above) = d.below.as_deref() else {
                continue;
            };
            if !changes.contains_key(&d.key) && !changes.contains_key(above) {
                continue;
            }
            let value = self.value_after(tx, tenant, changes, &d.key).await?;
            let limit = self.value_after(tx, tenant, changes, above).await?;
            if let (Some(v), Some(l)) = (value.as_i64(), limit.as_i64())
                && v >= l
            {
                refusals.push(
                    Reason::new("config.order")
                        .with("key", d.key.as_str())
                        .with("above", above)
                        .with("value", v)
                        .with("limit", l),
                );
            }
        }
        match Reason::gather(refusals) {
            Some(r) => Err(KernelError::Invalid(r)),
            None => Ok(()),
        }
    }

    /// The tenant value of `key` once `changes` apply.
    async fn value_after(
        &self,
        tx: &TenantTx,
        tenant: TenantId,
        changes: &BTreeMap<String, Option<J>>,
        key: &str,
    ) -> Result<J, KernelError> {
        match changes.get(key) {
            Some(Some(v)) => Ok(v.clone()),
            Some(None) => self.base_setting(key),
            None => self.setting_in_str(tx, tenant, key).await,
        }
    }
}
