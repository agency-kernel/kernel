//! Tenant config drafts, publish, history and restore (ADR 029 decision 6), over the tenant overlay
//! (`config_values`) and its version (`config_versions`, the settings document's optimistic check).
//!
//! - **One draft per tenant** (`config_drafts`, unique on the tenant): the settings version it was started from and
//!   its changes by key (`null` removes the tenant value). Saving checks every change like `PATCH /v1/settings`
//!   (`config.not_tenant_scoped`, `config.out_of_range`, `config.bad_value`, ...) and that the draft's version is
//!   the current one.
//! - **Publish** applies the draft in one unit of work: the version row locked `FOR UPDATE` first (the lock order of
//!   every writer of a tenant value), the draft's version compared (409 `record.stale`: a stale draft is refused,
//!   never merged), every change checked again against today's bounds and ceilings (a platform value may have been
//!   lowered since the save), the values written with their trail entries, the version moved by one, the whole
//!   overlay kept as a snapshot with the reason, and the draft removed. The reason is typed, or generated when no
//!   reason is typed and every change is to a `low`- or `medium`-risk key ([`typed_reason_needed`], ADR 029
//!   amendment of 23 Dec): `changed: <key>, ...`, kept with `reason_generated` so history tells it from a typed one.
//! - **History** lists the snapshots, newest first. **Restore** publishes an old snapshot's overlay as a new version
//!   (history is never rewritten): the same locks and checks, `restored_from` naming the version.
//!
//! Walls (tier 1): reads and writes run in the caller's tenant transaction through the tenant-bound builder (RLS
//! underneath); the same access as the settings document (Cedar `view` to read, `edit` plus a tenant-wide admin to
//! write, access checked first so a refused caller learns nothing); a typed reason is required for a restore and for a
//! publish with a `high`-risk change or a key of no declared risk, decided from the loaded registry, never from the
//! request; a
//! secret key's value is never answered by the draft or the history (it is stored, so a restore can bring it back).
use std::collections::BTreeMap;

use chrono::{DateTime, Utc};
use kernel_api::{Dir, ListQuery, Op, PortResult, Reason, Record, RequestCtx, Value};
use manifest::Scope;
use serde_json::{Value as J, json};
use uuid::Uuid;

use crate::access::Residual;
use crate::config_groups::{Entry, entry};
use crate::error::refused;
use crate::platform::audit::Why;
use crate::session::{CONTENDED_RETRIES, unit};
use crate::settings::{Confirmed, SETTINGS_ENTITY};
use crate::{Kernel, KernelError, Session, db, query};

const DRAFTS: &str = "config_drafts";
const SNAPSHOTS: &str = "config_snapshots";
const VALUES: &str = "config_values";
/// Trail actions on the draft and snapshot rows (the value rows get `settings.set` / `settings.unset`).
const PUBLISH: &str = "settings.publish";
const RESTORE: &str = "settings.restore";

/// What a secret key's value reads as in a draft or a version.
pub fn secret_marker() -> J {
    json!({ "secret": true })
}

/// The tenant's draft: the settings version it starts from and its changes (`None`: remove the tenant value).
#[derive(Debug, Clone, PartialEq, Default)]
pub struct ConfigDraft {
    pub base_version: i64,
    pub changes: BTreeMap<String, Option<J>>,
}

/// The tenant's draft, if any, and its current settings version (what a new draft starts from).
#[derive(Debug, Clone, PartialEq, Default)]
pub struct DraftDoc {
    pub draft: Option<ConfigDraft>,
    pub version: i64,
}

/// One published version of the tenant overlay.
#[derive(Debug, Clone, PartialEq)]
pub struct ConfigVersion {
    pub version: i64,
    pub reason: String,
    /// The kernel wrote the reason (a low-risk publish without one), not the admin.
    pub reason_generated: bool,
    pub published_by: Uuid,
    pub published_at: DateTime<Utc>,
    /// The version a restore brought back.
    pub restored_from: Option<i64>,
    /// Every tenant value at this version, by key (a secret key's value as [`secret_marker`]).
    pub overlay: BTreeMap<String, J>,
}

