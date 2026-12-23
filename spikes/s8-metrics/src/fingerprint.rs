//! Metric fingerprints and the lock (ADR 025 §1, "Versions are never rewritten").
//!
//! A fingerprint covers what can change a metric's numbers: its definition, the compiled SQL of both targets, and the
//! resolved inputs it reads (see [`reads`]): each read column's type, nullability and closed list, the refs and
//! relations it follows, the party fields of every row it joins, the access rules it reads (see [`access_read`]),
//! the synthetic declaration, the default zone and the compiler version. A column, an access attribute or a policy a
//! metric does not read is not an input: adding one changes no fingerprint.
//!
//! The lock names the scheme it was written under. A lock of another scheme is refused
//! (`metric.lock_scheme_changed`) until `emit --relock` rewrites it, and the relock first checks every entry against
//! the scheme it was written under, so a scheme change can never carry a definition change.
use std::collections::{BTreeMap, BTreeSet};
use std::sync::Mutex;

use kernel::KernelError;
use kernel::access::{PrincipalInfo, Residual, SqlColumn, SqlTarget};
use kernel::catalog::Attr;
use kernel_api::{ActorId, TenantId};
use sha2::{Digest, Sha256};
use uuid::Uuid;

use crate::catalogue::{COMPILER_VERSION, Catalogue, Metric, Refusal, refuse};
use crate::ir::{Pred, Val};

/// The fingerprint scheme this compiler writes. 1: whole entities a metric touches (every column, read or not).
/// 2: only what the metric reads (columns, refs, relations, and the residual of its roles' `view` policies).
pub const SCHEME: u32 = 2;
/// Schemes [`fingerprint`] can still compute, so `--relock` can prove an old lock matches the definitions.
pub const KNOWN_SCHEMES: [u32; 2] = [1, 2];

/// Lock header naming the scheme. A lock without one predates schemes (scheme 1).
const HEADER: &str = "scheme";

/// The parsed lock: its scheme (`None` for an empty lock) and the fingerprint per `(id, version)`.
#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct Lock {
    pub scheme: Option<u32>,
    pub entries: BTreeMap<(String, u32), String>,
}

pub fn parse_lock(s: &str) -> Result<Lock, Refusal> {
    let mut lock = Lock::default();
    let mut declared = None;
    for l in s
        .lines()
        .map(str::trim)
        .filter(|l| !l.is_empty() && !l.starts_with('#'))
    {
        let bad = || refuse("metric.bad_lock", l.to_string());
        match l.split_whitespace().collect::<Vec<_>>().as_slice() {
            [HEADER, v] if declared.is_none() && lock.entries.is_empty() => {
                declared = Some(v.parse().map_err(|_| bad())?);
            }
            [id, v, fp] if *id != HEADER => {
                let v = v.parse().map_err(|_| bad())?;
                if lock
                    .entries
                    .insert((id.to_string(), v), fp.to_string())
                    .is_some()
                {
                    return Err(bad());
                }
            }
            _ => return Err(bad()),
        }
    }
    lock.scheme = match declared {
        Some(v) => Some(v),
        None if lock.entries.is_empty() => None,
        None => Some(1),
    };
    Ok(lock)
}

pub fn lock_text(metrics: &[Metric]) -> String {
    let mut s = String::from(
        "# id version fingerprint. Written by `cargo run --bin emit`; a changed definition needs a new version.\n\
         # The scheme line names the fingerprint scheme (src/fingerprint.rs); a scheme change is `emit --relock`.\n",
    );
    s.push_str(&format!("{HEADER} {SCHEME}\n"));
    for m in metrics {
        s.push_str(&format!(
            "{} {} {}\n",
            m.def.id, m.def.version, m.fingerprint
        ));
    }
    s
}

/// Refuses a lock written under another scheme: its entries cannot be compared with this compiler's.
pub fn check_scheme(lock: &Lock) -> Result<(), Refusal> {
    match lock.scheme {
        None => Ok(()),
        Some(s) if s == SCHEME => Ok(()),
        Some(s) => Err(refuse(
            "metric.lock_scheme_changed",
            format!(
                "lock scheme {s}, compiler scheme {SCHEME}: `cargo run --bin emit -- --relock`"
            ),
        )),
    }
}

