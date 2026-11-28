//! Spike S2: can one Cedar policy set filter lists in the database?
//!
//! For each test principal: typed partial evaluation (TPE) with the resource unknown gives residual policies; the
//! residuals (as Cedar's JSON policy format) are translated to an SQL WHERE clause; the SQL result over 100,000 records
//! must equal the per-record decisions of the normal authorizer. Unknown expression shapes fail closed.
use std::collections::{BTreeMap, BTreeSet};
use std::str::FromStr;
use std::time::Instant;

use anyhow::{anyhow, bail, Result};
use cedar_policy::{
    Authorizer, Context, Decision, Entities, Entity, EntityId, EntityTypeName, EntityUid, PartialEntities,
    PartialEntityUid, PartialRequest, PolicySet, Request, RestrictedExpression, Schema,
};
use rand::{rngs::StdRng, Rng, SeedableRng};
use serde_json::{json, Value};

const NOW: i64 = 1_790_000_000;
const RECORDS: usize = 100_000;

fn uid(ty: &str, id: &str) -> EntityUid {
    EntityUid::from_type_name_and_id(EntityTypeName::from_str(ty).unwrap(), EntityId::new(id))
}
fn ent(ty: &str, id: &str) -> Value { json!({"__entity": {"type": ty, "id": id}}) }

// ---------------------------------------------------------------------------------------------- residual -> SQL

