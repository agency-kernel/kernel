//! Numeric limits of the kernel (H11), read from declared config keys.
use std::collections::{BTreeMap, BTreeSet};

use kernel_api::ConfigKey;
use manifest::KeyDecl;

use crate::{filter, query};

/// Numeric limits of the kernel (H11): declared, platform-scoped keys.
pub(crate) const LIST_LIMIT_DEFAULT: ConfigKey = ConfigKey("kernel.list_limit_default");
pub(crate) const LIST_LIMIT_MAX: ConfigKey = ConfigKey("kernel.list_limit_max");
/// Upper bound of memberships (or delegations) per person read per request.
pub(crate) const MEMBERSHIPS_READ_MAX: ConfigKey = ConfigKey("kernel.memberships_read_max");
/// Most children (guardian authority) one membership may list (bound into every reach check's queries).
pub(crate) const MEMBERSHIP_CHILDREN_MAX: ConfigKey = ConfigKey("records.membership_children_max");
/// Most rows one generic export reads (a longer result is cut and reported as such).
pub(crate) const EXPORT_ROWS_MAX: ConfigKey = ConfigKey("records.export_max_rows");
/// Limits of one list filter: group nesting, terms, values of one `in` (docs/filters.md).
pub(crate) const FILTER_MAX_DEPTH: ConfigKey = ConfigKey("records.filter_max_depth");
pub(crate) const FILTER_MAX_TERMS: ConfigKey = ConfigKey("records.filter_max_terms");
pub(crate) const FILTER_MAX_VALUES: ConfigKey = ConfigKey("records.filter_max_values");
pub(crate) const FILTER_MAX_VALUE_LENGTH: ConfigKey = ConfigKey("records.filter_max_value_length");
/// Most periods a relative filter term moves back (`back`: last month, the year before).
pub(crate) const FILTER_MAX_BACK: ConfigKey = ConfigKey("records.filter_max_back");
/// Saved views: longest name, most views read for one list.
pub(crate) const VIEW_NAME_MAX: ConfigKey = ConfigKey("views.name_max_length");
pub(crate) const VIEWS_READ_MAX: ConfigKey = ConfigKey("views.read_max");
/// Most messages one inbox read answers (D19).
pub(crate) const INBOX_MAX: ConfigKey = ConfigKey("messaging.inbox_max");
/// Most of the reader's own rows one inbox read scans to fill that list under their view (D19, bounded paging).
pub(crate) const INBOX_SCAN_MAX: ConfigKey = ConfigKey("messaging.inbox_scan_max");
/// Most messages one read of the failed messages answers (`messaging::failed`).
pub(crate) const FAILED_MAX: ConfigKey = ConfigKey("messaging.failed_max");
/// Most messages one read of a connection's delivery log answers (`connections::log`).
pub(crate) const LOG_MAX: ConfigKey = ConfigKey("connections.log_max");
/// Most banners one popup read answers (ADR 036).
pub(crate) const POPUP_BANNER_MAX: ConfigKey = ConfigKey("popups.banner_max");
pub(crate) const POPUPS_LIVE_MAX: ConfigKey = ConfigKey("popups.live_max");
pub(crate) const POPUPS_TEXT_MAX: ConfigKey = ConfigKey("popups.text_max");
pub(crate) const POPUPS_DOCUMENT_MAX_BYTES: ConfigKey = ConfigKey("popups.document_max_bytes");
/// Most records that follow one (ADR 046).
pub(crate) const FOLLOWERS_MAX: ConfigKey = ConfigKey("forms.followers_max");
/// A tenant's screen overlay document (ADR 030 decision 6): most bytes, most label overrides, longest label.
pub(crate) const OVERLAY_MAX_BYTES: ConfigKey = ConfigKey("screens.overlay_max_bytes");
pub(crate) const OVERLAY_MAX_LABELS: ConfigKey = ConfigKey("screens.overlay_max_labels");
pub(crate) const LABEL_MAX_LENGTH: ConfigKey = ConfigKey("screens.label_max_length");
pub(crate) const OVERLAY_MAX_NODES: ConfigKey = ConfigKey("screens.overlay_max_nodes");
/// A person's own preferences (k-user-prefs): most bytes of one person's kept keys and values together.
pub(crate) const PREFS_MAX_BYTES: ConfigKey = ConfigKey("prefs.max_bytes");
/// Most push devices one person holds (ADR 045); one more removes the device seen least recently.
pub(crate) const PUSH_MAX_DEVICES: ConfigKey = ConfigKey("messaging.push_max_devices");
/// The longest push token kept (ADR 045).
pub(crate) const PUSH_TOKEN_MAX: ConfigKey = ConfigKey("messaging.push_token_max_bytes");
/// The longest value of one tenant secret (ADR 034).
pub(crate) const SECRET_MAX_BYTES: ConfigKey = ConfigKey("secrets.value_max_bytes");
pub(crate) const FILTERS_PER_BLOCK: ConfigKey = ConfigKey("filters.per_block_max");

