//! The values of the fields a tenant adds (ADR 038). They are kept in a table of their own, one row per record, and
//! leave the kernel under one reader rule: who reads the record's internal fields, and a role in `read_by` on the rows
//! that role alone lets its holder view. A write names only the codes it changes; one its writer does not read answers
//! exactly as one that does not exist. A field its definition gives to the record's own person (`by_person`) is read and
//! written by that person too, on their own record alone.
use std::collections::{BTreeMap, BTreeSet};

use kernel_api::{Cause, ListQuery, Op, Reason, Record, RequestCtx, Value};
use manifest::FieldRules;
pub(crate) use manifest::tenant_fields::PREFIX;
use manifest::tenant_fields::TenantFields;
use serde_json::{Map, Value as J};
use uuid::Uuid;

use crate::access::{PrincipalInfo, Residual};
use crate::catalog::{Catalog, SqlType, Table};
use crate::command::value_json;
use crate::filter::{Own, Plan, Term, TermOp, check_own};
use crate::sources::holds;
use crate::{Kernel, KernelError, Session, db, query};

const VALUES: &str = "tenant_field_values";
/// Decimals a tenant's `decimal` keeps, exactly; a value with more is refused.
pub(crate) const SCALE: u8 = 4;
/// Beside the codes of a create that asks for the required ones; no code is written so.
const ASKED: &str = "?";
/// What a trail row keeps of a changed field: never its value.
const SET: &str = "set";
const CLEARED: &str = "cleared";

/// An active definition.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Def {
    pub code: String,
    pub ty: String,
    pub label: String,
    /// By language tag; one it lacks shows `label`.
    pub labels: BTreeMap<String, String>,
    pub required: bool,
    pub rules: FieldRules,
    pub list: Option<Uuid>,
    pub(crate) read_by: Vec<String>,
    /// The record's own person reads and writes it on their own record ([`Kernel::own_person_rows`]).
    pub(crate) by_person: bool,
}

/// A checked write of a record's values, not yet stored.
pub(crate) struct Checked {
    /// The stored row, when the record has one.
    row: Option<Uuid>,
    pub(crate) vals: Map<String, J>,
    /// The fields the write names, changed or not.
    pub(crate) sent: BTreeSet<String>,
    /// The required ones it sends empty, where a form rule of the agency may hide them: refused unless it does.
    pub(crate) emptied: BTreeSet<String>,
    /// The changed codes as the trail keeps them.
    pub told: Record,
    /// The fields the record's own person may answer.
    by_person: BTreeSet<String>,
}

/// The names of those of `defs` the record's own person may answer.
pub(crate) fn answered<'a>(defs: impl IntoIterator<Item = &'a Def>) -> BTreeSet<String> {
    let theirs = defs.into_iter().filter(|d| d.by_person);
    theirs.map(|d| name(&d.code)).collect()
}

impl Checked {
    /// A row's values as they are stored, nothing changed.
    pub(crate) fn of(row: Option<Uuid>, vals: Map<String, J>, defs: &[Def]) -> Self {
        Checked {
            row,
            vals,
            sent: BTreeSet::new(),
            emptied: BTreeSet::new(),
            told: Record::new(),
            by_person: answered(defs),
        }
    }

    /// Does it send and change nothing but fields the record's own person may answer?
    pub(crate) fn for_the_person(&self) -> bool {
        let mut named = self.sent.iter().chain(self.told.keys());
        named.all(|f| self.by_person.contains(f))
    }

    /// The refusal of the required fields it sends empty and shown.
    pub(crate) fn unanswered(&self) -> Vec<Reason> {
        let each = self.emptied.iter();
        each.map(|f| invalid("field.null_not_allowed", f)).collect()
    }

    /// Takes the value of `field` out (a form rule clears it). `had`: the row holds one.
    pub(crate) fn clear(&mut self, field: &str, had: bool) {
        self.vals.retain(|code, _| name(code) != field);
        self.told.remove(field);
        if had {
            self.told
                .insert(field.to_string(), Value::Text(CLEARED.into()));
        }
    }
}