#[derive(Debug, Clone)]
enum Term { Bool(bool), Cond(String), Col(&'static str), Num(String), Expr(String), Str(String), Ent(String), Set(Vec<Term>), Res }

/// Which resource attributes exist as columns. Anything else fails closed.
fn column(attr: &str) -> Result<&'static str> {
    Ok(match attr {
        "tenant" => "tenant_id", "site" => "site_id", "provider" => "provider_id", "beneficiary" => "beneficiary_id",
        "substitute" => "substitute_id", "status" => "status", "starts_at" => "starts_at", "ends_at" => "ends_at",
        other => bail!("attribute without column: {other}"),
    })
}
fn q(s: &str) -> String { format!("'{}'", s.replace('\'', "''")) }

fn lit(v: &Value) -> Result<Term> {
    Ok(match v {
        Value::Bool(b) => Term::Bool(*b),
        Value::Number(n) => Term::Num(n.as_i64().ok_or_else(|| anyhow!("non-integer"))?.to_string()),
        Value::String(s) => Term::Str(s.clone()),
        Value::Array(a) => Term::Set(a.iter().map(lit).collect::<Result<_>>()?),
        Value::Object(o) if o.contains_key("__entity") => Term::Ent(o["__entity"]["id"].as_str().unwrap_or_default().to_string()),
        other => bail!("unsupported literal {other}"),
    })
}

fn cond(t: Term) -> Result<String> {
    match t { Term::Bool(b) => Ok(if b { "1" } else { "0" }.into()), Term::Cond(s) => Ok(s), other => bail!("not a condition: {other:?}") }
}
fn scalar(t: &Term) -> Result<String> {
    match t {
        Term::Col(c) => Ok(c.to_string()), Term::Num(n) | Term::Expr(n) => Ok(n.clone()), Term::Str(s) | Term::Ent(s) => Ok(q(s)),
        other => bail!("not a scalar: {other:?}"),
    }
}
fn is_lit(t: &Term) -> bool { matches!(t, Term::Num(_) | Term::Str(_) | Term::Ent(_) | Term::Bool(_)) }
fn lit_eq(a: &Term, b: &Term) -> Option<bool> {
    match (a, b) {
        (Term::Num(x), Term::Num(y)) | (Term::Str(x), Term::Str(y)) | (Term::Ent(x), Term::Ent(y)) => Some(x == y),
        (Term::Bool(x), Term::Bool(y)) => Some(x == y),
        _ => None,
    }
}
fn ids(t: Term) -> Result<Vec<String>> {
    match t {
        Term::Ent(s) | Term::Str(s) => Ok(vec![s]),
        Term::Set(v) => v.into_iter().map(|x| match x { Term::Ent(s) | Term::Str(s) => Ok(s), o => bail!("set item {o:?}") }).collect(),
        o => bail!("not an id set: {o:?}"),
    }
}
fn and(a: Term, b: Term) -> Result<Term> {
    Ok(match (a, b) {
        (Term::Bool(false), _) | (_, Term::Bool(false)) => Term::Bool(false),
        (Term::Bool(true), x) | (x, Term::Bool(true)) => Term::Cond(cond(x)?),
        (x, y) => Term::Cond(format!("({} AND {})", cond(x)?, cond(y)?)),
    })
}
fn or(a: Term, b: Term) -> Result<Term> {
    Ok(match (a, b) {
        (Term::Bool(true), _) | (_, Term::Bool(true)) => Term::Bool(true),
        (Term::Bool(false), x) | (x, Term::Bool(false)) => Term::Cond(cond(x)?),
        (x, y) => Term::Cond(format!("({} OR {})", cond(x)?, cond(y)?)),
    })
}

/// Translate one Cedar JSON expression. Comparisons are wrapped in COALESCE(..., 0): a missing attribute is an
/// evaluation error in Cedar, which never satisfies a permit and never triggers a forbid.
fn tr(e: &Value, shapes: &mut BTreeSet<String>) -> Result<Term> {
    let obj = e.as_object().ok_or_else(|| anyhow!("expression is not an object"))?;
    let (k, v) = obj.iter().next().ok_or_else(|| anyhow!("empty expression"))?;
    shapes.insert(k.clone());
    let bin = |shapes: &mut BTreeSet<String>| -> Result<(Term, Term)> { Ok((tr(&v["left"], shapes)?, tr(&v["right"], shapes)?)) };
    Ok(match k.as_str() {
        "Value" => lit(v)?,
        "Var" if v == "resource" => Term::Res,
        "unknown" => Term::Res,
        "Set" => Term::Set(v.as_array().ok_or_else(|| anyhow!("bad set"))?.iter().map(|x| tr(x, shapes)).collect::<Result<_>>()?),
        "." => match tr(&v["left"], shapes)? {
            Term::Res => Term::Col(column(v["attr"].as_str().unwrap_or_default())?),
            o => bail!("attribute access on {o:?}"),
        },
        "has" => match tr(&v["left"], shapes)? {
            Term::Res => Term::Cond(format!("{} IS NOT NULL", column(v["attr"].as_str().unwrap_or_default())?)),
            o => bail!("has on {o:?}"),
        },
        "&&" => { let (a, b) = bin(shapes)?; and(a, b)? }
        "||" => { let (a, b) = bin(shapes)?; or(a, b)? }
        "!" => match tr(&v["arg"], shapes)? {
            Term::Bool(b) => Term::Bool(!b),
            Term::Cond(s) => Term::Cond(format!("NOT ({s})")),
            o => bail!("not on {o:?}"),
        },
        "==" | "!=" => {
            let (a, b) = bin(shapes)?;
            let neg = k == "!=";
            if let Some(x) = lit_eq(&a, &b) { return Ok(Term::Bool(x != neg)); }
            if is_lit(&a) && is_lit(&b) { return Ok(Term::Bool(neg)); }
            Term::Cond(format!("COALESCE({} {} {}, 0)", scalar(&a)?, if neg { "<>" } else { "=" }, scalar(&b)?))
        }
        "<" | "<=" | ">" | ">=" => {
            let (a, b) = bin(shapes)?;
            if let (Term::Num(x), Term::Num(y)) = (&a, &b) {
                let (x, y): (i64, i64) = (x.parse()?, y.parse()?);
                return Ok(Term::Bool(match k.as_str() { "<" => x < y, "<=" => x <= y, ">" => x > y, _ => x >= y }));
            }
            Term::Cond(format!("COALESCE({} {k} {}, 0)", scalar(&a)?, scalar(&b)?))
        }
        "+" | "-" | "*" => {
            let (a, b) = bin(shapes)?;
            if let (Term::Num(x), Term::Num(y)) = (&a, &b) {
                let (x, y): (i64, i64) = (x.parse()?, y.parse()?);
                // Cedar errors on overflow; fail closed rather than wrap.
                let r = match k.as_str() { "+" => x.checked_add(y), "-" => x.checked_sub(y), _ => x.checked_mul(y) };
                return Ok(Term::Num(r.ok_or_else(|| anyhow!("overflow"))?.to_string()));
            }
            Term::Expr(format!("({} {k} {})", scalar(&a)?, scalar(&b)?))
        }
        // Hierarchy: only the org tree is hierarchical here; it is answered from a closure table.
        "in" => {
            let (a, b) = bin(shapes)?;
            match a {
                Term::Col("site_id") => {
                    let set = ids(b)?;
                    if set.is_empty() { Term::Bool(false) } else {
                        Term::Cond(format!("site_id IN (SELECT descendant FROM org_closure WHERE ancestor IN ({}))",
                            set.iter().map(|s| q(s)).collect::<Vec<_>>().join(", ")))
                    }
                }
                o => bail!("`in` on {o:?} is not supported"),
            }
        }
        "contains" => {
            let (a, b) = bin(shapes)?;
            match b {
                Term::Col(c) => {
                    let set = ids(a)?;
                    if set.is_empty() { Term::Bool(false) } else {
                        Term::Cond(format!("COALESCE({c} IN ({}), 0)", set.iter().map(|s| q(s)).collect::<Vec<_>>().join(", ")))
                    }
                }
                o => bail!("contains of {o:?}"),
            }
        }
        "if-then-else" => {
            let c = cond(tr(&v["if"], shapes)?)?;
            let t = cond(tr(&v["then"], shapes)?)?;
            let f = cond(tr(&v["else"], shapes)?)?;
            Term::Cond(format!("(CASE WHEN {c} THEN {t} ELSE {f} END)"))
        }
        other => bail!("unsupported expression `{other}`"),
    })
}

/// One residual policy (Cedar JSON) to a condition: scope plus every when/unless clause.
fn policy_cond(p: &Value, shapes: &mut BTreeSet<String>) -> Result<Term> {
    // The principal and action are known, so TPE has already decided their scope constraints. The resource scope
    // must be "all" or "is Occurrence"; anything else fails closed.
    match p["resource"]["op"].as_str() {
        Some("All") => {}
        Some("is") if p["resource"]["entity_type"] == "Occurrence" && p["resource"].get("in").is_none() => {}
        other => bail!("resource scope {other:?} not supported"),
    }
    let mut acc = Term::Bool(true);
    for c in p["conditions"].as_array().cloned().unwrap_or_default() {
        let t = tr(&c["body"], shapes)?;
        let t = if c["kind"] == "unless" { match t { Term::Bool(b) => Term::Bool(!b), x => Term::Cond(format!("NOT ({})", cond(x)?)) } } else { t };
        acc = and(acc, t)?;
    }
    Ok(acc)
}

struct Filter { sql: String, residuals: Vec<String>, shapes: BTreeSet<String> }

fn list_filter(pset: &PolicySet, schema: &Schema, principal: &EntityUid, entities_json: &Value) -> Result<Filter> {
    let ctx = Context::from_pairs([("now".to_string(), RestrictedExpression::new_long(NOW))])?;
    let req = PartialRequest::new(
        PartialEntityUid::from_concrete(principal.clone()),
        uid("Action", "view"),
        PartialEntityUid::new(EntityTypeName::from_str("Occurrence")?, None),
        Some(ctx),
        schema,
    )?;
    let pents = PartialEntities::from_json_value(entities_json.clone(), schema)?;
    let resp = pset.tpe(&req, &pents, schema)?;
    let mut shapes = BTreeSet::new();
    let mut residuals = vec![];
    if let Some(d) = resp.decision() {
        return Ok(Filter { sql: if d == Decision::Allow { "1".into() } else { "0".into() }, residuals, shapes });
    }
    let mut permits = if resp.true_permits().next().is_some() { Term::Bool(true) } else { Term::Bool(false) };
    let mut forbids = if resp.true_forbids().next().is_some() { Term::Bool(true) } else { Term::Bool(false) };
    for p in resp.residual_policies() {
        let js = p.to_json()?;
        residuals.push(p.to_cedar().unwrap_or_else(|| js.to_string()));
        let c = policy_cond(&js, &mut shapes)?;
        if js["effect"] == "forbid" { forbids = or(forbids, c)?; } else { permits = or(permits, c)?; }
    }
    let sql = cond(and(permits, match forbids { Term::Bool(b) => Term::Bool(!b), x => Term::Cond(format!("NOT ({})", cond(x)?)) })?)?;
    Ok(Filter { sql, residuals, shapes })
}

// ---------------------------------------------------------------------------------------------- test data

struct Rec { id: String, tenant: String, site: String, provider: String, beneficiary: String, substitute: Option<String>, status: &'static str, starts_at: i64, ends_at: i64 }

struct Principal { label: String, id: String, tenant: String, roles: Vec<&'static str>, scope: Vec<String>, children: Vec<String> }

fn main() -> Result<()> {
    let (schema, _) = Schema::from_cedarschema_str(&std::fs::read_to_string("policies.cedarschema")?)?;
    let pset: PolicySet = std::fs::read_to_string("policies.cedar")?.parse()?;
    let mut rng = StdRng::seed_from_u64(42);

    // Org tree per tenant: network -> 3 regions -> 4 sites each. Closure table includes self-links.
    let db = rusqlite::Connection::open_in_memory()?;
    db.execute_batch("CREATE TABLE org_closure (ancestor TEXT, descendant TEXT, PRIMARY KEY (ancestor, descendant));
        CREATE TABLE occurrences (id TEXT PRIMARY KEY, tenant_id TEXT, site_id TEXT, provider_id TEXT, beneficiary_id TEXT,
          substitute_id TEXT, status TEXT, starts_at INTEGER, ends_at INTEGER);")?;
    let mut org_entities = vec![];
    let mut sites: BTreeMap<String, Vec<String>> = BTreeMap::new();
    for t in ["t1", "t2"] {
        let net = format!("{t}-net");
        org_entities.push(json!({"uid": {"type": "OrgUnit", "id": net}, "attrs": {}, "parents": []}));
        db.execute("INSERT INTO org_closure VALUES (?1, ?1)", [&net])?;
        for r in 1..=3 {
            let reg = format!("{t}-r{r}");
            org_entities.push(json!({"uid": {"type": "OrgUnit", "id": reg}, "attrs": {}, "parents": [{"type": "OrgUnit", "id": net}]}));
            for a in [&reg, &net] { db.execute("INSERT INTO org_closure VALUES (?1, ?2)", [a, &reg])?; }
            for s in 1..=4 {
                let site = format!("{t}-r{r}-s{s}");
                org_entities.push(json!({"uid": {"type": "OrgUnit", "id": site}, "attrs": {}, "parents": [{"type": "OrgUnit", "id": reg}]}));
                for a in [&site, &reg, &net] { db.execute("INSERT INTO org_closure VALUES (?1, ?2)", [a, &site])?; }
                sites.entry(t.into()).or_default().push(site);
            }
        }
    }

    // 100,000 occurrences over two tenants.
    let mut recs = Vec::with_capacity(RECORDS);
    {
        let tx = db.unchecked_transaction()?;
        let mut ins = tx.prepare("INSERT INTO occurrences VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9)")?;
        for i in 0..RECORDS {
            let t = if rng.gen_bool(0.5) { "t1" } else { "t2" };
            let st = NOW + rng.gen_range(-864_000..864_000);
            let r = Rec {
                id: format!("o{i}"), tenant: t.into(),
                site: sites[t][rng.gen_range(0..12)].clone(),
                provider: format!("{t}-tutor-{}", rng.gen_range(0..20)),
                beneficiary: format!("{t}-child-{}", rng.gen_range(0..60)),
                substitute: rng.gen_bool(0.2).then(|| format!("{t}-tutor-{}", rng.gen_range(0..20))),
                status: match rng.gen_range(0..20) { 0 | 1 => "archived", 2..=10 => "done", _ => "planned" },
                starts_at: st, ends_at: st + 3600,
            };
            ins.execute(rusqlite::params![r.id, r.tenant, r.site, r.provider, r.beneficiary, r.substitute, r.status, r.starts_at, r.ends_at])?;
            recs.push(r);
        }
        drop(ins);
        tx.commit()?;
    }

    // Test principals: each role, scope shape and combination, in both tenants.
    let mut principals = vec![];
    for t in ["t1", "t2"] {
        let p = |label: &str, id: String, roles: Vec<&'static str>, scope: Vec<String>, children: Vec<String>| Principal {
            label: format!("{t} {label}"), id, tenant: t.into(), roles, scope, children };
        principals.push(p("coordinator of a region", format!("{t}-coord-region"), vec!["coordinator"], vec![format!("{t}-r1")], vec![]));
        principals.push(p("coordinator of one site", format!("{t}-coord-site"), vec!["coordinator"], vec![format!("{t}-r2-s3")], vec![]));
        principals.push(p("coordinator of two sites", format!("{t}-coord-two"), vec!["coordinator"], vec![format!("{t}-r1-s1"), format!("{t}-r3-s4")], vec![]));
        principals.push(p("coordinator with empty scope", format!("{t}-coord-none"), vec!["coordinator"], vec![], vec![]));
        principals.push(p("tutor (own + substitute)", format!("{t}-tutor-0"), vec!["tutor"], vec![], vec![]));
        principals.push(p("tutor who is also a parent", format!("{t}-tutor-1"), vec!["tutor", "parent"], vec![], vec![format!("{t}-child-2")]));
        principals.push(p("parent of two", format!("{t}-parent-a"), vec!["parent"], vec![], vec![format!("{t}-child-0"), format!("{t}-child-1")]));
        principals.push(p("parent with no children", format!("{t}-parent-b"), vec!["parent"], vec![], vec![]));
        principals.push(p("user with no role", format!("{t}-nobody"), vec![], vec![], vec![]));
        principals.push(p("coordinator who also tutors", format!("{t}-tutor-3"), vec!["coordinator", "tutor"], vec![format!("{t}-r3")], vec![]));
    }

    let authorizer = Authorizer::new();
    let ctx = Context::from_pairs([("now".to_string(), RestrictedExpression::new_long(NOW))])?;
    let mut report = vec![];
    let mut all_shapes = BTreeSet::new();
    let mut total_mismatch = 0usize;
    let mut cross_tenant = 0usize;
    let mut timings_us = vec![];

    for pr in &principals {
        let mut ents = org_entities.clone();
        for r in ["coordinator", "tutor", "parent"] { ents.push(json!({"uid": {"type": "Role", "id": r}, "attrs": {}, "parents": []})); }
        for t in ["t1", "t2"] { ents.push(json!({"uid": {"type": "Tenant", "id": t}, "attrs": {}, "parents": []})); }
        ents.push(json!({"uid": {"type": "User", "id": pr.id},
            "attrs": {"tenant": ent("Tenant", &pr.tenant),
                      "scope": pr.scope.iter().map(|s| ent("OrgUnit", s)).collect::<Vec<_>>(),
                      "children": pr.children.iter().map(|c| ent("User", c)).collect::<Vec<_>>()},
            "parents": pr.roles.iter().map(|r| json!({"type": "Role", "id": r})).collect::<Vec<_>>()}));
        let ents_json = Value::Array(ents);
        let principal = uid("User", &pr.id);

        // Translation time, uncached (TPE + SQL), 200 runs.
        let f = list_filter(&pset, &schema, &principal, &ents_json)?;
        for _ in 0..200 {
            let t0 = Instant::now();
            let _ = list_filter(&pset, &schema, &principal, &ents_json)?;
            timings_us.push(t0.elapsed().as_micros() as u64);
        }
        all_shapes.extend(f.shapes.iter().cloned());

        let mut stmt = db.prepare(&format!("SELECT id, tenant_id FROM occurrences WHERE {}", f.sql))?;
        let mut via_sql = BTreeSet::new();
        for row in stmt.query_map([], |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?)))? {
            let (id, t) = row?;
            if t != pr.tenant { cross_tenant += 1; }
            via_sql.insert(id);
        }

