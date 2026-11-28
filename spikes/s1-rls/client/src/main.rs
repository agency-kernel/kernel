//! Spike S1 load client: mixed traffic through PgBouncer (transaction mode), tenant context set per
//! transaction, every returned row checked against the expected tenant, plus cross-tenant attacks.
use std::sync::atomic::{AtomicU64, Ordering::Relaxed};
use std::sync::Arc;
use std::time::{Duration, Instant};

use chrono::{TimeZone, Utc};
use hdrhistogram::Histogram;
use rand::{rngs::StdRng, Rng, SeedableRng};
use sqlx::postgres::{PgPoolOptions, PgRow};
use sqlx::{PgPool, Postgres, Row, Transaction};
use uuid::Uuid;

const CLASSES: [&str; 3] = ["small", "medium", "large"];
const OPS: [&str; 6] = ["list", "detail", "party", "insert", "update", "attack"];

struct Tenant {
    no: i32,
    id: Uuid,
    occ: i64,
    parties: i64,
}

#[derive(Default)]
struct Counters {
    started: AtomicU64,
    finished: AtomicU64,
    rows_checked: AtomicU64,
    leaks: AtomicU64,
    attacks: AtomicU64,
    attack_failures: AtomicU64,
    missing: AtomicU64,
    errors: AtomicU64,
    busy: AtomicU64,
}

fn det(s: &str) -> Uuid {
    Uuid::parse_str(&format!("{:x}", md5::compute(s))).unwrap()
}

fn env_or(k: &str, d: &str) -> String {
    std::env::var(k).unwrap_or_else(|_| d.to_string())
}

/// Opens a transaction and sets the tenant context the way the kernel would: transaction-local only.
async fn begin(app: &PgPool, t: &Tenant) -> anyhow::Result<(Transaction<'static, Postgres>, String)> {
    let mut tx = app.begin().await?;
    let row = sqlx::query(
        "SELECT set_config('app.tenant_id', $1, true), \
                set_config('app.tenant_at', extract(epoch FROM now())::text, true), \
                set_config('search_path', coalesce(schema_name || ', public', 'public'), true), \
                placement FROM public.tenants WHERE id = $2",
    )
    .bind(t.id.to_string())
    .bind(t.id)
    .fetch_one(&mut *tx)
    .await?;
    Ok((tx, row.get::<String, _>(3)))
}

fn check(rows: &[PgRow], t: &Tenant, c: &Counters) {
    c.rows_checked.fetch_add(rows.len() as u64, Relaxed);
    for r in rows {
        if r.get::<Uuid, _>(0) != t.id {
            c.leaks.fetch_add(1, Relaxed);
        }
    }
}

fn random_before(rng: &mut StdRng) -> chrono::DateTime<Utc> {
    Utc.timestamp_opt(1_704_067_200 + rng.gen_range(0..94_608_000), 0).unwrap()
}

// Normal queries carry an explicit tenant predicate (the kernel's query layer always adds it); RLS is the
// second wall. Without it, generic plans inherit the row estimate of whichever tenant planned first.
const LIST: &str = "SELECT tenant_id, id, starts_at, status, title FROM occurrences \
                    WHERE tenant_id = $2 AND starts_at < $1 ORDER BY starts_at DESC LIMIT 50";
// RLS-only variant, used by the attacks: the wall must hold even when the predicate is missing.
const LIST_RLS_ONLY: &str = "SELECT tenant_id, id, starts_at, status, title FROM occurrences \
                    WHERE starts_at < $1 ORDER BY starts_at DESC LIMIT 50";