/// The changes as stored (`null` for a removal).
fn changes_json(c: &BTreeMap<String, Option<J>>) -> J {
    J::Object(
        c.iter()
            .map(|(k, v)| (k.clone(), v.clone().unwrap_or(J::Null)))
            .collect(),
    )
}

fn changes_of(v: &J) -> BTreeMap<String, Option<J>> {
    v.as_object()
        .into_iter()
        .flatten()
        .map(|(k, v)| (k.clone(), (!v.is_null()).then(|| v.clone())))
        .collect()
}

/// The first changed key that needs a typed reason: a `high`-risk key, or one with no declared risk (counted as
/// high). `None`: every change is `low` or `medium`, so a publish without a reason gets a generated one.
pub(crate) fn typed_reason_needed<'a>(
    risks: &BTreeMap<String, manifest::registry_ui::Risk>,
    keys: impl IntoIterator<Item = &'a String>,
) -> Option<&'a str> {
    use manifest::registry_ui::Risk;
    keys.into_iter()
        .find(|k| !matches!(risks.get(*k), Some(Risk::Low | Risk::Medium)))
        .map(String::as_str)
}

/// The reason a publish of `changes` is kept with, and whether the kernel generated it: the typed one (trimmed) when
/// there is one; else `changed: <key>, ...` when no key needs a typed reason; else `config.reason_required`.
fn publish_reason(
    risks: &BTreeMap<String, manifest::registry_ui::Risk>,
    changes: &BTreeMap<String, Option<J>>,
    typed: &str,
) -> Result<(String, bool), KernelError> {
    if !typed.trim().is_empty() {
        return Ok((typed.trim().to_string(), false));
    }
    // The same code as an empty reason anywhere else, with no parameter (`reasons.yaml`): the page knows the risks.
    if typed_reason_needed(risks, changes.keys()).is_some() {
        return Err(KernelError::Invalid(Reason::new("config.reason_required")));
    }
    let keys: Vec<&str> = changes.keys().map(String::as_str).collect();
    Ok((format!("changed: {}", keys.join(", ")), true))
}

fn reason_of(reason: &str) -> Result<String, KernelError> {
    let r = reason.trim();
    if r.is_empty() {
        return Err(KernelError::Invalid(Reason::new("config.reason_required")));
    }
    Ok(r.to_string())
}

impl Kernel {
    /// Is `key` declared secret? (Unknown keys are not: they are refused before anything is stored.)
    fn is_secret(&self, key: &str) -> bool {
        self.decl(key).is_ok_and(|(_, d)| d.secret)
    }

    /// Access to read (Cedar `view` on the tenant's settings).
    fn require_view(&self, s: &Session, ctx: &RequestCtx) -> Result<(), KernelError> {
        if self.settings_allowed(s, ctx, "view")? {
            Ok(())
        } else {
            Err(KernelError::Forbidden)
        }
    }

    /// Access to write: Cedar `edit` and a tenant-wide admin, as for the settings document.
    async fn require_edit(&self, s: &Session, ctx: &RequestCtx) -> Result<(), KernelError> {
        if !self.settings_allowed(s, ctx, "edit")? {
            return Err(KernelError::Forbidden);
        }
        self.require_tenant_wide(s, ctx).await
    }

    /// Every refusal of a set of changes, at once (the settings document's checks).
    async fn change_refusals(
        &self,
        s: &Session,
        ctx: &RequestCtx,
        changes: &BTreeMap<String, Option<J>>,
    ) -> Result<(), KernelError> {
        let mut refusals = vec![];
        let own = self.own_fields_of(s, ctx, changes).await?;
        // Groups and their values: `group_refusals`, which reads what is stored.
        for (k, v) in changes
            .iter()
            .filter(|(k, _)| matches!(entry(k), Entry::Key(_)))
        {
            match v {
                Some(v) => refusals.extend(self.tenant_value_refusal_with(k, v, &own)?),
                None => {
                    let tenant_key = self
                        .decl(k)
                        .is_ok_and(|(_, d)| d.scopes.contains(&Scope::Tenant));
                    if !tenant_key {
                        refusals
                            .push(Reason::new("config.not_tenant_scoped").with("key", k.as_str()));
                    }
                }
            }
        }
        match Reason::gather(refusals) {
            Some(r) => Err(KernelError::Invalid(r)),
            None => Ok(()),
        }
    }

