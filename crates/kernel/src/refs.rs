//! References and their read model (ref-labels): every `ref` field points at a record the caller can view (org
//! units included: their view is the caller's org reach), and the declared label columns (H8) copy the target's
//! display, set on each write of the reference and rewritten when the target's display changes.
use kernel_api::{Reason, Record, RequestCtx, Value};
use uuid::Uuid;

use crate::access::Residual;
use crate::catalog::Table;
use crate::{Kernel, KernelError, Session, db, query};

/// Is `$2` the unit `$3` or one of its ancestors (this tenant's org closure)?
pub(crate) const UNIT_COVERS: &str =
    "SELECT 1 FROM org_closure WHERE tenant_id = $1 AND ancestor = $2 AND descendant = $3";

/// Fixed statements of this module (lint test).
pub(crate) fn static_sql() -> Vec<&'static str> {
    vec![UNIT_COVERS]
}

impl Kernel {
    /// Fields a create copies from its parent (blueprint `create.copy`, G30), for those the create leaves out: read
    /// with the kernel's rights through the declared `read: kernel` link (a `ref` the creator was just shown to see,
    /// `check_refs`) and locked `FOR SHARE` with it, so the copy is the parent as the write lands. A value the writer
    /// sends is kept for the blueprint's record rules to hold against the parent; no parent, or a parent without a value,
    /// no copy (the insert then names a missing field).
    pub(crate) async fn copy_from_parent(
        &self,
        s: &Session,
        ctx: &RequestCtx,
        t: &Table,
        fields: &mut Record,
    ) -> Result<(), KernelError> {
        let mut parents: std::collections::BTreeMap<&str, Option<Record>> = Default::default();
        for c in &t.create_copy {
            if fields.contains_key(c.field) {
                continue;
            }
            if !parents.contains_key(c.relation.as_str()) {
                let rel = t.relations.get(&c.relation).ok_or_else(|| {
                    KernelError::Config(format!("{}: no relation {}", t.name, c.relation))
                })?;
                let target = self.internal(rel.table)?;
                let parent = match rel.lookup(fields) {
                    None => None,
                    Some(q) => {
                        let built = query::select_list(
                            target,
                            ctx.tenant,
                            &q.limit(1),
                            &Residual::Always,
                            self.limits.list,
                        )?;
                        let built = if s.write {
                            query::for_share(built)
                        } else {
                            built
                        };
                        match s.tx.query(&built).await?.first() {
                            Some(row) => Some(db::decode(target, row)?),
                            None => None,
                        }
                    }
                };
                parents.insert(c.relation.as_str(), parent);
            }
            let parent = parents.get(c.relation.as_str()).and_then(|p| p.as_ref());
            let value = parent.and_then(|p| p.get(c.from));
            if let Some(v) = value.filter(|v| !matches!(v, Value::Null)) {
                fields.insert(c.field.to_string(), v.clone());
            }
        }
        Ok(())
    }

