//! The fields an agency added (ADR 038), as its own form rules read, ask, lock and hide them (ADR 033 decisions 15 and
//! 17). Beside a record's columns each one is `x.<code>`, a choice by its option's code; the engine tells no difference.
use std::collections::{BTreeMap, BTreeSet};

use kernel_api::{Record, RequestCtx, Value};
use manifest::form_rules::FormRules;
use manifest::form_rules_agency::{AgencyField, AgencyFields};
use serde_json::{Map, Value as J};
use uuid::Uuid;

use crate::agency_rules::KEY;
use crate::catalog::Table;
use crate::records::text_of;
use crate::tenant_fields::{Checked, Def, PREFIX, Sent, name, opened};
use crate::{Kernel, KernelError, Session, db, query};

/// The active definitions a set of rules may name, read in the write's own transaction.
#[derive(Default, PartialEq)]
pub(crate) struct OwnFields {
    /// By table.
    defs: BTreeMap<&'static str, Vec<Def>>,
    /// The code of each value of their option lists.
    codes: BTreeMap<Uuid, String>,
    /// As the checks of a rule see them, by entity.
    pub(crate) seen: AgencyFields,
}

/// What a write sends of these fields.
pub(crate) enum OwnWrite<'a> {
    Create(Option<&'a mut Sent>),
    Row(Uuid, &'a mut Option<Checked>),
}

pub(crate) fn is_own(field: &str) -> bool {
    code_of(field).is_some()
}

fn code_of(field: &str) -> Option<&str> {
    field.strip_prefix(PREFIX)?.strip_prefix('.')
}

/// May a rule of `set` name such a field? Most sets do not, and their writes read no definition.
fn may_name(set: &J) -> bool {
    match set {
        J::String(s) => {
            let mut s = s.clone();
            s.retain(|c| !c.is_whitespace());
            s.contains(&format!("{PREFIX}."))
        }
        J::Array(l) => l.iter().any(may_name),
        J::Object(o) => o.values().any(may_name),
        _ => false,
    }
}

impl OwnFields {
    /// Those of `entity` that their definition asks for.
    pub(crate) fn asked(&self, table: &str) -> BTreeSet<String> {
        let defs = self.defs.get(table).into_iter().flatten();
        let asked = defs.filter(|d| d.required);
        asked.map(|d| name(&d.code)).collect()
    }

    /// Each of `defs` on a record that holds `vals`, null without a value.
    fn row(&self, defs: &[Def], vals: &Map<String, J>) -> Record {
        let each = defs.iter().map(|d| {
            let j = vals.get(&d.code).unwrap_or(&J::Null);
            (name(&d.code), self.value(d, j))
        });
        each.collect()
    }

    fn value(&self, d: &Def, j: &J) -> Value {
        // A stored value outside bounds set since still reads as what it is (ADR 038 decision 1); a sent one is
        // refused by its own check.
        let j = d.checked(j).unwrap_or_else(|_| j.clone());
        let code = |x: &J| {
            let id = x.as_str().and_then(|s| Uuid::parse_str(s).ok());
            let code = id.and_then(|id| self.codes.get(&id).cloned());
            code.unwrap_or_else(|| x.as_str().unwrap_or_default().to_string())
        };
        match (d.ty.as_str(), &j) {
            (_, J::Null) => Value::Null,
            ("choice", x) => Value::Text(code(x)),
            ("choices", J::Array(l)) => Value::Json(l.iter().map(code).collect()),
            _ => d.typed(&j).unwrap_or(Value::Json(j)),
        }
    }
}

impl Kernel {
    /// The fields the rules of `set` may name; none when it names none.
    pub(crate) async fn own_fields(
        &self,
        s: &Session,
        ctx: &RequestCtx,
        set: &J,
    ) -> Result<OwnFields, KernelError> {
        let mut out = OwnFields::default();
        if !may_name(set) {
            return Ok(out);
        }
        let mut lists = BTreeSet::new();
        for t in self.catalog.tables().filter(|t| t.agency_rules.is_some()) {
            let defs = self.tenant_defs(s, ctx, t).await?;
            lists.extend(defs.iter().filter_map(|d| d.list));
            out.defs.insert(t.name, defs);
        }
        let mut of: BTreeMap<Uuid, Vec<String>> = BTreeMap::new();
        if !lists.is_empty() {
            let from = self.catalog.list_values()?;
            let t = self.exposed(from.table)?;
            // Archived ones too: a record may hold one, and a rule may name it.
            let lists: Vec<Uuid> = lists.into_iter().collect();
            let q = query::select_where_in(t, ctx.tenant, from.to, &lists)?;
            for row in &s.tx.query(&q).await? {
                let r = db::decode(t, row)?;
                if let (Some(Value::Uuid(id)), Some(Value::Uuid(list)), Some(code)) =
                    (r.get(t.id_column), r.get(from.to), text_of(&r, "code"))
                {
                    out.codes.insert(*id, code.clone());
                    of.entry(*list).or_default().push(code);
                }
            }
        }
        for (table, defs) in &out.defs {
            let Some(entity) = self.catalog.table(table).and_then(opened) else {
                continue;
            };
            let fields = defs.iter().map(|d| {
                let mut options = d.list.and_then(|l| of.get(&l).cloned()).unwrap_or_default();
                options.sort();
                AgencyField {
                    code: d.code.clone(),
                    ty: d.ty.clone(),
                    options,
                    read_by: d.read_by.iter().cloned().collect(),
                    by_person: d.by_person,
                }
            });
            out.seen.insert(entity.to_string(), fields.collect());
        }
        Ok(out)
    }

    /// The fields a change of the agency's settings may name in its rules.
    pub(crate) async fn own_fields_of(
        &self,
        s: &Session,
        ctx: &RequestCtx,
        changes: &BTreeMap<String, Option<J>>,
    ) -> Result<OwnFields, KernelError> {
        match changes.get(KEY.0) {
            Some(Some(set)) => self.own_fields(s, ctx, set).await,
            _ => Ok(OwnFields::default()),
        }
    }

    /// Those the writer reads on the row `id`; of a new row, those one of their roles may read somewhere.
    pub(crate) async fn own_read(
        &self,
        s: &Session,
        ctx: &RequestCtx,
        t: &Table,
        id: Option<Uuid>,
    ) -> Result<BTreeSet<String>, KernelError> {
        let defs = match id {
            None => self.tenant_defs_offered(s, ctx, t).await?,
            Some(id) => {
                let defs = self.tenant_defs(s, ctx, t).await?;
                let readers = self.readers(s, ctx, t, &defs, &[id]).await?;
                let read = defs.into_iter().zip(readers);
                read.filter(|(_, r)| r.contains(&id))
                    .map(|(d, _)| d)
                    .collect()
            }
        };
        Ok(defs.iter().map(|d| name(&d.code)).collect())
    }

    /// [`Kernel::fill_and_rule`], with the fields the agency added where one of its rules names them. What a rule clears
    /// of them leaves the write with the rest.
    #[allow(clippy::too_many_arguments)]
    pub(crate) async fn rule_write(
        &self,
        s: &Session,
        ctx: &RequestCtx,
        (t, rules): (&Table, &FormRules),
        cur: Option<&Record>,
        given: &Record,
        fields: &mut Record,
        x: OwnWrite<'_>,
    ) -> Result<Option<KernelError>, KernelError> {
        let own = s.agency_rules.get().filter(|_| rules.names_own());
        let defs = own.and_then(|r| Some((&r.own, r.own.defs.get(t.name)?)));
        let Some((own, defs)) = defs else {
            let ruled = self.fill_and_rule(s, ctx, (t, rules), cur, given, fields);
            return Ok(ruled.await?.refused);
        };
        let (mut before, mut given) = (Record::new(), given.clone());
        let mut stored = (None, Map::new());
        let mut sent: Record;
        match &x {
            OwnWrite::Create(x) => {
                let none = Map::new();
                let vals = x.as_ref().map_or(&none, |x| &x.vals);
                sent = own.row(defs, vals);
                let theirs = sent
                    .iter()
                    .filter(|(f, _)| code_of(f).is_some_and(|c| vals.contains_key(c)));
                given.extend(theirs.map(|(f, v)| (f.clone(), v.clone())));
            }
            OwnWrite::Row(id, x) => {
                let row = self.stored(s, ctx, t, &[*id]).await?.remove(id);
                stored = row.map_or((None, Map::new()), |(r, v)| (Some(r), v));
                before = own.row(defs, &stored.1);
                sent = x.as_ref().map_or(Record::new(), |x| own.row(defs, &x.vals));
                sent.retain(|f, _| x.as_ref().is_some_and(|x| x.sent.contains(f)));
                given.extend(sent.clone());
            }
        }
        fields.extend(sent.clone());
        let cur = cur.map(|c| {
            let mut c = c.clone();
            c.extend(before.clone());
            c
        });
        let ruled = self
            .fill_and_rule(s, ctx, (t, rules), cur.as_ref(), &given, fields)
            .await?;
        let filled = |r: &Record, f: &str| r.get(f).is_some_and(|v| *v != Value::Null);
        let cleared: Vec<String> = fields
            .extract_if(.., |f, _| is_own(f))
            .filter(|(f, v)| {
                let had = if sent.contains_key(f) { &sent } else { &before };
                *v == Value::Null && filled(had, f)
            })
            .map(|(f, _)| f)
            .collect();
        match x {
            OwnWrite::Create(Some(x)) => {
                let codes = |l: &[String]| -> Vec<String> {
                    l.iter()
                        .filter_map(|f| code_of(f))
                        .map(String::from)
                        .collect()
                };
                x.vals
                    .extend(codes(&cleared).into_iter().map(|c| (c, J::Null)));
                x.hidden = codes(&ruled.hidden).into_iter().collect();
            }
            OwnWrite::Row(_, x) => {
                if let Some(x) = x.as_mut() {
                    x.emptied.retain(|f| !ruled.hidden.contains(f));
                }
                if cleared.is_empty() {
                    return Ok(ruled.refused);
                }
                let x = x.get_or_insert_with(|| Checked::of(stored.0, stored.1, defs));
                for f in &cleared {
                    x.clear(f, filled(&before, f));
                }
            }
            _ => {}
        }
        Ok(ruled.refused)
    }
}