    /// What the draft does to `key`: nothing, a removal or a value.
    pub(crate) async fn drafted(
        &self,
        s: &Session,
        ctx: &RequestCtx,
        key: &str,
    ) -> Result<Option<Option<J>>, KernelError> {
        let draft = self.draft_row(s, ctx).await?;
        Ok(draft.and_then(|(_, mut d)| d.changes.remove(key)))
    }

    /// The draft row, `(id, draft)`.
    pub(crate) async fn draft_row(
        &self,
        s: &Session,
        ctx: &RequestCtx,
    ) -> Result<Option<(Uuid, ConfigDraft)>, KernelError> {
        let t = self.internal(DRAFTS)?;
        let rows =
            s.tx.query(&query::select_list(
                t,
                ctx.tenant,
                &ListQuery::default().limit(1),
                &Residual::Always,
                self.limits.list,
            )?)
            .await?;
        let Some(row) = rows.first() else {
            return Ok(None);
        };
        let r = db::decode(t, row)?;
        match (r.get("id"), r.get("base_version"), r.get("changes")) {
            (Some(Value::Uuid(id)), Some(Value::Int(v)), Some(Value::Json(c))) => Ok(Some((
                *id,
                ConfigDraft {
                    base_version: *v,
                    changes: changes_of(c),
                },
            ))),
            _ => Err(KernelError::Db(DRAFTS.into())),
        }
    }

    /// The tenant's stored values (one bounded read: only tenant-scoped keys are stored, one row each).
    async fn overlay(
        &self,
        s: &Session,
        ctx: &RequestCtx,
    ) -> Result<BTreeMap<String, J>, KernelError> {
        let t = self.internal(VALUES)?;
        let q = ListQuery::default()
            .order("key", Dir::Asc)
            .limit(self.limits.list.max);
        let rows =
            s.tx.query(&query::select_list(
                t,
                ctx.tenant,
                &q,
                &Residual::Always,
                self.limits.list,
            )?)
            .await?;
        if rows.len() >= self.limits.list.max as usize {
            return Err(KernelError::Config(
                "more tenant values than one list reads".into(),
            ));
        }
        let mut out = BTreeMap::new();
        for row in rows {
            let r = db::decode(t, &row)?;
            if let (Some(Value::Text(k)), Some(Value::Json(v))) = (r.get("key"), r.get("value")) {
                out.insert(k.clone(), v.clone());
            }
        }
        // The groups under their draft names: a snapshot holds them, a restore brings them back.
        out.extend(self.stored_groups(&s.tx, ctx.tenant).await?.overlay());
        Ok(out)
    }

    /// Writes `changes`, moves the version, keeps the overlay as a snapshot. The version row is locked and the
    /// changes checked by the caller. The new version.
    async fn apply_and_snapshot(
        &self,
        s: &Session,
        ctx: &RequestCtx,
        changes: &BTreeMap<String, Option<J>>,
        reason: &str,
        reason_generated: bool,
        restored_from: Option<i64>,
    ) -> Result<i64, KernelError> {
        let why = Why::typed(reason)?;
        for (k, v) in changes
            .iter()
            .filter(|(k, _)| matches!(entry(k), Entry::Key(_)))
        {
            // A draft or a restore confirms nothing: such a value is added by the settings document only.
            self.put_tenant_value(s, ctx, k, v.clone(), &why, &Confirmed::new())
                .await?;
        }
        self.apply_groups(s, ctx, changes, &why).await?;
        let version = self.bump_settings_version(&s.tx, ctx.tenant).await?;
        let overlay = self.overlay(s, ctx).await?;
        let t = self.internal(SNAPSHOTS)?;
        let rec = Record::from([
            ("version".to_string(), Value::Int(version)),
            (
                "overlay".to_string(),
                Value::Json(J::Object(overlay.into_iter().collect())),
            ),
            ("reason".to_string(), Value::Text(reason.to_string())),
            (
                "reason_generated".to_string(),
                Value::Bool(reason_generated),
            ),
            ("published_by".to_string(), Value::Uuid(ctx.actor.0)),
            (
                "published_at".to_string(),
                Value::Time(self.clock.now(ctx.tenant)),
            ),
            (
                "restored_from".to_string(),
                restored_from.map_or(Value::Null, Value::Int),
            ),
        ]);
        let (b, id) = query::insert(t, ctx.tenant, &rec)?;
        s.tx.query(&b).await?;
        let inputs = Record::from([
            ("version".to_string(), Value::Int(version)),
            ("reason".to_string(), Value::Text(reason.to_string())),
            (
                "reason_generated".to_string(),
                Value::Bool(reason_generated),
            ),
        ]);
        let action = if restored_from.is_some() {
            RESTORE
        } else {
            PUBLISH
        };
        self.trail(&s.tx, ctx, t, id, action, None, None, Some(&inputs))
            .await?;
        Ok(version)
    }

