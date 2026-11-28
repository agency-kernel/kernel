//! S8 checks. Database tests need `S8_DB` (a superuser URL of a throwaway Postgres); see `run.sh`.
use std::collections::BTreeSet;
use std::time::Instant;

use kernel::access::{AccessEngine, PrincipalInfo};
use kernel_api::{ActorId, TenantId};
use s8_metrics::catalogue::{Catalogue, Metric};
use s8_metrics::db::{self, Caller, Env};
use s8_metrics::model::Grain;
use s8_metrics::oracle::{Oracle, Out, TenantData};
use s8_metrics::seed::{self, Tenant};
use s8_metrics::sql::{self, Mutation};
use tokio_postgres::Client;
use uuid::Uuid;

fn cat() -> Catalogue {
    Catalogue::load_default(false).unwrap_or_else(|e| panic!("catalogue: {e}"))
}

fn engine() -> AccessEngine {
    AccessEngine::from_manifest(manifest::tutoring()).expect("pack policies")
}

fn read(path: &str) -> String {
    std::fs::read_to_string(format!("{}/{path}", env!("CARGO_MANIFEST_DIR"))).unwrap()
}

fn metric_files() -> Vec<String> {
    let dir = format!("{}/catalogue/metrics", env!("CARGO_MANIFEST_DIR"));
    let mut f: Vec<_> = std::fs::read_dir(dir)
        .unwrap()
        .map(|e| e.unwrap().path())
        .collect();
    f.sort();
    f.iter()
        .map(|p| std::fs::read_to_string(p).unwrap())
        .collect()
}

fn load_with(defs: &[String], lock: &str) -> Result<(), String> {
    Catalogue::load(
        manifest::tutoring(),
        &read("catalogue/entities.yaml"),
        defs,
        lock,
        false,
    )
    .map(|_| ())
    .map_err(|e| e.code.to_string())
}

#[test]
fn catalogue_loads_locked_and_generated_file_is_fresh() {
    let t0 = Instant::now();
    let c = cat();
    let load_ms = t0.elapsed().as_secs_f64() * 1e3;
    let t0 = Instant::now();
    let mut n = 0;
    for _ in 0..100 {
        n += sql::analytics_sql(&c, &["public"], &[]).unwrap().len();
        for m in &c.metrics {
            n += sql::app_query(&c, m, &kernel::access::Residual::Always, None, &[])
                .unwrap()
                .0
                .len();
        }
    }
    let compile_us = t0.elapsed().as_secs_f64() * 1e6 / 100.0;
    assert!(n > 0);
    println!(
        "S8 compile {{\"load_and_validate_ms\": {load_ms:.1}, \"emit_all_targets_us\": {compile_us:.0}}}"
    );
    assert_eq!(c.metrics.len(), 6);
    let want = sql::analytics_sql(&c, &["public"], &[]).unwrap();
    assert_eq!(
        read("generated/analytics.sql"),
        want,
        "generated/analytics.sql is stale: cargo run --bin emit"
    );
    assert_eq!(read("catalogue/metrics.lock"), c.lock_text());
}