async fn op(kind: usize, app: &PgPool, t: &Tenant, all: &[Tenant], rng: &mut StdRng, c: &Counters) -> anyhow::Result<()> {
    match kind {
        0 => {
            let (mut tx, _) = begin(app, t).await?;
            let rows = sqlx::query(LIST).bind(random_before(rng)).bind(t.id).fetch_all(&mut *tx).await?;
            check(&rows, t, c);
            tx.commit().await?;
        }
        1 => {
            let id = det(&format!("{}:{}", t.no, rng.gen_range(1..=t.occ)));
            let (mut tx, _) = begin(app, t).await?;
            let o = sqlx::query("SELECT tenant_id, id, status, title, data FROM occurrences WHERE tenant_id = $2 AND id = $1")
                .bind(id).bind(t.id).fetch_all(&mut *tx).await?;
            if o.is_empty() {
                c.missing.fetch_add(1, Relaxed);
            }
            check(&o, t, c);
            let p = sqlx::query("SELECT tenant_id, id, party_id, role, attendance FROM participations WHERE tenant_id = $2 AND occurrence_id = $1")
                .bind(id).bind(t.id).fetch_all(&mut *tx).await?;
            check(&p, t, c);
            tx.commit().await?;
        }
        2 => {
            let pid = det(&format!("p{}:{}", t.no, rng.gen_range(0..t.parties)));
            let (mut tx, _) = begin(app, t).await?;
            let rows = sqlx::query("SELECT tenant_id, id, occurrence_id, role FROM participations \
                                    WHERE tenant_id = $2 AND party_id = $1 ORDER BY occurrence_id LIMIT 50")
                .bind(pid).bind(t.id).fetch_all(&mut *tx).await?;
            check(&rows, t, c);
            tx.commit().await?;
        }
        3 => {
            let (mut tx, placement) = begin(app, t).await?;
            if placement == "moving" {
                c.busy.fetch_add(1, Relaxed);
                tx.rollback().await?;
                return Ok(());
            }
            let oid = Uuid::new_v4();
            sqlx::query("INSERT INTO occurrences (tenant_id, id, starts_at, ends_at, status, title) \
                         VALUES ($1, $2, now(), now() + interval '1 hour', 'planned', 'New')")
                .bind(t.id).bind(oid).execute(&mut *tx).await?;
            let pid = det(&format!("p{}:{}", t.no, rng.gen_range(0..t.parties)));
            sqlx::query("INSERT INTO participations (tenant_id, id, occurrence_id, party_id, role, attendance) \
                         SELECT $1, gen_random_uuid(), $2, $3, r, 'expected' \
                         FROM unnest(ARRAY['provider','beneficiary','beneficiary']) r")
                .bind(t.id).bind(oid).bind(pid).execute(&mut *tx).await?;
            tx.commit().await?;
        }
        4 => {
            let (mut tx, placement) = begin(app, t).await?;
            if placement == "moving" {
                c.busy.fetch_add(1, Relaxed);
                tx.rollback().await?;
                return Ok(());
            }
            let id = det(&format!("{}:{}", t.no, rng.gen_range(1..=t.occ)));
            let status = ["planned", "done", "cancelled"][rng.gen_range(0..3)];
            let r = sqlx::query("UPDATE occurrences SET status = $2, updated_at = now() WHERE tenant_id = $3 AND id = $1")
                .bind(id).bind(status).bind(t.id).execute(&mut *tx).await?;
            if r.rows_affected() == 0 {
                c.missing.fetch_add(1, Relaxed);
            }
            tx.commit().await?;
        }
        _ => attack(app, t, all, rng, c).await?,
    }
    Ok(())
}

