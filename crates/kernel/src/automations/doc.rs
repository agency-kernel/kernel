//! The tenant's flows as the console reads them (ADR 008 amendment of 22 Dec, point 5): what `GET
//! /v1/settings/automations` answers. Per live flow: its label key, version and trigger kind, what a tenant may change
//! and in which range (the version's `tenant:` block), the declared and the effective timing, and whether it is off,
//! paused or in shadow, and at which level. With a draft that changes `automations.timing`, how many pending jobs of
//! each flow would be due at once when it is published (`burst`), so moving a reminder earlier shows its burst before
//! it happens. Read only: the same Cedar `view` on the tenant's `Settings` as `GET /v1/settings`.
use chrono::{DateTime, Utc};
use kernel_api::{PortResult, RequestCtx};
use manifest::{AutomationDecl, TenantTiming, TenantTuning, Trigger};
use serde::Serialize;
use serde_json::Value as Json;

use super::run::{PAUSED, SHADOW};
use super::{JobKind, schedule, time, time_of, tuning};
use crate::{Kernel, KernelError, Session};

/// Where a brake or a mode is set: on the version (shadow only), by the platform, by the tenant.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize)]
pub struct Levels {
    pub version: bool,
    pub platform: bool,
    pub tenant: bool,
}

impl Levels {
    pub fn any(&self) -> bool {
        self.version || self.platform || self.tenant
    }
}

/// One live flow.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct FlowDoc {
    pub id: String,
    /// Label key (`automation.<id>`), worded by the edge.
    pub label: String,
    pub version: i64,
    /// `relative_time`, `schedule`, `record_created`...
    pub trigger: &'static str,
    /// What the live version lets a tenant change, with its ranges.
    pub changeable: TenantTuning,
    pub declared: TenantTiming,
    /// The timing the live version uses for this tenant.
    pub effective: TenantTiming,
    /// The tenant set a timing this version does not allow: it is not used (`automation.timing_ignored`).
    pub timing_ignored: bool,
    pub off: bool,
    /// The tenant's `automations.off` lists the flow but this version cannot be turned off: it runs.
    pub off_ignored: bool,
    pub paused: Levels,
    pub shadow: Levels,
    /// With a draft that changes `automations.timing`: the pending jobs of this flow that would be due at once when it
    /// is published (a schedule's firing that would run late today counts one).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub burst: Option<i64>,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct AutomationsDoc {
    pub flows: Vec<FlowDoc>,
    /// The tenant's settings version (what a draft or a `PATCH /v1/settings` starts from).
    pub version: i64,
}

fn trigger_kind(t: &Trigger) -> &'static str {
    match t {
        Trigger::RecordCreated { .. } => "record_created",
        Trigger::RecordChanged { .. } => "record_changed",
        Trigger::StateEntered { .. } => "state_entered",
        Trigger::CommandRun { .. } => "command_run",
        Trigger::RelativeTime { .. } => "relative_time",
        Trigger::Schedule { .. } => "schedule",
        Trigger::Counted { .. } => "counted",
        Trigger::EraseAsked { .. } => "erase_asked",
    }
}

fn listed(v: &Json, id: &str) -> bool {
    v.as_array()
        .is_some_and(|a| a.iter().any(|x| x.as_str() == Some(id)))
}

/// The declared timing of `a` and the one it uses with the tenant's `timing`, and whether a tenant value was not used.
pub(crate) fn timings(a: &AutomationDecl, timing: &Json) -> (TenantTiming, TenantTiming, bool) {
    match &a.trigger {
        Trigger::RelativeTime { offset, .. } => {
            let (o, ignored) = tuning::offset_for(a, offset, timing);
            (
                TenantTiming {
                    offset: Some(offset.clone()),
                    ..TenantTiming::default()
                },
                TenantTiming {
                    offset: Some(o),
                    ..TenantTiming::default()
                },
                ignored,
            )
        }
        Trigger::Schedule { at, days, .. } => {
            let (eat, edays, ignored) = tuning::schedule_for(a, at, days, timing);
            (
                TenantTiming {
                    at: Some(at.clone()),
                    days: Some(days.clone()),
                    ..TenantTiming::default()
                },
                TenantTiming {
                    at: Some(eat),
                    days: Some(edays),
                    ..TenantTiming::default()
                },
                ignored,
            )
        }
        _ => (TenantTiming::default(), TenantTiming::default(), false),
    }
}

impl Kernel {
    /// The tenant's live flows (point 5 of the amendment): Cedar `view` on `Settings`, read only.
    pub async fn automations_doc(&self, ctx: &RequestCtx) -> PortResult<AutomationsDoc> {
        let s = self.open(ctx, false).await?;
        let r = self.s_automations_doc(&s, ctx).await;
        Ok(self.finish(s, r).await?)
    }