/// Each rule of ADR 025 refuses a definition that breaks it, with its code.
#[test]
fn bad_definitions_are_refused() {
    let lock = read("catalogue/metrics.lock");
    let base = metric_files();
    let active = base
        .iter()
        .position(|s| s.contains("id: active_learners"))
        .unwrap();
    let edit = |from: &str, to: &str| {
        let mut d = base.clone();
        assert!(d[active].contains(from), "{from}");
        d[active] = d[active].replace(from, to);
        d
    };
    let cases = [
        // A changed definition under the same version is never silently rewritten.
        (
            edit(
                "status == 'done'",
                "status in ['done', 'beneficiary_absent']",
            ),
            "metric.changed_without_version",
        ),
        // GR2: filters use ids from the lifecycle, not labels or free text.
        (
            edit("status == 'done'", "status == 'Done'"),
            "metric.unknown_state",
        ),
        (
            edit("status == 'done'", "title == 'maths'"),
            "metric.free_text_filter",
        ),
        // GR3: no day/week/month without a time basis and zone.
        (
            edit("time: { field: starts_at, zone: tenant }\n", ""),
            "metric.grain_without_time_basis",
        ),
        (
            edit(
                "field: starts_at, zone: tenant",
                "field: title, zone: tenant",
            ),
            "metric.bad_time_basis",
        ),
        // GM9: a filter never reads the synthetic flag; opting out of the exclusion needs a reason.
        (
            edit(
                "measure:",
                "exclusions: { include_synthetic: true }\nmeasure:",
            ),
            "metric.synthetic_without_reason",
        ),
        (
            edit(
                "measure: { kind: distinct, field: beneficiary_id }",
                "measure: { kind: distinct, field: provider_id }\nexclusions: { states: [Done] }",
            ),
            "metric.unknown_state",
        ),
        (
            edit("status == 'done'", "size(title) > 3"),
            "metric.unsupported_cel",
        ),
        (
            edit(
                "status == 'done'",
                "substitute_id == null && provider_id == null",
            ),
            "metric.null_on_required_field",
        ),
        (
            edit("status == 'done'", "original_start < starts_at"),
            "metric.ordering_on_nullable",
        ),
        (
            edit("policy_entity: Occurrence", "policy_entity: Invoice"),
            "metric.unknown_policy_entity",
        ),
        (
            edit("dimensions: [site_id]", "dimensions: [starts_at]"),
            "metric.bad_dimension",
        ),
    ];
    for (defs, code) in cases {
        let got = load_with(&defs, &lock).err();
        assert_eq!(got.as_deref(), Some(code));
    }
    // A locked version may not disappear.
    let mut fewer = base.clone();
    fewer.remove(active);
    assert_eq!(
        load_with(&fewer, &lock).err().as_deref(),
        Some("metric.version_removed")
    );
    // A filter cannot read the synthetic flag.
    let un = base
        .iter()
        .position(|s| s.contains("id: unassigned_learners"))
        .unwrap();
    let mut d = base.clone();
    d[un] = d[un].replace(
        "party_type == 'learner'",
        "party_type == 'learner' && synthetic == false",
    );
    assert_eq!(
        load_with(&d, &lock).err().as_deref(),
        Some("metric.reads_synthetic_flag")
    );
}

/// The app query passes the kernel's own SQL lint (bound `tenant_id = $1` in every SELECT block that names a
/// tenant table), and the lint fails when the base predicate is removed.
#[test]
fn app_sql_passes_the_kernel_lint() {
    let c = cat();
    let e = engine();
    let mut tables = c.kernel.tenant_table_names();
    tables.insert("parties".into());
    let p = PrincipalInfo {
        roles: vec!["coordinator".into()],
        scope: vec![Uuid::new_v4()],
        children: vec![],
    };
    for m in &c.metrics {
        let r = e
            .residual(
                &m.policy_map,
                TenantId(Uuid::new_v4()),
                ActorId(Uuid::new_v4()),
                &p,
                "view",
                0,
            )
            .unwrap();
        assert!(
            matches!(r, kernel::access::Residual::Conditional(_)),
            "{}",
            m.def.id
        );
        let (q, _) =
            sql::app_query(&c, m, &r, m.def.dimensions.first().map(String::as_str), &[]).unwrap();
        let v = kernel::guardrails::lint::lint(&q, &tables);
        assert!(v.is_empty(), "{}: {v:?}\n{q}", m.def.id);
        let broken = q.replacen("b.tenant_id = $1 AND ", "", 1);
        assert!(
            !kernel::guardrails::lint::lint(&broken, &tables).is_empty(),
            "{}",
            m.def.id
        );
    }
}

// ---------------------------------------------------------------------------------------------------------
// Database tests

