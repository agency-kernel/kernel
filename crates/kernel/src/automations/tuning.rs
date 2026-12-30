//! What a tenant may change in a flow (ADR 008 amendment of 22 Dec, point 2): the two tenant keys
//! `automations.off` and `automations.timing`, checked against the `tenant:` block of each flow's live version.
//!
//! - **Off** lists only flows whose live version declares `can_turn_off` (`automations.not_optional`).
//! - **Timing** sets, per flow, only fields the live version declares tunable (`automations.not_tunable`), each
//!   inside its range (`automations.timing_out_of_range`, with the range in the params).
//!
//! The same checks answer a settings write and a pack upgrade's dry run (with the candidate's versions), so a stored
//! value a narrower version no longer allows is reported before the upgrade.
use std::collections::BTreeMap;

use kernel_api::Reason;
use manifest::{Manifest, TenantTiming, TenantTuning};
use serde_json::Value as Json;

/// A tenant timing outside the version's range (params: key, value, field, range).
pub(crate) const OUT_OF_RANGE: &str = "automations.timing_out_of_range";
/// The tenant key that turns flows off.
pub(crate) const OFF_KEY: kernel_api::ConfigKey = kernel_api::ConfigKey("automations.off");
/// Its name.
pub(crate) const OFF: &str = OFF_KEY.0;

/// The live version's `tenant:` block of each flow. The load check keeps each part on the trigger it belongs to.
pub(crate) type Tuning = BTreeMap<String, TenantTuning>;

/// The live versions of `m`, by flow id.
pub(crate) fn tuning_of(m: &Manifest) -> Tuning {
    m.live_automations()
        .into_iter()
        .map(|a| (a.id.clone(), a.tenant.clone()))
        .collect()
}

fn ids(v: &Json) -> impl Iterator<Item = &str> {
    v.as_array().into_iter().flatten().filter_map(Json::as_str)
}

/// Whether `automations.off` may list `id`: its live version lets a tenant turn it off. A flow with no live version
/// is `config.unknown_flow`'s, checked before, so it is not refused here.
pub(crate) fn may_turn_off(t: &Tuning, id: &str) -> bool {
    t.get(id).is_none_or(|x| x.can_turn_off)
}

/// Why `v`, a value of `automations.off`, is refused: a flow its live version does not let a tenant turn off.
pub(crate) fn off_refusal(t: &Tuning, v: &Json) -> Option<Reason> {
    ids(v).find(|id| !may_turn_off(t, id)).map(|id| {
        Reason::new("automations.not_optional")
            .with("key", OFF)
            .with("value", id)
    })
}

/// Why `v`, a `flow_timing` value of `key`, is refused, if it is.
pub(crate) fn timing_refusal(t: &Tuning, key: &str, v: &Json) -> Option<Reason> {
    let Some(set) = TenantTiming::set_of(v) else {
        return Some(Reason::new("config.bad_value").with("key", key));
    };
    for (flow, chosen) in &set {
        let no = |field: &str| {
            Some(
                Reason::new("automations.not_tunable")
                    .with("key", key)
                    .with("value", flow.as_str())
                    .with("field", field),
            )
        };
        let Some(tuning) = t.get(flow) else {
            return Some(
                Reason::new("config.unknown_flow")
                    .with("key", key)
                    .with("value", flow.as_str()),
            );
        };
        let out = |field: &str, range: String| {
            Some(
                Reason::new(OUT_OF_RANGE)
                    .with("key", key)
                    .with("value", flow.as_str())
                    .with("field", field)
                    .with("range", range),
            )
        };
        if let Some(o) = &chosen.offset {
            let Some(r) = tuning.offset.as_ref() else {
                return no("offset");
            };
            let (unit, bounds) = match (o.minutes, o.days) {
                (Some(_), _) => ("minutes", r.minutes),
                _ => ("days", r.days),
            };
            let Some(b) = bounds else {
                return no(&format!("offset.{unit}"));
            };
            if !r.holds(o) {
                return out(&format!("offset.{unit}"), format!("{}..{}", b.min, b.max));
            }
        }
        if let Some(at) = &chosen.at {
            let Some(r) = tuning.at.as_ref() else {
                return no("at");
            };
            if !within(at, r) {
                return out("at", format!("{}..{}", r.from, r.to));
            }
        }
        if chosen.days.is_some() && !tuning.days {
            return no("days");
        }
    }
    None
}

/// Whether `at` lies in `r`, compared as times: `%H:%M` also reads `1:00`, and "1:00" sorts after "16:00" as text.
/// A time that does not read is outside.
fn within(at: &str, r: &manifest::AtRange) -> bool {
    let t = |s: &str| chrono::NaiveTime::parse_from_str(s, "%H:%M").ok();
    match (t(at), t(&r.from), t(&r.to)) {
        (Some(x), Some(from), Some(to)) => from <= x && x <= to,
        _ => false,
    }
}

/// The tenant key that sets the timing of flows.
pub(crate) const TIMING: kernel_api::ConfigKey = kernel_api::ConfigKey("automations.timing");
/// Why a job of an off flow was skipped. Such a job is never made pending again (`REVIVE` leaves it alone).
pub(crate) const OFF_REASON: &str = "automation.off";
/// On the trail of a run whose version does not allow the tenant's timing: the declared one was used.
pub(crate) const TIMING_IGNORED: &str = "automation.timing_ignored";

/// The tenant's chosen timing of `flow`, if it set one and the value has the shape of a `flow_timing` (a stored value
/// is checked when set; one that no longer reads is ignored, never an error at run time).
fn chosen(timing: &Json, flow: &str) -> Option<TenantTiming> {
    TenantTiming::set_of(timing)?.remove(flow)
}

/// The offset a relative-time job of version `spec` uses: the tenant's, when `spec` itself declares it tunable and
/// the value inside its range; otherwise the declared one. `true` when the tenant set an offset this version does
/// not allow (a newer version narrowed it), so the trail can say why it is ignored (`automation.timing_ignored`).
pub(crate) fn offset_for(
    spec: &manifest::AutomationDecl,
    declared: &manifest::Offset,
    timing: &Json,
) -> (manifest::Offset, bool) {
    let Some(o) = chosen(timing, &spec.id).and_then(|t| t.offset) else {
        return (declared.clone(), false);
    };
    match &spec.tenant.offset {
        Some(r) if r.holds(&o) => (o, false),
        _ => (declared.clone(), true),
    }
}

/// The time and days a schedule firing of version `spec` uses: each the tenant's when `spec` declares it tunable
/// (and the time inside its range), otherwise the declared one. `true` when a tenant value was not used.
pub(crate) fn schedule_for(
    spec: &manifest::AutomationDecl,
    at: &str,
    days: &[manifest::Weekday],
    timing: &Json,
) -> (String, Vec<manifest::Weekday>, bool) {
    let (mut at, mut days, mut ignored) = (at.to_string(), days.to_vec(), false);
    let Some(t) = chosen(timing, &spec.id) else {
        return (at, days, ignored);
    };
    if let Some(x) = t.at {
        match &spec.tenant.at {
            Some(r) if within(&x, r) => at = x,
            _ => ignored = true,
        }
    }
    if let Some(d) = t.days {
        if spec.tenant.days {
            days = d;
        } else {
            ignored = true;
        }
    }
    (at, days, ignored)
}
