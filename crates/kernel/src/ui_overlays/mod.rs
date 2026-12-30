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
mod enabled;
mod filters;
mod help;
mod narrow;
mod public;
mod served;
mod terms;

pub use doc::{FORMAT, Labels, OverlayDoc, OverlayLimits, label_in, override_in};
pub(crate) use enabled::Addable;
pub use filters::{Choices, FilterItem, FilterOverlay, Place};
pub use help::{
    Help, LINK as HELP_LINK, PHONE as HELP_PHONE, TEXT_PREFIX as HELP_TEXT_PREFIX, audiences_of,
};
pub use narrow::{
    CALLER_TARGETS, FORM_BLOCK, MenuOverlay, NodeOverlay, entries_for, kept_fields, menu, narrow,
    partial_order, required_fields,
};
pub use public::{PAGES as PUBLIC_PAGES, PREFIX as PUBLIC_PREFIX, PublicPage};
pub use served::{Broken, ServedFilter, ServedFilters};
pub use terms::{Surface, TermEntry, Terms, Texts, Words, replace_words};

use std::collections::BTreeSet;

use kernel_api::targets::{Targets, UNKNOWN_TARGET};
use kernel_api::{ListQuery, PortResult, Reason, Record, RequestCtx, Value};
use manifest::Manifest;
use manifest::ui::{ResolvedNode, ResolvedPage};
use uuid::Uuid;

use crate::access::Residual;
use crate::error::refused;
use crate::platform::audit::{Change, Why};
use crate::session::{CONTENDED_RETRIES, unit};
use crate::{Kernel, KernelError, Session, db, query};
use filters::Timed;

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
    /// Filters just published that are slow on the agency's own data (`filters.<i>.items.<j>`): a warning.
    pub slow: Vec<String>,
    /// The filters to look at in the live document, then in the draft.
    pub broken_filters: [Broken; 2],
}

/// The stored row: its id (none before the first save) and documents.
type Row = (Option<Uuid>, ScreenOverlays);