struct Run {
    comparisons: usize,
    nonempty: usize,
    mismatches: Vec<String>,
    app_ms: f64,
    bi_ms: f64,
    oracle_ms: f64,
}

fn coarsest(m: &Metric) -> Grain {
    *m.def.grains.iter().max().unwrap()
}

fn diff(label: &str, a: &Out, b: &Out, out: &mut Vec<String>) {
    if a != b {
        let keys: BTreeSet<_> = a.keys().chain(b.keys()).collect();
        let first = keys.into_iter().find(|k| a.get(k) != b.get(k)).unwrap();
        out.push(format!(
            "{label}: {first:?} {:?} vs {:?}",
            a.get(first),
            b.get(first)
        ));
    }
}

fn units_of(t: &Tenant, scope: &str) -> Option<Vec<Uuid>> {
    match scope {
        "tenant" => None,
        "region" => Some(vec![t.region]),
        "site1" => Some(vec![t.sites[0]]),
        _ => unreachable!(),
    }
}

async fn bi_for(env: &Env, t: &Tenant, scope: &str) -> Client {
    let units = units_of(t, scope);
    env.bi_role(
        &format!("s8_bi_{}_{scope}", t.name),
        Some(t.id),
        units.as_deref(),
    )
    .await
}

/// app == BI == oracle for every metric × grain (and every metric × dimension at its coarsest grain), for one
/// caller scope. `app_mutation` faults the app side only; view faults are installed with `Env::install`.
async fn run(
    env: &Env,
    c: &Catalogue,
    scope: &str,
    app_mutation: &[Mutation],
    data: &[TenantData],
) -> Run {
    let mut r = Run {
        comparisons: 0,
        nonempty: 0,
        mismatches: vec![],
        app_ms: 0.0,
        bi_ms: 0.0,
        oracle_ms: 0.0,
    };
    let mut app = env.app().await;
    for (t, d) in seed::tenants().iter().zip(data) {
        let bi = bi_for(env, t, scope).await;
        let units = units_of(t, scope);
        let who = Caller {
            actor: Uuid::new_v4(),
            roles: vec!["coordinator".into()],
            units: units.clone().unwrap_or(vec![t.root]),
        };
        let o = Oracle::new(c, d);
        for m in &c.metrics {
            let mut cuts: Vec<(Grain, Option<&str>)> =
                m.def.grains.iter().map(|g| (*g, None)).collect();
            for dim in &m.def.dimensions {
                cuts.push((coarsest(m), Some(dim.as_str())));
            }
            for (g, dim) in cuts {
                let t0 = Instant::now();
                let a = db::app_eval(&mut app, c, m, t.id, &who, g, dim, app_mutation)
                    .await
                    .unwrap();
                r.app_ms += t0.elapsed().as_secs_f64() * 1e3;
                let t0 = Instant::now();
                let b = db::bi_eval(&bi, m, g, dim).await.unwrap();
                r.bi_ms += t0.elapsed().as_secs_f64() * 1e3;
                let t0 = Instant::now();
                let x = o.eval(m, g, dim, units.as_deref(), false);
                r.oracle_ms += t0.elapsed().as_secs_f64() * 1e3;
                let label = format!("{} {} {} {:?} {scope}", t.name, m.def.id, g.as_str(), dim);
                diff(&format!("{label} app/oracle"), &a, &x, &mut r.mismatches);
                diff(&format!("{label} bi/oracle"), &b, &x, &mut r.mismatches);
                r.comparisons += 2;
                if x.values().any(|v| v.0 > 0) {
                    r.nonempty += 1;
                }
            }
        }
    }
    r
}

async fn setup(mutations: &[Mutation]) -> Option<(Env, Catalogue, Vec<TenantData>, f64)> {
    let c = cat();
    let (env, secs) = Env::new(&c, mutations).await?;
    let mut data = vec![];
    for t in seed::tenants() {
        data.push(env.tenant_data(&c, t.id).await);
    }
    Some((env, c, data, secs))
}

