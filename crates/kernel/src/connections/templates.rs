//! Which messages a provider has no template for (c-email-hubspot). One that writes messages from templates of its own
//! refuses every message the agency named none for, the sign-up code too, so its connection says which those are
//! before somebody switches it on.
use std::collections::BTreeSet;

use kernel_api::TenantId;
use kernel_api::connections::TemplateNames;
use serde::Serialize;

use super::ConnectionView;
use super::store::Row;
use crate::db::tx::TenantTx;
use crate::identity::{CODE_CHANNELS, CODE_TEMPLATE};
use crate::messaging::channels::{CHANNELS, Moved, moved_in};
use crate::messaging::{Declarations, switch};
use crate::{Kernel, KernelError};

/// The messages of the agency that `provider` cannot send yet.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct TemplatesLeft {
    pub provider: String,
    /// The setting to name them in.
    pub key: String,
    pub missing: Vec<MissingTemplate>,
}

/// A message without a usable template of the provider.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct MissingTemplate {
    pub message: String,
    /// One nobody can do without (the sign-up code): no agency can switch it off.
    pub required: bool,
}

/// What an agency set about its messages.
struct Own {
    /// `message=template`, as it named them.
    named: Vec<String>,
    off: BTreeSet<String>,
    moved: Moved,
}

/// The messages that go out on `channel` and have no template in `own`, the required ones first. Out go those of a
/// step, on the channels the agency sends it on, and the code the kernel sends by itself.
fn missing(
    decl: &Declarations,
    names: TemplateNames,
    channel: &str,
    own: &Own,
) -> Vec<MissingTemplate> {
    let pairs = own.named.iter().filter_map(|p| p.split_once('='));
    let pairs: Vec<(&str, &str)> = pairs.collect();
    let named = |m: &str| pairs.iter().any(|(of, t)| *of == m && names.usable(t));
    let coded = |m: &str| m == CODE_TEMPLATE && CODE_CHANNELS.contains(&channel);
    let goes = |m: &str| {
        let mut steps = decl.steps.values().filter(|s| s.template == m);
        coded(m) || steps.any(|s| s.channels_in(&own.moved).contains(channel))
    };
    let mut out: Vec<MissingTemplate> = decl
        .templates
        .values()
        .filter(|t| !own.off.contains(&t.key) && !named(&t.key) && goes(&t.key))
        .map(|t| MissingTemplate {
            message: t.key.clone(),
            required: t.required,
        })
        .collect();
    out.sort_by_key(|m| !m.required);
    out
}

impl Kernel {
    /// [`Kernel::view`] with what each provider on offer has no template for.
    pub(super) async fn view_in(
        &self,
        tx: &TenantTx,
        tenant: TenantId,
        kind: &manifest::ConnectionKind,
        row: Option<&Row>,
    ) -> Result<ConnectionView, KernelError> {
        let mut view = self.view(kind, row);
        let Some(config) = self.config.as_ref() else {
            return Ok(view);
        };
        for p in self.providers.iter().filter(|p| p.kind == kind.id) {
            let Some(names) = p.templates else { continue };
            let named = self.setting_in_str(tx, tenant, names.key).await?;
            let off = self.setting_in(tx, tenant, switch::OFF).await?;
            let moved = self.setting_in(tx, tenant, CHANNELS).await?;
            let own = Own {
                named: serde_json::from_value(named).unwrap_or_default(),
                off: switch::off_in(&config.messaging, &off),
                moved: moved_in(moved),
            };
            view.templates.push(TemplatesLeft {
                provider: p.id.to_string(),
                key: names.key.to_string(),
                missing: missing(&config.messaging, names, &kind.id, &own),
            });
        }
        Ok(view)
    }
}