    /// Every stored label of `t` shown, for a read the kernel makes for itself and returns to nobody.
    pub(crate) fn unmasked_labels<'a>(
        &'a self,
        t: &'a Table,
    ) -> Result<Vec<query::LabelMask<'a>>, KernelError> {
        let mask = |l: &'a crate::catalog::LabelCol| {
            Ok(query::LabelMask {
                column: l.column,
                of: l.of,
                target: self.exposed(l.target)?,
                view: Residual::Always,
                internal: false,
                row: None,
                full: None,
            })
        };
        t.labels.iter().map(mask).collect()
    }

    /// The reader's masks for `t`'s reference labels: each label shows only when its target is in the reader's
    /// view, exactly as the target itself would (a stored copy never widens what the source shows). With them, the
    /// masks of `t`'s internal fields: each shows only where the reader may `view_internal` the row (ADR 004).
    pub(crate) fn label_masks<'a>(
        &'a self,
        s: &Session,
        ctx: &RequestCtx,
        t: &'a Table,
    ) -> Result<Vec<query::LabelMask<'a>>, KernelError> {
        let mut out = vec![];
        for l in &t.labels {
            let target = self.exposed(l.target).map_err(|_| {
                KernelError::Config(format!("label {}: {} is not exposed", l.column, l.target))
            })?;
            // G-PCB-17: a `read: kernel` label shows the target's display to whoever reads this row (the display is the
            // target's summary, checked at load; the copy is this tenant's own, written by the kernel).
            let view = if l.kernel {
                Residual::Always
            } else {
                self.residual(s, ctx, target, "view")?
            };
            // G41: a label showing summary fields only reads wherever the target reads as a summary.
            let view = if !l.kernel && crate::masks::summary_shows(target, l.field) {
                self.summary_rows(s, ctx, target, view)?
            } else {
                view
            };
            out.push(query::LabelMask {
                column: l.column,
                of: l.of,
                target,
                view,
                internal: false,
                row: None,
                full: None,
            });
        }
        // Internal fields: their own row under the reader's `view_internal` (one answer for all of them), and for the
        // `self_view` fields also where the reader may `view_self` the row and is its person (G6), and for the
        // `guardian_view` fields where they may `view_guardian` it and its person is one of their children. The
        // `contact_view` fields show also where they may `view_contact` the row (k-read-scopes).
        if !t.internal.is_empty() {
            let views = self.internal_views(s, ctx, t)?;
            for col in &t.internal {
                out.push(query::LabelMask {
                    column: col,
                    of: t.id_column,
                    target: t,
                    view: views.of(t, col),
                    internal: true,
                    row: None,
                    full: None,
                });
            }
        }
        // A reader who may read some rows as a summary only (G41): every field outside the summary shows only where
        // they may `view` the row, labels and internal fields included; a `guardian_view` field also where they read
        // it as a guardian of the row's person (f-guardian-child).
        let rv = self.read_view(s, ctx, t)?;
        if rv.summary_only {
            let guardian = self.guardian_mask(s, ctx, t)?;
            // The version also shows where they may edit the row as a guardian: their write must name it (GT13).
            let edits = self.guardian_edit_mask(s, ctx, t)?;
            for c in &t.columns {
                if c.name == t.id_column || c.name == t.tenant_column || t.summary.contains(&c.name)
                {
                    continue;
                }
                let row = match (&guardian, &edits) {
                    (_, Some(e)) if c.name == manifest::VERSION => {
                        crate::access::either(rv.full.clone(), e.clone())
                    }
                    (Some(g), _)
                        if t.guardian_view
                            .as_ref()
                            .is_some_and(|(_, f)| f.contains(&c.name)) =>
                    {
                        crate::access::either(rv.full.clone(), g.clone())
                    }
                    _ => rv.full.clone(),
                };
                match out.iter_mut().find(|m| m.column == c.name) {
                    Some(m) => m.row = Some(row),
                    None => out.push(query::LabelMask {
                        column: c.name,
                        of: t.id_column,
                        target: t,
                        view: Residual::Always,
                        internal: true,
                        row: Some(row),
                        full: None,
                    }),
                }
            }
            // The rows read in full, on every mask: counts and lookups take them from here, never from a field's
            // own `row` (a guardian field's is wider).
            for m in &mut out {
                m.full = Some(rv.full.clone());
            }
        }
        Ok(out)
    }

    /// The masks of a write's returned row: the labels only. The row a write returns feeds its rules, conflicts,
    /// label cascades and automations, which read the stored internal fields; the caller's answer is masked after
    /// them ([`Kernel::mask_answer`]).
    pub(crate) fn write_masks<'a>(
        &'a self,
        s: &Session,
        ctx: &RequestCtx,
        t: &'a Table,
    ) -> Result<Vec<query::LabelMask<'a>>, KernelError> {
        let mut m = self.label_masks(s, ctx, t)?;
        m.retain(|m| !m.internal);
        Ok(m)
    }

    /// Every reference field being written points at a record the caller can see; anything else is
    /// `field.ref_not_found` (404), so another site's or tenant's ids are never linked, and a record outside the
    /// caller's reach (an org unit included: its view is the caller's org reach) answers exactly like one that
    /// does not exist. The target's module is not asked here: a reference into a module's entity loads only from
    /// an entity that module gates (its own, or one of a module that needs it; manifest `module_reach`), so the
    /// target's module is on whenever the source passed the module wall. The same holds for `labels_for` and counts.
    pub(crate) async fn check_refs(
        &self,
        s: &Session,
        ctx: &RequestCtx,
        t: &Table,
        held: Option<&Record>,
        fields: &Record,
        by_member: bool,
    ) -> Result<(), KernelError> {
        for (f, target) in &t.refs {
            let Some(Value::Uuid(id)) = fields.get(*f) else {
                continue;
            };
            // A unit of the writer's own memberships (`ref_member`): known to them, seen or not. `by_member`: a
            // create, or a command on their own record.
            let member = |id: &Uuid| s.principal.units.values().any(|u| u.contains(id));
            if by_member && t.ref_member.contains(f) && member(id) {
                continue;
            }
            // Every target is an exposed table with an access map (manifest validation); fail closed otherwise.
            let tt = self.exposed(target).map_err(|_| {
                KernelError::Config(format!("ref {f}: {target} is not an exposed table"))
            })?;
            // A `ref_edit` field links only a target the writer may change (attaching to a group changes it); a link
            // kept as it was attaches nothing.
            let kept = held.is_some_and(|h| h.get(*f) == Some(&Value::Uuid(*id)));
            let view = match t.ref_edit.contains(f) && !kept {
                true => self.attach_residual(s, ctx, tt, *id).await?,
                false => self.residual(s, ctx, tt, "view")?,
            };
            // With `ref_where` (G88) the target must also hold the fixed values: anything else reads as unknown.
            let built = match t.ref_where.get(f) {
                Some(eq) => {
                    let eq: Vec<(&str, String)> = eq.iter().map(|(k, v)| (*k, v.clone())).collect();
                    query::ids_matching_where(tt, ctx.tenant, &[*id], &view, &eq)?
                }
                None => query::exists_by_id(tt, ctx.tenant, *id, &view)?,
            };
            let seen = view != Residual::Never && !s.tx.query(&built).await?.is_empty();
            if !seen {
                return Err(KernelError::Invalid(
                    Reason::new("field.ref_not_found").with("field", *f),
                ));
            }
        }
        self.check_ref_lists(s, ctx, t, held, fields).await
    }

    /// Every list of references being written (`refs`, G79): each id at most once (`field.repeated_option`), and
    /// each one a record the caller can see that holds the list's fixed values (`ref_where`, e.g. reference items of
    /// one kind); anything else is `field.ref_not_found`, the same answer as an id nobody holds. One query per list.
    /// An id the record's list already holds (`held`) stays: a writer who reaches fewer records than who chose it
    /// can reorder the list or add to it without losing the choice. They read that id in the record already: a write
    /// of a field hidden from them is refused before this.
    async fn check_ref_lists(
        &self,
        s: &Session,
        ctx: &RequestCtx,
        t: &Table,
        held: Option<&Record>,
        fields: &Record,
    ) -> Result<(), KernelError> {
        for (f, rl) in &t.ref_lists {
            let wrong = || KernelError::Invalid(Reason::new("field.wrong_type").with("field", *f));
            let items = match fields.get(*f) {
                None | Some(Value::Null) => continue,
                Some(Value::Json(serde_json::Value::Array(xs))) => xs,
                Some(_) => return Err(wrong()),
            };
            if let Some(r) = t.rules.get(*f) {
                query::check_count(r, f, items.len())?;
            }
            let mut ids: Vec<Uuid> = Vec::with_capacity(items.len());
            for x in items {
                let id = x
                    .as_str()
                    .and_then(|v| Uuid::parse_str(v).ok())
                    .ok_or_else(wrong)?;
                if ids.contains(&id) {
                    return Err(KernelError::Invalid(
                        Reason::new("field.repeated_option")
                            .with("field", *f)
                            .with("value", id.to_string()),
                    ));
                }
                ids.push(id);
            }
            if let Some(Value::Json(serde_json::Value::Array(kept))) = held.and_then(|h| h.get(*f))
            {
                ids.retain(|id| !kept.iter().any(|k| k.as_str() == Some(&id.to_string())));
            }
            if ids.is_empty() {
                continue;
            }
            let tt = self.exposed(&rl.target).map_err(|_| {
                KernelError::Config(format!("refs {f}: {} is not an exposed table", rl.target))
            })?;
            let view = self.residual(s, ctx, tt, "view")?;
            let eq: Vec<(&str, String)> = rl.r#where.iter().map(|(k, v)| (*k, v.clone())).collect();
            let found = if view == Residual::Never {
                0
            } else {
                s.tx.query(&query::ids_matching_where(
                    tt, ctx.tenant, &ids, &view, &eq,
                )?)
                .await?
                .len()
            };
            if found != ids.len() {
                return Err(KernelError::Invalid(
                    Reason::new("field.ref_not_found").with("field", *f),
                ));
            }
        }
        Ok(())
    }

    /// Every `ref_covers` reference of `row` (the record as it will be stored) whose reference or org-unit field is
    /// in `written` points at a target whose org unit is the record's unit or one of its ancestors; anything else is
    /// `field.ref_out_of_scope` (422). Called after `check_refs`: a written target is one the caller can see, and an
    /// unchanged one was checked when it was written, so the target's unit is read with the kernel's rights. A set
    /// reference with no unit on either side fails closed.
    pub(crate) async fn check_ref_covers(
        &self,
        s: &Session,
        ctx: &RequestCtx,
        t: &Table,
        row: &Record,
        written: &Record,
    ) -> Result<(), KernelError> {
        for c in &t.ref_covers {
            if !written.contains_key(c.field) && !written.contains_key(c.unit) {
                continue;
            }
            let Some(Value::Uuid(id)) = row.get(c.field) else {
                continue;
            };
            let tt = self.internal(c.target)?;
            let rows =
                s.tx.query(&query::select_by_id(
                    tt,
                    ctx.tenant,
                    *id,
                    &Residual::Always,
                )?)
                .await?;
            let target_unit = match rows.first() {
                Some(r) => db::decode(tt, r)?.get(c.target_unit).cloned(),
                None => None,
            };
            let covers = match (target_unit, row.get(c.unit)) {
                (Some(Value::Uuid(above)), Some(Value::Uuid(unit))) => !s
                    .tx
                    .query(&query::Built {
                        sql: UNIT_COVERS.to_string(),
                        params: vec![
                            db::Param::Uuid(ctx.tenant.0),
                            db::Param::Uuid(above),
                            db::Param::Uuid(*unit),
                        ],
                    })
                    .await?
                    .is_empty(),
                _ => false,
            };
            if !covers {
                // The field the caller wrote: the reference, or the unit when only the unit moved.
                let named = if written.contains_key(c.field) {
                    c.field
                } else {
                    c.unit
                };
                return Err(KernelError::Invalid(
                    Reason::new("field.ref_out_of_scope").with("field", named),
                ));
            }
        }
        Ok(())
    }

    /// Read-model labels for the references being written (H8): the target's display, or null for a cleared
    /// reference. Called after `check_refs`, so every target is one the caller can see.
    pub(crate) async fn labels_for(
        &self,
        s: &Session,
        ctx: &RequestCtx,
        t: &Table,
        fields: &Record,
    ) -> Result<Record, KernelError> {
        let mut out = Record::new();
        for l in &t.labels {
            let v = match fields.get(l.of) {
                None => continue,
                Some(Value::Uuid(id)) => {
                    let tt = self.internal(l.target)?;
                    let rows =
                        s.tx.query(&query::select_by_id(
                            tt,
                            ctx.tenant,
                            *id,
                            &Residual::Always,
                        )?)
                        .await?;
                    match rows.first() {
                        Some(row) => label_of(tt, l.field, &db::decode(tt, row)?),
                        None => Value::Null,
                    }
                }
                Some(_) => Value::Null,
            };
            out.insert(l.column.to_string(), v);
        }
        Ok(out)
    }

    /// The record `rec` of `t` changed: every stored label copying its display, or a field the write changed, is
    /// rewritten (same transaction).
    pub(crate) async fn cascade_labels(
        &self,
        s: &Session,
        ctx: &RequestCtx,
        t: &Table,
        id: Uuid,
        rec: &Record,
        changed: &Record,
    ) -> Result<(), KernelError> {
        let touches_display = t.display.as_deref().is_some_and(|tpl| {
            manifest::template_fields(tpl)
                .iter()
                .any(|f| changed.contains_key(*f))
        });
        for d in &t.label_dependents {
            let touched = match d.field {
                Some(f) => changed.contains_key(f),
                None => touches_display,
            };
            if !touched {
                continue;
            }
            let dt = self.internal(d.table)?;
            let label = label_of(t, d.field, rec);
            s.tx.query(&query::set_label(
                dt, ctx.tenant, d.column, d.of, id, &label,
            )?)
            .await?;
        }
        Ok(())
    }
}

/// What a label copies of the record `r`: its `field` where it names one (G61), else its display.
pub(crate) fn label_of(t: &Table, field: Option<&str>, r: &Record) -> Value {
    match field {
        Some(f) => r.get(f).cloned().unwrap_or(Value::Null),
        None => display_of(t, r),
    }
}

/// A record's display (its blueprint's template over its own fields); null without a template.
pub(crate) fn display_of(t: &Table, r: &Record) -> Value {
    let Some(tpl) = &t.display else {
        return Value::Null;
    };
    Value::Text(manifest::render_template(tpl, &|f| match r.get(f) {
        None | Some(Value::Null) => None,
        Some(Value::Text(s)) => Some(s.clone()),
        Some(Value::Uuid(u)) => Some(u.to_string()),
        Some(Value::Int(i)) => Some(i.to_string()),
        Some(Value::Decimal(d)) => Some(d.clone()),
        Some(Value::Bool(b)) => Some(b.to_string()),
        Some(Value::Date(d)) => Some(d.to_string()),
        Some(Value::Time(t)) => Some(t.to_rfc3339()),
        Some(Value::Json(_)) => None,
    }))
}