/// Checks that an old-scheme lock may be rewritten for `cat` (loaded against no lock): the lock names another scheme
/// this compiler can still compute, it holds exactly the catalogue's `(id, version)`s, and every entry matches its
/// definition under that scheme. Returns the old scheme. Anything else is refused: a relock never carries a
/// definition change, a new version or a retirement.
pub fn check_relock(cat: &Catalogue, old: &Lock) -> Result<u32, Refusal> {
    let scheme = match old.scheme {
        Some(s) if s == SCHEME => {
            return Err(refuse(
                "metric.relock_same_scheme",
                format!(
                    "the lock is already scheme {SCHEME}; a changed definition needs a new version"
                ),
            ));
        }
        Some(s) if KNOWN_SCHEMES.contains(&s) => s,
        other => return Err(refuse("metric.unknown_scheme", format!("{other:?}"))),
    };
    let keys: BTreeSet<_> = cat
        .metrics
        .iter()
        .map(|m| (m.def.id.clone(), m.def.version))
        .collect();
    if keys != old.entries.keys().cloned().collect() {
        return Err(refuse(
            "metric.relock_versions_differ",
            "definitions and lock hold different versions; add or retire them under the old scheme first",
        ));
    }
    for m in &cat.metrics {
        if old.entries[&(m.def.id.clone(), m.def.version)] != fingerprint(cat, m, scheme)? {
            return Err(refuse(
                "metric.changed_without_version",
                format!("{} v{} under scheme {scheme}", m.def.id, m.def.version),
            ));
        }
    }
    Ok(scheme)
}

/// What a metric reads, per entity: the columns its compiled SQL or its residual can touch, and the relations it
/// follows. Built from the IR and from the compiler's fixed shape (tenant key, every declared ref joined, the
/// synthetic exclusion over party fields, the access attribute map); `tests/review.rs` holds it to the columns the
/// emitted SQL names.
#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct Reads {
    pub columns: BTreeMap<String, BTreeSet<String>>,
    pub relations: BTreeSet<(String, String)>,
}

impl Reads {
    fn col(&mut self, entity: &str, column: &str) {
        self.columns
            .entry(entity.to_string())
            .or_default()
            .insert(column.to_string());
    }

    /// A joined row of `entity`: its keys and, under the synthetic exclusion, its party fields.
    fn row(&mut self, cat: &Catalogue, entity: &str) {
        self.col(entity, "tenant_id");
        self.col(entity, "id");
        for f in &cat.entity(entity).party_fields {
            self.col(entity, f);
        }
    }

    fn val(&mut self, v: &Val) {
        match v {
            Val::F(f) => self.col(&f.entity, &f.column),
            Val::Sub(a, b) => {
                self.val(a);
                self.val(b);
            }
            Val::Str(_) | Val::Int(_) | Val::Bool(_) | Val::Null => {}
        }
    }

    fn pred(&mut self, cat: &Catalogue, base: &str, p: &Pred) {
        match p {
            Pred::Const(_) => {}
            Pred::And(a, b) | Pred::Or(a, b) => {
                self.pred(cat, base, a);
                self.pred(cat, base, b);
            }
            Pred::Not(a) => self.pred(cat, base, a),
            Pred::Cmp(_, a, b) => {
                self.val(a);
                self.val(b);
            }
            Pred::In(v, _) => self.val(v),
            Pred::Exists {
                relation,
                entity,
                fk,
                pred,
                ..
            } => {
                self.relations.insert((base.to_string(), relation.clone()));
                self.row(cat, entity);
                self.col(entity, fk);
                self.pred(cat, base, pred);
            }
        }
    }
}

/// The access rules a metric reads: the pack's `view` policies on its policy entity for callers holding exactly the
/// metric's roles. They are probed with one caller per combination of empty and non-empty set-valued principal
/// attributes (`scope`, `children`, `units`, `paired`; fixed ids), so a rule that reads the resource only once a set has a member
/// (`Role::"parent".children.contains(resource.beneficiary)`) is seen. Each probe contributes its residual in a canonical
/// rendering ([`canonical_residual`]), so the conditions themselves are inputs, and the policy attributes
/// (`Attr::column` on the policy table) it reads. Policies of other roles, and attributes only they read, are not.
#[derive(Clone)]
pub struct AccessRead {
    /// One canonical residual per `scope` and `children` probe, in probe order, each followed by that of the same
    /// caller also holding `units` and `paired` where it differs.
    pub canonical: Vec<String>,
    pub attrs: BTreeSet<&'static str>,
}

