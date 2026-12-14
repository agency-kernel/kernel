//! References and their read model (ref-labels): every `ref` field points at a record the caller can view (org
//! units included: their view is the caller's org reach), and the declared label columns (H8) copy the target's
//! display, set on each write of the reference and rewritten when the target's display changes.
use kernel_api::{Reason, Record, RequestCtx, Value};
use uuid::Uuid;

use crate::access::Residual;
use crate::catalog::Table;
use crate::{Kernel, KernelError, Session, db, query};

impl Kernel {
    /// Fields a create copies from its parent (blueprint `create.copy`, G30), for those the create leaves out: read
    /// with the kernel's rights through the declared `read: kernel` link (a `ref` the creator was just shown to see,
    /// `check_refs`) and locked `FOR SHARE` with it, so the copy is the parent as the write lands. A value the writer
    /// sends is kept for the blueprint's record rules to hold against the parent; no parent, no copy (the insert then
    /// names a missing field).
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
            if let Some(Some(p)) = parents.get(c.relation.as_str()) {
                fields.insert(
                    c.field.to_string(),
                    p.get(c.from).cloned().unwrap_or(Value::Null),
                );
            }
        }
        Ok(())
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
            out.push(query::LabelMask {
                column: l.column,
                of: l.of,
                target,
                view: self.residual(s, ctx, target, "view")?,
                internal: false,
            });
        }
        // Internal fields: their own row under the reader's `view_internal` (one answer for all of them), and for the
        // `self_view` fields also where the reader may `view_self` the row and is its person (G6).
        if !t.internal.is_empty() {
            let view = self.residual(s, ctx, t, "view_internal")?;
            let own = match &t.self_view {
                Some((by, _)) => Some(crate::access::self_or_internal(
                    t,
                    by,
                    ctx.actor,
                    view.clone(),
                    self.residual(s, ctx, t, "view_self")?,
                )?),
                None => None,
            };
            for col in &t.internal {
                let self_field = t.self_view.as_ref().is_some_and(|(_, f)| f.contains(col));
                out.push(query::LabelMask {
                    column: col,
                    of: t.id_column,
                    target: t,
                    view: match (&own, self_field) {
                        (Some(o), true) => o.clone(),
                        _ => view.clone(),
                    },
                    internal: true,
                });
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
        fields: &Record,
    ) -> Result<(), KernelError> {
        for (f, target) in &t.refs {
            let Some(Value::Uuid(id)) = fields.get(*f) else {
                continue;
            };
            // Every target is an exposed table with an access map (manifest validation); fail closed otherwise.
            let tt = self.exposed(target).map_err(|_| {
                KernelError::Config(format!("ref {f}: {target} is not an exposed table"))
            })?;
            // A `ref_edit` field links only a target the writer may change (attaching to a group changes it).
            let action = if t.ref_edit.contains(f) {
                "edit"
            } else {
                "view"
            };
            let view = self.residual(s, ctx, tt, action)?;
            let seen = view != Residual::Never
                && !s
                    .tx
                    .query(&query::exists_by_id(tt, ctx.tenant, *id, &view)?)
                    .await?
                    .is_empty();
            if !seen {
                return Err(KernelError::Invalid(
                    Reason::new("field.ref_not_found").with("field", *f),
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
fn label_of(t: &Table, field: Option<&str>, r: &Record) -> Value {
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
        Some(Value::Bool(b)) => Some(b.to_string()),
        Some(Value::Date(d)) => Some(d.to_string()),
        Some(Value::Time(t)) => Some(t.to_rfc3339()),
        Some(Value::Json(_)) => None,
    }))
}
