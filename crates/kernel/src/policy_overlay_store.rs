//! A tenant's policy overlay as config (ADR 004, k-policy-overlay branch 2): each publish is a version of
//! `access_policies` with its reason, who published it and, for a restore, the version it brought back. Every
//! operation is judged on the pack's set alone (`Kernel::open_on_pack`), so a broken union, or an overlay that forbids
//! Settings `edit`, never locks its own repair out. A whole-set (`replace`) row stays readable but is never restored:
//! a restore is a publish of the old version, and that copy would come back without the pack's later fixes.
use chrono::{DateTime, Utc};
use kernel_api::{Dir, ListQuery, PortResult, Record, RequestCtx, Value};
use uuid::Uuid;

use crate::access::Residual;
use crate::error::refused;
use crate::platform::audit::{Change, Why};
use crate::policy_overlay::{self, Grant};
use crate::session::Session;
use crate::{Kernel, KernelError, db, query, text_of};

/// The most grants one overlay holds (platform and pack only: an agency cannot raise it).
pub const MAX_GRANTS: kernel_api::ConfigKey = kernel_api::ConfigKey("access.overlay_max_grants");

/// One published version of a tenant's policies, newest first in [`Kernel::overlay_versions`].
#[derive(Debug, Clone, PartialEq)]
pub struct OverlayVersion {
    pub version: i64,
    /// `add` (an overlay of grants) or `replace` (a whole set written before the overlay: read only).
    pub kind: String,
    /// The admin's reason; `None` on a row written before reasons were kept.
    pub reason: Option<String>,
    pub published_by: Option<Uuid>,
    pub published_at: DateTime<Utc>,
    pub restored_from: Option<i64>,
    /// The grants of an `add` row.
    pub grants: Option<Vec<Grant>>,
}

impl Kernel {
    /// Publishes `grants` as the tenant's overlay with `reason` (required): a new version, the union checked as a
    /// whole (`policy_overlay::check`), by a tenant-wide admin judged on the pack's set. The new version.
    pub async fn publish_overlay(
        &self,
        ctx: &RequestCtx,
        grants: &[Grant],
        reason: &str,
    ) -> PortResult<i64> {
        let s = self.open_on_pack(ctx).await?;
        let r = async {
            self.require_overlay_writer(&s, ctx).await?;
            self.publish_grants(&s, ctx, grants, reason, None).await
        }
        .await;
        Ok(self.finish(s, r).await?)
    }

    /// Publishes again the grants of `version` with `reason`, as a new version naming it (`restored_from`). A
    /// whole-set row is refused (`access.overlay_restore_replace`), and so is a version the tenant never wrote
    /// (`config.unknown_version`).
    pub async fn restore_overlay(
        &self,
        ctx: &RequestCtx,
        version: i64,
        reason: &str,
    ) -> PortResult<i64> {
        let s = self.open_on_pack(ctx).await?;
        let r = async {
            // Who asks first: a version's existence is not told to someone who may not restore it.
            self.require_overlay_writer(&s, ctx).await?;
            let row = self
                .policy_version(&s, ctx, version)
                .await?
                .ok_or_else(|| {
                    KernelError::Refused(
                        refused("config.unknown_version").with("version", version.to_string()),
                    )
                })?;
            let Some(grants) = policy_overlay::stored(&row)? else {
                return Err(KernelError::Refused(
                    refused("access.overlay_restore_replace").with("version", version.to_string()),
                ));
            };
            self.publish_grants(&s, ctx, &grants, reason, Some(version))
                .await
        }
        .await;
        Ok(self.finish(s, r).await?)
    }

