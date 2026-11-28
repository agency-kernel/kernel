//! Spike S1b load client. Same workload and checks as s1-client, but:
//! - every request is ONE network round trip: BEGIN, tenant context, queries and COMMIT are pipelined;
//! - placement (shared / moving / own schema) comes from an in-app cache refreshed every 500 ms,
//!   instead of a read of the tenants table in every transaction;
//! - new ids are UUIDv7 (time-ordered).
//! S1c additions:
//! - CTX=server (default): the first statement is `tenant_ctx($t, write)`, which sets the tenant, takes the
//!   per-tenant move lock for writes and sets search_path from the live placement. CTX=client: the S1b
//!   statement (search_path from the app cache), kept to measure the cost difference.
//! - a lost connection (pooler or server restart, killed backend) is reconnected with backoff and the request
//!   retried; it only counts as an error if it still fails after the retries.
use std::collections::HashMap;
use std::sync::atomic::{AtomicU64, Ordering::Relaxed};
use std::sync::{Arc, RwLock};
use std::time::{Duration, Instant};

use chrono::{TimeZone, Utc};
use hdrhistogram::Histogram;
use rand::{rngs::StdRng, Rng, SeedableRng};
use tokio_postgres::{error::SqlState, Client, NoTls, Row, Statement};
use uuid::Uuid;

const CLASSES: [&str; 3] = ["small", "medium", "large"];
const OPS: [&str; 6] = ["list", "detail", "party", "insert", "update", "attack"];

struct Tenant { no: i32, id: Uuid, occ: i64, parties: i64 }

#[derive(Clone)]
struct Place { placement: String, search_path: String }
type Cache = Arc<RwLock<HashMap<Uuid, Place>>>;

#[derive(Default)]
struct Counters {
    started: AtomicU64, finished: AtomicU64, rows_checked: AtomicU64, leaks: AtomicU64, attacks: AtomicU64,
    attack_failures: AtomicU64, missing: AtomicU64, errors: AtomicU64, busy: AtomicU64,
    retries: AtomicU64, reconnects: AtomicU64,
}

fn det(s: &str) -> Uuid { Uuid::parse_str(&format!("{:x}", md5::compute(s))).unwrap() }
fn env_or(k: &str, d: &str) -> String { std::env::var(k).unwrap_or_else(|_| d.to_string()) }

struct St {
    server_ctx: bool, ctx: Statement, ctx_r: Statement, ctx_w: Statement, list: Statement, list_rls: Statement, det_o: Statement, det_p: Statement, party: Statement,
    ins_o: Statement, ins_p: Statement, upd: Statement, a_read_o: Statement, a_read_p: Statement,
    a_ins: Statement, a_upd: Statement, a_explicit: Statement,
}

async fn prepare(c: &Client) -> anyhow::Result<St> {
    Ok(St {
        server_ctx: env_or("CTX", "server") == "server",
        ctx_r: c.prepare("SELECT tenant_ctx($1, false)").await?,
        ctx_w: c.prepare("SELECT tenant_ctx($1, true)").await?,
        ctx: c.prepare("SELECT set_config('app.tenant_id', $1, true), \
                        set_config('app.tenant_at', extract(epoch FROM now())::text, true), \
                        set_config('search_path', $2, true)").await?,
        list: c.prepare("SELECT tenant_id, id, starts_at, status, title FROM occurrences \
                         WHERE tenant_id = $2 AND starts_at < $1 ORDER BY starts_at DESC LIMIT 50").await?,
        list_rls: c.prepare("SELECT tenant_id, id, starts_at, status, title FROM occurrences \
                             WHERE starts_at < $1 ORDER BY starts_at DESC LIMIT 50").await?,
        det_o: c.prepare("SELECT tenant_id, id, status, title, data::text FROM occurrences WHERE tenant_id = $2 AND id = $1").await?,
        det_p: c.prepare("SELECT tenant_id, id, party_id, role, attendance FROM participations WHERE tenant_id = $2 AND occurrence_id = $1").await?,
        party: c.prepare("SELECT tenant_id, id, occurrence_id, role FROM participations \
                          WHERE tenant_id = $2 AND party_id = $1 ORDER BY occurrence_id LIMIT 50").await?,
        ins_o: c.prepare("INSERT INTO occurrences (tenant_id, id, starts_at, ends_at, status, title) \
                          VALUES ($1, $2, now(), now() + interval '1 hour', 'planned', 'New')").await?,
        ins_p: c.prepare("INSERT INTO participations (tenant_id, id, occurrence_id, party_id, role, attendance) \
                          VALUES ($1, $3, $2, $4, 'provider', 'expected'), ($1, $5, $2, $4, 'beneficiary', 'expected'), \
                                 ($1, $6, $2, $4, 'beneficiary', 'expected')").await?,
        upd: c.prepare("UPDATE occurrences SET status = $2, updated_at = now() WHERE tenant_id = $3 AND id = $1").await?,
        a_read_o: c.prepare("SELECT tenant_id FROM occurrences WHERE id = $1").await?,
        a_read_p: c.prepare("SELECT tenant_id FROM participations WHERE occurrence_id = $1").await?,
        a_ins: c.prepare("INSERT INTO occurrences (tenant_id, id, starts_at, ends_at, status, title) \
                          VALUES ($1, $2, now(), now(), 'planned', 'attack')").await?,
        a_upd: c.prepare("UPDATE occurrences SET title = 'attack' WHERE id = $1").await?,
        a_explicit: c.prepare("SELECT tenant_id FROM occurrences WHERE tenant_id = $1 ORDER BY starts_at DESC LIMIT 50").await?,
    })
}