///
/// For the shipped pack the answer depends only on the policy map and the roles, and is kept for the process: the
/// refusal tests load the catalogue over a thousand times, and the probes were nearly all of each load.
pub fn access_read(cat: &Catalogue, m: &Metric) -> Result<AccessRead, Refusal> {
    static SHIPPED: Mutex<BTreeMap<String, AccessRead>> = Mutex::new(BTreeMap::new());
    if !cat.shipped {
        return probe_access(cat, m);
    }
    let key = format!("{:?} {:?}", m.policy_map, m.def.access.roles);
    if let Some(a) = SHIPPED.lock().expect("no panic while held").get(&key) {
        return Ok(a.clone());
    }
    let a = probe_access(cat, m)?;
    SHIPPED
        .lock()
        .expect("no panic while held")
        .insert(key, a.clone());
    Ok(a)
}

fn probe_access(cat: &Catalogue, m: &Metric) -> Result<AccessRead, Refusal> {
    let id = |n: u128| Uuid::from_u128(n);
    let untranslatable = |e: KernelError| refuse("metric.scope_untranslatable", format!("{e:?}"));
    let scope_sets = [vec![], vec![id(1)]];
    let children_sets = [vec![], vec![id(4)]];
    let seen = std::cell::RefCell::new(BTreeSet::new());
    let column = |a: &Attr| -> Result<SqlColumn, KernelError> {
        seen.borrow_mut().insert(a.column);
        Ok(SqlColumn {
            sql: a.column.to_string(),
            nullable: a.nullable,
        })
    };
    let closure = |t: &'static str| -> Result<String, KernelError> { Ok(t.to_string()) };
    let target = SqlTarget {
        tenant: "$1",
        params_before: 1,
        column: &column,
        closure: &closure,
    };
    let mut canonical = Vec::new();
    let mut sees_rows = false;
    for scope in &scope_sets {
        for children in &children_sets {
            // Each role the metric lists holds the probe's sets as its own (they belong to their role): every role's
            // policies see a non-empty set in some probe.
            let roles = &m.def.access.roles;
            let held = |ids: &[Uuid]| -> BTreeMap<String, Vec<Uuid>> {
                roles.iter().map(|r| (r.clone(), ids.to_vec())).collect()
            };
            let mut probe = |units: &[Uuid], paired: &[Uuid]| -> Result<String, Refusal> {
                let p = PrincipalInfo {
                    roles: roles.clone(),
                    scopes: held(scope),
                    children: held(children),
                    units: held(units),
                    paired: held(paired),
                };
                let r = cat
                    .access
                    .residual(
                        &m.policy_map,
                        TenantId(id(2)),
                        ActorId(id(3)),
                        &p,
                        "view",
                        0,
                    )
                    .map_err(untranslatable)?;
                sees_rows |= r != Residual::Never;
                let out = r.to_sql(&target).map_err(untranslatable)?;
                canonical_residual(&out.sql, &out.params)
            };
            let base = probe(&[], &[])?;
            // `units` and `paired` came after the locks were written: the probe holding them is an input only where
            // a rule reads one of them (its residual differs), so every other metric keeps its fingerprint.
            let more = probe(&[id(5)], &[id(6)])?;
            let differs = more != base;
            canonical.push(base);
            if differs {
                canonical.push(format!("units, paired: {more}"));
            }
        }
    }
    // A metric its roles can never see rows of: the probes saw no rule to fingerprint (and the tile is always empty).
    if !sees_rows {
        return Err(refuse(
            "metric.roles_see_nothing",
            format!("{} on {}", m.def.id, m.def.access.policy_entity),
        ));
    }
    Ok(AccessRead {
        canonical,
        attrs: seen.into_inner(),
    })
}

