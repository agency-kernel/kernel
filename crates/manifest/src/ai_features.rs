//! The closed list of AI features (c-ai-port): `packs/core/ai-features.yaml`. Each says whether its questions carry
//! personal data; a tenant switches one on by its id (`ai.features`).
use std::collections::{BTreeMap, BTreeSet};

use serde::Deserialize;

use crate::{ManifestError, err};

pub const PATH: &str = "packs/core/ai-features.yaml";
const FORMAT: &str = "ai-features/1";

/// One feature.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct AiFeature {
    pub id: String,
    /// Its questions may name or describe a person: it needs that person's consent, not only the tenant's switch.
    pub personal_data: bool,
    /// The i18n key of its name.
    pub label: String,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct AiFeaturesFile {
    format: String,
    features: Vec<AiFeature>,
}

/// The features of `f`, checked: the format, no id twice, an English label each.
pub(crate) fn features(
    f: AiFeaturesFile,
    labels: &BTreeMap<String, String>,
) -> Result<Vec<AiFeature>, ManifestError> {
    if f.format != FORMAT {
        return Err(err(PATH, format!("format {}", f.format)));
    }
    let mut seen = BTreeSet::new();
    for x in &f.features {
        if !seen.insert(x.id.as_str()) {
            return Err(err(PATH, format!("feature {} declared twice", x.id)));
        }
        if !labels.contains_key(&x.label) {
            return Err(err(
                PATH,
                format!("feature {}: label {} has no English text", x.id, x.label),
            ));
        }
    }
    Ok(f.features)
}
