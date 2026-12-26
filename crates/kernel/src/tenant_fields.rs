//! The values of the fields a tenant adds (ADR 038). They are kept in a table of their own, one row per record, and
//! leave the kernel under one reader rule: who reads the record's internal fields, and a role in `read_by` on the rows
//! that role alone lets its holder view. A write names only the codes it changes; one its writer does not read answers
//! exactly as one that does not exist.
use std::collections::{BTreeMap, BTreeSet};

use kernel_api::{ListQuery, Op, Reason, Record, RequestCtx, Value};
pub(crate) use manifest::tenant_fields::PREFIX;
use manifest::tenant_fields::TenantFields;
use serde_json::{Map, Value as J};
use uuid::Uuid;

use crate::access::{PrincipalInfo, Residual};
use crate::catalog::{Catalog, SqlType, Table};
use crate::command::value_json;
use crate::{Kernel, KernelError, Session, db, query};

const VALUES: &str = "tenant_field_values";
/// Decimals a tenant's `decimal` keeps, exactly; a value with more is refused.
const SCALE: u8 = 4;
/// An active definition.
#[derive(Debug, Clone)]
pub(crate) struct Def {
    pub code: String,
    ty: String,
    read_by: Vec<String>,
}

/// A checked write of a record's values, not yet stored.
pub(crate) struct Checked {
    /// The stored row, when the record has one.
    row: Option<Uuid>,
    vals: Map<String, J>,
    changed: bool,
}

fn invalid(code: &str, field: &str) -> Reason {
    Reason::new(code).with("field", field)
}

fn name(code: &str) -> String {
    format!("{PREFIX}.{code}")
}

/// The entity a tenant may extend that `t` holds.
fn opened(t: &Table) -> Option<&'static str> {
    match t.tenant_fields {
        Some((TenantFields::Open, entity)) => Some(entity),
        _ => None,
    }
}

/// Is `x` a tenant's fields on `t`: only on an entity tenants extend, and only an object.
pub(crate) fn sent_value(t: &Table, j: &J) -> Option<Result<Value, Reason>> {
    opened(t)?;
    Some(match j {
        J::Object(_) => Ok(Value::Json(j.clone())),
        _ => Err(invalid("field.wrong_type", PREFIX)),
    })
}

/// Takes a tenant's fields out of a write. Left in, they are refused as any field the entity does not have.
pub(crate) fn take(t: &Table, fields: &mut Record) -> Option<Map<String, J>> {
    opened(t)?;
    match fields.remove(PREFIX)? {
        Value::Json(J::Object(o)) => Some(o),
        other => {
            fields.insert(PREFIX.to_string(), other);
            None
        }
    }
}

impl Def {
    fn of(r: &Record) -> Result<Self, KernelError> {
        let text = |f: &str| crate::records::text_of(r, f);
        let (Some(code), Some(ty)) = (text("code"), text("type")) else {
            return Err(KernelError::Config("a definition without a code".into()));
        };
        Ok(Self {
            code,
            ty,
            read_by: match r.get("read_by") {
                Some(Value::Json(J::Array(l))) => l
                    .iter()
                    .filter_map(|x| x.as_str().map(String::from))
                    .collect(),
                _ => vec![],
            },
        })
    }

    /// The value as it is stored, of the definition's type. `null` and an empty text are no value.
    fn checked(&self, j: &J) -> Result<J, Reason> {
        let field = name(&self.code);
        if j.is_null() || j.as_str() == Some("") {
            return Ok(J::Null);
        }
        let wrong = || invalid("field.wrong_type", &field);
        let ty = match self.ty.as_str() {
            "text" | "long_text" => SqlType::Text,
            "int" => SqlType::Int8,
            "decimal" => SqlType::Numeric(SCALE),
            "date" => SqlType::Date,
            "bool" => SqlType::Bool,
            _ => return Err(wrong()),
        };
        if let (SqlType::Numeric(_), Some(s)) = (ty, j.as_str()) {
            db::numeric::canonical(s, SCALE).map_err(|e| db::numeric::reason(e, &field, SCALE))?;
        }
        let v = crate::filter::typed_value(ty, j).ok_or_else(wrong)?;
        Ok(value_json(&v))
    }
}

impl Catalog {
    /// The table of the definitions (one per pack, checked at load).
    fn definitions(&self) -> Result<&Table, KernelError> {
        self.tables()
            .find(|t| matches!(t.tenant_fields, Some((TenantFields::Definitions, _))))
            .ok_or_else(|| KernelError::Config("no table of definitions".into()))
    }
}