/// A rendered residual in a form that does not depend on the order Cedar lists its parts in: each placeholder
/// replaced by the value bound to it (`$1` by the tenant marker), nested ANDs and ORs flattened and their operands
/// sorted, the two sides of `=` and `<>` sorted. Two residuals with the same canonical form accept the same rows.
pub fn canonical_residual(
    sql: &str,
    params: &[kernel::access::SqlParam],
) -> Result<String, Refusal> {
    use sqlparser::ast::{
        BinaryOperator as B, Expr, SetExpr, Statement, UnaryOperator, Value, visit_expressions_mut,
    };
    let bad = |e: String| refuse("metric.scope_untranslatable", format!("residual: {e}"));
    let mut stmts = sqlparser::parser::Parser::parse_sql(
        &sqlparser::dialect::PostgreSqlDialect {},
        &format!("SELECT 1 WHERE {sql}"),
    )
    .map_err(|e| bad(e.to_string()))?;
    let _ = visit_expressions_mut(&mut stmts, |e: &mut Expr| {
        if let Expr::Value(v) = e
            && let Value::Placeholder(p) = &v.value
        {
            let n: usize = p.trim_start_matches('$').parse().unwrap_or(0);
            let lit = match n {
                1 => "tenant".to_string(),
                n => params
                    .get(n - 2)
                    .map_or_else(|| format!("unbound {p}"), |x| format!("{x:?}")),
            };
            *e = Expr::Value(Value::SingleQuotedString(lit).into());
        }
        std::ops::ControlFlow::<()>::Continue(())
    });
    fn canon(e: &Expr) -> String {
        fn flat<'a>(e: &'a Expr, want: &B, out: &mut Vec<&'a Expr>) {
            match e {
                Expr::Nested(x) => flat(x, want, out),
                Expr::BinaryOp { left, op, right } if op == want => {
                    flat(left, want, out);
                    flat(right, want, out);
                }
                other => out.push(other),
            }
        }
        match e {
            Expr::Nested(x) => canon(x),
            Expr::BinaryOp {
                op: op @ (B::And | B::Or),
                ..
            } => {
                let mut parts = Vec::new();
                flat(e, op, &mut parts);
                let mut s: Vec<String> = parts.into_iter().map(canon).collect();
                s.sort();
                format!("({})", s.join(&format!(" {op} ")))
            }
            Expr::BinaryOp {
                left,
                op: op @ (B::Eq | B::NotEq),
                right,
            } => {
                let mut s = [canon(left), canon(right)];
                s.sort();
                format!("({} {op} {})", s[0], s[1])
            }
            Expr::BinaryOp { left, op, right } => {
                format!("({} {op} {})", canon(left), canon(right))
            }
            Expr::UnaryOp {
                op: UnaryOperator::Not,
                expr,
            } => format!("(NOT {})", canon(expr)),
            other => other.to_string(),
        }
    }
    match stmts.as_slice() {
        [Statement::Query(q)] => match q.body.as_ref() {
            SetExpr::Select(sel) => sel
                .selection
                .as_ref()
                .map(canon)
                .ok_or_else(|| bad("no condition".into())),
            _ => Err(bad("not a select".into())),
        },
        _ => Err(bad("not one statement".into())),
    }
}

pub fn reads(cat: &Catalogue, m: &Metric) -> Result<Reads, Refusal> {
    read_set(cat, m, &access_read(cat, m)?)
}

fn read_set(cat: &Catalogue, m: &Metric, access: &AccessRead) -> Result<Reads, Refusal> {
    let mut r = Reads::default();
    let ent = cat.entity(&m.entity);
    r.row(cat, &ent.name);
    r.col(&ent.name, &m.scope_column);
    for d in &m.def.dimensions {
        r.col(&ent.name, d);
    }
    // The population columns the residual reads, through the attribute map. An attribute it reads without a
    // column refuses here, at load, as the app query would at run time.
    for a in &access.attrs {
        let c = m
            .attr_cols
            .get(*a)
            .ok_or_else(|| refuse("metric.scope_untranslatable", format!("no column for {a}")))?;
        r.col(&ent.name, c);
    }
    if !m.def.exclusions.states.is_empty()
        && let Some(lf) = &ent.lifecycle_field
    {
        r.col(&ent.name, lf);
    }
    for rd in ent.refs.values() {
        r.col(&ent.name, &rd.field);
        r.row(cat, &rd.entity);
    }
    r.pred(cat, &ent.name, &m.filter);
    if let Some(p) = &m.numerator {
        r.pred(cat, &ent.name, p);
    }
    for v in [&m.measure_val, &m.per, &m.time].into_iter().flatten() {
        r.val(v);
    }
    if let Some(s) = cat
        .entities
        .values()
        .find(|e| e.table == cat.synthetic.table)
    {
        r.row(cat, &s.name);
        r.col(&s.name, &cat.synthetic.flag);
    }
    Ok(r)
}