/// Each attack must find nothing, change nothing, or be refused.
async fn attack(app: &PgPool, t: &Tenant, all: &[Tenant], rng: &mut StdRng, c: &Counters) -> anyhow::Result<()> {
    let o = loop {
        let cand = &all[rng.gen_range(0..all.len())];
        if cand.id != t.id {
            break cand;
        }
    };
    let foreign = det(&format!("{}:{}", o.no, rng.gen_range(1..=o.occ)));
    c.attacks.fetch_add(1, Relaxed);
    let bad = match rng.gen_range(0..5) {
        // read another tenant's record by id
        0 => {
            let (mut tx, _) = begin(app, t).await?;
            let a = sqlx::query("SELECT tenant_id FROM occurrences WHERE id = $1").bind(foreign).fetch_all(&mut *tx).await?;
            let b = sqlx::query("SELECT tenant_id FROM participations WHERE occurrence_id = $1").bind(foreign).fetch_all(&mut *tx).await?;
            tx.commit().await?;
            !a.is_empty() || !b.is_empty()
        }
        // write a row stamped with another tenant's id
        1 => {
            let (mut tx, _) = begin(app, t).await?;
            let r = sqlx::query("INSERT INTO occurrences (tenant_id, id, starts_at, ends_at, status, title) \
                                 VALUES ($1, gen_random_uuid(), now(), now(), 'planned', 'attack')")
                .bind(o.id).execute(&mut *tx).await;
            tx.rollback().await.ok();
            match r {
                Ok(_) => true,
                Err(e) => e.as_database_error().and_then(|d| d.code()).as_deref() != Some("42501"),
            }
        }
        // update another tenant's record
        2 => {
            let (mut tx, _) = begin(app, t).await?;
            let r = sqlx::query("UPDATE occurrences SET title = 'attack' WHERE id = $1").bind(foreign).execute(&mut *tx).await?;
            tx.rollback().await?;
            r.rows_affected() > 0
        }
        // no tenant context at all, on a pooled connection another tenant just used
        3 => {
            let mut tx = app.begin().await?;
            let a = sqlx::query(LIST_RLS_ONLY).bind(random_before(rng)).fetch_all(&mut *tx).await?;
            tx.commit().await?;
            !a.is_empty()
        }
        // ask for another tenant explicitly
        _ => {
            let (mut tx, _) = begin(app, t).await?;
            let a = sqlx::query("SELECT tenant_id FROM occurrences WHERE tenant_id = $1 ORDER BY starts_at DESC LIMIT 50")
                .bind(o.id).fetch_all(&mut *tx).await?;
            tx.commit().await?;
            !a.is_empty()
        }
    };
    if bad {
        c.attack_failures.fetch_add(1, Relaxed);
    }
    Ok(())
}

async fn worker(wid: u64, app: PgPool, all: Arc<Vec<Tenant>>, by_class: Arc<[Vec<usize>; 3]>, c: Arc<Counters>, target: u64) -> Vec<Histogram<u64>> {
    let mut rng = StdRng::seed_from_u64(wid * 7919 + 17);
    let mut h: Vec<Histogram<u64>> = (0..18).map(|_| Histogram::new_with_bounds(1, 120_000_000, 3).unwrap()).collect();
    loop {
        if c.started.fetch_add(1, Relaxed) >= target {
            break;
        }
        let r: f64 = rng.gen();
        let class = if r < 0.4 { 0 } else if r < 0.7 { 1 } else { 2 };
        let t = &all[by_class[class][rng.gen_range(0..by_class[class].len())]];
        let kind = match rng.gen_range(0..100) {
            0..=34 => 0,
            35..=59 => 1,
            60..=74 => 2,
            75..=82 => 3,
            83..=94 => 4,
            _ => 5,
        };
        let start = Instant::now();
        match op(kind, &app, t, &all, &mut rng, &c).await {
            Ok(()) => {
                h[kind * 3 + class].record((start.elapsed().as_micros() as u64).max(1)).ok();
            }
            Err(e) => {
                if c.errors.fetch_add(1, Relaxed) < 20 {
                    eprintln!("error op={} tenant={}: {e}", OPS[kind], t.no);
                }
            }
        }
        c.finished.fetch_add(1, Relaxed);
    }
    h
}