impl Kernel {
    /// The active definitions of `t`, in the tenant's order; none for an entity tenants do not extend.
    pub(crate) async fn tenant_defs(
        &self,
        s: &Session,
        ctx: &RequestCtx,
        t: &Table,
    ) -> Result<Vec<Def>, KernelError> {
        let Some(entity) = opened(t) else {
            return Ok(vec![]);
        };
        let rows = self.active_defs(s, ctx, entity).await?;
        rows.iter().map(Def::of).collect()
    }

    async fn active_defs(
        &self,
        s: &Session,
        ctx: &RequestCtx,
        entity: &str,
    ) -> Result<Vec<Record>, KernelError> {
        let d = self.catalog.definitions()?;
        let mut q = ListQuery::default().filter("entity", Op::Eq, Value::Text(entity.into()));
        if let Some(lc) = &d.lifecycle {
            q = q.filter(&lc.field, Op::Eq, Value::Text(lc.initial.clone()));
        }
        // The next change bounds them, under the list maximum.
        q.limit = Some(self.limits.list.max);
        let q = q.order("sort_order", kernel_api::Dir::Asc);
        let built = query::select_list(d, ctx.tenant, &q, &Residual::Always, self.limits.list)?;
        let rows = s.tx.query(&built).await?;
        rows.iter().map(|r| db::decode(d, r)).collect()
    }

    /// For each of `defs`, the rows among `ids` where the caller reads it (ADR 038 decision 4).
    async fn readers(
        &self,
        s: &Session,
        ctx: &RequestCtx,
        t: &Table,
        defs: &[Def],
        ids: &[Uuid],
    ) -> Result<Vec<BTreeSet<Uuid>>, KernelError> {
        if defs.is_empty() || ids.is_empty() {
            return Ok(vec![BTreeSet::new(); defs.len()]);
        }
        let internal = self.internal_shown_of(s, ctx, t, ids).await?;
        let handed = self.handed_over(ctx)?;
        let me = handed.as_ref().unwrap_or(&s.principal);
        let named: BTreeSet<&String> = defs.iter().flat_map(|d| &d.read_by).collect();
        let mut by_role = BTreeMap::new();
        for role in named.into_iter().filter(|r| me.roles.contains(r)) {
            let seen = self.seen_as(s, ctx, t, &me.only(role), ids).await?;
            by_role.insert(role, seen);
        }
        Ok(defs
            .iter()
            .map(|d| {
                let given = d.read_by.iter().filter_map(|r| by_role.get(r)).flatten();
                internal.iter().chain(given).copied().collect()
            })
            .collect())
    }

    /// The rows among `ids` that `p` views.
    async fn seen_as(
        &self,
        s: &Session,
        ctx: &RequestCtx,
        t: &Table,
        p: &PrincipalInfo,
        ids: &[Uuid],
    ) -> Result<BTreeSet<Uuid>, KernelError> {
        let map = t.access.as_ref().ok_or(KernelError::Forbidden)?;
        let now = self.clock.now(ctx.tenant).timestamp();
        let r = s
            .engine
            .residual(map, ctx.tenant, ctx.actor, p, "view", now)?;
        if r == Residual::Never {
            return Ok(BTreeSet::new());
        }
        let rows =
            s.tx.query(&query::ids_matching(t, ctx.tenant, ids, &r)?)
                .await?;
        Ok(rows.iter().map(|row| row.get::<_, Uuid>(0)).collect())
    }

    /// The stored values of the records `ids`: by record, the row's id and every code, archived ones included.
    async fn stored(
        &self,
        s: &Session,
        ctx: &RequestCtx,
        t: &Table,
        ids: &[Uuid],
    ) -> Result<BTreeMap<Uuid, (Uuid, Map<String, J>)>, KernelError> {
        let vt = self.internal(VALUES)?;
        let q = query::select_tenant_values(vt, ctx.tenant, t.name, ids)?;
        let mut out = BTreeMap::new();
        for row in &s.tx.query(&q).await? {
            let r = db::decode(vt, row)?;
            if let (
                Some(Value::Uuid(rec)),
                Some(Value::Uuid(id)),
                Some(Value::Json(J::Object(o))),
            ) = (r.get("record_id"), r.get("id"), r.get("vals"))
            {
                out.insert(*rec, (*id, o.clone()));
            }
        }
        Ok(out)
    }