/// The fingerprint of `m` under `scheme` (one of [`KNOWN_SCHEMES`]).
pub fn fingerprint(cat: &Catalogue, m: &Metric, scheme: u32) -> Result<String, Refusal> {
    let mut v = serde_json::to_value(&m.def).expect("serialisable");
    if let Some(o) = v.as_object_mut() {
        o.remove("owner");
        o.remove("description");
    }
    let mut h = Sha256::new();
    h.update(COMPILER_VERSION.as_bytes());
    if scheme != 1 {
        h.update(format!("scheme {scheme}\n").as_bytes());
    }
    h.update(serde_json::to_string(&v).expect("json").as_bytes());
    // The view comment carries the description and owner, which do not change the numbers.
    let mut bare = m.clone();
    bare.def.description.clear();
    bare.def.owner.clear();
    bare.fingerprint.clear();
    h.update(crate::sql::views(cat, &bare, &["public"], &[])?.as_bytes());
    // The residual is hashed in its canonical form below (Cedar's disjunct order varies between processes).
    let app = crate::sql::app_query(cat, m, &Residual::Always, None, &[])?;
    h.update(app.0.as_bytes());
    let access = match scheme {
        1 => None,
        _ => Some(access_read(cat, m)?),
    };
    match (scheme, &access) {
        (1, _) => {
            scheme1_entities(cat, m, &mut h);
            h.update(format!("{:?}", m.policy_map).as_bytes());
        }
        (2, Some(access)) => {
            let r = read_set(cat, m, access)?;
            for (name, cols) in &r.columns {
                let e = cat.entity(name);
                h.update(format!("entity {name} {} {:?}\n", e.table, e.party_fields).as_bytes());
                if name == &m.entity {
                    // Every declared ref of the population is joined (and carries the synthetic exclusion).
                    h.update(format!("refs {:?}\n", e.refs).as_bytes());
                }
                if e.lifecycle_field
                    .as_ref()
                    .is_some_and(|lf| cols.contains(lf))
                {
                    h.update(format!("lifecycle {:?}\n", e.lifecycle_field).as_bytes());
                }
                for (c, col) in e.columns.iter().filter(|(c, _)| cols.contains(c.as_str())) {
                    h.update(format!("column {c} {col:?}\n").as_bytes());
                }
                // A read column the entity no longer has is a different input from any column it has.
                for c in cols.iter().filter(|c| !e.columns.contains_key(c.as_str())) {
                    h.update(format!("missing {c}\n").as_bytes());
                }
            }
            // The access rules read: the policy entity, its hierarchy (the BI scope) and the roles' residuals
            // (canonical; they name each policy column they read). The population columns those attributes map to
            // are in the read set above. Other attributes of the map, and other roles' policies, are not inputs.
            let pm = &m.policy_map;
            h.update(format!("access {} {:?}\n", pm.entity_type, pm.closures).as_bytes());
            for c in &access.canonical {
                h.update(format!("residual {c}\n").as_bytes());
            }
            for (owner, rel) in &r.relations {
                h.update(
                    format!(
                        "relation {owner}.{rel} {:?}\n",
                        cat.entity(owner).relations[rel]
                    )
                    .as_bytes(),
                );
            }
        }
        (other, _) => return Err(refuse("metric.unknown_scheme", other.to_string())),
    }
    h.update(format!("{:?}", cat.synthetic).as_bytes());
    h.update(cat.zone_default.as_bytes());
    Ok(h.finalize()
        .iter()
        .take(8)
        .map(|b| format!("{b:02x}"))
        .collect())
}

/// Scheme 1: the whole metadata of every entity the metric touches. Kept only so `--relock` can check a scheme-1
/// lock before rewriting it; delete with the last scheme-1 lock.
fn scheme1_entities(cat: &Catalogue, m: &Metric, h: &mut Sha256) {
    let ent = cat.entity(&m.entity);
    let mut touched: BTreeSet<&str> = BTreeSet::from([ent.name.as_str()]);
    touched.extend(ent.refs.values().map(|r| r.entity.as_str()));
    touched.extend(ent.relations.values().map(|r| r.entity.as_str()));
    for e in cat.entities.values() {
        if e.table == cat.synthetic.table {
            touched.insert(&e.name);
        }
    }
    for t in touched {
        h.update(format!("{:?}", cat.entity(t)).as_bytes());
    }
}