fn check(rows: &[Row], t: &Tenant, c: &Counters) {
    c.rows_checked.fetch_add(rows.len() as u64, Relaxed);
    for r in rows { if r.get::<_, Uuid>(0) != t.id { c.leaks.fetch_add(1, Relaxed); } }
}

fn before(rng: &mut StdRng) -> chrono::DateTime<Utc> {
    Utc.timestamp_opt(1_704_067_200 + rng.gen_range(0..94_608_000), 0).unwrap()
}

async fn op(kind: usize, db: &Client, s: &St, t: &Tenant, all: &[Tenant], cache: &Cache, rng: &mut StdRng, c: &Counters) -> anyhow::Result<()> {
    let place = cache.read().unwrap().get(&t.id).cloned().unwrap();
    let tid = t.id.to_string();
    let sp = place.search_path.as_str();
    let tid_s = tid.as_str();
    let tid_u = t.id;
    let cq: [&(dyn tokio_postgres::types::ToSql + Sync); 2] = [&tid_s, &sp];
    let cs: [&(dyn tokio_postgres::types::ToSql + Sync); 1] = [&tid_u];
    let ((cr, pr), (cw, pw)): ((&Statement, &[&(dyn tokio_postgres::types::ToSql + Sync)]), (&Statement, &[&(dyn tokio_postgres::types::ToSql + Sync)])) =
        if s.server_ctx { ((&s.ctx_r, &cs[..]), (&s.ctx_w, &cs[..])) } else { ((&s.ctx, &cq[..]), (&s.ctx, &cq[..])) };
    match kind {
        0 => {
            let b = before(rng);
            let q2: [&(dyn tokio_postgres::types::ToSql + Sync); 2] = [&b, &t.id];
            let (x, y, r, z) = tokio::join!(db.batch_execute("BEGIN"), db.query(cr, pr),
                                            db.query(&s.list, &q2), db.batch_execute("COMMIT"));
            x?; y?; z?; check(&r?, t, c);
        }
        1 => {
            let id = det(&format!("{}:{}", t.no, rng.gen_range(1..=t.occ)));
            let q4: [&(dyn tokio_postgres::types::ToSql + Sync); 2] = [&id, &t.id];
            let q5: [&(dyn tokio_postgres::types::ToSql + Sync); 2] = [&id, &t.id];
            let (x, y, o, p, z) = tokio::join!(db.batch_execute("BEGIN"), db.query(cr, pr),
                db.query(&s.det_o, &q4), db.query(&s.det_p, &q5), db.batch_execute("COMMIT"));
            x?; y?; z?;
            let o = o?;
            if o.is_empty() { c.missing.fetch_add(1, Relaxed); }
            check(&o, t, c); check(&p?, t, c);
        }
        2 => {
            let pid = det(&format!("p{}:{}", t.no, rng.gen_range(0..t.parties)));
            let q7: [&(dyn tokio_postgres::types::ToSql + Sync); 2] = [&pid, &t.id];
            let (x, y, r, z) = tokio::join!(db.batch_execute("BEGIN"), db.query(cr, pr),
                                            db.query(&s.party, &q7), db.batch_execute("COMMIT"));
            x?; y?; z?; check(&r?, t, c);
        }
        3 | 4 if !s.server_ctx && place.placement == "moving" => { c.busy.fetch_add(1, Relaxed); }
        3 => {
            let oid = Uuid::now_v7();
            let (p1, p2, p3) = (Uuid::now_v7(), Uuid::now_v7(), Uuid::now_v7());
            let pid = det(&format!("p{}:{}", t.no, rng.gen_range(0..t.parties)));
            let q9: [&(dyn tokio_postgres::types::ToSql + Sync); 2] = [&t.id, &oid];
            let q10: [&(dyn tokio_postgres::types::ToSql + Sync); 6] = [&t.id, &oid, &p1, &pid, &p2, &p3];
            let (x, y, a, b, z) = tokio::join!(db.batch_execute("BEGIN"), db.query(cw, pw),
                db.execute(&s.ins_o, &q9), db.execute(&s.ins_p, &q10),
                db.batch_execute("COMMIT"));
            x?; y?; a?; b?; z?;
        }
        4 => {
            let id = det(&format!("{}:{}", t.no, rng.gen_range(1..=t.occ)));
            let st = ["planned", "done", "cancelled"][rng.gen_range(0..3)];
            let q12: [&(dyn tokio_postgres::types::ToSql + Sync); 3] = [&id, &st, &t.id];
            let (x, y, n, z) = tokio::join!(db.batch_execute("BEGIN"), db.query(cw, pw),
                                            db.execute(&s.upd, &q12), db.batch_execute("COMMIT"));
            x?; y?; z?;
            if n? == 0 { c.missing.fetch_add(1, Relaxed); }
        }
        _ => {
            let o = loop { let x = &all[rng.gen_range(0..all.len())]; if x.id != t.id { break x; } };
            let foreign = det(&format!("{}:{}", o.no, rng.gen_range(1..=o.occ)));
            c.attacks.fetch_add(1, Relaxed);
            let bad = match rng.gen_range(0..5) {
                0 => {
                    let q14: [&(dyn tokio_postgres::types::ToSql + Sync); 1] = [&foreign];
                    let q15: [&(dyn tokio_postgres::types::ToSql + Sync); 1] = [&foreign];
                    let (x, y, a, b, z) = tokio::join!(db.batch_execute("BEGIN"), db.query(cr, pr),
                        db.query(&s.a_read_o, &q14), db.query(&s.a_read_p, &q15), db.batch_execute("COMMIT"));
                    x?; y?; z?; !a?.is_empty() || !b?.is_empty()
                }
                1 => {
                    let nid = Uuid::now_v7();
                    let q17: [&(dyn tokio_postgres::types::ToSql + Sync); 2] = [&o.id, &nid];
                    let (x, y, a, z) = tokio::join!(db.batch_execute("BEGIN"), db.query(cw, pw),
                        db.execute(&s.a_ins, &q17), db.batch_execute("ROLLBACK"));
                    x?; y?; z?;
                    match a { Ok(_) => true, Err(e) => e.code() != Some(&SqlState::INSUFFICIENT_PRIVILEGE) }
                }
                2 => {
                    let q19: [&(dyn tokio_postgres::types::ToSql + Sync); 1] = [&foreign];
                    let (x, y, a, z) = tokio::join!(db.batch_execute("BEGIN"), db.query(cw, pw),
                        db.execute(&s.a_upd, &q19), db.batch_execute("ROLLBACK"));
                    x?; y?; z?; a? > 0
                }
                3 => {
                    let b = before(rng);
                    let q20: [&(dyn tokio_postgres::types::ToSql + Sync); 1] = [&b];
                    let (x, a, z) = tokio::join!(db.batch_execute("BEGIN"), db.query(&s.list_rls, &q20), db.batch_execute("COMMIT"));
                    x?; z?; !a?.is_empty()
                }
                _ => {
                    let q22: [&(dyn tokio_postgres::types::ToSql + Sync); 1] = [&o.id];
                    let (x, y, a, z) = tokio::join!(db.batch_execute("BEGIN"), db.query(cr, pr),
                        db.query(&s.a_explicit, &q22), db.batch_execute("COMMIT"));
                    x?; y?; z?; !a?.is_empty()
                }
            };
            if bad { c.attack_failures.fetch_add(1, Relaxed); }
        }
    }
    Ok(())
}

