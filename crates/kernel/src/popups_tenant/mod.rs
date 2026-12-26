//! A tenant's own popups (ADR 036 decision 8): its draft and live `popups/1` documents, one row per tenant in the
//! kernel table `popups`, with a version compared on every save and publish (409 `record.stale`).
//!
//! Access is the tenant's settings access, as for its screen overlays (ADR 030): a Cedar decision on the kernel entity
//! `Settings`, `view` to read the documents, `edit` and a tenant-wide admin to save or publish. What a person is
//! shown from the live document is decided in `popups`, under the same walls as a pack's popup. A publish runs every
//! check against the pack and the tenant's own units and people, and refuses with every refusal gathered. Its trail
//! entry holds the published document: a popup may ask for an agreement, and the words agreed to must stay readable.
//! The audit log (ADR 029) gets the publish with its versions and reason, without the document: it may name people.
mod doc;

pub use doc::{PopupLimits, PopupTexts, TenantPopups, text_in};

use std::collections::{BTreeSet, HashMap};

use kernel_api::{ListQuery, PortResult, Reason, Record, RequestCtx, Value};
use manifest::Manifest;
use manifest::popups::{Popup, check_one};
use uuid::Uuid;

use crate::access::Residual;
use crate::db::Param;
use crate::error::refused;
use crate::platform::audit::{Change, Why};
use crate::popups::POPUP_ENTITY;
use crate::query::Built;
use crate::session::{CONTENDED_RETRIES, unit};
use crate::{Kernel, KernelError, Session, db, query};

/// The kernel table of the documents (one row per tenant).
const TABLE: &str = "popups";
/// Trail actions: a draft saved, a draft published.
const SAVE: &str = "popups.save";
const PUBLISH: &str = "popups.publish";

/// The units `$2`, each with itself and every unit above it.
const UNITS_ABOVE: &str =
    "SELECT descendant, ancestor FROM org_closure WHERE tenant_id = $1 AND descendant = ANY($2)";
/// The ids among `$2` that are no org unit of the tenant.
const UNKNOWN_UNITS: &str = "SELECT u.id FROM unnest($2::uuid[]) AS u(id) WHERE NOT EXISTS \
     (SELECT 1 FROM org_closure c WHERE c.tenant_id = $1 AND c.ancestor = u.id AND c.descendant = u.id)";
/// The ids among `$2` that hold no membership in the tenant.
const UNKNOWN_PEOPLE: &str = "SELECT p.id FROM unnest($2::uuid[]) AS p(id) WHERE NOT EXISTS \
     (SELECT 1 FROM memberships m WHERE m.tenant_id = $1 AND m.actor_id = p.id)";

/// The fixed SQL of this module (guardrails lint).
pub(crate) fn static_sql() -> Vec<&'static str> {
    vec![UNITS_ABOVE, UNKNOWN_UNITS, UNKNOWN_PEOPLE]
}

/// A tenant's two documents and their version (0 before the first save).
#[derive(Debug, Clone, PartialEq, Default)]
pub struct TenantPopupDocs {
    pub draft: TenantPopups,
    pub live: TenantPopups,
    pub version: i64,
}

fn doc_of(r: &Record, column: &str) -> Result<TenantPopups, KernelError> {
    match r.get(column) {
        Some(Value::Json(j)) => {
            TenantPopups::read(j).map_err(|e| KernelError::Db(format!("{TABLE}: {}", e.code)))
        }
        _ => Err(KernelError::Db(format!("{TABLE}: no document"))),
    }
}

impl Kernel {
    async fn rows_for(
        &self,
        s: &Session,
        ctx: &RequestCtx,
        sql: &str,
        ids: Vec<Uuid>,
    ) -> Result<Vec<tokio_postgres::Row>, KernelError> {
        if ids.is_empty() {
            return Ok(vec![]);
        }
        s.tx.query(&Built {
            sql: sql.to_string(),
            params: vec![Param::Uuid(ctx.tenant.0), Param::UuidArray(ids)],
        })
        .await
    }

    /// Each org unit the caller belongs to, with itself and every unit above it.
    pub(crate) async fn units_above(
        &self,
        s: &Session,
        ctx: &RequestCtx,
    ) -> Result<HashMap<Uuid, BTreeSet<Uuid>>, KernelError> {
        let mine = s.principal.units.values().flatten().copied().collect();
        let mut out: HashMap<Uuid, BTreeSet<Uuid>> = HashMap::new();
        for r in self.rows_for(s, ctx, UNITS_ABOVE, mine).await? {
            out.entry(r.get(0)).or_default().insert(r.get(1));
        }
        Ok(out)
    }