    /// The version row locked, compared with `expected` (409 `record.stale`).
    async fn lock_version(
        &self,
        s: &Session,
        ctx: &RequestCtx,
        expected: i64,
    ) -> Result<(), KernelError> {
        let (_, current) = self.settings_version(&s.tx, ctx.tenant, true).await?;
        if current != expected {
            return Err(KernelError::Refused(
                refused("record.stale")
                    .with("entity", SETTINGS_ENTITY)
                    .with("expected", expected)
                    .with("current", current),
            ));
        }
        Ok(())
    }

    /// A draft as a reader sees it: a secret key's value as the marker.
    fn shown_draft(&self, mut d: ConfigDraft) -> ConfigDraft {
        for (k, v) in d.changes.iter_mut() {
            if v.is_some() && self.is_secret(k) {
                *v = Some(secret_marker());
            }
        }
        d
    }

    /// The tenant's draft, if any (Cedar `view`).
    pub async fn config_draft(&self, ctx: &RequestCtx) -> PortResult<DraftDoc> {
        let s = self.open(ctx, false).await?;
        let r = async {
            self.require_view(&s, ctx)?;
            let draft = self
                .draft_row(&s, ctx)
                .await?
                .map(|(_, d)| self.shown_draft(d));
            let (_, version) = self.settings_version(&s.tx, ctx.tenant, false).await?;
            Ok(DraftDoc { draft, version })
        }
        .await;
        Ok(self.finish(s, r).await?)
    }

    /// Saves the tenant's draft (replacing the one there): its version must be the current one and every change
    /// must pass the settings checks.
    pub async fn save_config_draft(
        &self,
        ctx: &RequestCtx,
        draft: ConfigDraft,
    ) -> PortResult<ConfigDraft> {
        let r: Result<ConfigDraft, KernelError> = unit!(self, ctx, true, |s| {
            async {
                self.require_edit(s, ctx).await?;
                if draft.changes.is_empty() {
                    return Err(KernelError::Invalid(Reason::new(
                        "record.nothing_to_change",
                    )));
                }
                self.change_refusals(s, ctx, &draft.changes).await?;
                self.lock_version(s, ctx, draft.base_version).await?;
                self.member_check(&s.tx, ctx.tenant, &draft.changes).await?;
                self.group_refusals(&s.tx, ctx.tenant, &draft.changes)
                    .await?;
                // Refused now rather than at publish.
                let now = self.overlay(s, ctx).await?;
                for (k, v) in &draft.changes {
                    self.newly_confirmed(k, now.get(k), v.as_ref(), &Confirmed::new())?;
                }
                let t = self.internal(DRAFTS)?;
                let set = Record::from([
                    ("base_version".to_string(), Value::Int(draft.base_version)),
                    (
                        "changes".to_string(),
                        Value::Json(changes_json(&draft.changes)),
                    ),
                ]);
                match self.draft_row(s, ctx).await? {
                    Some((id, _)) => {
                        s.tx.query(&query::update(t, ctx.tenant, id, &set, &Residual::Always)?)
                            .await?;
                    }
                    None => {
                        s.tx.query(&query::insert(t, ctx.tenant, &set)?.0).await?;
                    }
                }
                Ok(self.shown_draft(draft.clone()))
            }
            .await
        });
        Ok(r?)
    }

