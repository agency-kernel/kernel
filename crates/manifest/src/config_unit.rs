//! `unit` on a config key (G-PCL-30): a duration is an `int` key that says the unit its value counts in, so a
//! settings screen shows and takes it in a unit people read while the stored value stays in that unit. Only an `int`
//! key declares one, and a key named for a unit (`..._minutes`, `....minutes`) declares that one: no duration goes unmarked.

use crate::model::{DurationUnit, KeyType, Manifest};
use crate::{ManifestError, err};

pub(crate) fn units(m: &Manifest) -> Result<(), ManifestError> {
    let f = "config-registry.yaml";
    for k in &m.registry {
        if k.unit.is_some() && k.ty != KeyType::Int {
            return Err(err(
                f,
                format!("{}: config.unit_not_int: a unit is for an int key", k.key),
            ));
        }
        let named = DurationUnit::ALL
            .into_iter()
            // `..._minutes` or `....minutes` (rev9 #258: `video.rating.hours`)
            .find(|u| {
                ["_", "."]
                    .iter()
                    .any(|sep| k.key.ends_with(&format!("{sep}{}", u.as_str())))
            });
        if k.ty == KeyType::Int && named.is_some() && k.unit != named {
            let u = named.map(DurationUnit::as_str).unwrap_or_default();
            return Err(err(
                f,
                format!(
                    "{}: config.unit_missing: a key named for {u} declares `unit: {u}`",
                    k.key
                ),
            ));
        }
    }
    Ok(())
}