    /// The tenant's row, locked `FOR UPDATE` when `lock` (created empty first, so two first saves serialise).
    async fn popups_row(
        &self,
        s: &Session,
        ctx: &RequestCtx,
        lock: bool,
    ) -> Result<Option<(Uuid, Record)>, KernelError> {
        let t = self.internal(TABLE)?;
        if lock {
            let empty = Value::Json(TenantPopups::default().source().clone());
            let rec = Record::from([
                ("draft".to_string(), empty.clone()),
                ("live".to_string(), empty),
                ("version".to_string(), Value::Int(0)),
            ]);
            s.tx.query(&query::ignoring_duplicates(
                query::insert(t, ctx.tenant, &rec)?.0,
            ))
            .await?;
        }
        let mut q = query::select_list(
            t,
            ctx.tenant,
            &ListQuery::default().limit(1),
            &Residual::Always,
            self.limits.list,
        )?;
        if lock {
            q.sql.push_str(" FOR UPDATE");
        }
        let rows = s.tx.query(&q).await?;
        let Some(row) = rows.first() else {
            return Ok(None);
        };
        let r = db::decode(t, row)?;
        match r.get("id") {
            Some(Value::Uuid(id)) => Ok(Some((*id, r))),
            _ => Err(KernelError::Db(format!("{TABLE}: id"))),
        }
    }

    /// The tenant's published popups, for `popups_now` and the marks.
    pub(crate) async fn live_popups(
        &self,
        s: &Session,
        ctx: &RequestCtx,
    ) -> Result<TenantPopups, KernelError> {
        match self.popups_row(s, ctx, false).await? {
            Some((_, r)) => doc_of(&r, "live"),
            None => Ok(TenantPopups::default()),
        }
    }

    /// A tenant's popup against the pack as it is now, its count filters included.
    pub(crate) fn tenant_popup_fits(&self, m: &Manifest, p: &Popup) -> Result<(), String> {
        check_one(m, p)?;
        self.check_popup_counts(m, p)
            .map_err(|_| "counts: a filter that cannot run".to_string())
    }

    fn popup_docs(r: Option<(Uuid, Record)>) -> Result<TenantPopupDocs, KernelError> {
        let Some((_, r)) = r else {
            return Ok(TenantPopupDocs::default());
        };
        let Some(Value::Int(version)) = r.get("version") else {
            return Err(KernelError::Db(format!("{TABLE}: version")));
        };
        Ok(TenantPopupDocs {
            draft: doc_of(&r, "draft")?,
            live: doc_of(&r, "live")?,
            version: *version,
        })
    }

    /// `GET /v1/popups`: a tenant-wide admin who may view the tenant's settings. A coordinator of one site does not
    /// read the people and units of the others from it.
    pub async fn tenant_popups(&self, ctx: &RequestCtx) -> PortResult<TenantPopupDocs> {
        let s = self.open(ctx, false).await?;
        let r = async {
            if !self.settings_allowed(&s, ctx, "view")? {
                return Err(KernelError::Forbidden);
            }
            self.require_tenant_wide(&s, ctx).await?;
            Self::popup_docs(self.popups_row(&s, ctx, false).await?)
        }
        .await;
        Ok(self.finish(s, r).await?)
    }

    /// Access, then the version, on the locked row: nothing about the documents is told to a caller who may not
    /// edit them.
    async fn popups_write(
        &self,
        s: &Session,
        ctx: &RequestCtx,
        version: i64,
    ) -> Result<(Uuid, TenantPopupDocs), KernelError> {
        if !self.settings_allowed(s, ctx, "edit")? {
            return Err(KernelError::Forbidden);
        }
        // A popup may be for every org unit: only a tenant-wide admin writes one (as for tenant settings).
        self.require_tenant_wide(s, ctx).await?;
        let row = self.popups_row(s, ctx, true).await?;
        let id = row
            .as_ref()
            .map(|(id, _)| *id)
            .ok_or_else(|| KernelError::Db(format!("{TABLE}: row")))?;
        let docs = Self::popup_docs(row)?;
        if docs.version != version {
            return Err(KernelError::Refused(
                refused("record.stale")
                    .with("entity", POPUP_ENTITY)
                    .with("expected", version)
                    .with("current", docs.version),
            ));
        }
        Ok((id, docs))
    }

