//! Saved list views (docs/filters.md): config data (filter, columns, sort) per person, or shared with a role.
//!
//! - Readable by their owner, and when shared (`role` set) by every holder of that role. A view the caller cannot
//!   read is "not found", whether it exists or not.
//! - Personal views are written by their owner only; sharing, and changing or deleting a shared view, needs one of
//!   the tenant's admin roles (`admin.roles`).
//! - Checked against the entity's list contract when saved (strictly) and when read: a view whose fields were
//!   removed, or are no longer filterable or sortable, loses those parts and says why (`degraded`). It never fails.
//!
//! A view only ever narrows a list: its filter runs inside the reader's own view residual like any filter.
use kernel_api::{Dir, PortResult, Reason, Record, RequestCtx, Uuid, Value};
use serde_json::{Value as J, json};

use crate::access::Residual;
use crate::catalog::Table;
use crate::filter::{self, Filter, FilterLimits};
use crate::{ADMIN_ROLES, Kernel, KernelError, Session, db, query, text_of};

const TABLE: &str = "saved_views";

/// What a view holds. Columns and sort are optional: absent means the screen's own.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Definition {
    pub filter: Option<Filter>,
    pub columns: Vec<String>,
    pub sort: Option<(String, Dir)>,
}

fn malformed(at: &str) -> KernelError {
    KernelError::Invalid(Reason::new("filter.malformed").with("at", at))
}

fn parse_columns(j: &J) -> Result<Vec<String>, KernelError> {
    j.as_array()
        .ok_or_else(|| malformed("definition.columns"))?
        .iter()
        .map(|c| {
            c.as_str()
                .map(str::to_string)
                .ok_or_else(|| malformed("definition.columns"))
        })
        .collect()
}

fn parse_sort(j: &J) -> Result<(String, Dir), KernelError> {
    let o = j
        .as_object()
        .filter(|o| o.keys().all(|k| k == "field" || k == "dir"))
        .ok_or_else(|| malformed("definition.sort"))?;
    let field = o
        .get("field")
        .and_then(J::as_str)
        .ok_or_else(|| malformed("definition.sort"))?;
    let dir = match o.get("dir").and_then(J::as_str) {
        None | Some("asc") => Dir::Asc,
        Some("desc") => Dir::Desc,
        Some(_) => return Err(malformed("definition.sort")),
    };
    Ok((field.to_string(), dir))
}

/// The wire form of a definition: `{ filter?, columns?, sort?: { field, dir } }`; unknown keys are refused.
pub fn parse_definition(j: &J) -> Result<Definition, KernelError> {
    let o = j.as_object().ok_or_else(|| malformed("definition"))?;
    if let Some(k) = o
        .keys()
        .find(|k| !["filter", "columns", "sort"].contains(&k.as_str()))
    {
        return Err(malformed(&format!("definition.{k}")));
    }
    let some = |k: &str| o.get(k).filter(|v| !v.is_null());
    Ok(Definition {
        filter: some("filter").map(filter::parse).transpose()?,
        columns: some("columns")
            .map(parse_columns)
            .transpose()?
            .unwrap_or_default(),
        sort: some("sort").map(parse_sort).transpose()?,
    })
}

pub fn definition_json(d: &Definition) -> J {
    json!({
        "filter": d.filter.as_ref().map(filter::to_json),
        "columns": d.columns,
        "sort": d.sort.as_ref().map(|(f, dir)| json!({
            "field": f, "dir": if *dir == Dir::Desc { "desc" } else { "asc" },
        })),
    })
}

fn column_ok(t: &Table, c: &str) -> bool {
    t.column(c).is_some_and(|x| x.name != t.tenant_column)
}

/// Strict check when saving: every filter term, column and the sort must be in today's contract.
fn check_definition(t: &Table, d: &Definition, lim: &FilterLimits) -> Result<(), KernelError> {
    if let Some(f) = &d.filter {
        filter::check(t, f, lim)?;
    }
    for (i, c) in d.columns.iter().enumerate() {
        if !column_ok(t, c) || d.columns[..i].contains(c) {
            return Err(KernelError::Invalid(
                Reason::new("view.bad_column").with("field", c.as_str()),
            ));
        }
    }
    if let Some((f, _)) = &d.sort
        && !t.list.sort.contains(f)
    {
        return Err(KernelError::Invalid(
            Reason::new("list.not_sortable").with("field", f.as_str()),
        ));
    }
    Ok(())
}