    /// Puts under `x` the tenant's fields the caller reads on each of `rows`, those without a value as null. A row
    /// where they read none gets nothing: that a field exists is itself not told.
    pub(crate) async fn with_tenant_fields(
        &self,
        s: &Session,
        ctx: &RequestCtx,
        t: &Table,
        rows: &mut [Record],
    ) -> Result<(), KernelError> {
        let defs = self.tenant_defs(s, ctx, t).await?;
        let id_of = |r: &Record| match r.get(t.id_column) {
            Some(Value::Uuid(u)) => Some(*u),
            _ => None,
        };
        let ids: Vec<Uuid> = rows.iter().filter_map(id_of).collect();
        let readers = self.readers(s, ctx, t, &defs, &ids).await?;
        if readers.iter().all(BTreeSet::is_empty) {
            return Ok(());
        }
        let stored = self.stored(s, ctx, t, &ids).await?;
        for r in rows {
            let Some(id) = id_of(r) else { continue };
            let vals = stored.get(&id).map(|(_, v)| v);
            let x: Map<String, J> = defs
                .iter()
                .zip(&readers)
                .filter(|(_, seen)| seen.contains(&id))
                .map(|(d, _)| {
                    let v = vals.and_then(|v| v.get(&d.code)).cloned();
                    (d.code.clone(), v.unwrap_or(J::Null))
                })
                .collect();
            if !x.is_empty() {
                r.insert(PREFIX.to_string(), Value::Json(J::Object(x)));
            }
        }
        Ok(())
    }

    /// Checks what a write sends for record `id`, on the row as it is stored: every refusal at once. A code that is
    /// unknown, archived or hidden from the writer has one answer.
    pub(crate) async fn check_tenant_fields(
        &self,
        s: &Session,
        ctx: &RequestCtx,
        t: &Table,
        id: Uuid,
        sent: &Map<String, J>,
    ) -> Result<(Checked, Vec<Reason>), KernelError> {
        let defs = self.tenant_defs(s, ctx, t).await?;
        let readers = self.readers(s, ctx, t, &defs, &[id]).await?;
        let seen: BTreeMap<&str, &Def> = defs
            .iter()
            .zip(&readers)
            .filter(|(_, r)| r.contains(&id))
            .map(|(d, _)| (d.code.as_str(), d))
            .collect();
        let stored = self.stored(s, ctx, t, &[id]).await?.remove(&id);
        let (row, mut vals) = stored.map_or((None, Map::new()), |(r, v)| (Some(r), v));
        let mut bad: Vec<Reason> = vec![];
        let mut changed = false;
        for (code, j) in sent {
            let field = name(code);
            let Some(d) = seen.get(code.as_str()) else {
                bad.push(invalid("field.unknown", &field));
                continue;
            };
            let v = match d.checked(j) {
                Ok(v) => v,
                Err(r) => {
                    bad.push(r);
                    continue;
                }
            };
            if v.is_null() {
                changed |= vals.remove(code).is_some();
                continue;
            }
            changed |= vals.insert(code.clone(), v.clone()) != Some(v);
        }
        let max = self.limits.tenant_field_bytes;
        if J::Object(vals.clone()).to_string().len() > max as usize {
            bad.push(Reason::new("tenant_field.values_too_large").with("max", max));
        }
        Ok((Checked { row, vals, changed }, bad))
    }

    /// Stores a checked write, in the record's own unit of work: the record's row is new or locked, so no other write
    /// of its values runs beside it.
    pub(crate) async fn store_tenant_fields(
        &self,
        s: &Session,
        ctx: &RequestCtx,
        t: &Table,
        id: Uuid,
        c: &Checked,
    ) -> Result<(), KernelError> {
        if !c.changed {
            return Ok(());
        }
        let vt = self.internal(VALUES)?;
        let mut r = Record::from([("vals".to_string(), Value::Json(J::Object(c.vals.clone())))]);
        let built = match c.row {
            Some(row) => query::update(vt, ctx.tenant, row, &r, &Residual::Always)?,
            None => {
                r.insert("table_name".into(), Value::Text(t.name.into()));
                r.insert("record_id".into(), Value::Uuid(id));
                query::insert(vt, ctx.tenant, &r)?.0
            }
        };
        s.tx.query(&built).await?;
        Ok(())
    }
}