    async fn s_automations_doc(
        &self,
        s: &Session,
        ctx: &RequestCtx,
    ) -> Result<AutomationsDoc, KernelError> {
        if !self.settings_allowed(s, ctx, "view")? {
            return Err(KernelError::Forbidden);
        }
        let Some(d) = self.automation_decls() else {
            let (_, version) = self.settings_version(&s.tx, ctx.tenant, false).await?;
            return Ok(AutomationsDoc {
                flows: vec![],
                version,
            });
        };
        let tenant = |key: kernel_api::ConfigKey| async move {
            Ok::<_, KernelError>(
                self.tenant_value(&s.tx, ctx.tenant, key.0)
                    .await?
                    .map(|(_, v)| v)
                    .unwrap_or(Json::Null),
            )
        };
        let timing = self.setting_in(&s.tx, ctx.tenant, tuning::TIMING).await?;
        let off = self.setting_in(&s.tx, ctx.tenant, tuning::OFF_KEY).await?;
        let (paused_p, paused_t) = (self.base_setting(PAUSED.0)?, tenant(PAUSED).await?);
        let (shadow_p, shadow_t) = (self.base_setting(SHADOW.0)?, tenant(SHADOW).await?);
        // A draft that sets or removes the timing: what its publish would leave.
        let drafted = self
            .draft_row(s, ctx)
            .await?
            .and_then(|(_, dr)| dr.changes.get(tuning::TIMING.0).cloned())
            .map(|v| v.unwrap_or_else(|| serde_json::json!({})));
        let now = self.due_now_in(&s.tx, ctx.tenant).await?;
        // The pending jobs a drafted timing would re-plan, read once for every flow.
        let pending = match &drafted {
            Some(_) => Some((
                self.pending_jobs(&s.tx, ctx.tenant, JobKind::Run).await?,
                self.pending_jobs(&s.tx, ctx.tenant, JobKind::Fanout)
                    .await?,
                self.zone_in(&s.tx, ctx.tenant).await?,
            )),
            None => None,
        };
        let mut flows = vec![];
        for a in &d.live {
            let (declared, effective, timing_ignored) = timings(a, &timing);
            let is_off = listed(&off, &a.id);
            let burst = match (&drafted, &pending) {
                (Some(next), Some((runs, firings, tz))) => {
                    let jobs = match a.trigger {
                        Trigger::Schedule { .. } => firings,
                        _ => runs,
                    };
                    Some(self.burst(s, ctx, a, next, jobs, *tz, now).await?)
                }
                _ => None,
            };
            flows.push(FlowDoc {
                id: a.id.clone(),
                label: a.label.clone(),
                version: a.version,
                trigger: trigger_kind(&a.trigger),
                changeable: a.tenant.clone(),
                declared,
                effective,
                timing_ignored,
                off: is_off && a.tenant.can_turn_off,
                off_ignored: is_off && !a.tenant.can_turn_off,
                paused: Levels {
                    version: false,
                    platform: listed(&paused_p, &a.id),
                    tenant: listed(&paused_t, &a.id),
                },
                shadow: Levels {
                    version: a.mode == manifest::RunMode::Shadow,
                    platform: listed(&shadow_p, &a.id),
                    tenant: listed(&shadow_t, &a.id),
                },
                burst,
            });
        }
        let (_, version) = self.settings_version(&s.tx, ctx.tenant, false).await?;
        Ok(AutomationsDoc { flows, version })
    }

    /// The pending `jobs` of `a`'s flow that `next` (a value of `automations.timing`) would make due at once: each
    /// job re-planned with its own version, as the publish would re-plan it.
    #[allow(clippy::too_many_arguments)]
    async fn burst(
        &self,
        s: &Session,
        ctx: &RequestCtx,
        a: &AutomationDecl,
        next: &Json,
        jobs: &[super::replan::PendingJob],
        tz: chrono_tz::Tz,
        now: DateTime<Utc>,
    ) -> Result<i64, KernelError> {
        let mut n = 0;
        match &a.trigger {
            Trigger::RelativeTime { .. } => {
                for j in jobs {
                    let Trigger::RelativeTime { field, offset, .. } = &j.spec.trigger else {
                        continue;
                    };
                    if j.spec.id != a.id {
                        continue;
                    }
                    let Some(rec) = self.pending_record(&s.tx, ctx.tenant, j).await? else {
                        continue;
                    };
                    let (o, _) = tuning::offset_for(&j.spec, offset, next);
                    let at = time_of(&rec, field).and_then(|b| time::relative_instant(b, &o, tz));
                    if j.planned_at > now && at.is_some_and(|i| i <= now) {
                        n += 1;
                    }
                }
            }
            Trigger::Schedule { .. } => {
                for j in jobs {
                    if j.spec.id != a.id || j.event.after.is_some() {
                        continue;
                    }
                    let Some(wall) = j.event.base.as_deref().and_then(schedule::firing_wall) else {
                        continue;
                    };
                    let Some((at, days)) = schedule::timing_of(&j.spec, next) else {
                        continue;
                    };
                    let today = now.with_timezone(&tz).date_naive();
                    if j.planned_at > now
                        && !schedule::in_force(wall, at, &days)
                        && wall.date() == today
                        && time::day_allowed(today, &days)
                        && time::resolve_local(today.and_time(at), tz).is_some_and(|i| i <= now)
                        && !self.day_taken(&s.tx, ctx.tenant, &a.id, today).await?
                    {
                        n += 1;
                    }
                }
            }
            _ => {}
        }
        Ok(n)
    }
}
