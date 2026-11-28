//! Independent oracle (AGENTS rule 4): evaluates each definition row by row with the CEL interpreter the app
//! uses for derived status, over raw rows read by the database owner, with its own exclusion, zone and bucket
//! code. It shares no SQL with the compiler, so a compiler bug that hits both targets still shows here.
use std::collections::{BTreeMap, BTreeSet, HashMap};

use cel_interpreter::{Context, Program, Value as Cel};
use chrono::{DateTime, Datelike, NaiveDate};
use chrono_tz::Tz;
use uuid::Uuid;

use crate::catalogue::{Catalogue, Metric};
use crate::model::{Grain, Measure};

#[derive(Debug, Clone, PartialEq)]
pub enum V {
    Null,
    Str(String),
    Int(i64),
    Bool(bool),
}

pub type Row = BTreeMap<String, V>;

/// One tenant's raw data, keyed by table.
#[derive(Debug, Default, Clone)]
pub struct TenantData {
    pub tables: BTreeMap<String, Vec<Row>>,
    pub zone: Option<String>,
    /// (ancestor, descendant)
    pub closure: Vec<(Uuid, Uuid)>,
}

/// (bucket, per key, dimension) -> (value, numerator, denominator)
pub type Out =
    BTreeMap<(Option<NaiveDate>, Option<String>, Option<String>), (i64, Option<i64>, Option<i64>)>;

fn cel(v: &V) -> Cel {
    match v {
        V::Null => Cel::Null,
        V::Str(s) => s.clone().into(),
        V::Int(i) => Cel::Int(*i),
        V::Bool(b) => Cel::Bool(*b),
    }
}

fn row_map(r: &Row) -> Cel {
    let m: HashMap<String, Cel> = r.iter().map(|(k, v)| (k.clone(), cel(v))).collect();
    m.into()
}

fn bucket(ts: i64, zone: &Tz, g: Grain) -> Option<NaiveDate> {
    let local = DateTime::from_timestamp(ts, 0)?
        .with_timezone(zone)
        .date_naive();
    Some(match g {
        Grain::Day => local,
        Grain::Week => local - chrono::Days::new(local.weekday().num_days_from_monday() as u64),
        Grain::Month => local.with_day(1)?,
        Grain::Total => return None,
    })
}

pub struct Oracle<'a> {
    pub cat: &'a Catalogue,
    pub data: &'a TenantData,
    synthetic: BTreeSet<String>,
    /// Party columns per table, derived on their own (not from the compiler's `party_fields`): the blueprint's
    /// access attributes typed `User`, and the row's own id on the party table.
    party_cols: BTreeMap<String, Vec<String>>,
}

/// Party columns of every table the catalogue reads, from the kernel's access maps.
pub fn party_columns(cat: &Catalogue) -> BTreeMap<String, Vec<String>> {
    let mut out = BTreeMap::new();
    for e in cat.entities.values() {
        let mut cols: Vec<String> = cat
            .kernel
            .table(&e.table)
            .and_then(|t| t.access.as_ref())
            .map(|a| {
                a.attrs
                    .values()
                    .filter(|x| x.ent_type == Some("User"))
                    .map(|x| x.column.to_string())
                    .collect()
            })
            .unwrap_or_default();
        if e.table == cat.synthetic.table {
            cols.push("id".into());
        }
        out.insert(e.table.clone(), cols);
    }
    out
}

impl<'a> Oracle<'a> {
    pub fn new(cat: &'a Catalogue, data: &'a TenantData) -> Self {
        let syn = &cat.synthetic;
        let synthetic = data.tables[&syn.table]
            .iter()
            .filter(|r| r.get(&syn.flag) == Some(&V::Bool(true)))
            .filter_map(|r| match r.get("id") {
                Some(V::Str(s)) => Some(s.clone()),
                _ => None,
            })
            .collect();
        Oracle {
            cat,
            data,
            synthetic,
            party_cols: party_columns(cat),
        }
    }

    fn is_synthetic(&self, entity: &str, r: &Row) -> bool {
        self.party_cols[&self.cat.entity(entity).table]
            .iter()
            .any(|f| matches!(r.get(f), Some(V::Str(s)) if self.synthetic.contains(s)))
    }

    fn rows(&self, entity: &str) -> &[Row] {
        &self.data.tables[&self.cat.entity(entity).table]
    }

    /// Sites visible to org units `units` (closure, self links included). `None` = whole tenant.
    pub fn sites(&self, units: Option<&[Uuid]>) -> Option<BTreeSet<String>> {
        units.map(|u| {
            self.data
                .closure
                .iter()
                .filter(|(a, _)| u.contains(a))
                .map(|(_, d)| d.to_string())
                .collect()
        })
    }

