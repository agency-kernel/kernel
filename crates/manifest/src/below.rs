//! `below` on a config key (RULE-SES-036): the key and the key it names are `int` keys of the same unit and the same
//! scopes, never set by an org unit, and every value the manifest gives (the defaults, the pack's own values) keeps the
//! key strictly below the other. Tenant writes are checked by the kernel (`config_member`).

use crate::model::{KeyType, Manifest, Scope};
use crate::{ManifestError, err};

pub(crate) fn below(m: &Manifest) -> Result<(), ManifestError> {
    let f = "config-registry.yaml";
    for k in &m.registry {
        let Some(above) = k.below.as_deref() else {
            continue;
        };
        let Some(a) = m.key(above).filter(|a| a.key != k.key) else {
            return Err(err(f, format!("{}: below names another int key", k.key)));
        };
        if k.ty != KeyType::Int || a.ty != KeyType::Int || k.unit != a.unit {
            return Err(err(
                f,
                format!(
                    "{}: below names an int key of the same unit, on an int key",
                    k.key
                ),
            ));
        }
        // The kernel checks the tenant's values only, so both keys are set where it reads them, and nowhere else.
        if k.scopes != a.scopes || k.scopes.contains(&Scope::OrgUnit) {
            return Err(err(
                f,
                format!(
                    "{}: below is for two keys of the same scopes, none set by an org unit",
                    k.key
                ),
            ));
        }
        let value = |key: &str, default: &serde_json::Value| {
            m.pack_config.get(key).unwrap_or(default).as_i64()
        };
        if let (Some(v), Some(limit)) = (value(&k.key, &k.default), value(above, &a.default))
            && v >= limit
        {
            return Err(err(
                "config.yaml",
                format!("{}: {v} is not below {above} ({limit})", k.key),
            ));
        }
    }
    Ok(())
}