#[tokio::main]
async fn main() -> anyhow::Result<()> {
    let admin_url = env_or("ADMIN_URL", "postgres://postgres:admin@127.0.0.1:55432/spike");
    let app_url = env_or("APP_URL", "postgres://app:app@127.0.0.1:56432/spike");
    let target: u64 = env_or("REQUESTS", "100000").parse()?;
    let workers: u64 = env_or("WORKERS", "32").parse()?;
    let out = env_or("OUT", "results.json");

    let admin = PgPoolOptions::new().max_connections(2).connect(&admin_url).await?;
    let rows = sqlx::query("SELECT no, id, size_class, occ_count::bigint, parties::bigint FROM tenants ORDER BY no")
        .fetch_all(&admin).await?;
    let mut by_class: [Vec<usize>; 3] = Default::default();
    let all: Vec<Tenant> = rows.iter().enumerate().map(|(i, r)| {
        let cls: String = r.get(2);
        by_class[CLASSES.iter().position(|c| *c == cls).unwrap()].push(i);
        Tenant { no: r.get(0), id: r.get(1), occ: r.get(3), parties: r.get(4) }
    }).collect();
    let (all, by_class) = (Arc::new(all), Arc::new(by_class));

    let app = PgPoolOptions::new()
        .max_connections(workers as u32)
        .test_before_acquire(false)
        .connect(&app_url).await?;
    let c = Arc::new(Counters::default());
    let t0 = Instant::now();

    let pc = c.clone();
    let progress = tokio::spawn(async move {
        loop {
            tokio::time::sleep(Duration::from_secs(30)).await;
            let done = pc.finished.load(Relaxed);
            println!("[{:>6.0}s] {done} done, {:.0}/s, leaks {}, attack failures {}, errors {}, busy {}",
                t0.elapsed().as_secs_f64(), done as f64 / t0.elapsed().as_secs_f64(),
                pc.leaks.load(Relaxed), pc.attack_failures.load(Relaxed), pc.errors.load(Relaxed), pc.busy.load(Relaxed));
        }
    });

    let handles: Vec<_> = (0..workers).map(|w| tokio::spawn(worker(w, app.clone(), all.clone(), by_class.clone(), c.clone(), target))).collect();
    let mut merged: Vec<Histogram<u64>> = (0..18).map(|_| Histogram::new_with_bounds(1, 120_000_000, 3).unwrap()).collect();
    for h in handles {
        for (i, x) in h.await?.into_iter().enumerate() {
            merged[i].add(&x)?;
        }
    }
    progress.abort();
    let secs = t0.elapsed().as_secs_f64();

    let ms = |v: u64| v as f64 / 1000.0;
    let mut table = vec![];
    println!("\n{:<7} {:<7} {:>9} {:>8} {:>8} {:>8} {:>9}", "op", "class", "count", "p50 ms", "p95 ms", "p99 ms", "max ms");
    for (k, opn) in OPS.iter().enumerate() {
        for (ci, cl) in CLASSES.iter().enumerate() {
            let h = &merged[k * 3 + ci];
            if h.len() == 0 {
                continue;
            }
            println!("{:<7} {:<7} {:>9} {:>8.2} {:>8.2} {:>8.2} {:>9.2}", opn, cl, h.len(),
                ms(h.value_at_quantile(0.5)), ms(h.value_at_quantile(0.95)), ms(h.value_at_quantile(0.99)), ms(h.max()));
            table.push(serde_json::json!({"op": opn, "class": cl, "count": h.len(),
                "p50_ms": ms(h.value_at_quantile(0.5)), "p95_ms": ms(h.value_at_quantile(0.95)),
                "p99_ms": ms(h.value_at_quantile(0.99)), "max_ms": ms(h.max())}));
        }
    }
    let summary = serde_json::json!({
        "requests": c.finished.load(Relaxed), "seconds": secs, "rate_per_s": c.finished.load(Relaxed) as f64 / secs,
        "workers": workers, "rows_checked": c.rows_checked.load(Relaxed), "leaks": c.leaks.load(Relaxed),
        "attacks": c.attacks.load(Relaxed), "attack_failures": c.attack_failures.load(Relaxed),
        "missing": c.missing.load(Relaxed), "errors": c.errors.load(Relaxed), "busy_rejected_writes": c.busy.load(Relaxed),
        "latency": table,
    });
    println!("\n{}", serde_json::to_string_pretty(&summary)?.lines().take(12).collect::<Vec<_>>().join("\n"));
    std::fs::write(&out, serde_json::to_string_pretty(&summary)?)?;
    Ok(())
}