    pub fn eval(
        &self,
        m: &Metric,
        grain: Grain,
        dim: Option<&str>,
        units: Option<&[Uuid]>,
        utc_buckets: bool,
    ) -> Out {
        let def = &m.def;
        let ent = self.cat.entity(&m.entity);
        let zone: Tz = if utc_buckets {
            Tz::UTC
        } else {
            self.data
                .zone
                .clone()
                .unwrap_or(self.cat.zone_default.clone())
                .parse()
                .expect("zone")
        };
        let sites = self.sites(units);
        let compile = |s: &str| Program::compile(s).expect("cel compiles");
        let filter = compile(&def.population.filter);
        let numerator = match &def.measure {
            Measure::Ratio { numerator } => Some(compile(numerator)),
            _ => None,
        };
        let value_prog = match &def.measure {
            Measure::Distinct { field } => Some(compile(field)),
            Measure::Sum { expr, .. } => Some(compile(expr)),
            _ => None,
        };
        let per = def.per.as_deref().map(compile);
        let time = def.time.as_ref().map(|t| compile(&t.field));
        // Index refs and relations by id / fk.
        let mut ref_rows: BTreeMap<String, HashMap<String, &Row>> = BTreeMap::new();
        for (name, rd) in &ent.refs {
            let idx = self
                .rows(&rd.entity)
                .iter()
                .filter_map(|r| match r.get("id") {
                    Some(V::Str(s)) => Some((s.clone(), r)),
                    _ => None,
                })
                .collect();
            ref_rows.insert(name.clone(), idx);
        }
        let mut rel_rows: BTreeMap<String, HashMap<String, Vec<&Row>>> = BTreeMap::new();
        for (name, rd) in &ent.relations {
            let mut idx: HashMap<String, Vec<&Row>> = HashMap::new();
            for r in self.rows(&rd.entity) {
                if !def.exclusions.include_synthetic && self.is_synthetic(&rd.entity, r) {
                    continue;
                }
                if let Some(V::Str(fk)) = r.get(&rd.fk) {
                    idx.entry(fk.clone()).or_default().push(r);
                }
            }
            rel_rows.insert(name.clone(), idx);
        }

        let mut groups: BTreeMap<_, (i64, i64, i64, BTreeSet<String>)> = BTreeMap::new();
        'rows: for r in self.rows(&m.entity) {
            let mut ctx = Context::default();
            for (k, v) in r {
                ctx.add_variable_from_value(k.clone(), cel(v));
            }
            if !def.exclusions.include_synthetic && self.is_synthetic(&m.entity, r) {
                continue;
            }
            for (name, rd) in &ent.refs {
                let Some(V::Str(id)) = r.get(&rd.field) else {
                    continue;
                };
                let Some(target) = ref_rows[name].get(id) else {
                    continue 'rows; // inner join
                };
                if !def.exclusions.include_synthetic && self.is_synthetic(&rd.entity, target) {
                    continue 'rows;
                }
                ctx.add_variable_from_value(name.clone(), row_map(target));
            }
            let id = match r.get("id") {
                Some(V::Str(s)) => s.clone(),
                _ => String::new(),
            };
            for name in ent.relations.keys() {
                let list: Vec<Cel> = rel_rows[name]
                    .get(&id)
                    .map(|v| v.iter().map(|x| row_map(x)).collect())
                    .unwrap_or_default();
                ctx.add_variable_from_value(name.clone(), list);
            }
            if let Some(lf) = &ent.lifecycle_field
                && let Some(V::Str(s)) = r.get(lf)
                && def.exclusions.states.contains(s)
            {
                continue;
            }
            if let Some(s) = &sites {
                match r.get(&m.scope_column) {
                    Some(V::Str(x)) if s.contains(x) => {}
                    _ => continue,
                }
            }
            if filter.execute(&ctx).expect("filter runs") != Cel::Bool(true) {
                continue;
            }
            let b = match &time {
                Some(p) => match p.execute(&ctx).expect("time runs") {
                    Cel::Int(ts) => bucket(ts, &zone, grain),
                    other => panic!("time basis gave {other:?}"),
                },
                None => None,
            };
            let pk = per
                .as_ref()
                .map(|p| match p.execute(&ctx).expect("per runs") {
                    Cel::String(s) => s.to_string(),
                    other => panic!("per gave {other:?}"),
                });
            let dk = dim.map(|d| match r.get(d) {
                Some(V::Str(s)) => s.clone(),
                other => panic!("dimension {d} gave {other:?}"),
            });
            let e = groups.entry((b, pk, dk)).or_default();
            e.0 += 1;
            if let Some(n) = &numerator
                && n.execute(&ctx).expect("numerator runs") == Cel::Bool(true)
            {
                e.1 += 1;
            }
            match (&def.measure, &value_prog) {
                (Measure::Sum { .. }, Some(p)) => match p.execute(&ctx).expect("sum runs") {
                    Cel::Int(i) => e.2 += i,
                    other => panic!("sum gave {other:?}"),
                },
                (Measure::Distinct { .. }, Some(p)) => match p.execute(&ctx).expect("key runs") {
                    Cel::String(s) => {
                        e.3.insert(s.to_string());
                    }
                    other => panic!("distinct key gave {other:?}"),
                },
                _ => {}
            }
        }
        groups
            .into_iter()
            .map(|(k, (n, num, sum, set))| {
                let v = match def.measure {
                    Measure::Count | Measure::Ratio { .. } => (n, None, None),
                    Measure::Distinct { .. } => (set.len() as i64, None, None),
                    Measure::Sum { .. } => (sum, None, None),
                };
                let v = if matches!(def.measure, Measure::Ratio { .. }) {
                    (n, Some(num), Some(n))
                } else {
                    v
                };
                (k, v)
            })
            .collect()
    }
}