fn invalid(code: &str, field: &str) -> Reason {
    Reason::new(code).with("field", field)
}

pub(crate) fn name(code: &str) -> String {
    format!("{PREFIX}.{code}")
}

/// The entity a tenant may extend that `t` holds.
pub(crate) fn opened(t: &Table) -> Option<&'static str> {
    match t.tenant_fields {
        Some((TenantFields::Open, entity)) => Some(entity),
        _ => None,
    }
}

/// Is `x` a tenant's fields on `t`: only on an entity tenants extend, and only an object.
pub(crate) fn sent_value(t: &Table, j: &J) -> Option<Result<Value, Reason>> {
    opened(t)?;
    Some(match j {
        J::Object(o) if o.contains_key(ASKED) => Err(invalid("field.unknown", &name(ASKED))),
        J::Object(_) => Ok(Value::Json(j.clone())),
        _ => Err(invalid("field.wrong_type", PREFIX)),
    })
}

/// Is `field` a name a tenant's own field of `t` could have (`x.<code>`)?
pub(crate) fn names_one(t: &Table, field: &str) -> bool {
    opened(t).is_some() && field.split_once('.').is_some_and(|(p, _)| p == PREFIX)
}

fn unsettled(p: &Plan) -> bool {
    match p {
        Plan::All(xs) | Plan::Any(xs) => xs.iter().any(unsettled),
        Plan::Leaf(_) | Plan::Linked(_) => false,
        Plan::Unsettled(_) => true,
    }
}

/// What a write sends of a tenant's fields.
#[derive(Clone)]
pub(crate) struct Sent {
    /// Each code it names, with its value.
    pub vals: Map<String, J>,
    /// Is a required field asked of it ([`asked`])?
    asked: bool,
    /// The codes a form rule of the agency hides from this writer: a required one is not asked of them.
    pub(crate) hidden: BTreeSet<String>,
}

/// Takes a tenant's fields out of a write. Left in, they are refused as any field the entity does not have.
pub(crate) fn take(t: &Table, fields: &mut Record) -> Option<Sent> {
    opened(t)?;
    match fields.remove(PREFIX)? {
        Value::Json(J::Object(mut vals)) => Some(Sent {
            asked: vals.remove(ASKED).is_some(),
            hidden: BTreeSet::new(),
            vals,
        }),
        other => {
            fields.insert(PREFIX.to_string(), other);
            None
        }
    }
}

/// Marks a create that a person makes, whether or not it names a tenant's field: `required` is asked of it, and of no
/// other. An import, an automation and a module's code are not marked, whatever they send (ADR 038 decision 6).
pub(crate) fn asked(t: &Table, fields: &mut Record) {
    if opened(t).is_none() {
        return;
    }
    let x = fields
        .entry(PREFIX.to_string())
        .or_insert_with(|| Value::Json(J::Object(Map::new())));
    if let Value::Json(J::Object(vals)) = x {
        vals.insert(ASKED.to_string(), J::Bool(true));
    }
}

impl Def {
    fn of(r: &Record) -> Result<Self, KernelError> {
        let text = |f: &str| crate::records::text_of(r, f);
        let int = |f: &str| match r.get(f) {
            Some(Value::Int(i)) => Some(*i),
            _ => None,
        };
        let (Some(code), Some(ty)) = (text("code"), text("type")) else {
            return Err(KernelError::Config("a definition without a code".into()));
        };
        Ok(Self {
            code,
            ty,
            label: text("label").unwrap_or_default(),
            labels: match r.get("labels") {
                Some(Value::Json(J::Object(o))) => o
                    .iter()
                    .filter_map(|(k, v)| Some((k.clone(), v.as_str()?.to_string())))
                    .collect(),
                _ => BTreeMap::new(),
            },
            required: r.get("required") == Some(&Value::Bool(true)),
            rules: FieldRules {
                min: int("min_value"),
                max: int("max_value"),
                max_len: int("max_len").and_then(|n| u32::try_from(n).ok()),
                ..FieldRules::default()
            },
            list: match r.get("list_id") {
                Some(Value::Uuid(u)) => Some(*u),
                _ => None,
            },
            read_by: match r.get("read_by") {
                Some(Value::Json(J::Array(l))) => l
                    .iter()
                    .filter_map(|x| x.as_str().map(String::from))
                    .collect(),
                _ => vec![],
            },
            by_person: r.get("by_person") == Some(&Value::Bool(true)),
        })
    }