fn code_of(e: &KernelError) -> String {
    match e {
        KernelError::Invalid(r) | KernelError::Refused(r) => r.code.clone(),
        _ => "internal.error".into(),
    }
}

/// A stored definition read against today's contract: what no longer fits is dropped, with a reason each.
pub(crate) fn degrade_definition(
    t: &Table,
    stored: &J,
    lim: &FilterLimits,
) -> (Definition, Vec<Reason>) {
    let mut out = vec![];
    let get = |k: &str| stored.get(k).filter(|v| !v.is_null());
    let filter = match get("filter").map(filter::parse) {
        None => None,
        Some(Ok(f)) => {
            let (kept, why) = filter::degrade(t, &f, lim);
            out.extend(why);
            kept
        }
        Some(Err(e)) => {
            out.push(
                Reason::new("view.filter_dropped")
                    .with("field", "filter")
                    .with("cause", code_of(&e)),
            );
            None
        }
    };
    let mut columns = vec![];
    for c in get("columns")
        .map(parse_columns)
        .and_then(Result::ok)
        .unwrap_or_default()
    {
        if column_ok(t, &c) && !columns.contains(&c) {
            columns.push(c);
        } else {
            out.push(Reason::new("view.column_dropped").with("field", c));
        }
    }
    let sort = match get("sort").map(parse_sort) {
        Some(Ok((f, d))) if t.list.sort.contains(&f) => Some((f, d)),
        Some(Ok((f, _))) => {
            out.push(Reason::new("view.sort_dropped").with("field", f));
            None
        }
        Some(Err(_)) => {
            out.push(Reason::new("view.sort_dropped").with("field", "sort"));
            None
        }
        None => None,
    };
    (
        Definition {
            filter,
            columns,
            sort,
        },
        out,
    )
}

/// A view as served: the definition as it applies today, and what was dropped from it.
#[derive(Debug, Clone, PartialEq)]
pub struct SavedView {
    pub id: Uuid,
    pub name: String,
    pub role: Option<String>,
    /// The caller owns it.
    pub mine: bool,
    pub definition: J,
    pub degraded: Vec<Reason>,
}

impl SavedView {
    pub fn json(&self) -> J {
        json!({
            "id": self.id, "name": self.name, "role": self.role, "mine": self.mine,
            "definition": self.definition,
            "degraded": self.degraded.iter().map(|r| json!({ "code": r.code, "params": r.params })).collect::<Vec<_>>(),
        })
    }
}

/// A change to a view; `None` leaves a part as it is. `role: Some(None)` makes a shared view personal again.
#[derive(Debug, Clone, Default)]
pub struct ViewChange {
    pub name: Option<String>,
    pub role: Option<Option<String>>,
    pub definition: Option<J>,
}

impl Kernel {
    fn views_table(&self) -> Result<&Table, KernelError> {
        self.internal(TABLE)
    }

    /// A stored view as this reader gets it: read against today's contract, and without reference values the
    /// reader cannot see (checked with the target's view residual, as reference filters are).
    async fn served(
        &self,
        s: &Session,
        t: &Table,
        ctx: &RequestCtx,
        row: &Record,
    ) -> Result<SavedView, KernelError> {
        let id = match row.get("id") {
            Some(Value::Uuid(u)) => *u,
            _ => return Err(KernelError::Db("saved view without id".into())),
        };
        let stored = match row.get("definition") {
            Some(Value::Json(j)) => j.clone(),
            _ => J::Null,
        };
        let (mut d, mut degraded) = degrade_definition(t, &stored, &self.limits.filter);
        if let Some(f) = &d.filter {
            let mut refs = std::collections::BTreeMap::new();
            filter::ref_values(t, f, &mut refs);
            let mut visible = std::collections::BTreeSet::new();
            for (target, ids) in refs {
                let tt = self.internal(&target)?;
                let view = if tt.exposed {
                    self.residual(s, ctx, tt, "view")?
                } else {
                    Residual::Always
                };
                if view == Residual::Never || ids.is_empty() {
                    continue;
                }
                let ids: Vec<Uuid> = ids.into_iter().collect();
                for r in
                    s.tx.query(&query::ids_matching(tt, ctx.tenant, &ids, &view)?)
                        .await?
                {
                    visible.insert(r.get::<_, Uuid>(0));
                }
            }
            d.filter = filter::hide_refs(t, f, &visible, &mut degraded);
        }
        Ok(SavedView {
            id,
            name: text_of(row, "name").unwrap_or_default(),
            role: text_of(row, "role"),
            mine: row.get("owner_id") == Some(&Value::Uuid(ctx.actor.0)),
            definition: definition_json(&d),
            degraded,
        })
    }