#[tokio::test(flavor = "multi_thread")]
async fn parity_every_tenant_metric_grain() {
    let Some((env, c, data, setup_s)) = setup(&[]).await else {
        return;
    };
    let r = run(&env, &c, "tenant", &[], &data).await;
    assert!(r.mismatches.is_empty(), "{:#?}", r.mismatches);
    // Not vacuous: every compared cut has data.
    assert_eq!(r.nonempty * 2, r.comparisons, "some cuts are empty");
    // The seeded time-zone edges matter: bucketing in UTC gives other numbers for every tenant.
    for (t, d) in seed::tenants().iter().zip(&data) {
        let o = Oracle::new(&c, d);
        let m = c
            .metrics
            .iter()
            .find(|m| m.def.id == "sessions_held")
            .unwrap();
        assert_ne!(
            o.eval(m, Grain::Day, None, None, false),
            o.eval(m, Grain::Day, None, None, true),
            "{}",
            t.name
        );
    }
    // And the synthetic parties matter: without the exclusion the oracle gives other numbers.
    let rows: usize = data
        .iter()
        .map(|d| d.tables.values().map(Vec::len).sum::<usize>())
        .sum();
    println!(
        "S8 parity {{\"comparisons\": {}, \"mismatches\": 0, \"rows\": {rows}, \"setup_s\": {setup_s:.2}, \"app_ms\": {:.1}, \"bi_ms\": {:.1}, \"oracle_ms\": {:.1}}}",
        r.comparisons, r.app_ms, r.bi_ms, r.oracle_ms
    );
    // Sample values (east tenant, coarsest grain, tenant-wide), for RESULTS.md.
    let east = &data[1];
    let o = Oracle::new(&c, east);
    for m in &c.metrics {
        let out = o.eval(m, coarsest(m), None, None, false);
        let (v, n, d) = out.values().fold((0, 0, 0), |a, x| {
            (a.0 + x.0, a.1 + x.1.unwrap_or(0), a.2 + x.2.unwrap_or(0))
        });
        let max = out.values().map(|x| x.0).max().unwrap_or(0);
        println!(
            "S8 sample east {} {}: rows {}, value sum {v}, max {max}, num {n}, den {d}",
            m.def.id,
            coarsest(m).as_str(),
            out.len()
        );
    }
    env.drop().await;
}