    /// The type of its one value; a field of several has none.
    fn sql(&self) -> Option<SqlType> {
        Some(match self.ty.as_str() {
            "text" | "long_text" => SqlType::Text,
            "int" => SqlType::Int8,
            "decimal" => SqlType::Numeric(SCALE),
            "date" => SqlType::Date,
            "bool" => SqlType::Bool,
            "choice" => SqlType::Uuid,
            _ => return None,
        })
    }

    /// A checked value as a column of its type holds it.
    pub(crate) fn typed(&self, j: &J) -> Option<Value> {
        crate::filter::typed_value(self.sql()?, j)
    }

    /// The value as it is stored: typed and within the definition's rules. `null` and an empty text are no value.
    pub(crate) fn checked(&self, j: &J) -> Result<J, Reason> {
        let field = name(&self.code);
        if j.is_null() || j.as_str() == Some("") {
            return Ok(J::Null);
        }
        let wrong = || invalid("field.wrong_type", &field);
        let ty = match (self.ty.as_str(), self.sql()) {
            (_, Some(ty)) => ty,
            ("choices", _) => {
                let items = j.as_array().ok_or_else(wrong)?;
                let mut seen = BTreeSet::new();
                for x in items {
                    let id = x.as_str().and_then(|s| Uuid::parse_str(s).ok());
                    if !seen.insert(id.ok_or_else(wrong)?) {
                        return Err(
                            invalid("field.repeated_option", &field).with("value", x.clone())
                        );
                    }
                }
                let ids: Vec<J> = seen.iter().map(|u| u.to_string().into()).collect();
                return Ok(if ids.is_empty() { J::Null } else { ids.into() });
            }
            _ => return Err(wrong()),
        };
        if let (SqlType::Numeric(_), Some(s)) = (ty, j.as_str()) {
            db::numeric::canonical(s, SCALE).map_err(|e| db::numeric::reason(e, &field, SCALE))?;
        }
        let v = crate::filter::typed_value(ty, j).ok_or_else(wrong)?;
        match query::check_against(&self.rules, &field, &v) {
            Err(KernelError::Invalid(r)) => Err(r),
            _ => Ok(value_json(&v)),
        }
    }
}

/// The choices a stored or sent value names.
fn choices(j: &J) -> BTreeSet<Uuid> {
    let one = |x: &J| x.as_str().and_then(|s| Uuid::parse_str(s).ok());
    match j {
        J::Array(l) => l.iter().filter_map(one).collect(),
        x => one(x).into_iter().collect(),
    }
}

impl Catalog {
    /// The table of the definitions (one per pack, checked at load).
    pub(crate) fn definitions(&self) -> Result<&Table, KernelError> {
        self.tables()
            .find(|t| matches!(t.tenant_fields, Some((TenantFields::Definitions, _))))
            .ok_or_else(|| KernelError::Config("no table of definitions".into()))
    }

    /// From an option list to its values: where a choice is taken from.
    pub(crate) fn list_values(&self) -> Result<&crate::catalog::Relation, KernelError> {
        let lists = self.definitions()?.refs.get("list_id");
        lists
            .and_then(|l| self.table(l)?.relations.get("values"))
            .ok_or_else(|| KernelError::Config("an option list without values".into()))
    }
}