    fn view_name(&self, name: &str) -> Result<String, KernelError> {
        let n = name.trim();
        let max = self.limits.view_name;
        if n.is_empty() || n.chars().count() > max as usize {
            return Err(KernelError::Invalid(
                Reason::new("view.name_invalid").with("max", max),
            ));
        }
        Ok(n.to_string())
    }

    /// The entity's table, if the caller may see some of its records (a view of a list one cannot read is moot).
    fn viewable<'a>(
        &'a self,
        s: &Session,
        ctx: &RequestCtx,
        entity: &str,
    ) -> Result<&'a Table, KernelError> {
        let t = self.exposed(entity)?;
        if self.residual(s, ctx, t, "view")? == Residual::Never {
            return Err(KernelError::Forbidden);
        }
        Ok(t)
    }

    /// Sharing, and any change to a shared view, needs an admin role. A personal view needs nothing more: only its
    /// owner can reach it, since `select_views` reads the caller's own views and those shared with their roles
    /// (mutation `view-visibility`).
    fn may_share(&self, s: &Session, shared: bool) -> Result<(), KernelError> {
        if shared && !self.holds_listed_role(&s.principal, ADMIN_ROLES.0)? {
            return Err(KernelError::Refused(Reason::new("view.share_not_allowed")));
        }
        Ok(())
    }

    async fn locked_view(
        &self,
        s: &Session,
        ctx: &RequestCtx,
        vt: &Table,
        t: &Table,
        id: Uuid,
    ) -> Result<Record, KernelError> {
        let q = query::select_views(
            vt,
            ctx.tenant,
            t.name,
            ctx.actor.0,
            &s.principal.roles,
            Some(id),
            1,
        )?;
        let rows = s.tx.query(&q).await?;
        rows.first()
            .map(|r| db::decode(vt, r))
            .transpose()?
            .ok_or(KernelError::NotFound)
    }

    /// The views of a list the caller may use, each read against today's contract.
    pub async fn views(&self, ctx: &RequestCtx, entity: &str) -> PortResult<Vec<SavedView>> {
        let s = self.open(ctx, false).await?;
        let r = async {
            let t = self.exposed(entity)?;
            if self.residual(&s, ctx, t, "view")? == Residual::Never {
                return Ok(vec![]);
            }
            let t = &*self.as_filtered(&s, ctx, t).await?;
            let vt = self.views_table()?;
            let q = query::select_views(
                vt,
                ctx.tenant,
                t.name,
                ctx.actor.0,
                &s.principal.roles,
                None,
                self.limits.views_read,
            )?;
            let mut out = vec![];
            for row in s.tx.query(&q).await? {
                out.push(self.served(&s, t, ctx, &db::decode(vt, &row)?).await?);
            }
            Ok(out)
        }
        .await;
        Ok(self.finish(s, r).await?)
    }

    /// Saves a new view, checked strictly against the list contract.
    pub async fn save_view(
        &self,
        ctx: &RequestCtx,
        entity: &str,
        name: &str,
        role: Option<String>,
        definition: &J,
    ) -> PortResult<SavedView> {
        let s = self.open(ctx, true).await?;
        let r = async {
            let t = self.viewable(&s, ctx, entity)?;
            let t = &*self.as_filtered(&s, ctx, t).await?;
            let vt = self.views_table()?;
            let d = parse_definition(definition)?;
            check_definition(t, &d, &self.limits.filter)?;
            let role = shared_role(role)?;
            let mut rec = Record::from([
                ("entity".to_string(), Value::Text(t.name.to_string())),
                ("name".to_string(), Value::Text(self.view_name(name)?)),
                ("owner_id".to_string(), Value::Uuid(ctx.actor.0)),
                ("definition".to_string(), Value::Json(definition_json(&d))),
            ]);
            self.may_share(&s, role.is_some())?;
            rec.insert("role".into(), role.map_or(Value::Null, Value::Text));
            let (q, id) = query::insert(vt, ctx.tenant, &rec)?;
            let rows = s.tx.query(&q).await?;
            let row = rows
                .first()
                .map(|r| db::decode(vt, r))
                .transpose()?
                .ok_or(KernelError::Db("insert returned nothing".into()))?;
            self.trail(&s.tx, ctx, vt, id, "view.save", None, None, None)
                .await?;
            self.served(&s, t, ctx, &row).await
        }
        .await;
        Ok(self.finish(s, r).await?)
    }

    /// Changes a view the caller may read and write.
    pub async fn change_view(
        &self,
        ctx: &RequestCtx,
        entity: &str,
        id: Uuid,
        ch: ViewChange,
    ) -> PortResult<SavedView> {
        let s = self.open(ctx, true).await?;
        let r = async {
            let t = self.viewable(&s, ctx, entity)?;
            let t = &*self.as_filtered(&s, ctx, t).await?;
            let vt = self.views_table()?;
            let row = self.locked_view(&s, ctx, vt, t, id).await?;
            let role_changed = ch.role.is_some();
            let role_after = match ch.role {
                Some(r) => shared_role(r)?,
                None => text_of(&row, "role"),
            };
            let shared = text_of(&row, "role").is_some() || role_after.is_some();
            self.may_share(&s, shared)?;
            let mut rec = Record::new();
            if let Some(n) = &ch.name {
                rec.insert("name".into(), Value::Text(self.view_name(n)?));
            }
            if role_changed {
                rec.insert("role".into(), role_after.map_or(Value::Null, Value::Text));
            }
            if let Some(j) = &ch.definition {
                let d = parse_definition(j)?;
                check_definition(t, &d, &self.limits.filter)?;
                rec.insert("definition".into(), Value::Json(definition_json(&d)));
            }
            let rows =
                s.tx.query(&query::update(vt, ctx.tenant, id, &rec, &Residual::Always)?)
                    .await?;
            let row = rows
                .first()
                .map(|r| db::decode(vt, r))
                .transpose()?
                .ok_or(KernelError::NotFound)?;
            self.trail(&s.tx, ctx, vt, id, "view.change", None, None, None)
                .await?;
            self.served(&s, t, ctx, &row).await
        }
        .await;
        Ok(self.finish(s, r).await?)
    }

    /// Deletes a view the caller may read and write.
    pub async fn delete_view(&self, ctx: &RequestCtx, entity: &str, id: Uuid) -> PortResult<()> {
        let s = self.open(ctx, true).await?;
        let r = async {
            let t = self.viewable(&s, ctx, entity)?;
            let vt = self.views_table()?;
            let row = self.locked_view(&s, ctx, vt, t, id).await?;
            self.may_share(&s, text_of(&row, "role").is_some())?;
            s.tx.query(&query::delete_by_id(vt, ctx.tenant, id)?)
                .await?;
            self.trail(&s.tx, ctx, vt, id, "view.delete", None, None, None)
                .await?;
            Ok(())
        }
        .await;
        Ok(self.finish(s, r).await?)
    }
}

/// A role to share with: a non-empty name, or none.
fn shared_role(role: Option<String>) -> Result<Option<String>, KernelError> {
    match role {
        None => Ok(None),
        Some(r) if !r.trim().is_empty() => Ok(Some(r.trim().to_string())),
        Some(_) => Err(KernelError::Invalid(
            Reason::new("field.wrong_type").with("field", "role"),
        )),
    }
}
