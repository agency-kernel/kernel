//! Loads the entity view and the metric definitions, resolves them against the pack (blueprints through the
//! kernel catalog, the config registry, the access maps) and refuses anything it cannot check. Each refusal has
//! a stable code (ADR 024).
use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;

use kernel::Catalog;
use kernel::access::AccessEngine;
use kernel::catalog::{AccessMap, AttrKind, SqlType};
use manifest::Manifest;

use crate::ir::{self, Pred, Val};
use crate::model::*;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Refusal {
    pub code: &'static str,
    pub detail: String,
}

impl std::fmt::Display for Refusal {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{} ({})", self.code, self.detail)
    }
}

pub fn refuse(code: &'static str, detail: impl Into<String>) -> Refusal {
    Refusal {
        code,
        detail: detail.into(),
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Ty {
    Uuid,
    Text,
    Int,
    Bool,
    Ts,
    Other,
}

#[derive(Debug, Clone)]
pub struct Col {
    pub ty: Ty,
    pub nullable: bool,
    /// Closed list of ids for a text column (lifecycle states, declared lists). Literals must come from it.
    pub closed: Option<Vec<String>>,
}

#[derive(Debug, Clone)]
pub struct Entity {
    pub name: String,
    pub table: String,
    pub columns: BTreeMap<String, Col>,
    pub lifecycle_field: Option<String>,
    pub party_fields: Vec<String>,
    pub refs: BTreeMap<String, RefDecl>,
    pub relations: BTreeMap<String, RelationDecl>,
}

/// A validated metric with its filters parsed into the IR both engines are compiled from.
#[derive(Debug, Clone)]
pub struct Metric {
    pub def: MetricDef,
    pub fingerprint: String,
    pub entity: String,
    pub filter: Pred,
    pub numerator: Option<Pred>,
    /// Distinct key or sum expression.
    pub measure_val: Option<Val>,
    pub per: Option<Val>,
    pub time: Option<Val>,
    /// Column of the population that the policy entity's hierarchy attribute names (`site_id`).
    pub scope_column: String,
    pub policy_map: AccessMap,
    /// Policy-table column -> population column. The identity when the policy entity is the population's own
    /// table; otherwise exactly the declared `access.attrs` (an attribute left out is untranslatable).
    pub attr_cols: BTreeMap<String, String>,
}

impl Metric {
    pub fn view_name(&self) -> String {
        format!("m_{}_v{}", self.def.id, self.def.version)
    }
    pub fn facts_name(&self) -> String {
        format!("f_{}_v{}", self.def.id, self.def.version)
    }
}

pub struct Catalogue {
    pub entities: BTreeMap<String, Entity>,
    pub synthetic: SyntheticDecl,
    pub metrics: Vec<Metric>,
    /// `tenant.time_zone` after the pack overlay: the value used when a tenant sets none.
    pub zone_default: String,
    pub zone_key: &'static str,
    pub kernel: Catalog,
    /// The pack's Cedar policies: a fingerprint covers the `view` residual of each metric's roles.
    pub access: AccessEngine,
    /// The pack is the shipped one, whose policies never change within a process (see `fingerprint::access_read`).
    pub shipped: bool,
}

fn ty(t: SqlType) -> Ty {
    match t {
        SqlType::Uuid => Ty::Uuid,
        SqlType::Text => Ty::Text,
        SqlType::Int8 => Ty::Int,
        SqlType::Bool => Ty::Bool,
        SqlType::Timestamptz => Ty::Ts,
        // A decimal is no measure yet (`Ty::Int` counts only): refused wherever a typed value is needed.
        SqlType::Date | SqlType::Jsonb | SqlType::Numeric(_) => Ty::Other,
    }
}

/// The pack's policies, validated. The shipped pack's are validated once per process: that is most of a load, and the
/// refusal tests load it over a thousand times.
fn access_engine(m: &Manifest) -> Result<AccessEngine, kernel::KernelError> {
    static SHIPPED: std::sync::OnceLock<AccessEngine> = std::sync::OnceLock::new();
    if !std::ptr::eq(m, manifest::tutoring()) {
        return AccessEngine::from_manifest(m);
    }
    if let Some(e) = SHIPPED.get() {
        return Ok(e.clone());
    }
    let e = AccessEngine::from_manifest(m)?;
    Ok(SHIPPED.get_or_init(|| e).clone())
}

pub const ZONE_KEY: &str = "tenant.time_zone";
/// Bumped whenever the compiler's output for an unchanged definition changes. Part of every fingerprint.
pub const COMPILER_VERSION: &str = "s8-2";

/// Identifiers that reach generated SQL unquoted (tables, columns, refs, relations, iteration variables).
pub fn is_ident(s: &str) -> bool {
    let mut c = s.chars();
    matches!(c.next(), Some(x) if x.is_ascii_lowercase() || x == '_')
        && s.len() <= 63
        && c.all(|x| x.is_ascii_lowercase() || x.is_ascii_digit() || x == '_')
}

/// Dotted ids (owner, label key, unit, role): `^[a-z0-9_.]+$`.
pub fn is_dotted(s: &str) -> bool {
    !s.is_empty()
        && s.chars()
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '_' || c == '.')
}

fn ident(s: &str) -> Result<(), Refusal> {
    if is_ident(s) {
        Ok(())
    } else {
        Err(refuse("metric.bad_name", s.escape_debug().to_string()))
    }
}

impl Catalogue {
    /// The spike's catalogue: `catalogue/` next to this crate, over the tutoring pack.
    /// `allow_new`: a definition missing from the lock is accepted (the emitter adds it); tests pass `false`.
    pub fn load_default(allow_new: bool) -> Result<Self, Refusal> {
        let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("catalogue");
        let entities = std::fs::read_to_string(dir.join("entities.yaml"))
            .map_err(|e| refuse("metric.io", e.to_string()))?;
        let mut defs = Vec::new();
        let mut files: Vec<_> = std::fs::read_dir(dir.join("metrics"))
            .map_err(|e| refuse("metric.io", e.to_string()))?
            .filter_map(|e| e.ok().map(|e| e.path()))
            .filter(|p| p.extension().is_some_and(|x| x == "yaml"))
            .collect();
        files.sort();
        for f in files {
            defs.push(std::fs::read_to_string(&f).map_err(|e| refuse("metric.io", e.to_string()))?);
        }
        let lock = std::fs::read_to_string(dir.join("metrics.lock")).unwrap_or_default();
        Self::load(manifest::tutoring(), &entities, &defs, &lock, allow_new)
    }

    pub fn load(
        m: &Manifest,
        entities: &str,
        defs: &[String],
        lock: &str,
        allow_new: bool,
    ) -> Result<Self, Refusal> {
        let ef: EntitiesFile = serde_yaml_ng::from_str(entities)
            .map_err(|e| refuse("metric.bad_yaml", e.to_string()))?;
        let kernel = Catalog::from_manifest(m);
        let mut ents = BTreeMap::new();
        for (name, d) in &ef.entities {
            ident(name)?;
            ident(&d.table)?;
            for (r, x) in &d.refs {
                ident(r)?;
                ident(&x.field)?;
            }
            for (r, x) in &d.relations {
                ident(r)?;
                ident(&x.fk)?;
            }
            for f in d.party_fields.iter().chain(d.closed.keys()) {
                ident(f)?;
            }
            if let Some(l) = &d.local {
                for c in &l.columns {
                    ident(&c.name)?;
                }
            }
            ents.insert(name.clone(), resolve_entity(m, &kernel, name, d)?);
        }
        ident(&ef.synthetic.table)?;
        ident(&ef.synthetic.flag)?;
        // Refs and relations must name declared entities and existing uuid fields.
        for e in ents.values() {
            for (r, d) in &e.refs {
                let t = ents
                    .get(&d.entity)
                    .ok_or_else(|| refuse("metric.unknown_entity", format!("{}.{r}", e.name)))?;
                uuid_col(e, &d.field)?;
                uuid_col(t, "id")?;
                // Refs are inner-joined (and carry the synthetic exclusion): a NULL ref would drop the row.
                if e.columns[&d.field].nullable {
                    return Err(refuse("metric.nullable_ref", format!("{}.{r}", e.name)));
                }
            }
            for (r, d) in &e.relations {
                let t = ents
                    .get(&d.entity)
                    .ok_or_else(|| refuse("metric.unknown_entity", format!("{}.{r}", e.name)))?;
                uuid_col(t, &d.fk)?;
            }
            for f in &e.party_fields {
                uuid_col(e, f)?;
            }
        }
        let syn = ents
            .values()
            .find(|e| e.table == ef.synthetic.table)
            .ok_or_else(|| refuse("metric.unknown_entity", ef.synthetic.table.clone()))?;
        match syn.columns.get(&ef.synthetic.flag) {
            Some(c) if c.ty == Ty::Bool && !c.nullable => {}
            _ => {
                return Err(refuse(
                    "metric.bad_synthetic_flag",
                    ef.synthetic.flag.clone(),
                ));
            }
        }
        let key = m
            .key(ZONE_KEY)
            .ok_or_else(|| refuse("config.undeclared_key", ZONE_KEY))?;
        let zone_default = m
            .pack_config
            .get(ZONE_KEY)
            .unwrap_or(&key.default)
            .as_str()
            .ok_or_else(|| refuse("metric.bad_zone_default", ZONE_KEY))?
            .to_string();
        zone_default
            .parse::<chrono_tz::Tz>()
            .map_err(|_| refuse("metric.bad_zone_default", zone_default.clone()))?;

        let mut cat = Catalogue {
            entities: ents,
            synthetic: ef.synthetic,
            metrics: Vec::new(),
            zone_default,
            zone_key: ZONE_KEY,
            kernel,
            shipped: std::ptr::eq(m, manifest::tutoring()),
            access: access_engine(m)
                .map_err(|e| refuse("metric.bad_policies", format!("{e:?}")))?,
        };
        let lock = crate::fingerprint::parse_lock(lock)?;
        crate::fingerprint::check_scheme(&lock)?;
        let locked = lock.entries;
        let mut seen = BTreeSet::new();
        for src in defs {
            let def: MetricDef = serde_yaml_ng::from_str(src)
                .map_err(|e| refuse("metric.bad_yaml", e.to_string()))?;
            if !seen.insert((def.id.clone(), def.version)) {
                return Err(refuse(
                    "metric.duplicate",
                    format!("{} v{}", def.id, def.version),
                ));
            }
            let metric = cat.validate(def)?;
            match locked.get(&(metric.def.id.clone(), metric.def.version)) {
                Some(fp) if *fp != metric.fingerprint => {
                    return Err(refuse(
                        "metric.changed_without_version",
                        format!("{} v{}", metric.def.id, metric.def.version),
                    ));
                }
                None if !allow_new => {
                    return Err(refuse(
                        "metric.not_in_lock",
                        format!("{} v{}", metric.def.id, metric.def.version),
                    ));
                }
                _ => {}
            }
            cat.metrics.push(metric);
        }
        // A locked version may not disappear: definitions are retired explicitly, never rewritten in place.
        for (id, v) in locked.keys() {
            if !cat
                .metrics
                .iter()
                .any(|m| &m.def.id == id && m.def.version == *v)
            {
                return Err(refuse("metric.version_removed", format!("{id} v{v}")));
            }
        }
        Ok(cat)
    }

    pub fn entity(&self, name: &str) -> &Entity {
        &self.entities[name]
    }

    pub fn lock_text(&self) -> String {
        crate::fingerprint::lock_text(&self.metrics)
    }

    fn validate(&self, def: MetricDef) -> Result<Metric, Refusal> {
        let id_ok = |s: &str| {
            !s.is_empty()
                && s.chars()
                    .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '_')
        };
        if !id_ok(&def.id) || def.version == 0 {
            return Err(refuse("metric.bad_id", def.id.clone()));
        }
        if def.owner.is_empty() || !def.label.starts_with("metric.") {
            return Err(refuse("metric.missing_owner_or_label", def.id.clone()));
        }
        // No definition string reaches generated SQL unless it passed a strict grammar or is quoted (the
        // description is the only free text, and it is only ever emitted through `quote`).
        let mut names: Vec<&str> = vec![&def.owner, &def.label, &def.access.policy_entity];
        names.extend(def.access.roles.iter().map(String::as_str));
        if let Measure::Sum { unit, .. } = &def.measure {
            names.push(unit);
        }
        for n in names {
            let ok = if n == def.access.policy_entity {
                !n.is_empty() && n.chars().all(|c| c.is_ascii_alphanumeric() || c == '_')
            } else {
                is_dotted(n)
            };
            if !ok {
                return Err(refuse("metric.bad_name", n.escape_debug().to_string()));
            }
        }
        for (k, v) in &def.access.attrs {
            ident(k)?;
            ident(v)?;
        }
        let ent = self
            .entities
            .get(&def.population.entity)
            .ok_or_else(|| refuse("metric.unknown_entity", def.population.entity.clone()))?;
        let filter = ir::parse_pred(self, ent, &def.population.filter)?;
        let (numerator, measure_val) = match &def.measure {
            Measure::Count => (None, None),
            Measure::Distinct { field } => {
                let v = ir::parse_val(self, ent, field)?;
                if !matches!(ir::val_ty(&v), Ty::Uuid | Ty::Text) {
                    return Err(refuse("metric.bad_measure", field.clone()));
                }
                nonnull(&v, field)?;
                (None, Some(v))
            }
            Measure::Sum {
                expr,
                unit,
                display_scale,
            } => {
                let v = ir::parse_val(self, ent, expr)?;
                if ir::val_ty(&v) != Ty::Int || unit.is_empty() || *display_scale == 0 {
                    return Err(refuse("metric.bad_measure", expr.clone()));
                }
                nonnull(&v, expr)?;
                (None, Some(v))
            }
            Measure::Ratio { numerator } => (Some(ir::parse_pred(self, ent, numerator)?), None),
        };
        let per = match &def.per {
            Some(p) => {
                let v = ir::parse_val(self, ent, p)?;
                if ir::val_ty(&v) != Ty::Uuid {
                    return Err(refuse("metric.bad_per", p.clone()));
                }
                nonnull(&v, p)?;
                Some(v)
            }
            None => None,
        };
        let time = match &def.time {
            Some(t) => {
                let v = ir::parse_val(self, ent, &t.field)?;
                if ir::val_ty(&v) != Ty::Ts {
                    return Err(refuse("metric.bad_time_basis", t.field.clone()));
                }
                nonnull(&v, &t.field)?;
                Some(v)
            }
            None => None,
        };
        if def.grains.is_empty() {
            return Err(refuse("metric.no_grain", def.id.clone()));
        }
        // GR3: a metric cut by day, week or month declares its time basis and its day-boundary zone.
        if time.is_none() && def.grains.iter().any(|g| *g != Grain::Total) {
            return Err(refuse("metric.grain_without_time_basis", def.id.clone()));
        }
        for d in &def.dimensions {
            match ent.columns.get(d) {
                Some(c) if matches!(c.ty, Ty::Uuid | Ty::Text) && !c.nullable => {}
                _ => return Err(refuse("metric.bad_dimension", d.clone())),
            }
        }
        if !def.exclusions.states.is_empty() {
            let lf = ent
                .lifecycle_field
                .as_ref()
                .ok_or_else(|| refuse("metric.no_lifecycle", ent.name.clone()))?;
            let closed = ent.columns[lf].closed.clone().unwrap_or_default();
            for s in &def.exclusions.states {
                if !closed.contains(s) {
                    return Err(refuse("metric.unknown_state", s.clone()));
                }
            }
        }
        if def.exclusions.include_synthetic
            && def
                .exclusions
                .include_synthetic_reason
                .as_deref()
                .is_none_or(str::is_empty)
        {
            return Err(refuse("metric.synthetic_without_reason", def.id.clone()));
        }
        if def.access.roles.is_empty() {
            return Err(refuse("metric.no_access_rule", def.id.clone()));
        }
        let policy_map = self
            .kernel
            .tables()
            .filter_map(|t| t.access.as_ref())
            .find(|a| a.entity_type == def.access.policy_entity)
            .cloned()
            .ok_or_else(|| {
                refuse(
                    "metric.unknown_policy_entity",
                    def.access.policy_entity.clone(),
                )
            })?;
        // The residual is written over the policy table's columns. On the population's own table they are the
        // same columns; on another table only an explicit attribute map translates them (never a column-name
        // coincidence).
        let policy_table = self
            .kernel
            .tables()
            .find(|t| t.access.as_ref() == Some(&policy_map))
            .map(|t| t.name)
            .unwrap_or_default();
        let mut attr_cols = BTreeMap::new();
        if policy_table == ent.table && def.access.attrs.is_empty() {
            for a in policy_map.attrs.values() {
                attr_cols.insert(a.column.to_string(), a.column.to_string());
            }
        } else {
            if def.access.attrs.is_empty() {
                return Err(refuse(
                    "metric.policy_entity_mismatch",
                    format!("{} on {}", def.access.policy_entity, ent.table),
                ));
            }
            for (attr, col) in &def.access.attrs {
                let a = policy_map
                    .attrs
                    .get(attr.as_str())
                    .ok_or_else(|| refuse("metric.unknown_attr", attr.clone()))?;
                let want = match a.kind {
                    AttrKind::EntityUuid => Ty::Uuid,
                    AttrKind::String => Ty::Text,
                    AttrKind::Long => Ty::Int,
                    AttrKind::EpochSeconds => Ty::Ts,
                };
                match ent.columns.get(col) {
                    Some(c) if c.ty == want && !c.nullable => {}
                    _ => return Err(refuse("metric.bad_attr_map", format!("{attr}: {col}"))),
                }
                attr_cols.insert(a.column.to_string(), col.clone());
            }
        }
        // The BI scope is the policy entity's hierarchy attribute, on the population column it maps to.
        let scope_column = match policy_map.closures.as_slice() {
            [c] => match attr_cols.get(c.column) {
                Some(col)
                    if ent
                        .columns
                        .get(col)
                        .is_some_and(|x| x.ty == Ty::Uuid && !x.nullable) =>
                {
                    col.clone()
                }
                _ => {
                    return Err(refuse(
                        "metric.no_scope_column",
                        def.access.policy_entity.clone(),
                    ));
                }
            },
            _ => {
                return Err(refuse(
                    "metric.no_scope_column",
                    def.access.policy_entity.clone(),
                ));
            }
        };
        let mut metric = Metric {
            entity: ent.name.clone(),
            def,
            fingerprint: String::new(),
            filter,
            numerator,
            measure_val,
            per,
            time,
            scope_column,
            policy_map,
            attr_cols,
        };
        metric.fingerprint = self.fingerprint(&metric)?;
        Ok(metric)
    }

    /// The metric's fingerprint under the current scheme (`crate::fingerprint`).
    fn fingerprint(&self, m: &Metric) -> Result<String, Refusal> {
        crate::fingerprint::fingerprint(self, m, crate::fingerprint::SCHEME)
    }
}