impl Kernel {
    /// The rows of `t` whose own person is the caller, acting as themself, where a policy lets them change their own
    /// record (`self_update`): where a `by_person` field is theirs. No row for anyone who acts for someone else.
    pub(crate) fn own_person_rows(
        &self,
        s: &Session,
        ctx: &RequestCtx,
        t: &Table,
    ) -> Result<Residual, KernelError> {
        let Some((by, _)) = &t.self_update else {
            return Ok(Residual::Never);
        };
        if ctx.cause != Cause::User || ctx.subject != ctx.actor {
            return Ok(Residual::Never);
        }
        let grant = self.residual(s, ctx, t, "self_update")?;
        crate::access::own_rows(t, by, ctx.actor, grant)
    }

    /// The active definitions of `t`, in the tenant's order; none for an entity tenants do not extend, and none in a look
    /// (docs/assisted-access.md): `read_by` gives a field to the person's role, not to a member who looks.
    pub(crate) async fn tenant_defs(
        &self,
        s: &Session,
        ctx: &RequestCtx,
        t: &Table,
    ) -> Result<Vec<Def>, KernelError> {
        if s.look.is_some() {
            return Ok(vec![]);
        }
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
        // Bounded by `tenant_fields.per_entity_max`, which stays under the list maximum.
        q.limit = Some(self.limits.list.max);
        let q = q.order("sort_order", kernel_api::Dir::Asc);
        let built = query::select_list(d, ctx.tenant, &q, &Residual::Always, self.limits.list)?;
        let rows = s.tx.query(&built).await?;
        rows.iter().map(|r| db::decode(d, r)).collect()
    }

    /// An entity takes at most the declared number of active fields: checked on a definition as written, when it is
    /// new or comes back. Any other change stays free, also when the limit went below what is there.
    pub(crate) async fn check_definition_count(
        &self,
        s: &Session,
        ctx: &RequestCtx,
        t: &Table,
        before: Option<&Record>,
        rec: &Record,
    ) -> Result<(), KernelError> {
        let state = t.lifecycle.as_ref().map(|l| l.field.as_str());
        let stayed = before.is_some_and(|b| state.is_none_or(|f| b.get(f) == rec.get(f)));
        if !matches!(t.tenant_fields, Some((TenantFields::Definitions, _))) || stayed {
            return Ok(());
        }
        let entity = crate::records::text_of(rec, "entity").unwrap_or_default();
        let active = self.active_defs(s, ctx, &entity).await?;
        let max = self.limits.tenant_fields.per_entity;
        let counted = active.iter().any(|d| d.get("id") == rec.get("id"));
        if counted && active.len() > max as usize {
            return Err(KernelError::Invalid(
                Reason::new("tenant_field.too_many").with("max", max),
            ));
        }
        Ok(())
    }

    /// For each of `defs`, the rows among `ids` where the caller reads it (ADR 038 decision 4).
    pub(crate) async fn readers(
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
        let own = match defs.iter().any(|d| d.by_person) {
            true => Self::ids_allowed(s, ctx, t, ids, &self.own_person_rows(s, ctx, t)?).await?,
            false => BTreeSet::new(),
        };
        Ok(defs
            .iter()
            .map(|d| {
                let given = d.read_by.iter().filter_map(|r| by_role.get(r)).flatten();
                let theirs = own.iter().filter(|_| d.by_person);
                internal
                    .iter()
                    .chain(given)
                    .chain(theirs)
                    .copied()
                    .collect()
            })
            .collect())
    }

    /// What `p` views of `t`.
    fn view_as(
        &self,
        s: &Session,
        ctx: &RequestCtx,
        t: &Table,
        p: &PrincipalInfo,
    ) -> Result<Residual, KernelError> {
        let map = t.access.as_ref().ok_or(KernelError::Forbidden)?;
        let now = self.clock.now(ctx.tenant).timestamp();
        s.engine
            .residual(map, ctx.tenant, ctx.actor, p, "view", now)
    }

