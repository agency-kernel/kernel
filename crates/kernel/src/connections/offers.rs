//! What a provider on offer asks of an agency (ADR 037 decision 3): its settings, named in every language of the pack,
//! and the keys it reads. A page draws a form from it, so a new provider needs no page of its own.
use std::collections::BTreeMap;

use serde::Serialize;

use super::{ProviderDecl, SettingType};
use crate::Kernel;

/// One provider an agency may choose.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Offer {
    pub provider: String,
    pub settings: Vec<Asked>,
    /// The names of its keys (`/v1/settings/secrets`), never a value.
    pub keys: Vec<String>,
}

/// One setting of a provider. A confirmation is not one: [`super::ConnectionView::confirm`] holds its words.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Asked {
    pub setting: String,
    /// `text`, `int`, `bool` or `host`.
    #[serde(rename = "type")]
    pub ty: &'static str,
    pub required: bool,
    /// A change of it deletes the provider's keys: they go to another place.
    pub drops_keys: bool,
    /// A change of it needs a new test.
    pub retest: bool,
    /// Its name, by language.
    pub texts: BTreeMap<String, String>,
}

/// `None` for a confirmation, which is not asked as a value.
fn name_of(ty: SettingType) -> Option<&'static str> {
    Some(match ty {
        SettingType::Text => "text",
        SettingType::Int => "int",
        SettingType::Bool => "bool",
        SettingType::Host => "host",
        SettingType::Confirmed => return None,
    })
}

impl Kernel {
    pub(super) fn offer(&self, p: &ProviderDecl) -> Offer {
        let texts = |name: &str| {
            let words = self.config.as_ref().map(|c| &c.setting_texts);
            words.and_then(|w| w.get(name).cloned()).unwrap_or_default()
        };
        let asked = p.settings.iter().filter_map(|d| {
            Some(Asked {
                setting: d.name.to_string(),
                ty: name_of(d.ty)?,
                required: d.required,
                drops_keys: d.routes_credential,
                retest: d.retest,
                texts: texts(d.name),
            })
        });
        Offer {
            provider: p.id.to_string(),
            settings: asked.collect(),
            keys: p.secrets.iter().map(|k| k.to_string()).collect(),
        }
    }
}