fn stale(expected: i64, current: i64) -> KernelError {
    KernelError::Refused(
        refused("record.stale")
            .with("entity", SCREENS_ENTITY)
            .with("expected", expected)
            .with("current", current),
    )
}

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
                slow: vec![],
                broken_filters: Default::default(),
            },
        ))
    }

    /// `GET /v1/screen-overlays`: the caller must be allowed to view the tenant's settings.
    pub async fn screen_overlays(
        &self,
        ctx: &RequestCtx,
        m: &Manifest,
    ) -> PortResult<ScreenOverlays> {
        let s = self.open(ctx, false).await?;
        let r = async {
            if !self.settings_allowed(&s, ctx, "view")? {
                return Err(KernelError::Forbidden);
            }
            let o = self.overlay_row(&s, ctx, false).await?.1;
            self.with_broken(&s, ctx, m, o).await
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

    async fn with_broken(
        &self,
        s: &Session,
        ctx: &RequestCtx,
        m: &Manifest,
        mut o: ScreenOverlays,
    ) -> Result<ScreenOverlays, KernelError> {
        o.broken_filters = [
            self.broken_filters(s, ctx, m, &o.live).await?,
            self.broken_filters(s, ctx, m, &o.draft).await?,
        ];
        Ok(o)
    }

    /// Whether the caller may save and publish the agency's documents, as [`Kernel::overlay_write`] judges it.
    pub(crate) async fn may_publish_overlays(
        &self,
        s: &Session,
        ctx: &RequestCtx,
    ) -> Result<bool, KernelError> {
        if !self.settings_allowed(s, ctx, "edit")? {
            return Ok(false);
        }
        match self.require_tenant_wide(s, ctx).await {
            Ok(()) => Ok(true),
            Err(KernelError::Refused(_)) => Ok(false),
            Err(e) => Err(e),
        }
    }

    /// Access, then the version, on the row (locked for a write): nothing about the documents is told to a caller who
    /// may not edit them.
    async fn overlay_write(
        &self,
        s: &Session,
        ctx: &RequestCtx,
        version: i64,
        lock: bool,
    ) -> Result<Row, KernelError> {
        if !self.settings_allowed(s, ctx, "edit")? {
            return Err(KernelError::Forbidden);
        }
        // The overlay holds for every org unit: only a tenant-wide admin changes it (as for tenant settings).
        self.require_tenant_wide(s, ctx).await?;
        let row = self.overlay_row(s, ctx, lock).await?;
        if row.1.version != version {
            return Err(stale(version, row.1.version));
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
        m: &Manifest,
        version: i64,
        draft: &serde_json::Value,
    ) -> PortResult<ScreenOverlays> {
        Ok(unit!(self, ctx, true, |s| {
            async {
                let (id, mut cur) = self.overlay_write(s, ctx, version, true).await?;
                cur.draft =
                    OverlayDoc::parse(draft, self.limits.overlay).map_err(KernelError::Invalid)?;
                let set = Record::from([("draft".to_string(), doc_value(&cur.draft)?)]);
                self.overlay_put(s, ctx, (id, version), set, SAVE, Record::new())
                    .await?;
                cur.version += 1;
                self.with_broken(s, ctx, m, cur).await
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
        // Who may publish, which version, and every refusal that needs no timing, before anything is timed; asked again
        // on the locked row, so what was timed is what is published.
        let s = self.open(ctx, false).await?;
        let r = async {
            let (_, cur) = self.overlay_write(&s, ctx, version, false).await?;
            if reason.trim().is_empty() {
                return Err(KernelError::Invalid(
                    Reason::new("field.missing").with("field", "reason"),
                ));
            }
            self.checked(&s, ctx, m, &cur.draft, &Timed::default())
                .await?;
            Ok(cur.draft)
        }
        .await;
        let draft = self.finish(s, r).await?;
        let timed = self.time_filters(ctx, m, &draft).await?;
        Ok(unit!(self, ctx, true, |s| {
            async {
                let (id, mut cur) = self.overlay_write(s, ctx, version, true).await?;
                self.checked(s, ctx, m, &cur.draft, &timed).await?;
                cur.live = cur.draft.clone();
                let set = Record::from([("live".to_string(), doc_value(&cur.live)?)]);
                let inputs =
                    Record::from([("reason".to_string(), Value::Text(reason.to_string()))]);
                self.overlay_put(s, ctx, (id, version), set, PUBLISH, inputs)
                    .await?;
                self.audit(
                    s,
                    ctx,
                    Change {
                        action: PUBLISH,
                        object: SCREENS_ENTITY,
                        from: Some(serde_json::json!({ "version": version })),
                        to: Some(serde_json::json!({ "version": version + 1 })),
                        why: &Why::typed(reason)?,
                    },
                )
                .await?;
                cur.version += 1;
                cur.slow = timed.slow.clone();
                Ok(cur)
            }
            .await
        })?)
    }

    /// Refuses a draft with everything wrong in it at once: the document against the pack, then its filters.
    async fn checked(
        &self,
        s: &Session,
        ctx: &RequestCtx,
        m: &Manifest,
        draft: &OverlayDoc,
        timed: &Timed,
    ) -> Result<(), KernelError> {
        let mut bad = draft.check(m, self.limits.overlay);
        bad.extend(self.check_filters(s, ctx, m, draft, timed).await?);
        match Reason::gather(bad) {
            Some(r) => Err(KernelError::Invalid(r)),
            None => Ok(()),
        }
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
        locale: Option<&str>,
    ) -> PortResult<(ResolvedPage, Vec<ServedFilters>)> {
        let s = self.open(ctx, false).await?;
        let r = async {
            if !m.ui.routes.contains_key(route) {
                return Err(KernelError::NotFound);
            }
            known_targets(m, targets)?;
            let roles: std::collections::BTreeSet<String> =
                s.principal.roles.iter().cloned().collect();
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
                .map(kept_fields)
                .unwrap_or_default();
            // The tenant's targeted entries follow the reader's own roles too, never the request's.
            let mut t = targets.clone();
            t.audience = roles;
            narrow(&mut page.root, &page.page, &live.nodes, &required, &t);
            let mut filters = self
                .filters_for(&s, ctx, m, &page.entity, &live, (targets, locale))
                .await?;
            filters.retain(|f| f.page == page.page);
            Ok((page, filters))
        }
        .await;
        Ok(self.finish(s, r).await?)
    }

    /// `GET /v1/screens/{entity}/live` (ADR 030 decision 11): the tenant's live changes an app applies over its own
    /// compiled pages of `entity`, for a caller who may `view` it: the overlay's version, the node entries of the
    /// pack's pages of that entity, the menu and the live texts. A field the caller can never read
    /// (`view_internal` is `Never`) is named in no entry, so nothing about it reaches the app. A field a form keeps
    /// (`kept_fields`, decision 5) is never in a form node's `hide_fields`, so an app keeps it as the built screen does.
    /// An entity the caller may not view at all, or of an off module, is refused like its list. An entry for a target
    /// is answered only to its readers ([`entries_for`]), the audience being the caller's own roles, never the
    /// request's.
    pub async fn screen_live(
        &self,
        ctx: &RequestCtx,
        m: &Manifest,
        entity: &str,
        targets: &Targets,
        locale: Option<&str>,
    ) -> PortResult<LiveScreens> {
        let s = self.open(ctx, false).await?;
        let r = async {
            let b = m.blueprint(entity).ok_or(KernelError::NotFound)?;
            let t = self.exposed(&b.table)?;
            // the module of the entity's table must be on, as for its list
            let gate = self.module_gate(&s.tx, ctx.tenant, t);
            gate.await?;
            if self.residual(&s, ctx, t, "view")? == Residual::Never {
                return Err(KernelError::Forbidden);
            }
            let hidden: Vec<&str> = if !t.internal.is_empty()
                && self.residual(&s, ctx, t, "view_internal")? == Residual::Never
            {
                t.internal.clone()
            } else {
                vec![]
            };
            // the menu names only routes the caller may open: a route whose page's entity it may view (module on)
            let mut routes = BTreeSet::new();
            for (id, r) in &m.ui.routes {
                let Some(pg) = r
                    .variants
                    .iter()
                    .find(|v| v.applies_when == Default::default())
                    .and_then(|v| m.ui.pages.get(&v.page))
                else {
                    continue;
                };
                let Some(rt) = m
                    .blueprint(&pg.entity)
                    .and_then(|rb| self.exposed(&rb.table).ok())
                else {
                    continue;
                };
                if self.module_gate(&s.tx, ctx.tenant, rt).await.is_ok()
                    && self.residual(&s, ctx, rt, "view")? != Residual::Never
                {
                    routes.insert(id.clone());
                }
            }
            known_targets(m, targets)?;
            let kept = kept_fields(b);
            let row = self.overlay_row(&s, ctx, false).await?.1;
            let filters = self
                .filters_for(&s, ctx, m, entity, &row.live, (targets, locale))
                .await?;
            let mut menu = row.live.menu.clone();
            menu.order.retain(|r| routes.contains(r));
            menu.hidden.retain(|r| routes.contains(r));
            let mut chosen = targets.clone();
            chosen.audience = s.principal.roles.iter().cloned().collect();
            let nodes = entries_for(&row.live.nodes, &chosen)
                .into_iter()
                .filter(|e| m.ui.pages.get(&e.page).is_some_and(|p| p.entity == entity))
                .map(|mut e| {
                    let mut all = vec![];
                    if let Some(p) = m.ui.pages.get(&e.page) {
                        p.root.walk(&mut all);
                    }
                    let form = all.iter().any(|n| n.id == e.node && n.block == FORM_BLOCK);
                    if let Some(l) = &mut e.hide_fields {
                        l.retain(|f| !(form && kept.contains(f)));
                    }
                    for list in [&mut e.hide_fields, &mut e.field_order] {
                        if let Some(l) = list {
                            l.retain(|f| !hidden.contains(&f.as_str()));
                        }
                        if list.as_ref().is_some_and(Vec::is_empty) {
                            *list = None;
                        }
                    }
                    e
                })
                .collect();
            Ok(LiveScreens {
                version: row.version,
                nodes,
                filters,
                menu,
                routes,
                internal: hidden.iter().map(|f| f.to_string()).collect(),
                texts: row.live.texts(),
            })
        }
        .await;
        Ok(self.finish(s, r).await?)
    }
}

/// Each target a request names is a value the pack declares.
fn known_targets(m: &Manifest, t: &Targets) -> Result<(), KernelError> {
    m.targets.check_targets(t).map_err(|(d, v)| {
        KernelError::Invalid(
            Reason::new(UNKNOWN_TARGET)
                .with("dimension", d.as_str())
                .with("value", v),
        )
    })
}

/// What `screen_live` answers: the overlay's version, the node entries of one entity's pages (internal fields the
/// caller cannot read taken out), the live menu and texts.
#[derive(Debug, Clone)]
pub struct LiveScreens {
    pub version: i64,
    pub nodes: Vec<NodeOverlay>,
    /// The filters of those pages the agency chose, for this caller.
    pub filters: Vec<ServedFilters>,
    pub menu: MenuOverlay,
    /// The routes the caller may open (the only ones the menu names).
    pub routes: BTreeSet<String>,
    /// The entity's fields the caller can never read: no answer names them or their texts.
    pub internal: Vec<String>,
    pub texts: Texts,
}

/// Removes `fields` from every node under `n`.
fn drop_fields(n: &mut ResolvedNode, fields: &[&str]) {
    n.fields.retain(|f| !fields.contains(&f.as_str()));
    for c in &mut n.children {
        drop_fields(c, fields);
    }
}