    /// Removes the tenant's draft (`config.no_draft` when there is none).
    pub async fn discard_config_draft(&self, ctx: &RequestCtx) -> PortResult<()> {
        let r: Result<(), KernelError> = unit!(self, ctx, true, |s| {
            async {
                self.require_edit(s, ctx).await?;
                let (id, _) = self
                    .draft_row(s, ctx)
                    .await?
                    .ok_or_else(|| KernelError::Refused(refused("config.no_draft")))?;
                let t = self.internal(DRAFTS)?;
                s.tx.query(&query::delete_by_id(t, ctx.tenant, id)?).await?;
                Ok(())
            }
            .await
        });
        Ok(r?)
    }

    /// Publishes the tenant's draft as one new version with `reason`; the new version.
    pub async fn publish_config_draft(&self, ctx: &RequestCtx, reason: &str) -> PortResult<i64> {
        let r: Result<i64, KernelError> = unit!(self, ctx, true, |s| {
            async {
                self.require_edit(s, ctx).await?;
                // The version row first (every writer's lock order), then the draft as that lock sees it.
                self.settings_version(&s.tx, ctx.tenant, true).await?;
                let (id, draft) = self
                    .draft_row(s, ctx)
                    .await?
                    .ok_or_else(|| KernelError::Refused(refused("config.no_draft")))?;
                self.lock_version(s, ctx, draft.base_version).await?;
                // Checked again: bounds and ceilings are today's, not the save's.
                self.change_refusals(s, ctx, &draft.changes).await?;
                // And the groups: the tree and the limits are today's too.
                self.group_refusals(&s.tx, ctx.tenant, &draft.changes)
                    .await?;
                // And the lists (`member_of`): a stored value may have moved since the save.
                self.member_check(&s.tx, ctx.tenant, &draft.changes).await?;
                // From the loaded registry, never from the request (ADR 029 amendment of 23 Dec).
                let cfg = self
                    .config
                    .as_ref()
                    .ok_or_else(|| KernelError::Config("no manifest: settings are off".into()))?;
                let (reason, generated) = publish_reason(&cfg.risks, &draft.changes, reason)?;
                let version = self
                    .apply_and_snapshot(s, ctx, &draft.changes, &reason, generated, None)
                    .await?;
                let t = self.internal(DRAFTS)?;
                s.tx.query(&query::delete_by_id(t, ctx.tenant, id)?).await?;
                Ok(version)
            }
            .await
        });
        Ok(r?)
    }

    /// The published versions, newest first (at most one list's worth; Cedar `view`), and the current settings
    /// version.
    pub async fn config_history(&self, ctx: &RequestCtx) -> PortResult<(Vec<ConfigVersion>, i64)> {
        let s = self.open(ctx, false).await?;
        let r = async {
            self.require_view(&s, ctx)?;
            let mut out = self.snapshots(&s, ctx, None).await?;
            for v in &mut out {
                for (k, x) in v.overlay.iter_mut() {
                    if self.is_secret(k) {
                        *x = secret_marker();
                    }
                }
            }
            let (_, version) = self.settings_version(&s.tx, ctx.tenant, false).await?;
            Ok((out, version))
        }
        .await;
        Ok(self.finish(s, r).await?)
    }

    /// Snapshots newest first, or the one of `version`.
    async fn snapshots(
        &self,
        s: &Session,
        ctx: &RequestCtx,
        version: Option<i64>,
    ) -> Result<Vec<ConfigVersion>, KernelError> {
        let t = self.internal(SNAPSHOTS)?;
        let mut q = ListQuery::default()
            .order("version", Dir::Desc)
            .limit(self.limits.list.max);
        if let Some(v) = version {
            q = q.filter("version", Op::Eq, Value::Int(v));
        }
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
            .map(|row| {
                let r = db::decode(t, row)?;
                match (
                    r.get("version"),
                    r.get("overlay"),
                    r.get("reason"),
                    r.get("published_by"),
                    r.get("published_at"),
                ) {
                    (
                        Some(Value::Int(v)),
                        Some(Value::Json(o)),
                        Some(Value::Text(reason)),
                        Some(Value::Uuid(by)),
                        Some(Value::Time(at)),
                    ) => Ok(ConfigVersion {
                        version: *v,
                        reason: reason.clone(),
                        reason_generated: matches!(
                            r.get("reason_generated"),
                            Some(Value::Bool(true))
                        ),
                        published_by: *by,
                        published_at: *at,
                        restored_from: match r.get("restored_from") {
                            Some(Value::Int(x)) => Some(*x),
                            _ => None,
                        },
                        overlay: o
                            .as_object()
                            .into_iter()
                            .flatten()
                            .map(|(k, v)| (k.clone(), v.clone()))
                            .collect(),
                    }),
                    _ => Err(KernelError::Db("config snapshot".into())),
                }
            })
            .collect()
    }

