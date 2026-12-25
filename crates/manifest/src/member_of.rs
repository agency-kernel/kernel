//! `member_of` on a config key (ADR 024): the key is a `text` key, its list a declared `text_list` key, and every
//! value the manifest gives (the defaults, the pack's own values) is one of the list's while that list is set.
//! Tenant writes are checked by the kernel (`config_member`).

use crate::model::{KeyDecl, KeyType, Manifest, Scope};
use crate::{ManifestError, err};

pub(crate) fn member_of(m: &Manifest) -> Result<(), ManifestError> {
    let f = "config-registry.yaml";
    for k in &m.registry {
        let Some(list) = k.member_of.as_deref() else {
            continue;
        };
        let target = m.key(list);
        if k.ty != KeyType::Text || target.is_none_or(|t| t.ty != KeyType::TextList) {
            return Err(err(
                f,
                format!("{}: member_of names a text_list key, on a text key", k.key),
            ));
        }
        // The kernel checks tenant writes only: an org unit's value would never be checked (rev8 #291).
        let scoped = |d: &KeyDecl| d.scopes.contains(&Scope::OrgUnit);
        if scoped(k) || target.is_some_and(scoped) {
            return Err(err(
                f,
                format!("{}: member_of is for keys an org unit does not set", k.key),
            ));
        }
        let value = m.pack_config.get(&k.key).unwrap_or(&k.default);
        let offered = m
            .pack_config
            .get(list)
            .or(target.map(|t| &t.default))
            .and_then(|v| v.as_array())
            .cloned()
            .unwrap_or_default();
        if !offered.is_empty() && !offered.contains(value) {
            return Err(err(
                "config.yaml",
                format!("{}: {value} is not one of {list}", k.key),
            ));
        }
    }
    Ok(())
}