fn uuid_col(e: &Entity, f: &str) -> Result<(), Refusal> {
    match e.columns.get(f) {
        Some(c) if c.ty == Ty::Uuid => Ok(()),
        _ => Err(refuse("metric.unknown_field", format!("{}.{f}", e.name))),
    }
}

fn resolve_entity(
    m: &Manifest,
    kernel: &Catalog,
    name: &str,
    d: &EntityDecl,
) -> Result<Entity, Refusal> {
    let mut columns = BTreeMap::new();
    let mut lifecycle_field = None;
    if let Some(local) = &d.local {
        if kernel.table(&d.table).is_some() {
            return Err(refuse("metric.local_shadows_blueprint", d.table.clone()));
        }
        for c in &local.columns {
            let t = match c.ty.as_str() {
                "uuid" => Ty::Uuid,
                "text" => Ty::Text,
                "int8" => Ty::Int,
                "bool" => Ty::Bool,
                "timestamptz" => Ty::Ts,
                other => return Err(refuse("metric.bad_type", other.to_string())),
            };
            let closed = (!c.allowed.is_empty()).then(|| c.allowed.clone());
            columns.insert(
                c.name.clone(),
                Col {
                    ty: t,
                    nullable: c.nullable,
                    closed,
                },
            );
        }
        let lf = &local.lifecycle.field;
        let col = columns
            .get_mut(lf)
            .ok_or_else(|| refuse("metric.unknown_field", lf.clone()))?;
        col.closed = Some(local.lifecycle.states.clone());
        lifecycle_field = Some(lf.clone());
    } else {
        let t = kernel
            .table(&d.table)
            .ok_or_else(|| refuse("metric.unknown_table", d.table.clone()))?;
        let bp = m.blueprint_for_table(&d.table);
        // The kernel's write counter (optimistic concurrency) is bookkeeping, never a number a metric reads: it is
        // not offered to definitions. (No fingerprint depends on it either way: a fingerprint covers only the
        // columns its metric reads, `crate::fingerprint`.)
        for c in t.columns.iter().filter(|c| c.name != manifest::VERSION) {
            columns.insert(
                c.name.to_string(),
                Col {
                    ty: ty(c.ty),
                    nullable: c.nullable,
                    closed: None,
                },
            );
        }
        if let Some(lc) = bp.and_then(|b| b.lifecycle.as_ref()) {
            if let Some(c) = columns.get_mut(&lc.field) {
                c.closed = Some(lc.states.iter().map(|s| s.id.clone()).collect());
            }
            lifecycle_field = Some(lc.field.clone());
        }
    }
    for (field, from) in &d.closed {
        let bp = m
            .blueprint(&from.participants_of)
            .or_else(|| {
                m.blueprints
                    .iter()
                    .find(|b| b.table.starts_with(&from.participants_of))
            })
            .ok_or_else(|| refuse("metric.unknown_entity", from.participants_of.clone()))?;
        if bp.participants.is_empty() {
            return Err(refuse(
                "metric.no_participants",
                from.participants_of.clone(),
            ));
        }
        let col = columns
            .get_mut(field)
            .ok_or_else(|| refuse("metric.unknown_field", field.clone()))?;
        col.closed = Some(bp.participants.keys().cloned().collect());
    }
    Ok(Entity {
        name: name.to_string(),
        table: d.table.clone(),
        columns,
        lifecycle_field,
        party_fields: d.party_fields.clone(),
        refs: d.refs.clone(),
        relations: d.relations.clone(),
    })
}

fn nonnull(v: &Val, src: &str) -> Result<(), Refusal> {
    match v {
        Val::F(f) if f.nullable => Err(refuse("metric.nullable_measure", src.to_string())),
        _ => Ok(()),
    }
}

/// Party references the blueprints declare (access attributes typed `User`) that an entity's `party_fields`
/// leave out, as `table.column`. Must be empty: the synthetic exclusion reads `party_fields`.
pub fn party_field_gaps(cat: &Catalogue) -> Vec<String> {
    let mut out = Vec::new();
    for e in cat.entities.values() {
        let Some(map) = cat.kernel.table(&e.table).and_then(|t| t.access.as_ref()) else {
            continue;
        };
        for a in map.attrs.values() {
            if a.ent_type == Some("User") && !e.party_fields.iter().any(|f| f == a.column) {
                out.push(format!("{}.{}", e.table, a.column));
            }
        }
    }
    out.sort();
    out
}
