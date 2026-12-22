//! Tenant screen overlays (ADR 030): the tenant's draft and live `screen-overlays/1` documents, one row per tenant
//! in the kernel table `ui_overlays`, with a version compared on every save and publish (409 `record.stale`).
//!
//! Access is the tenant's settings access (ADR 030 decision 8): a Cedar decision on the kernel entity `Settings`,
//! `view` to read the documents, `edit` and a tenant-wide admin to save or publish. The live labels are read by every
//! principal of the tenant (they are what its screens show). Every read and write goes through the tenant-bound
//! query builder in the caller's tenant transaction, so RLS holds underneath. Publish runs every check of the draft
//! against the pack, refuses the whole publish with every refusal gathered, then copies the draft to live in the
//! same transaction and writes one trail entry with the reason.
mod doc;
mod narrow;
mod terms;

pub use doc::{FORMAT, Labels, OverlayDoc, OverlayLimits, label_in, override_in};
pub use narrow::{
    FORM_BLOCK, MenuOverlay, NodeOverlay, menu, narrow, partial_order, required_fields,
};
pub use terms::{Surface, TermEntry, Terms, Texts, Words, replace_words};

use kernel_api::targets::{Targets, UNKNOWN_TARGET};
use kernel_api::{ListQuery, PortResult, Reason, Record, RequestCtx, Value};
use manifest::Manifest;
use manifest::ui::{ResolvedNode, ResolvedPage};
use uuid::Uuid;

use crate::access::Residual;
use crate::error::refused;
use crate::session::{CONTENDED_RETRIES, unit};
use crate::{Kernel, KernelError, Session, db, query};

/// The kernel table of the documents (one row per tenant).
const TABLE: &str = "ui_overlays";
/// The `entity` of a `record.stale` refusal and of the trail entries.
pub const SCREENS_ENTITY: &str = "ui_overlay";
/// Trail actions: a draft saved, a draft published.
const SAVE: &str = "screens.save";
const PUBLISH: &str = "screens.publish";

/// A tenant's two documents and their version (0 before the first save).
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct ScreenOverlays {
    pub draft: OverlayDoc,
    pub live: OverlayDoc,
    pub version: i64,
}

/// The stored row: its id (none before the first save) and documents.
type Row = (Option<Uuid>, ScreenOverlays);

fn decode_doc(v: Option<&Value>) -> Result<OverlayDoc, KernelError> {
    match v {
        Some(Value::Json(j)) => {
            serde_json::from_value(j.clone()).map_err(|e| KernelError::Db(format!("{TABLE}: {e}")))
        }
        _ => Err(KernelError::Db(format!("{TABLE}: no document"))),
    }
}

fn doc_value(d: &OverlayDoc) -> Result<Value, KernelError> {
    serde_json::to_value(d)
        .map(Value::Json)
        .map_err(|e| KernelError::Db(format!("{TABLE}: {e}")))
}

impl OverlayLimits {
    /// The declared defaults of the `screens.*` limit keys (a kernel without a pack overlay).
    pub fn declared() -> Self {
        crate::Limits::declared().overlay
    }
}

impl Kernel {
    /// The tenant's row, locked `FOR UPDATE` when `lock` (created empty first, so two first saves serialise).
    async fn overlay_row(
        &self,
        s: &Session,
        ctx: &RequestCtx,
        lock: bool,
    ) -> Result<Row, KernelError> {
        let t = self.internal(TABLE)?;
        if lock {
            let empty = doc_value(&OverlayDoc::default())?;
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
            return Ok((None, ScreenOverlays::default()));
        };
        let r = db::decode(t, row)?;
        let (Some(Value::Uuid(id)), Some(Value::Int(version))) = (r.get("id"), r.get("version"))
        else {
            return Err(KernelError::Db(format!("{TABLE}: row")));
        };
        Ok((
            Some(*id),
            ScreenOverlays {
                draft: decode_doc(r.get("draft"))?,
                live: decode_doc(r.get("live"))?,
                version: *version,
            },
        ))
    }

    /// `GET /v1/screen-overlays`: the caller must be allowed to view the tenant's settings.
    pub async fn screen_overlays(&self, ctx: &RequestCtx) -> PortResult<ScreenOverlays> {
        let s = self.open(ctx, false).await?;
        let r = async {
            if !self.settings_allowed(&s, ctx, "view")? {
                return Err(KernelError::Forbidden);
            }
            Ok(self.overlay_row(&s, ctx, false).await?.1)
        }
        .await;
        Ok(self.finish(s, r).await?)
    }

    /// The tenant's live texts (overrides and glossary), for any principal of the tenant (what its screens show).
    pub async fn screen_labels(&self, ctx: &RequestCtx) -> PortResult<Texts> {
        let s = self.open(ctx, false).await?;
        let r = async { Ok(self.overlay_row(&s, ctx, false).await?.1.live.texts()) }.await;
        Ok(self.finish(s, r).await?)
    }

    /// Access, then the version, on the locked row: nothing about the documents is told to a caller who may not
    /// edit them.
    async fn overlay_write(
        &self,
        s: &Session,
        ctx: &RequestCtx,
        version: i64,
    ) -> Result<Row, KernelError> {
        if !self.settings_allowed(s, ctx, "edit")? {
            return Err(KernelError::Forbidden);
        }
        // The overlay holds for every org unit: only a tenant-wide admin changes it (as for tenant settings).
        self.require_tenant_wide(s, ctx).await?;
        let row = self.overlay_row(s, ctx, true).await?;
        if row.1.version != version {
            return Err(KernelError::Refused(
                refused("record.stale")
                    .with("entity", SCREENS_ENTITY)
                    .with("expected", version)
                    .with("current", row.1.version),
            ));
        }
        Ok(row)
    }