    /// Publishes the overlay of published `version` as a new version with `reason`; the new version. A pending
    /// draft becomes stale (its version is no longer the current one).
    pub async fn restore_config_version(
        &self,
        ctx: &RequestCtx,
        version: i64,
        reason: &str,
    ) -> PortResult<i64> {
        let r: Result<i64, KernelError> = unit!(self, ctx, true, |s| {
            async {
                self.require_edit(s, ctx).await?;
                let reason = reason_of(reason)?;
                self.settings_version(&s.tx, ctx.tenant, true).await?;
                let old = self
                    .snapshots(s, ctx, Some(version))
                    .await?
                    .into_iter()
                    .next()
                    .ok_or_else(|| {
                        KernelError::Refused(
                            refused("config.unknown_version").with("version", version),
                        )
                    })?;
                let now = self.overlay(s, ctx).await?;
                let mut changes: BTreeMap<String, Option<J>> = old
                    .overlay
                    .iter()
                    .map(|(k, v)| (k.clone(), Some(v.clone())))
                    .collect();
                for k in now.keys().filter(|k| !old.overlay.contains_key(*k)) {
                    changes.insert(k.clone(), None);
                }
                // Today's bounds and ceilings: an old value above a since-lowered ceiling is refused.
                self.change_refusals(s, ctx, &changes).await?;
                // An old version's groups against today's tree, vocabulary and limits.
                self.group_refusals(&s.tx, ctx.tenant, &changes).await?;
                // A restore is a tenant write too: its default must be one of its list (rev8 #291).
                self.member_check(&s.tx, ctx.tenant, &changes).await?;
                self.apply_and_snapshot(s, ctx, &changes, &reason, false, Some(version))
                    .await
            }
            .await
        });
        Ok(r?)
    }
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;

    use manifest::registry_ui::Risk;
    use serde_json::json;

    use super::{publish_reason, typed_reason_needed};

    fn risks() -> BTreeMap<String, Risk> {
        [
            ("a.low", Risk::Low),
            ("b.medium", Risk::Medium),
            ("c.high", Risk::High),
        ]
        .into_iter()
        .map(|(k, r)| (k.to_string(), r))
        .collect()
    }

    fn changes(keys: &[&str]) -> BTreeMap<String, Option<serde_json::Value>> {
        keys.iter()
            .map(|k| (k.to_string(), Some(json!(1))))
            .collect()
    }

    #[test]
    fn a_high_or_undeclared_risk_change_needs_a_typed_reason() {
        let r = risks();
        let keys = |ks: &[&str]| ks.iter().map(|k| k.to_string()).collect::<Vec<_>>();
        assert_eq!(typed_reason_needed(&r, &keys(&["a.low", "b.medium"])), None);
        assert_eq!(
            typed_reason_needed(&r, &keys(&["a.low", "c.high"])),
            Some("c.high"),
            "A HIGH-RISK CHANGE PUBLISHED WITHOUT A TYPED REASON"
        );
        assert_eq!(
            typed_reason_needed(&r, &keys(&["a.low", "z.unlisted"])),
            Some("z.unlisted"),
            "A KEY OF NO DECLARED RISK COUNTED AS LOW"
        );
    }

    #[test]
    fn a_low_risk_publish_without_a_reason_gets_a_generated_one() {
        let r = risks();
        assert_eq!(
            publish_reason(&r, &changes(&["b.medium", "a.low"]), "  ").unwrap(),
            ("changed: a.low, b.medium".to_string(), true)
        );
        assert_eq!(
            publish_reason(&r, &changes(&["a.low"]), " typo fixed ").unwrap(),
            ("typo fixed".to_string(), false),
            "a typed reason is kept as typed"
        );
        assert!(publish_reason(&r, &changes(&["c.high"]), "").is_err());
        assert_eq!(
            publish_reason(&r, &changes(&["c.high"]), "new admin role").unwrap(),
            ("new admin role".to_string(), false)
        );
    }
}
