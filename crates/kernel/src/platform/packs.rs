//! The packs this server runs and the candidates for their next version, for the operators (row bo-packs-versions,
//! ADR 029). A pack declares no version: what identifies one is its id, its origin (`built-in` or the name of its
//! `AP_PACKS_PATH` entry, never a server path) and the digest of its files ([`manifest::LoadedPack::digest`]).
//!
//! The dry run (`kernel::pack_upgrade::dry_run`) compares a loaded pack with its candidate on one tenant's stored
//! changes, read here from the tenant's own tables in one read-only operator transaction: its values, its org units'
//! values, its open settings draft and its live screen overlay (ADR 029 item 2: config and metadata, never records).
//! It writes nothing. The secret store is not read (ADR 034: a secret's value is never in these tables), and a
//! finding names keys, levels, codes and the candidate's bounds: the only stored text it can carry is a flow id. Like the other operator reads of one tenant's config, it writes no audit row: ADR 029 asks
//! for one per operator action and per read of records under a grant, not per read of config.
use std::sync::Arc;

use tokio::sync::OnceCell;

use kernel_api::{Dir, ListQuery, PortResult, Reason, Record, TenantId, Value};
use manifest::{LoadedPack, PackOrigin};
use serde_json::Value as J;

use super::{Operator, access};
use crate::access::Residual;
use crate::db::tx::TenantTx;
use crate::error::refused;
use crate::pack_upgrade::{self, FORMAT, TenantChanges};
use crate::ui_overlays::OverlayDoc;
use crate::{Kernel, KernelError, db, query};

const VALUES: &str = "config_values";
const UNIT_VALUES: &str = "org_unit_config_values";
const DRAFTS: &str = "config_drafts";
const OVERLAYS: &str = "ui_overlays";

/// The server's packs and their candidates, as loaded at start.
#[derive(Default)]
pub(crate) struct PackSet {
    loaded: Vec<LoadedPack>,
    /// `None`: `AP_PACKS_CANDIDATE_PATH` is unset, this server has no candidate.
    candidates: Option<Vec<LoadedPack>>,
    /// Per candidate, by position: what its own access policies refuse that the live pack's do not
    /// ([`pack_upgrade::pack_access`]), worked out at its first dry run and the same for every tenant.
    own: Vec<OnceCell<Option<pack_upgrade::Finding>>>,
}

/// One pack as the operators see it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PackEntry {
    pub id: String,
    pub origin: String,
    pub digest: String,
}

impl PackEntry {
    fn of(p: &LoadedPack) -> Self {
        PackEntry {
            id: p.manifest.pack.clone(),
            origin: p.origin.name(),
            digest: p.digest.clone(),
        }
    }
}

/// `GET /v1/platform/packs`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Packs {
    pub loaded: Vec<PackEntry>,
    /// `None`: no candidate path is set.
    pub candidates: Option<Vec<PackEntry>>,
}

/// One finding of a dry run.
#[derive(Debug, Clone, PartialEq)]
pub struct PackFinding {
    pub kind: &'static str,
    pub reason: Reason,
}

/// `GET /v1/platform/packs/{id}/dry-run`: what the candidate of `pack` would change for `tenant`.
#[derive(Debug, Clone, PartialEq)]
pub struct DryRun {
    pub pack: String,
    pub tenant: TenantId,
    pub current: PackEntry,
    pub candidate: PackEntry,
    pub findings: Vec<PackFinding>,
}

fn no(code: &'static str) -> KernelError {
    KernelError::Refused(refused(code))
}

impl Kernel {
    /// The packs this server loaded (`manifest::load_packs`) and the candidates (`manifest::load_candidates`), both
    /// validated before this is called: a server whose packs do not load does not start.
    pub fn with_packs(
        mut self,
        loaded: Vec<LoadedPack>,
        candidates: Option<Vec<LoadedPack>>,
    ) -> Self {
        let own = candidates
            .iter()
            .flatten()
            .map(|_| OnceCell::new())
            .collect();
        self.packs = Arc::new(PackSet {
            loaded,
            candidates,
            own,
        });
        self
    }

    /// The loaded packs and the candidates, for every operator role.
    pub fn platform_packs(&self, by: &Operator) -> PortResult<Packs> {
        by.require(access::VIEW, access::PACKS)?;
        let p = &self.packs;
        Ok(Packs {
            loaded: p.loaded.iter().map(PackEntry::of).collect(),
            candidates: p
                .candidates
                .as_ref()
                .map(|c| c.iter().map(PackEntry::of).collect()),
        })
    }