    /// The active fields the caller may read through one of their roles: what a form, a list or an export offers them.
    /// It goes by the role, not by the rows there are (ADR 038 decision 4).
    pub(crate) async fn tenant_defs_offered(
        &self,
        s: &Session,
        ctx: &RequestCtx,
        t: &Table,
    ) -> Result<Vec<Def>, KernelError> {
        let read = self.tenant_defs_read(s, ctx, t).await?;
        Ok(read.into_iter().map(|(d, _)| d).collect())
    }

    /// The active fields the caller may read through one of their roles, each with the rows: those where one of its
    /// views holds.
    pub(crate) async fn tenant_defs_read(
        &self,
        s: &Session,
        ctx: &RequestCtx,
        t: &Table,
    ) -> Result<Vec<(Def, Vec<Residual>)>, KernelError> {
        let defs = self.tenant_defs(s, ctx, t).await?;
        if defs.is_empty() {
            return Ok(vec![]);
        }
        let internal = self.residual(s, ctx, t, "view_internal")?;
        let handed = self.handed_over(ctx)?;
        let me = handed.as_ref().unwrap_or(&s.principal);
        let mut held = BTreeMap::new();
        for role in &me.roles {
            held.insert(role, self.view_as(s, ctx, t, &me.only(role))?);
        }
        let own = self.own_person_rows(s, ctx, t)?;
        let mut out = vec![];
        for d in defs {
            let given = d.read_by.iter().filter_map(|r| held.get(r));
            let on: Vec<Residual> = std::iter::once(&internal)
                .chain(given)
                .chain(d.by_person.then_some(&own))
                .filter(|r| **r != Residual::Never)
                .cloned()
                .collect();
            if !on.is_empty() {
                out.push((d, on));
            }
        }
        Ok(out)
    }

    /// Gives each term of `p` on a field the tenant added its type and the rows it may match. One the caller reads
    /// nowhere is refused as one that does not exist.
    pub(crate) async fn settle_own(
        &self,
        s: &Session,
        ctx: &RequestCtx,
        t: &Table,
        p: Plan,
    ) -> Result<Plan, KernelError> {
        let p = self.settle_linked(s, ctx, t, p).await?;
        if !unsettled(&p) {
            return Ok(p);
        }
        let defs = self.tenant_defs_read(s, ctx, t).await?;
        let values = self.internal(VALUES)?.name;
        self.settle(p, &defs, values)
    }

    /// The active fields of `t` whose choices are those of `list`, as far as the caller reads them, each with how many
    /// of the records it sees and reads the field on hold `value`: none when the module of `t` is off.
    pub(crate) async fn tenant_fields_holding(
        &self,
        s: &Session,
        ctx: &RequestCtx,
        t: &Table,
        list: Uuid,
        value: Uuid,
    ) -> Result<Vec<(String, Option<i64>)>, KernelError> {
        let defs = self.tenant_defs_read(s, ctx, t).await?;
        if defs.is_empty() {
            return Ok(vec![]);
        }
        let on = self.module_on(&s.tx, ctx.tenant, t).await?;
        let view = self.residual(s, ctx, t, "view")?;
        let values = self.internal(VALUES)?.name;
        let mut out = vec![];
        for (d, _) in defs.iter().filter(|(d, _)| d.list == Some(list)) {
            if !on {
                out.push((name(&d.code), None));
                continue;
            }
            let v = J::String(value.to_string());
            let term = Term {
                field: name(&d.code),
                op: match d.ty.as_str() {
                    "choices" => TermOp::ContainsAny(vec![v]),
                    _ => TermOp::Eq(v),
                },
            };
            let plan = self.settle(Plan::Unsettled(term), &defs, values)?;
            let f = self.compile_filter(s, ctx, t, plan).await?;
            let all = ListQuery::default();
            let q = query::count_list_of(t, ctx.tenant, &all, Some(&f), &view, &[], &[], None)?;
            let n = s.tx.query(&q).await?;
            out.push((name(&d.code), Some(n.first().map_or(0, |r| r.get(0)))));
        }
        Ok(out)
    }