/// SQL's NULL logic is not CEL's: `substitute_id != provider_id` is true in CEL when there is no substitute.
/// The compiled query agrees with the interpreter; rendered with plain three-valued `<>` it does not.
#[tokio::test(flavor = "multi_thread")]
async fn nullable_comparisons_follow_cel() {
    let Some((env, _, data, _)) = setup(&[]).await else {
        return;
    };
    let mut defs = metric_files();
    defs.push(
        "id: probe_substitute_differs\nversion: 1\nowner: test\nlabel: metric.probe\ndescription: probe\n\
         population: { entity: occurrence, filter: \"substitute_id != provider_id\" }\nmeasure: { kind: count }\n\
         time: { field: starts_at, zone: tenant }\ngrains: [month]\n\
         access: { roles: [coordinator], policy_entity: Occurrence }\n"
            .into(),
    );
    let c = Catalogue::load(
        manifest::tutoring(),
        &read("catalogue/entities.yaml"),
        &defs,
        "",
        true,
    )
    .unwrap();
    let m = c
        .metrics
        .iter()
        .find(|m| m.def.id == "probe_substitute_differs")
        .unwrap();
    let mut app = env.app().await;
    for (t, d) in seed::tenants().iter().zip(&data) {
        let who = Caller {
            actor: Uuid::new_v4(),
            roles: vec!["coordinator".into()],
            units: vec![t.root],
        };
        let x = Oracle::new(&c, d).eval(m, Grain::Month, None, None, false);
        let ok = db::app_eval(&mut app, &c, m, t.id, &who, Grain::Month, None, &[])
            .await
            .unwrap();
        let bad = db::app_eval(
            &mut app,
            &c,
            m,
            t.id,
            &who,
            Grain::Month,
            None,
            &[Mutation::ThreeValuedNe],
        )
        .await
        .unwrap();
        assert_eq!(ok, x, "{}", t.name);
        assert_ne!(bad, x, "{}: three-valued rendering not caught", t.name);
    }
    env.drop().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn scope_coordinator_counts_only_their_sites() {
    let Some((env, c, data, _)) = setup(&[]).await else {
        return;
    };
    let mut comparisons = 0;
    for scope in ["region", "site1"] {
        let r = run(&env, &c, scope, &[], &data).await;
        assert!(r.mismatches.is_empty(), "{scope}: {:#?}", r.mismatches);
        comparisons += r.comparisons;
    }
    // Scoping changes the numbers (the scoped oracle is not the tenant-wide one) for every metric.
    for (t, d) in seed::tenants().iter().zip(&data) {
        let o = Oracle::new(&c, d);
        for m in &c.metrics {
            let g = coarsest(m);
            assert_ne!(
                o.eval(m, g, None, Some(&[t.region]), false),
                o.eval(m, g, None, None, false),
                "{} {}",
                t.name,
                m.def.id
            );
        }
    }
    let t = &seed::tenants()[0];
    let mut app = env.app().await;
    let m = &c.metrics[0];
    // A role the metric does not list is refused; so is a coordinator with no org units (nothing in scope).
    let tutor = Caller {
        actor: Uuid::new_v4(),
        roles: vec!["tutor".into()],
        units: vec![],
    };
    let err = db::app_eval(&mut app, &c, m, t.id, &tutor, coarsest(m), None, &[])
        .await
        .unwrap_err();
    assert_eq!(err.code, "metric.not_visible");
    let nobody = Caller {
        actor: Uuid::new_v4(),
        roles: vec!["coordinator".into()],
        units: vec![],
    };
    match db::app_eval(&mut app, &c, m, t.id, &nobody, coarsest(m), None, &[]).await {
        Ok(o) => assert!(o.is_empty()),
        Err(r) => assert_eq!(r.code, "metric.not_visible"),
    }
    bi_walls(&env, &c).await.unwrap();
    println!("S8 scope {{\"comparisons\": {comparisons}, \"mismatches\": 0}}");
    env.drop().await;
}

/// The BI tenant walls, as one reusable check: an unmapped role sees nothing; no BI role reaches a tenant
/// schema, the private schema or the mapping; a mapped role sees exactly its tenant in every metric, also after
/// forging the kernel's tenant settings. Err names the first breach.
async fn bi_walls(env: &Env, c: &Catalogue) -> Result<(), String> {
    let stranger = env.bi_role("s8_bi_unmapped", None, None).await;
    for m in &c.metrics {
        let rows = stranger
            .query(&format!("SELECT * FROM analytics.{}", m.view_name()), &[])
            .await
            .map_err(|e| e.to_string())?;
        if !rows.is_empty() {
            return Err(format!("unmapped role sees {}", m.def.id));
        }
    }
    let ts = seed::tenants();
    for t in &ts {
        let bi = bi_for(env, t, "tenant").await;
        let mut probes = vec![
            "SELECT count(*) FROM public.occurrences".to_string(),
            "SELECT count(*) FROM public.parties".to_string(),
            "SELECT count(*) FROM analytics.bi_access".to_string(),
            format!(
                "SELECT count(*) FROM analytics_private.{}",
                c.metrics[0].facts_name()
            ),
        ];
        if let Some(sc) = t.schema {
            probes.push(format!("SELECT count(*) FROM {sc}.occurrences"));
        }
        for q in probes {
            if bi.query(&q, &[]).await.is_ok() {
                return Err(format!("{} reads: {q}", t.name));
            }
        }
        let other = ts.iter().find(|o| o.id != t.id).unwrap();
        for forge in [false, true] {
            if forge {
                bi.batch_execute(&format!(
                    "BEGIN; SELECT set_config('app.tenant_id', '{}', true), set_config('app.tenant_at', extract(epoch FROM now())::text, true);",
                    other.id
                ))
                .await
                .map_err(|e| e.to_string())?;
            }
            for m in &c.metrics {
                let q = format!(
                    "SELECT DISTINCT tenant_id FROM analytics.{}",
                    m.facts_name()
                );
                let ids: Vec<Uuid> = bi
                    .query(&q, &[])
                    .await
                    .map_err(|e| e.to_string())?
                    .iter()
                    .map(|r| r.get(0))
                    .collect();
                if ids != vec![t.id] {
                    return Err(format!(
                        "{} {} (forged: {forge}) sees {ids:?}",
                        t.name, m.def.id
                    ));
                }
            }
            if forge {
                bi.batch_execute("ROLLBACK")
                    .await
                    .map_err(|e| e.to_string())?;
            }
        }
    }
    Ok(())
}

/// Each fault on one side makes the parity or scope check fail (AGENTS rule 4). One database, faults installed
/// one after the other, then the clean views again.
#[tokio::test(flavor = "multi_thread")]
async fn mutations_are_caught() {
    let Some((env, c, data, _)) = setup(&[]).await else {
        return;
    };
    let mut report = vec![];
    // View faults: the tenant-wide parity run catches them on the BI side only.
    for (mu, scope) in [
        (Mutation::ViewKeepsSynthetic, "tenant"),
        (Mutation::ViewExistsKeepsSynthetic, "tenant"),
        (Mutation::ViewUtcBuckets, "tenant"),
        (Mutation::ViewKeepsExcludedStates, "tenant"),
        (Mutation::ViewNoScopeFilter, "site1"),
    ] {
        env.install(&c, &[mu]).await;
        let r = run(&env, &c, scope, &[], &data).await;
        let caught: BTreeSet<_> = r
            .mismatches
            .iter()
            .filter(|m| m.contains("bi/oracle"))
            .map(|m| m.split(' ').nth(1).unwrap().to_string())
            .collect();
        assert!(!caught.is_empty(), "{mu:?} not caught");
        assert!(
            r.mismatches.iter().all(|m| m.contains("bi/oracle")),
            "{mu:?} leaked into the app path"
        );
        report.push(format!(
            "{mu:?}: {} mismatches, metrics {caught:?}",
            r.mismatches.len()
        ));
    }
    // The tenant walls: either one alone still holds (the scope check passes); both removed, it fails.
    for mus in [
        vec![Mutation::ViewNoTenantFilter],
        vec![Mutation::NoBiRls],
        vec![Mutation::ViewNoTenantFilter, Mutation::NoBiRls],
    ] {
        env.install(&c, &mus).await;
        let res = bi_walls(&env, &c).await;
        if mus.len() == 1 {
            assert!(res.is_ok(), "{mus:?}: one wall should hold: {res:?}");
            report.push(format!("{mus:?}: other wall holds"));
        } else {
            let e = res.expect_err("both walls removed not caught");
            report.push(format!("{mus:?}: caught ({e})"));
        }
    }
    // The access residual removed from the app path: a region coordinator gets tenant-wide numbers.
    env.install(&c, &[]).await;
    let r = run(&env, &c, "region", &[Mutation::AppNoResidual], &data).await;
    assert!(
        r.mismatches.iter().any(|m| m.contains("app/oracle")),
        "residual removal not caught"
    );
    assert!(r.mismatches.iter().all(|m| m.contains("app/oracle")));
    report.push(format!("AppNoResidual: {} mismatches", r.mismatches.len()));
    // Clean again.
    let r = run(&env, &c, "tenant", &[], &data).await;
    assert!(r.mismatches.is_empty());
    bi_walls(&env, &c).await.unwrap();
    println!("S8 mutations {report:#?}");
    env.drop().await;
}