enum Fail { Busy, Conn, Other }

/// Busy = the tenant is being moved (refused at once, not retried here). Conn = the connection or its server
/// session is gone (pooler restart, killed backend, failover): reconnect and retry. Anything else is an error.
fn classify(e: &anyhow::Error, db: &Client) -> Fail {
    if let Some(pe) = e.downcast_ref::<tokio_postgres::Error>() {
        if let Some(code) = pe.code() {
            let c = code.code();
            if c == "AP503" { return Fail::Busy; }
            if c.starts_with("08") || matches!(c, "57P01" | "57P02" | "57P03") { return Fail::Conn; }
        }
        if pe.is_closed() { return Fail::Conn; }
    }
    if db.is_closed() { Fail::Conn } else { Fail::Other }
}

async fn connect(url: &str, c: &Counters) -> anyhow::Result<(Client, St)> {
    let mut wait = Duration::from_millis(50);
    let deadline = Instant::now() + Duration::from_secs(90);
    loop {
        let r = async {
            let (db, conn) = tokio_postgres::connect(url, NoTls).await?;
            tokio::spawn(async move { let _ = conn.await; });
            let s = prepare(&db).await?;
            anyhow::Ok((db, s))
        }.await;
        match r {
            Ok(x) => return Ok(x),
            Err(e) if Instant::now() < deadline => {
                c.reconnects.fetch_add(1, Relaxed);
                if c.reconnects.load(Relaxed) < 5 { eprintln!("reconnect: {e}"); }
                tokio::time::sleep(wait).await;
                wait = (wait * 2).min(Duration::from_secs(2));
            }
            Err(e) => return Err(e),
        }
    }
}