    /// How many records the caller sees hold a value in the added field `field` where they read it; none for one they
    /// read nowhere, as for one that does not exist.
    pub(crate) async fn holding_added(
        &self,
        s: &Session,
        ctx: &RequestCtx,
        t: &Table,
        field: &str,
    ) -> Result<Option<i64>, KernelError> {
        let defs = self.tenant_defs_read(s, ctx, t).await?;
        if !defs.iter().any(|(d, _)| name(&d.code) == field) {
            return Ok(None);
        }
        let term = Term {
            field: field.to_string(),
            op: TermOp::IsNotEmpty,
        };
        let plan = self.settle(Plan::Unsettled(term), &defs, self.internal(VALUES)?.name)?;
        let f = self.compile_filter(s, ctx, t, plan).await?;
        let view = self.residual(s, ctx, t, "view")?;
        let all = ListQuery::default();
        let q = query::count_list_of(t, ctx.tenant, &all, Some(&f), &view, &[], &[], None)?;
        let n = s.tx.query(&q).await?;
        Ok(Some(n.first().map_or(0, |r| r.get(0))))
    }

    fn settle(
        &self,
        p: Plan,
        defs: &[(Def, Vec<Residual>)],
        values: &'static str,
    ) -> Result<Plan, KernelError> {
        let all = |xs: Vec<Plan>| {
            xs.into_iter()
                .map(|x| self.settle(x, defs, values))
                .collect::<Result<Vec<_>, _>>()
        };
        Ok(match p {
            Plan::All(xs) => Plan::All(all(xs)?),
            Plan::Any(xs) => Plan::Any(all(xs)?),
            p @ (Plan::Leaf(_) | Plan::Linked(_)) => p,
            Plan::Unsettled(x) => {
                let (d, on) = defs
                    .iter()
                    .find(|(d, _)| name(&d.code) == x.field)
                    .ok_or_else(|| {
                        let r = Reason::new("list.not_filterable");
                        KernelError::Invalid(r.with("field", x.field.as_str()))
                    })?;
                let own = Own {
                    values,
                    code: d.code.clone(),
                    readers: on.clone(),
                };
                Plan::Leaf(check_own(&x, &d.ty, own, &self.limits.filter)?)
            }
        })
    }

    /// The rows among `ids` that `p` views.
    /// It asks the engine as `p`, without the support rule of `residual_as`: `read_by` names no support role.
    async fn seen_as(
        &self,
        s: &Session,
        ctx: &RequestCtx,
        t: &Table,
        p: &PrincipalInfo,
        ids: &[Uuid],
    ) -> Result<BTreeSet<Uuid>, KernelError> {
        let r = self.view_as(s, ctx, t, p)?;
        if r == Residual::Never {
            return Ok(BTreeSet::new());
        }
        let rows =
            s.tx.query(&query::ids_matching(t, ctx.tenant, ids, &r)?)
                .await?;
        Ok(rows.iter().map(|row| row.get::<_, Uuid>(0)).collect())
    }