    /// Writes `doc` in `column` with one more on the version, and the trail entry.
    async fn popups_put(
        &self,
        s: &Session,
        ctx: &RequestCtx,
        (id, version): (Uuid, i64),
        (column, doc): (&str, &TenantPopups),
        (action, inputs): (&str, Record),
    ) -> Result<(), KernelError> {
        let t = self.internal(TABLE)?;
        let set = Record::from([
            (column.to_string(), Value::Json(doc.source().clone())),
            ("version".to_string(), Value::Int(version + 1)),
        ]);
        s.tx.query(&query::update(t, ctx.tenant, id, &set, &Residual::Always)?)
            .await?;
        self.trail(&s.tx, ctx, t, id, action, None, None, Some(&inputs))
            .await
    }

    /// `PUT /v1/popups/draft`: replaces the draft (shape and size checked; the pack is checked at publish).
    pub async fn save_popup_draft(
        &self,
        ctx: &RequestCtx,
        version: i64,
        draft: &serde_json::Value,
    ) -> PortResult<TenantPopupDocs> {
        Ok(unit!(self, ctx, true, |s| {
            async {
                let (id, mut cur) = self.popups_write(s, ctx, version).await?;
                cur.draft = TenantPopups::parse(draft, self.limits.popup_docs)
                    .map_err(KernelError::Invalid)?;
                let said = (SAVE, Record::new());
                self.popups_put(s, ctx, (id, version), ("draft", &cur.draft), said)
                    .await?;
                cur.version += 1;
                Ok(cur)
            }
            .await
        })?)
    }

    /// Every refusal of a publish of `d`: the pack's checks, the count filters, and the units and people it names.
    async fn popup_refusals(
        &self,
        s: &Session,
        ctx: &RequestCtx,
        m: &Manifest,
        d: &TenantPopups,
    ) -> Result<Vec<Reason>, KernelError> {
        let mut out = d.check(m, self.limits.popup_docs);
        for p in d.popups() {
            if check_one(m, p).is_ok()
                && let Err(e) = self.tenant_popup_fits(m, p)
            {
                out.push(
                    Reason::new("popup.invalid")
                        .with("popup", p.id.as_str())
                        .with("detail", e),
                );
            }
        }
        let all = |of: fn(&Popup) -> &Vec<Uuid>| -> Vec<Uuid> {
            d.popups().iter().flat_map(of).copied().collect()
        };
        for (kind, sql, ids) in [
            ("units", UNKNOWN_UNITS, all(|p| &p.units)),
            ("people", UNKNOWN_PEOPLE, all(|p| &p.people)),
        ] {
            for r in self.rows_for(s, ctx, sql, ids).await? {
                let id: Uuid = r.get(0);
                out.push(Reason::new("popup.unknown_id").with("path", format!("{kind}.{id}")));
            }
        }
        Ok(out)
    }

    /// `POST /v1/popups/publish`: every check of the draft (all refusals at once), then the draft becomes live, with
    /// `reason` and the document in the trail.
    pub async fn publish_popups(
        &self,
        ctx: &RequestCtx,
        m: &Manifest,
        version: i64,
        reason: &str,
    ) -> PortResult<TenantPopupDocs> {
        Ok(unit!(self, ctx, true, |s| {
            async {
                let (id, mut cur) = self.popups_write(s, ctx, version).await?;
                let why = Why::typed(reason)?;
                let refusals = self.popup_refusals(s, ctx, m, &cur.draft).await?;
                if let Some(r) = Reason::gather(refusals) {
                    return Err(KernelError::Invalid(r));
                }
                cur.live = cur.draft.clone();
                let inputs = Record::from([
                    ("reason".to_string(), Value::Text(reason.to_string())),
                    (
                        "document".to_string(),
                        Value::Json(cur.live.source().clone()),
                    ),
                ]);
                self.popups_put(
                    s,
                    ctx,
                    (id, version),
                    ("live", &cur.live),
                    (PUBLISH, inputs),
                )
                .await?;
                self.audit(
                    s,
                    ctx,
                    Change {
                        action: PUBLISH,
                        object: POPUP_ENTITY,
                        from: Some(serde_json::json!({ "version": version })),
                        to: Some(serde_json::json!({ "version": version + 1 })),
                        why: &why,
                    },
                )
                .await?;
                cur.version += 1;
                Ok(cur)
            }
            .await
        })?)
    }
}