/// Fields a tenant adds (ADR 038): most active ones on an entity, most bytes of values on a record.
pub(crate) const TENANT_FIELDS_MAX: ConfigKey = ConfigKey("tenant_fields.per_entity_max");
pub(crate) const TENANT_FIELDS_BYTES: ConfigKey = ConfigKey("tenant_fields.values_max_bytes");

/// A filter an agency chooses, timed on its own data (ADR 039): from when it is slow, and when it is refused.
pub(crate) const FILTER_SLOW_MS: ConfigKey = ConfigKey("filters.slow_ms");
pub(crate) const FILTER_REFUSED_MS: ConfigKey = ConfigKey("filters.refused_ms");
/// The values a filter offers: most in one page, fewest letters of a search, longest read.
pub(crate) const VALUES_PAGE_MAX: ConfigKey = ConfigKey("filters.values_page_max");
pub(crate) const VALUES_FIND_MIN: ConfigKey = ConfigKey("filters.values_find_min");
pub(crate) const VALUES_MS: ConfigKey = ConfigKey("filters.values_ms");

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct FilterValues {
    pub page: u32,
    pub find_min: u32,
    pub ms: u32,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct FilterCost {
    pub slow_ms: u32,
    pub refused_ms: u32,
}

impl FilterCost {
    /// Slow comes before refused, or no filter is ever published with a warning.
    fn of(slow_ms: u32, refused_ms: u32) -> Result<Self, String> {
        if slow_ms < refused_ms {
            Ok(FilterCost {
                slow_ms,
                refused_ms,
            })
        } else {
            Err(format!(
                "{}: {slow_ms} is not below {} ({refused_ms})",
                FILTER_SLOW_MS.0, FILTER_REFUSED_MS.0
            ))
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct TenantFieldLimits {
    pub per_entity: u32,
    pub bytes: u32,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Limits {
    pub list: query::ListLimits,
    pub memberships: u32,
    /// Most children one membership may list.
    pub membership_children: u32,
    /// Most rows a guard or lock reads through one `many` relation.
    pub related: u32,
    pub export_rows: u32,
    pub filter: filter::FilterLimits,
    pub view_name: u32,
    pub views_read: u32,
    /// Most messages one inbox read answers.
    pub inbox: u32,
    /// Most rows one inbox read scans (its declared minimum is above `inbox`'s maximum).
    pub inbox_scan: u32,
    /// Most messages one read of the failed messages answers (its maximum is below `inbox_scan`'s minimum).
    pub failed: u32,
    /// Most messages one read of a delivery log answers (its maximum is below `inbox_scan`'s minimum).
    pub log: u32,
    /// Most banners one popup read answers.
    pub popup_banners: u32,
    /// Limits of a tenant's own popups.
    pub popup_docs: crate::popups_tenant::PopupLimits,
    /// Most records that follow one, asked of a record that starts to.
    pub followers: u32,
    /// Size limits of a tenant's screen overlay document.
    pub overlay: crate::ui_overlays::OverlayLimits,
    /// The longest value of one tenant secret, in bytes.
    pub secret_bytes: usize,
    /// Most bytes of one person's preferences.
    pub prefs_bytes: usize,
    pub tenant_fields: TenantFieldLimits,
    /// Most push devices of one person (ADR 045).
    pub push_devices: i64,
    /// The longest push token, in bytes.
    pub push_token: usize,
    pub filter_cost: FilterCost,
    pub filter_values: FilterValues,
}

impl Limits {
    /// From the registry defaults and the pack overlay.
    pub(crate) fn from_config(
        registry: &[KeyDecl],
        pack: &BTreeMap<String, serde_json::Value>,
    ) -> Self {
        Self::build(|k: ConfigKey| -> u32 {
            let d = registry
                .iter()
                .find(|d| d.key == k.0)
                .unwrap_or_else(|| panic!("{} is not declared", k.0));
            pack.get(k.0)
                .unwrap_or(&d.default)
                .as_u64()
                .and_then(|v| u32::try_from(v).ok())
                .unwrap_or_else(|| panic!("{} is not a positive integer", k.0))
        })
    }

    /// The keys read here, once, when the kernel is built.
    pub(crate) fn keys() -> BTreeSet<&'static str> {
        let seen = std::cell::RefCell::new(BTreeSet::new());
        let registry = manifest::core_registry();
        Self::build(|k| {
            seen.borrow_mut().insert(k.0);
            let d = registry.iter().find(|d| d.key == k.0);
            d.and_then(|d| d.default.as_u64())
                .and_then(|v| u32::try_from(v).ok())
                .unwrap_or_else(|| panic!("{} is not a positive integer", k.0))
        });
        seen.into_inner()
    }

    fn build(get: impl Fn(ConfigKey) -> u32) -> Self {
        let list = query::ListLimits {
            default: get(LIST_LIMIT_DEFAULT),
            max: get(LIST_LIMIT_MAX),
        };
        Self {
            related: related_max(get(RELATED_MAX), list.max).unwrap_or_else(|e| panic!("{e}")),
            list,
            memberships: under_list_max(MEMBERSHIPS_READ_MAX, get(MEMBERSHIPS_READ_MAX), list.max)
                .unwrap_or_else(|e| panic!("{e}")),
            membership_children: get(MEMBERSHIP_CHILDREN_MAX),
            export_rows: get(EXPORT_ROWS_MAX),
            filter: filter::FilterLimits {
                depth: get(FILTER_MAX_DEPTH),
                terms: get(FILTER_MAX_TERMS),
                values: get(FILTER_MAX_VALUES),
                value_len: get(FILTER_MAX_VALUE_LENGTH),
                back: get(FILTER_MAX_BACK),
            },
            view_name: get(VIEW_NAME_MAX),
            views_read: get(VIEWS_READ_MAX),
            inbox: get(INBOX_MAX),
            inbox_scan: get(INBOX_SCAN_MAX),
            failed: get(FAILED_MAX),
            log: get(LOG_MAX),
            popup_banners: get(POPUP_BANNER_MAX),
            popup_docs: crate::popups_tenant::PopupLimits {
                popups: get(POPUPS_LIVE_MAX) as usize,
                text_chars: get(POPUPS_TEXT_MAX) as usize,
                bytes: get(POPUPS_DOCUMENT_MAX_BYTES) as usize,
            },
            followers: get(FOLLOWERS_MAX),
            overlay: crate::ui_overlays::OverlayLimits {
                bytes: get(OVERLAY_MAX_BYTES) as usize,
                labels: get(OVERLAY_MAX_LABELS) as usize,
                label_chars: get(LABEL_MAX_LENGTH) as usize,
                nodes: get(OVERLAY_MAX_NODES) as usize,
                filters: get(FILTERS_PER_BLOCK) as usize,
            },
            secret_bytes: get(SECRET_MAX_BYTES) as usize,
            prefs_bytes: get(PREFS_MAX_BYTES) as usize,
            filter_values: FilterValues {
                page: get(VALUES_PAGE_MAX),
                find_min: get(VALUES_FIND_MIN),
                ms: get(VALUES_MS),
            },
            filter_cost: FilterCost::of(get(FILTER_SLOW_MS), get(FILTER_REFUSED_MS))
                .unwrap_or_else(|e| panic!("{e}")),
            tenant_fields: TenantFieldLimits {
                per_entity: under_list_max(TENANT_FIELDS_MAX, get(TENANT_FIELDS_MAX), list.max)
                    .unwrap_or_else(|e| panic!("{e}")),
                bytes: get(TENANT_FIELDS_BYTES),
            },
            push_devices: i64::from(get(PUSH_MAX_DEVICES)),
            push_token: get(PUSH_TOKEN_MAX) as usize,
        }
    }

    /// The platform defaults (a kernel without a pack).
    pub(crate) fn declared() -> Self {
        Self::from_config(manifest::core_registry(), &BTreeMap::new())
    }
}

/// A read cap the list query clamps to `list.max`: it must stay below it, or a read that hits the cap is
/// indistinguishable from one that was clamped (the caller could not tell "more rows exist").
pub(crate) fn under_list_max(key: ConfigKey, n: u32, cap: u32) -> Result<u32, String> {
    if n > 0 && n < cap {
        Ok(n)
    } else {
        Err(format!(
            "{}: {n} is not between 1 and {} (below {})",
            key.0,
            cap.saturating_sub(1),
            LIST_LIMIT_MAX.0
        ))
    }
}

/// Most rows a guard or lock reads through one relation.
pub(crate) const RELATED_MAX: ConfigKey = ConfigKey("command.related_max");

/// The declared read limit of a `many` relation. One row more than the limit is read to detect an overflow, and
/// the query builder caps every read at `cap` (`kernel.list_limit_max`), so a limit at or above that cap would
/// judge a rule on a silent part.
pub(crate) fn related_max(n: u32, cap: u32) -> Result<u32, String> {
    if n > 0 && n < cap {
        Ok(n)
    } else {
        Err(format!(
            "{}: {n} is not between 1 and {} (below {})",
            RELATED_MAX.0,
            cap.saturating_sub(1),
            LIST_LIMIT_MAX.0
        ))
    }
}

#[cfg(test)]
mod read_cap_tests {
    use super::*;

    #[test]
    fn the_membership_read_cap_must_stay_below_the_list_maximum() {
        assert_eq!(under_list_max(MEMBERSHIPS_READ_MAX, 200, 500), Ok(200));
        assert!(
            under_list_max(MEMBERSHIPS_READ_MAX, 500, 500).is_err(),
            "a read cap equal to the list maximum refused"
        );
        assert!(under_list_max(MEMBERSHIPS_READ_MAX, 0, 500).is_err());
    }

    #[test]
    fn a_filter_is_slow_before_it_is_refused() {
        assert!(FilterCost::of(300, 2000).is_ok());
        for (slow, refused) in [(2000, 2000), (5000, 2000)] {
            assert!(
                FilterCost::of(slow, refused).is_err(),
                "SLOW AFTER REFUSED: {slow}, {refused}"
            );
        }
    }
}