    /// Writes `set` on the tenant's row with one more on its version, and its trail entry.
    async fn overlay_put(
        &self,
        s: &Session,
        ctx: &RequestCtx,
        (id, version): (Option<Uuid>, i64),
        mut set: Record,
        action: &str,
        inputs: Record,
    ) -> Result<(), KernelError> {
        let t = self.internal(TABLE)?;
        let id = id.ok_or_else(|| KernelError::Db(format!("{TABLE}: row")))?;
        set.insert("version".to_string(), Value::Int(version + 1));
        s.tx.query(&query::update(t, ctx.tenant, id, &set, &Residual::Always)?)
            .await?;
        self.trail(&s.tx, ctx, t, id, action, None, None, Some(&inputs))
            .await
    }

    /// `PUT /v1/screen-overlays/draft`: replaces the draft (format and size checked; the pack is checked at
    /// publish). The documents after the save.
    pub async fn save_screen_draft(
        &self,
        ctx: &RequestCtx,
        version: i64,
        draft: &serde_json::Value,
    ) -> PortResult<ScreenOverlays> {
        Ok(unit!(self, ctx, true, |s| {
            async {
                let (id, mut cur) = self.overlay_write(s, ctx, version).await?;
                cur.draft =
                    OverlayDoc::parse(draft, self.limits.overlay).map_err(KernelError::Invalid)?;
                let set = Record::from([("draft".to_string(), doc_value(&cur.draft)?)]);
                self.overlay_put(s, ctx, (id, version), set, SAVE, Record::new())
                    .await?;
                cur.version += 1;
                Ok(cur)
            }
            .await
        })?)
    }

    /// `POST /v1/screen-overlays/publish`: every check of the draft against the pack `m` (all refusals at once),
    /// then the draft becomes live, with `reason` in the trail. The documents after the publish.
    pub async fn publish_screens(
        &self,
        ctx: &RequestCtx,
        m: &Manifest,
        version: i64,
        reason: &str,
    ) -> PortResult<ScreenOverlays> {
        Ok(unit!(self, ctx, true, |s| {
            async {
                let (id, mut cur) = self.overlay_write(s, ctx, version).await?;
                if reason.trim().is_empty() {
                    return Err(KernelError::Invalid(
                        Reason::new("field.missing").with("field", "reason"),
                    ));
                }
                if let Some(r) = Reason::gather(cur.draft.check(m, self.limits.overlay)) {
                    return Err(KernelError::Invalid(r));
                }
                cur.live = cur.draft.clone();
                let set = Record::from([("live".to_string(), doc_value(&cur.live)?)]);
                let inputs =
                    Record::from([("reason".to_string(), Value::Text(reason.to_string()))]);
                self.overlay_put(s, ctx, (id, version), set, PUBLISH, inputs)
                    .await?;
                cur.version += 1;
                Ok(cur)
            }
            .await
        })?)
    }

    /// The page `route` serves to the caller (ADR 030 decision 4), built in this order: the pack's page for
    /// `targets` with the audience of the caller's own roles (`Manifest::screen`), then every internal field the
    /// caller can never read removed (Cedar's `view_internal` residual is `Never`), then the tenant's live overlay
    /// applied by [`narrow`], which only drops and permutes. A route of an entity the caller may not `view`
    /// at all, or of an off module, is refused like the entity's list.
    pub async fn screen_for(
        &self,
        ctx: &RequestCtx,
        m: &Manifest,
        route: &str,
        targets: &Targets,
    ) -> PortResult<ResolvedPage> {
        let s = self.open(ctx, false).await?;
        let r = async {
            if !m.ui.routes.contains_key(route) {
                return Err(KernelError::NotFound);
            }
            m.targets.check_targets(targets).map_err(|(d, v)| {
                KernelError::Invalid(
                    Reason::new(UNKNOWN_TARGET)
                        .with("dimension", d.as_str())
                        .with("value", v),
                )
            })?;
            let roles = s.principal.roles.iter().cloned().collect();
            let mut page = m
                .screen(route, targets, &roles)
                .map_err(KernelError::Config)?;
            // The page names its entity (blueprint); the catalogue knows it by its table.
            let table = m
                .blueprint(&page.entity)
                .map_or(page.entity.as_str(), |b| b.table.as_str());
            let t = self.exposed(table)?;
            self.module_gate(&s.tx, ctx.tenant, t).await?;
            if self.residual(&s, ctx, t, "view")? == Residual::Never {
                return Err(KernelError::Forbidden);
            }
            if !t.internal.is_empty()
                && self.residual(&s, ctx, t, "view_internal")? == Residual::Never
            {
                drop_fields(&mut page.root, &t.internal);
            }
            let live = self.overlay_row(&s, ctx, false).await?.1.live;
            let required = m
                .blueprint(&page.entity)
                .map(required_fields)
                .unwrap_or_default();
            narrow(&mut page.root, &page.page, &live.nodes, &required);
            Ok(page)
        }
        .await;
        Ok(self.finish(s, r).await?)
    }
}

/// Removes `fields` from every node under `n`.
fn drop_fields(n: &mut ResolvedNode, fields: &[&str]) {
    n.fields.retain(|f| !fields.contains(&f.as_str()));
    for c in &mut n.children {
        drop_fields(c, fields);
    }
}