    /// The dry run of `pack`'s candidate on `tenant`'s stored changes. Refused in this order: an operator who may
    /// not view packs, no candidate path (`platform.no_candidates`), a pack with no candidate
    /// (`platform.unknown_pack`), a pack no tenant runs (`platform.pack_not_run`: every tenant runs the built-in
    /// pack, so an external pack's findings would speak of a pack that is not theirs), a tenant nobody has
    /// (`platform.unknown_tenant`).
    pub async fn platform_pack_dry_run(
        &self,
        by: &Operator,
        pack: &str,
        tenant: TenantId,
    ) -> PortResult<DryRun> {
        by.require(access::VIEW, access::PACKS)?;
        let candidates = self
            .packs
            .candidates
            .as_ref()
            .ok_or_else(|| no("platform.no_candidates"))?;
        let found = |l: &[LoadedPack]| l.iter().position(|p| p.manifest.pack == pack);
        let (Some(at), Some(live)) = (found(candidates), found(&self.packs.loaded)) else {
            return Err(no("platform.unknown_pack").into());
        };
        let (candidate, current) = (candidates[at].clone(), self.packs.loaded[live].clone());
        if !matches!(current.origin, PackOrigin::BuiltIn) {
            return Err(no("platform.pack_not_run").into());
        }
        self.router.refresh().await?;
        if !self.router.every()?.contains(&tenant) {
            return Err(no("platform.unknown_tenant").into());
        }
        let tx = self.begin_as_operator(tenant, false).await?;
        let changes = self.stored_changes(&tx, tenant).await;
        let _ = tx.rollback().await;
        let mut found = pack_upgrade::dry_run(&current.manifest, &candidate.manifest, &changes?)
            .map_err(KernelError::Refused)?;
        // Seconds on a whole set: on a blocking thread, once per candidate; a second dry run meanwhile waits on the
        // cell without holding a thread that serves requests (rev7 #781).
        let (live_m, next_m) = (current.manifest.clone(), candidate.manifest.clone());
        let own = self.packs.own[at]
            .get_or_try_init(|| async move {
                tokio::task::spawn_blocking(move || pack_upgrade::pack_access(&live_m, &next_m))
                    .await
            })
            .await
            .map_err(|e| KernelError::Db(format!("pack access check: {e}")))?;
        found.extend(own.clone());
        found.sort_by_key(|f| f.kind);
        let findings = found
            .into_iter()
            .map(|f| PackFinding {
                kind: f.kind.as_str(),
                reason: f.reason,
            })
            .collect();
        Ok(DryRun {
            pack: pack.to_string(),
            tenant,
            current: PackEntry::of(&current),
            candidate: PackEntry::of(&candidate),
            findings,
        })
    }

    /// One tenant's stored changes, as an export would carry them (`tenant-changes/1`).
    pub(crate) async fn stored_changes(
        &self,
        tx: &TenantTx,
        tenant: TenantId,
    ) -> Result<TenantChanges, KernelError> {
        let mut out = TenantChanges {
            format: FORMAT.to_string(),
            ..Default::default()
        };
        for r in self.rows(tx, tenant, VALUES, "key").await? {
            if let (Some(Value::Text(k)), Some(Value::Json(v))) = (r.get("key"), r.get("value")) {
                out.values.insert(k.clone(), v.clone());
            }
        }
        for r in self.rows(tx, tenant, UNIT_VALUES, "key").await? {
            if let (Some(Value::Uuid(u)), Some(Value::Text(k)), Some(Value::Json(v))) =
                (r.get("org_unit_id"), r.get("key"), r.get("value"))
            {
                out.unit_values
                    .entry(u.to_string())
                    .or_default()
                    .insert(k.clone(), v.clone());
            }
        }
        if let Some(r) = self.rows(tx, tenant, DRAFTS, "id").await?.first()
            && let Some(Value::Json(J::Object(c))) = r.get("changes")
        {
            out.draft = c
                .iter()
                .map(|(k, v)| (k.clone(), (!v.is_null()).then(|| v.clone())))
                .collect();
        }
        if let Some(r) = self.live_policies(tx, tenant).await? {
            out.access_grants = crate::policy_overlay::stored(&r)?;
        }
        if let Some(cfg) = &self.config {
            let order = cfg.platform.get(crate::reach::ROLE_ORDER.0).cloned();
            out.platform_role_order = order.map(|v| crate::policy_overlay::roles_of(Some(&v)));
        }
        if let Some(r) = self.rows(tx, tenant, OVERLAYS, "id").await?.first()
            && let Some(Value::Json(live)) = r.get("live")
        {
            let doc: OverlayDoc = serde_json::from_value(live.clone())
                .map_err(|e| KernelError::Db(format!("{OVERLAYS}: {e}")))?;
            out.overlay = Some(doc);
        }
        Ok(out)
    }

    /// Every row of the tenant's internal table `name`, in one bounded read: more than one list reads is refused
    /// rather than cut, so a dry run never answers on part of a tenant's changes.
    async fn rows(
        &self,
        tx: &TenantTx,
        tenant: TenantId,
        name: &str,
        by: &str,
    ) -> Result<Vec<Record>, KernelError> {
        let t = self.internal(name)?;
        let q = ListQuery::default()
            .order(by, Dir::Asc)
            .limit(self.limits.list.max);
        let rows = tx
            .query(&query::select_list(
                t,
                tenant,
                &q,
                &Residual::Always,
                self.limits.list,
            )?)
            .await?;
        if rows.len() >= self.limits.list.max as usize {
            return Err(KernelError::Config(format!(
                "{name}: more rows than one list reads"
            )));
        }
        rows.iter().map(|r| db::decode(t, r)).collect()
    }
}