async fn worker(wid: u64, url: String, all: Arc<Vec<Tenant>>, by_class: Arc<[Vec<usize>; 3]>, cache: Cache, c: Arc<Counters>, target: u64) -> anyhow::Result<Vec<Histogram<u64>>> {
    let (mut db, mut s) = connect(&url, &c).await?;
    let mut rng = StdRng::seed_from_u64(wid * 7919 + 17);
    let mut h: Vec<Histogram<u64>> = (0..18).map(|_| Histogram::new_with_bounds(1, 120_000_000, 3).unwrap()).collect();
    loop {
        if c.started.fetch_add(1, Relaxed) >= target { break; }
        let r: f64 = rng.gen();
        let class = if r < 0.4 { 0 } else if r < 0.7 { 1 } else { 2 };
        let t = &all[by_class[class][rng.gen_range(0..by_class[class].len())]];
        let kind = match rng.gen_range(0..100) { 0..=34 => 0, 35..=59 => 1, 60..=74 => 2, 75..=82 => 3, 83..=94 => 4, _ => 5 };
        let start = Instant::now();
        // A write retried after a lost connection may have committed already (ambiguous commit). Here inserts
        // get fresh ids and updates are idempotent; the kernel uses idempotency keys for this.
        let mut attempt = 0;
        loop {
            match op(kind, &db, &s, t, &all, &cache, &mut rng, &c).await {
                Ok(()) => { h[kind * 3 + class].record((start.elapsed().as_micros() as u64).max(1)).ok(); break; }
                Err(e) => match classify(&e, &db) {
                    Fail::Busy => { c.busy.fetch_add(1, Relaxed); break; }
                    Fail::Conn if attempt < 3 => {
                        attempt += 1; c.retries.fetch_add(1, Relaxed);
                        if db.is_closed() || attempt > 1 { (db, s) = connect(&url, &c).await?; }
                    }
                    _ => {
                        if c.errors.fetch_add(1, Relaxed) < 20 { eprintln!("error op={} tenant={}: {e:?}", OPS[kind], t.no); }
                        break;
                    }
                },
            }
        }
        c.finished.fetch_add(1, Relaxed);
    }
    Ok(h)
}

async fn load_cache(admin: &Client) -> anyhow::Result<HashMap<Uuid, Place>> {
    Ok(admin.query("SELECT id, placement, coalesce(schema_name || ', public', 'public') FROM tenants", &[]).await?
        .iter().map(|r| (r.get(0), Place { placement: r.get(1), search_path: r.get(2) })).collect())
}