    /// The stored values of the records `ids`: by record, the row's id and every code, archived ones included.
    pub(crate) async fn stored(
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

    /// For each of `ids`, the names (`x.<code>`) of the tenant's fields the caller reads there.
    pub(crate) async fn tenant_fields_read(
        &self,
        s: &Session,
        ctx: &RequestCtx,
        t: &Table,
        ids: &[Uuid],
    ) -> Result<BTreeMap<Uuid, BTreeSet<String>>, KernelError> {
        let defs = self.tenant_defs(s, ctx, t).await?;
        let readers = self.readers(s, ctx, t, &defs, ids).await?;
        let mut out: BTreeMap<Uuid, BTreeSet<String>> = BTreeMap::new();
        for (d, seen) in defs.iter().zip(readers) {
            for id in seen {
                out.entry(id).or_default().insert(name(&d.code));
            }
        }
        Ok(out)
    }

    /// Checks what a write sends for record `id`, on the row as it is stored: every refusal at once. A code that is
    /// unknown, archived or hidden from the writer has one answer. A create a person makes ([`asked`]) must have a value
    /// for each required field that person reads there.
    pub(crate) async fn check_tenant_fields(
        &self,
        s: &Session,
        ctx: &RequestCtx,
        t: &Table,
        id: Uuid,
        sent: &Sent,
        create: bool,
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
        let person = ctx.cause == Cause::User;
        let rules = self.agency_rules(s, ctx, t).await?;
        let mut emptied = BTreeSet::new();
        let mut bad: Vec<Reason> = vec![];
        let mut refused = BTreeSet::new();
        let mut told = Record::new();
        for (code, j) in &sent.vals {
            let field = name(code);
            let Some(d) = seen.get(code.as_str()) else {
                bad.push(invalid("field.unknown", &field));
                continue;
            };
            let v = match d.checked(j) {
                Ok(v) => v,
                Err(r) => {
                    refused.insert(code.as_str());
                    bad.push(r);
                    continue;
                }
            };
            if v.is_null() {
                if d.required && person && !create {
                    if !rules.is_some_and(|j| j.fields.may_hide(&field)) {
                        bad.push(invalid("field.null_not_allowed", &field));
                        continue;
                    }
                    emptied.insert(field.clone());
                }
                if vals.remove(code).is_some() {
                    told.insert(field, Value::Text(CLEARED.into()));
                }
                continue;
            }
            let old = vals.get(code);
            if let Some(list) = d.list {
                // A choice kept from before stays valid after it is archived, as a pack's own does (ADR 035).
                let held = old.map(choices).unwrap_or_default();
                let new: Vec<Uuid> = choices(&v).difference(&held).copied().collect();
                if !self.chosen_from(s, ctx, list, &new).await? {
                    refused.insert(code.as_str());
                    bad.push(invalid("field.ref_not_found", &field));
                    continue;
                }
            }
            if old != Some(&v) {
                vals.insert(code.clone(), v);
                told.insert(field, Value::Text(SET.into()));
            }
        }
        if sent.asked {
            let missing = seen
                .iter()
                .filter(|(c, d)| d.required && !vals.contains_key(**c) && !refused.contains(*c))
                .filter(|(c, _)| !sent.hidden.contains(**c));
            bad.extend(missing.map(|(c, _)| invalid("field.missing", &name(c))));
        }
        let max = self.limits.tenant_fields.bytes;
        if J::Object(vals.clone()).to_string().len() > max as usize {
            bad.push(Reason::new("tenant_field.values_too_large").with("max", max));
        }
        let sent = sent.vals.keys().map(|c| name(c)).collect();
        let by_person = answered(seen.into_values());
        Ok((
            Checked {
                row,
                vals,
                sent,
                emptied,
                told,
                by_person,
            },
            bad,
        ))
    }

    /// Is each of `ids` a live value of the option list `list` that the writer sees?
    pub(crate) async fn chosen_from(
        &self,
        s: &Session,
        ctx: &RequestCtx,
        list: Uuid,
        ids: &[Uuid],
    ) -> Result<bool, KernelError> {
        let values = self.catalog.list_values()?;
        let mut conds = vec![holds(values.to, list.to_string())];
        let vt = self.exposed(values.table)?;
        if let Some(lc) = &vt.lifecycle
            && let Some(c) = vt.column(&lc.field)
        {
            conds.push(holds(c.name, lc.initial.clone()));
        }
        self.all_fit(s, ctx, values.table, ids, &conds).await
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
        if c.told.is_empty() {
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
