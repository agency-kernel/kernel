//! A provider plans a one-off session of one of their own pairs (k-tutor-oneoff-session). Who takes part, the school and
//! the delivery mode are the pair's, never the request's: the request gives a time and, if it wants one, a title.
//!
//! A provider has no right to create sessions, and gains none: the pair is read with their own rights, and the session
//! is written as the declared principal [`PRINCIPAL`] once the pair is found to be theirs, live and remote. Every check
//! of a new session holds (closed days, commitment dates, taken slots). A clash names only the sessions the provider
//! sees, as when they write themselves.
use kernel_api::{
    ConfigKey, DateTime, PortError, PortResult, Reason, RecordId, Records, RequestCtx, Settings,
    Utc, VideoRooms, read,
};
use manifest::Manifest;

use crate::{ENTITY, NewDetails, NewOccurrence, Occurrence, Occurrences, PAIR_FIELD, settings};

/// The declared principal that writes the session (`automations.yaml`; its rights: `policies.d/pair-planner.cedar`).
pub const PRINCIPAL: &str = "pair_planner";
const ALLOWED: ConfigKey = ConfigKey("occurrence.provider_plans");
const REMOTE: &str = "remote";

/// What the provider gives: when, and what it is called (the pair's title when `None`).
#[derive(Debug, Clone, PartialEq)]
pub struct OwnSession {
    pub title: Option<String>,
    pub starts_at: DateTime<Utc>,
    pub ends_at: DateTime<Utc>,
    /// The tenant's clock now: a provider plans ahead only.
    pub now: DateTime<Utc>,
}

impl<R: Records, V: VideoRooms, S: Settings> Occurrences<R, V, S> {
    /// Plans one session of `pair` for its provider, the caller. A pair they do not see is not found; one they see
    /// but do not provide is forbidden. `planner` is [`PRINCIPAL`] in the caller's tenant.
    pub async fn plan_own(
        &self,
        ctx: &RequestCtx,
        planner: &RequestCtx,
        manifest: &Manifest,
        pair: RecordId,
        new: OwnSession,
    ) -> PortResult<Occurrence> {
        let b = self
            .blueprint
            .field(PAIR_FIELD)
            .and_then(|f| manifest.blueprint(f.ref_to.as_deref()?))
            .ok_or_else(|| PortError::Internal(format!("{PAIR_FIELD} names no entity")))?;
        let live = b.access.as_ref().and_then(|a| a.pairs.as_ref());
        let live = live.ok_or_else(|| PortError::Internal("a pair is never live".into()))?;
        let row = self.records.get(ctx, &b.table, pair).await?;
        let provider = read::uuid(&row, "provider_id")?;
        if provider != ctx.actor.0 || ctx.actor != ctx.subject {
            return Err(PortError::Forbidden);
        }
        if !live.states.contains(&read::text(&row, "status")?) {
            return Err(PortError::refused("engagement.not_active"));
        }
        if read::text(&row, "delivery_mode")? != REMOTE {
            return Err(PortError::refused("engagement.not_remote"));
        }
        let site = read::opt_uuid(&row, "site_id")?
            .ok_or_else(|| PortError::invalid("engagement.site_required"))?;
        if !settings::bool_at(&self.settings, ctx, ALLOWED, site).await? {
            return Err(PortError::refused("engagement.staff_plan"));
        }
        if new.starts_at <= new.now {
            return Err(PortError::refused("occurrence.planned_in_past"));
        }
        let session = NewOccurrence {
            site_id: site,
            provider_id: provider,
            beneficiary_id: Some(read::uuid(&row, "beneficiary_id")?),
            substitute_id: None,
            classroom_id: None,
            title: match new.title {
                Some(t) => t,
                None => read::text(&row, "title")?,
            },
            starts_at: new.starts_at,
            ends_at: new.ends_at,
            now: new.now,
            online: false,
            allow_closed_day: false,
            kind: None,
            parent_id: None,
            more: NewDetails {
                engagement_id: Some(pair.0),
                ..NewDetails::default()
            },
        };
        match self.create(planner, session).await {
            Err(PortError::Refused(r)) => Err(PortError::Refused(self.as_seen(ctx, r).await?)),
            done => done,
        }
    }

    /// `why` with only the clashes `ctx` sees named; the others are counted with the hidden ones.
    async fn as_seen(&self, ctx: &RequestCtx, mut why: Reason) -> PortResult<Reason> {
        for r in std::iter::once(&mut why.params).chain(why.also.iter_mut().map(|r| &mut r.params))
        {
            let Some(serde_json::Value::Array(all)) = r.get("conflicts") else {
                continue;
            };
            let mut shown = vec![];
            for c in all {
                let id = c["id"].as_str().and_then(|i| i.parse().ok());
                let seen = match id {
                    Some(id) => self.records.get(ctx, ENTITY, RecordId(id)).await,
                    None => Err(PortError::NotFound),
                };
                match seen {
                    Ok(_) => shown.push(c.clone()),
                    Err(PortError::NotFound) => {}
                    Err(e) => return Err(e),
                }
            }
            let hidden = r
                .get("hidden")
                .and_then(serde_json::Value::as_u64)
                .unwrap_or(0)
                + (all.len() - shown.len()) as u64;
            r.insert("conflicts".into(), shown.into());
            r.insert("hidden".into(), hidden.into());
        }
        Ok(why)
    }
}