#[tokio::main]
async fn main() -> anyhow::Result<()> {
    let admin_url = env_or("ADMIN_URL", "host=127.0.0.1 port=55432 user=postgres password=admin dbname=spike");
    let app_url = env_or("APP_URL", "host=127.0.0.1 port=56432 user=app password=app dbname=spike");
    let target: u64 = env_or("REQUESTS", "100000").parse()?;
    let workers: u64 = env_or("WORKERS", "32").parse()?;
    let out = env_or("OUT", "results.json");

    let (admin, conn) = tokio_postgres::connect(&admin_url, NoTls).await?;
    tokio::spawn(async move { let _ = conn.await; });
    let rows = admin.query("SELECT no, id, size_class, occ_count::bigint, parties::bigint FROM tenants ORDER BY no", &[]).await?;
    let mut by_class: [Vec<usize>; 3] = Default::default();
    let all: Vec<Tenant> = rows.iter().enumerate().map(|(i, r)| {
        let cls: String = r.get(2);
        by_class[CLASSES.iter().position(|c| *c == cls).unwrap()].push(i);
        Tenant { no: r.get(0), id: r.get(1), occ: r.get(3), parties: r.get(4) }
    }).collect();
    let (all, by_class) = (Arc::new(all), Arc::new(by_class));

    // Placement cache: in production refreshed by a "tenant moved" event; here polled every 500 ms.
    let cache: Cache = Arc::new(RwLock::new(load_cache(&admin).await?));
    let cc = cache.clone();
    let refresher = tokio::spawn(async move {
        loop {
            tokio::time::sleep(Duration::from_millis(500)).await;
            if let Ok(m) = load_cache(&admin).await { *cc.write().unwrap() = m; }
        }
    });

    let c = Arc::new(Counters::default());
    let t0 = Instant::now();
    let pc = c.clone();
    let progress = tokio::spawn(async move {
        loop {
            tokio::time::sleep(Duration::from_secs(30)).await;
            let done = pc.finished.load(Relaxed);
            println!("[{:>6.0}s] {done} done, {:.0}/s, leaks {}, attack failures {}, errors {}, busy {}, retries {}, reconnects {}",
                t0.elapsed().as_secs_f64(), done as f64 / t0.elapsed().as_secs_f64(), pc.leaks.load(Relaxed),
                pc.attack_failures.load(Relaxed), pc.errors.load(Relaxed), pc.busy.load(Relaxed),
                pc.retries.load(Relaxed), pc.reconnects.load(Relaxed));
        }
    });
    let handles: Vec<_> = (0..workers).map(|w| tokio::spawn(worker(w, app_url.clone(), all.clone(), by_class.clone(), cache.clone(), c.clone(), target))).collect();
    let mut merged: Vec<Histogram<u64>> = (0..18).map(|_| Histogram::new_with_bounds(1, 120_000_000, 3).unwrap()).collect();
    for h in handles { for (i, x) in h.await??.into_iter().enumerate() { merged[i].add(&x)?; } }
    progress.abort(); refresher.abort();
    let secs = t0.elapsed().as_secs_f64();

    let ms = |v: u64| v as f64 / 1000.0;
    let mut table = vec![];
    println!("\n{:<7} {:<7} {:>9} {:>8} {:>8} {:>8} {:>9}", "op", "class", "count", "p50 ms", "p95 ms", "p99 ms", "max ms");
    for (k, opn) in OPS.iter().enumerate() {
        for (ci, cl) in CLASSES.iter().enumerate() {
            let h = &merged[k * 3 + ci];
            if h.len() == 0 { continue; }
            println!("{:<7} {:<7} {:>9} {:>8.2} {:>8.2} {:>8.2} {:>9.2}", opn, cl, h.len(), ms(h.value_at_quantile(0.5)),
                ms(h.value_at_quantile(0.95)), ms(h.value_at_quantile(0.99)), ms(h.max()));
            table.push(serde_json::json!({"op": opn, "class": cl, "count": h.len(), "p50_ms": ms(h.value_at_quantile(0.5)),
                "p95_ms": ms(h.value_at_quantile(0.95)), "p99_ms": ms(h.value_at_quantile(0.99)), "max_ms": ms(h.max())}));
        }
    }
    let summary = serde_json::json!({
        "client": "pipelined", "requests": c.finished.load(Relaxed), "seconds": secs,
        "rate_per_s": c.finished.load(Relaxed) as f64 / secs, "workers": workers,
        "rows_checked": c.rows_checked.load(Relaxed), "leaks": c.leaks.load(Relaxed), "attacks": c.attacks.load(Relaxed),
        "attack_failures": c.attack_failures.load(Relaxed), "missing": c.missing.load(Relaxed),
        "errors": c.errors.load(Relaxed), "busy_rejected_writes": c.busy.load(Relaxed),
        "retries": c.retries.load(Relaxed), "reconnects": c.reconnects.load(Relaxed),
        "ctx": env_or("CTX", "server"), "latency": table,
    });
    let s = serde_json::to_string_pretty(&serde_json::json!({ "rate_per_s": summary["rate_per_s"], "leaks": summary["leaks"],
        "attack_failures": summary["attack_failures"], "errors": summary["errors"], "missing": summary["missing"],
        "busy": summary["busy_rejected_writes"], "retries": summary["retries"], "reconnects": summary["reconnects"],
        "rows_checked": summary["rows_checked"] }))?;
    println!("\n{s}");
    std::fs::write(&out, serde_json::to_string_pretty(&summary)?)?;
    Ok(())
}