        // Per-record decisions with the normal authorizer.
        let base = Entities::from_json_value(ents_json.clone(), Some(&schema))?;
        let mut via_point = BTreeSet::new();
        for r in &recs {
            let mut attrs = json!({"tenant": ent("Tenant", &r.tenant), "site": ent("OrgUnit", &r.site),
                "provider": ent("User", &r.provider), "beneficiary": ent("User", &r.beneficiary),
                "status": r.status, "starts_at": r.starts_at, "ends_at": r.ends_at});
            if let Some(s) = &r.substitute { attrs["substitute"] = ent("User", s); }
            let e = Entity::from_json_value(json!({"uid": {"type": "Occurrence", "id": r.id}, "attrs": attrs, "parents": []}), Some(&schema))?;
            let entities = base.clone().add_entities([e], Some(&schema))?;
            let req = Request::new(principal.clone(), uid("Action", "view"), uid("Occurrence", &r.id), ctx.clone(), Some(&schema))?;
            if authorizer.is_authorized(&req, &pset, &entities).decision() == Decision::Allow { via_point.insert(r.id.clone()); }
        }
        let mismatch = via_sql.symmetric_difference(&via_point).count();
        total_mismatch += mismatch;
        println!("{:<38} sql {:>6}  point {:>6}  mismatch {:>3}", pr.label, via_sql.len(), via_point.len(), mismatch);
        report.push(json!({"principal": pr.label, "sql_rows": via_sql.len(), "point_rows": via_point.len(), "mismatch": mismatch,
            "residuals": f.residuals, "where": f.sql}));
    }

    timings_us.sort_unstable();
    let pct = |p: f64| timings_us[((timings_us.len() as f64 - 1.0) * p) as usize] as f64 / 1000.0;
    let summary = json!({
        "records": RECORDS, "principals": principals.len(), "decisions_checked": RECORDS * principals.len(),
        "total_mismatch": total_mismatch, "cross_tenant_rows": cross_tenant,
        "translate_ms_uncached": {"p50": pct(0.5), "p95": pct(0.95), "max": pct(1.0)},
        "expression_shapes_seen": all_shapes, "per_principal": report,
    });
    println!("\nmismatches {total_mismatch}, cross-tenant rows {cross_tenant}, translation p50 {:.3} ms p95 {:.3} ms (uncached)",
        pct(0.5), pct(0.95));
    println!("expression shapes seen in residuals: {:?}", all_shapes);
    std::fs::write("results.json", serde_json::to_string_pretty(&summary)?)?;
    Ok(())
}