    /// Every published version, newest first (at most one list's worth), for a reader of the settings (Cedar `view`
    /// on the pack's set).
    pub async fn overlay_versions(&self, ctx: &RequestCtx) -> PortResult<Vec<OverlayVersion>> {
        let s = self.open_on_pack(ctx).await?;
        let r = async {
            if !self.settings_allowed(&s, ctx, "view")? {
                return Err(KernelError::Forbidden);
            }
            let t = self.internal("access_policies")?;
            let q = ListQuery::default().order("version", Dir::Desc);
            let rows =
                s.tx.query(&query::select_list(
                    t,
                    ctx.tenant,
                    &q,
                    &Residual::Always,
                    self.limits.list,
                )?)
                .await?;
            rows.iter()
                .map(|r| {
                    let r = db::decode(t, r)?;
                    let int = |k: &str| match r.get(k) {
                        Some(Value::Int(v)) => Some(*v),
                        _ => None,
                    };
                    Ok(OverlayVersion {
                        version: int("version").unwrap_or_default(),
                        kind: text_of(&r, "kind").unwrap_or_else(|| "replace".into()),
                        reason: text_of(&r, "reason"),
                        published_by: match r.get("published_by") {
                            Some(Value::Uuid(u)) => Some(*u),
                            _ => None,
                        },
                        published_at: match r.get("published_at") {
                            Some(Value::Time(t)) => *t,
                            _ => DateTime::<Utc>::default(),
                        },
                        restored_from: int("restored_from"),
                        grants: policy_overlay::stored(&r)?,
                    })
                })
                .collect()
        }
        .await;
        Ok(self.finish(s, r).await?)
    }

    /// A tenant-wide admin acting for themself, judged on the pack's set: who may publish or restore an overlay.
    async fn require_overlay_writer(
        &self,
        s: &Session,
        ctx: &RequestCtx,
    ) -> Result<(), KernelError> {
        self.require_admin(s)?;
        self.require_tenant_wide(s, ctx).await
    }

    /// The publish both [`Kernel::publish_overlay`] and [`Kernel::restore_overlay`] run, on a session opened on the
    /// pack's set.
    async fn publish_grants(
        &self,
        s: &Session,
        ctx: &RequestCtx,
        grants: &[Grant],
        reason: &str,
        restored_from: Option<i64>,
    ) -> Result<i64, KernelError> {
        if reason.trim().is_empty() {
            return Err(KernelError::Refused(refused("config.reason_required")));
        }
        let max = self.base_setting(MAX_GRANTS.0)?.as_i64().unwrap_or(0);
        if grants.len() as i64 > max {
            return Err(KernelError::Refused(
                refused("access.overlay_too_many")
                    .with("count", grants.len().to_string())
                    .with("max", max.to_string()),
            ));
        }
        let now = self.clock.now(ctx.tenant).timestamp();
        let rights = self.catalog.person_rights();
        let reads = self.all_read_scopes()?;
        let people = self.people()?;
        let checked = policy_overlay::check(
            grants,
            &self.access,
            &self.catalog,
            &people,
            &reads,
            &rights,
            now,
        );
        checked.map_err(KernelError::Refused)?;
        let grants = serde_json::to_value(grants).map_err(|e| KernelError::Db(e.to_string()))?;
        let rec = Record::from([
            // Never the compiled grants: a binary that predates `kind` reads `source` as a whole set, and an empty
            // one refuses everything (fail closed) where the grants alone would drop the pack's forbids.
            ("source".to_string(), Value::Text(String::new())),
            ("kind".to_string(), Value::Text("add".into())),
            ("grants".to_string(), Value::Json(grants)),
            ("reason".to_string(), Value::Text(reason.trim().to_string())),
            ("published_by".to_string(), Value::Uuid(ctx.actor.0)),
            (
                "restored_from".to_string(),
                restored_from.map_or(Value::Null, Value::Int),
            ),
        ]);
        let version = self.write_version(&s.tx, ctx.tenant, rec).await?;
        // The tenant's audit log, as every config change of an agency admin (ADR 029 item 4), in the same unit.
        let action = match restored_from {
            Some(_) => "access.overlay_restore",
            None => "access.overlay_publish",
        };
        let change = Change {
            action,
            object: "access_policies",
            from: Some(serde_json::json!({ "version": version - 1 })),
            to: Some(serde_json::json!({ "version": version, "restored_from": restored_from })),
            why: &Why::typed(reason.trim())?,
        };
        self.audit(s, ctx, change).await?;
        Ok(version)
    }

    /// The tenant's `access_policies` row at `version`.
    async fn policy_version(
        &self,
        s: &Session,
        ctx: &RequestCtx,
        version: i64,
    ) -> Result<Option<Record>, KernelError> {
        let t = self.internal("access_policies")?;
        let q = ListQuery::default()
            .filter("version", kernel_api::Op::Eq, Value::Int(version))
            .limit(1);
        let rows =
            s.tx.query(&query::select_list(
                t,
                ctx.tenant,
                &q,
                &Residual::Always,
                self.limits.list,
            )?)
            .await?;
        rows.first().map(|r| db::decode(t, r)).transpose()
    }
}
