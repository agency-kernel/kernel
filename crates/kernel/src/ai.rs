//! The AI calls of a tenant (c-ai-port): one `ai_calls` row per call, and the monthly limit read from them. A call
//! holds the most it can use before it is made and is corrected to what it used after, so a call that was lost
//! counts in full. The limit holds as long as no call uses more than it held. The question and the answer are never stored.
use chrono::{DateTime, Datelike, Utc};
use kernel_api::assistant::{AiCall, AiUsage, AiUse};
use kernel_api::{ConfigKey, PortResult, Reason, Record, RequestCtx, TenantId, Uuid, Value};

use crate::db::Param;
use crate::db::tx::TenantTx;
use crate::query::{self, Binder};
use crate::session::{CONTENDED_RETRIES, unit};
use crate::{Kernel, KernelError, Session, filter};

const TABLE: &str = "ai_calls";
const FEATURES: ConfigKey = ConfigKey("ai.features");
const TOKENS_PER_MONTH: ConfigKey = ConfigKey("ai.tokens_per_month");
const TIME_ZONE: ConfigKey = ConfigKey("tenant.time_zone");

/// Serialises the limit check of one tenant until commit.
const LOCK: &str =
    "SELECT pg_advisory_xact_lock(hashtextextended($1::uuid::text || '/ai_calls', 0))";
/// The tokens used or held since `$2`.
const SINCE: &str =
    "SELECT coalesce(sum(tokens), 0)::int8 FROM ai_calls WHERE tenant_id = $1 AND made_at >= $2";
/// Settles the call `$2` of `$3`, once: `$4` tokens in, `$5` out, `$6` now.
const SETTLE: &str = "UPDATE ai_calls SET tokens = $4::int8 + $5::int8, tokens_in = $4, tokens_out = $5, settled_at = $6 \
     WHERE tenant_id = $1 AND id = $2 AND person_id = $3 AND settled_at IS NULL RETURNING id";

pub(crate) fn static_sql() -> Vec<&'static str> {
    vec![LOCK, SINCE, SETTLE]
}

fn refused(code: &str) -> KernelError {
    KernelError::Refused(Reason::new(code))
}

impl Kernel {
    /// The first instant of the tenant's calendar month.
    async fn month_start(
        &self,
        tx: &TenantTx,
        tenant: TenantId,
        now: DateTime<Utc>,
    ) -> Result<DateTime<Utc>, KernelError> {
        let zone = self.setting_in(tx, tenant, TIME_ZONE).await?;
        zone.as_str()
            .and_then(|z| z.parse::<chrono_tz::Tz>().ok())
            .and_then(|z| {
                filter::local_midnight(z, now.with_timezone(&z).date_naive().with_day(1)?)
            })
            .ok_or_else(|| {
                KernelError::Invalid(
                    Reason::new("config.unknown_time_zone").with("key", TIME_ZONE.0),
                )
            })
    }

    async fn take_in(
        &self,
        s: &Session,
        ctx: &RequestCtx,
        call: &AiCall,
    ) -> Result<Uuid, KernelError> {
        let config = self
            .config
            .as_ref()
            .ok_or_else(|| KernelError::Config("no manifest: settings are off".into()))?;
        let Some(feature) = config.ai_features.iter().find(|f| f.id == call.feature) else {
            return Err(KernelError::Invalid(
                Reason::new("ai.unknown_feature").with("feature", call.feature.as_str()),
            ));
        };
        let on = self.setting_in(&s.tx, ctx.tenant, FEATURES).await?;
        let on = on
            .as_array()
            .is_some_and(|a| a.iter().any(|f| f.as_str() == Some(&feature.id)));
        if !on {
            return Err(refused("ai.switched_off"));
        }
        // Nothing records a consent yet (c-ai-consent): until then such a feature sends nothing.
        if feature.personal_data {
            return Err(refused("ai.consent_required"));
        }
        if call.most_tokens <= 0 {
            return Err(KernelError::Config("an AI call that holds nothing".into()));
        }
        let limit = self.setting_in(&s.tx, ctx.tenant, TOKENS_PER_MONTH).await?;
        let limit = limit.as_i64().unwrap_or(0);
        s.tx.query(&Binder::new(ctx.tenant).finish(LOCK.to_string()))
            .await?;
        // The clock is read under the lock: a call that waited for it counts in the month it is made in.
        let now = self.clock.now(ctx.tenant);
        let mut b = Binder::new(ctx.tenant);
        b.bind(Param::Time(self.month_start(&s.tx, ctx.tenant, now).await?));
        let rows = s.tx.query(&b.finish(SINCE.to_string())).await?;
        let used: i64 = rows
            .first()
            .ok_or_else(|| KernelError::Db("sum returned no row".into()))?
            .try_get(0)
            .map_err(|e| KernelError::Db(e.to_string()))?;
        if used.saturating_add(call.most_tokens) > limit {
            return Err(KernelError::Refused(
                Reason::new("ai.monthly_limit").with("limit", limit),
            ));
        }
        let row = Record::from([
            ("feature".to_string(), Value::Text(feature.id.clone())),
            ("service".to_string(), Value::Text(call.service.clone())),
            ("model".to_string(), Value::Text(call.model.clone())),
            ("person_id".to_string(), Value::Uuid(ctx.actor.0)),
            ("tokens".to_string(), Value::Int(call.most_tokens)),
            ("made_at".to_string(), Value::Time(now)),
        ]);
        let (insert, id) = query::insert(self.internal(TABLE)?, ctx.tenant, &row)?;
        s.tx.query(&insert).await?;
        Ok(id)
    }

    async fn settle_in(
        &self,
        s: &Session,
        ctx: &RequestCtx,
        call: Uuid,
        used: AiUse,
    ) -> Result<(), KernelError> {
        if used.tokens_in < 0 || used.tokens_out < 0 {
            return Err(KernelError::Config(
                "an AI call used less than nothing".into(),
            ));
        }
        let mut b = Binder::new(ctx.tenant);
        b.bind(Param::Uuid(call));
        b.bind(Param::Uuid(ctx.actor.0));
        b.bind(Param::Int8(used.tokens_in));
        b.bind(Param::Int8(used.tokens_out));
        b.bind(Param::Time(self.clock.now(ctx.tenant)));
        let done = s.tx.query(&b.finish(SETTLE.to_string())).await?;
        if done.is_empty() {
            return Err(KernelError::NotFound);
        }
        Ok(())
    }
}

impl AiUsage for Kernel {
    async fn take(&self, ctx: &RequestCtx, call: &AiCall) -> PortResult<Uuid> {
        Ok(unit!(self, ctx, true, |s| self
            .take_in(s, ctx, call)
            .await)?)
    }

    async fn settle(&self, ctx: &RequestCtx, call: Uuid, used: AiUse) -> PortResult<()> {
        Ok(unit!(self, ctx, true, |s| self
            .settle_in(s, ctx, call, used)
            .await)?)
    }
}
