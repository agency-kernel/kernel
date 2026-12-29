//! What an operator may set for a tenant that does not exist yet (ADR 029 item 2): the keys `create_tenant` takes, with
//! what holds when one is left out. Only the declared keys and the platform's and the pack's values: no tenant is read.
use std::time::Duration;

use kernel_api::PortResult;
use manifest::KeyType;
use serde_json::Value as J;

use super::{Operator, access};
use crate::{Kernel, KernelError};

/// One key an operator may set for a new tenant.
#[derive(Debug, Clone, PartialEq)]
pub struct FirstSetting {
    pub key: String,
    pub ty: &'static str,
    /// The i18n key of its label.
    pub label: String,
    /// What a new tenant has when it is left out.
    pub value: J,
    /// The bounds of a new tenant's value, no more than the platform allows, when it is a number. On a list, `max` is the
    /// most entries; with `pairs`, the most bytes of a name.
    pub min: Option<i64>,
    pub max: Option<i64>,
    /// The only values, or entries of a list, it may have. Empty: what its type and `format` take.
    pub options: Vec<String>,
    /// Each entry is `option=name`, with an option of `options`.
    pub pairs: bool,
    /// The unit a duration counts in.
    pub unit: Option<&'static str>,
    /// The named format each text must match (`manifest::FORMATS`).
    pub format: Option<String>,
    /// The list key its value must be one of, while that list has any.
    pub member_of: Option<String>,
}

impl Kernel {
    /// The keys, in registry order. Asked by whoever may add a tenant. Three kinds are left out, since the write refuses
    /// them: a secret, a list whose values the tenant's own admin confirms (ADR 041), and pictures, which only the tenant's
    /// own people upload.
    pub async fn first_settings(&self, by: &Operator) -> PortResult<Vec<FirstSetting>> {
        by.require(access::CREATE, access::TENANTS)?;
        self.refresh_platform_values(Duration::ZERO).await?;
        let keys = self.tenant_keys()?;
        let given = keys.into_iter().filter(|d| !d.secret && !d.confirm);
        let given = given.filter(|d| d.ty != KeyType::Pictures);
        let items = given.map(|d| {
            let (min, max) = self.shown_bounds(d)?;
            Ok(FirstSetting {
                key: d.key.clone(),
                ty: d.ty.as_str(),
                label: d.label.clone(),
                value: self.tenant_wide_value(d, None)?.0,
                min,
                max,
                options: self.choices_of(d),
                pairs: d.pairs,
                unit: d.unit.map(|u| u.as_str()),
                format: d.format.clone(),
                member_of: d.member_of.clone(),
            })
        });
        Ok(items.collect::<Result<_, KernelError>>()?)
    }
}
