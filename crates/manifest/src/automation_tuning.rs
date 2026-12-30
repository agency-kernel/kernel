//! Load checks of a version's `tenant:` block (ADR 008 amendment of 22 Dec): what a tenant may change, declared on
//! the version and checked like the rest of it.
//!
//! - `offset` belongs to a `relative_time` trigger, `at` and `days` to a `schedule` trigger.
//! - Each range is ordered, and the version's own timing is inside it: the declared offset in the range of its own
//!   unit, the declared `at` between `from` and `to`. So the pack's value is always one a tenant could choose.
use crate::model::{AutomationDecl, Trigger};

fn time(t: &str) -> Option<chrono::NaiveTime> {
    chrono::NaiveTime::parse_from_str(t, "%H:%M").ok()
}

/// Why the version's `tenant:` block is refused, if it is.
pub(crate) fn check(a: &AutomationDecl) -> Result<(), String> {
    let t = &a.tenant;
    match &a.trigger {
        Trigger::RelativeTime { offset, .. } => {
            if t.at.is_some() || t.days {
                return Err("tenant: at and days belong to a schedule trigger".into());
            }
            if let Some(r) = &t.offset {
                if r.minutes.is_none() && r.days.is_none() {
                    return Err("tenant: offset names no unit".into());
                }
                for (unit, b) in [("minutes", r.minutes), ("days", r.days)] {
                    if let Some(b) = b
                        && b.min > b.max
                    {
                        return Err(format!(
                            "tenant: offset {unit} min {} is above max {}",
                            b.min, b.max
                        ));
                    }
                }
                if !r.holds(offset) {
                    return Err(
                        "tenant: the declared offset is outside the range of its unit".into(),
                    );
                }
            }
        }
        Trigger::Schedule { at, .. } => {
            if t.offset.is_some() {
                return Err("tenant: offset belongs to a relative_time trigger".into());
            }
            if let Some(r) = &t.at {
                let (Some(from), Some(to)) = (time(&r.from), time(&r.to)) else {
                    return Err(format!("tenant: at {} to {} is not HH:MM", r.from, r.to));
                };
                if from > to {
                    return Err(format!("tenant: at from {} is after to {}", r.from, r.to));
                }
                // The trigger's own `at` is checked as HH:MM before this.
                if time(at).is_some_and(|x| x < from || x > to) {
                    return Err(format!(
                        "tenant: the declared at {at} is outside {} to {}",
                        r.from, r.to
                    ));
                }
            }
        }
        _ => {
            if t.tunable() {
                return Err(
                    "tenant: only a relative_time or schedule trigger has a timing to change"
                        .into(),
                );
            }
        }
    }
    Ok(())
}
