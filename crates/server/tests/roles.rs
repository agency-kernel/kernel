//! The binary's three roles on a real database (ADR 027): `migrate` brings an empty database to this build's version
//! and exits 0 (and a second run applies nothing); `api` never migrates, answers `/livez` whatever the database, and
//! `/readyz` only once the database is reachable and migrated.
#![cfg(feature = "testkit")]

use std::io::{BufRead, BufReader, Read, Write};
use std::net::{TcpListener, TcpStream};
use std::process::{Child, Command, Stdio};
use std::sync::{Arc, Mutex, mpsc};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use kernel::testkit::TestDb;

const ORIGIN_HEADER: &str = "x-edge-origin";
const ORIGIN_SECRET: &str = "test-only-origin-secret-0123456789abcdef";

fn server() -> Command {
    let mut c = Command::new(env!("CARGO_BIN_EXE_server"));
    for v in [
        "AP_ROLE",
        "AP_PACKS_PATH",
        "DATABASE_URL",
        "MIGRATE_DATABASE_URL",
        "AP_ORIGIN_HEADER",
        "AP_ORIGIN_SECRET",
    ] {
        c.env_remove(v);
    }
    c
}

fn migrate(owner_url: &str) -> (Option<i32>, String) {
    let out = server()
        .args(["--role", "migrate"])
        .env("MIGRATE_DATABASE_URL", owner_url)
        // A branch's placeholder migration (lane P1) runs on this throwaway database; never in a deploy.
        .env("KERNEL_ALLOW_PLACEHOLDERS", "1")
        .output()
        .unwrap();
    (
        out.status.code(),
        String::from_utf8_lossy(&out.stderr).into(),
    )
}

struct Api {
    child: Child,
    addr: String,
}

impl Drop for Api {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

fn free_addr() -> String {
    let l = TcpListener::bind("127.0.0.1:0").unwrap();
    l.local_addr().unwrap().to_string()
}

fn api(database_url: &str) -> Api {
    api_with(database_url, None)
}

/// An api, optionally misconfigured with the owner's URL in its environment too.
fn api_with(database_url: &str, owner_url: Option<&str>) -> Api {
    let addr = free_addr();
    let mut c = server();
    if let Some(o) = owner_url {
        c.env("MIGRATE_DATABASE_URL", o);
    }
    let child = c
        .env("AP_ROLE", "api")
        .env("AP_ORIGIN_HEADER", ORIGIN_HEADER)
        .env("AP_ORIGIN_SECRET", ORIGIN_SECRET)
        .env("DATABASE_URL", database_url)
        .env("LISTEN", &addr)
        .stderr(Stdio::null())
        .spawn()
        .unwrap();
    let api = Api { child, addr };
    wait_until_listening(&api.addr);
    api
}

fn wait_until_listening(addr: &str) {
    let t = Instant::now();
    while TcpStream::connect(addr).is_err() {
        assert!(t.elapsed() < Duration::from_secs(30), "api did not listen");
        std::thread::sleep(Duration::from_millis(50));
    }
}

/// What a process writes on stderr, readable while it runs.
struct Said {
    text: Arc<Mutex<String>>,
    reader: JoinHandle<()>,
}

impl Said {
    fn by(child: &mut Child) -> Self {
        let text = Arc::new(Mutex::new(String::new()));
        let (stderr, into) = (child.stderr.take().unwrap(), text.clone());
        let reader = std::thread::spawn(move || {
            for line in BufReader::new(stderr).lines() {
                let line = line.unwrap();
                *into.lock().unwrap() += &format!("{line}\n");
            }
        });
        Self { text, reader }
    }

    fn so_far(&self) -> String {
        self.text.lock().unwrap().clone()
    }

    /// Everything, once the process ended.
    fn all(self) -> String {
        self.reader.join().unwrap();
        self.text.lock().unwrap().clone()
    }
}

/// (status, body) of a GET without a token or origin header (what a health probe sends).
fn get(addr: &str, path: &str) -> (u16, serde_json::Value) {
    request(addr, "GET", path, &[])
}

/// (status, body) of a request without a token.
fn request(
    addr: &str,
    method: &str,
    path: &str,
    headers: &[(&str, &str)],
) -> (u16, serde_json::Value) {
    let mut s = TcpStream::connect(addr).unwrap();
    // A request that hangs (a pool waiting on a database that does not answer) fails the test instead.
    s.set_read_timeout(Some(Duration::from_secs(10))).unwrap();
    let extra: String = headers
        .iter()
        .map(|(k, v)| format!("{k}: {v}\r\n"))
        .collect();
    write!(
        s,
        "{method} {path} HTTP/1.1\r\nHost: {addr}\r\nContent-Length: 0\r\n{extra}Connection: close\r\n\r\n"
    )
    .unwrap();
    let mut out = String::new();
    s.read_to_string(&mut out).unwrap();
    let status = out[9..12].parse().unwrap();
    let body = out.split_once("\r\n\r\n").map(|(_, b)| b).unwrap_or("");
    (status, serde_json::from_str(body).unwrap_or_default())
}

#[tokio::test(flavor = "multi_thread")]
async fn migrate_then_api_becomes_ready_and_api_never_migrates() {
    let Some(db) = TestDb::empty().await else {
        return;
    };
    // Even with the owner's URL in its environment, the api role does not migrate.
    let api = api_with(&db.app_url(), Some(&db.owner_url()));
    assert_eq!(get(&api.addr, "/livez").0, 200);
    // The api role ran no migration: the database is still empty.
    assert_eq!(
        db.scalar(
            "SELECT count(*) FROM pg_class WHERE relname IN ('kernel_migrations', 'tenants')"
        )
        .await,
        0,
        "the api role must never run migrations"
    );
    let (s, b) = get(&api.addr, "/readyz");
    assert_eq!(
        (s, b["code"].as_str()),
        (503, Some("ready.migrations_behind")),
        "{b}"
    );
    assert_eq!(b["params"]["migration"], "0001_kernel.sql", "{b}");

    let (code, err) = migrate(&db.owner_url());
    assert_eq!(code, Some(0), "{err}");
    assert!(err.contains("applied 0001_kernel.sql"), "{err}");
    assert!(err.contains("at this build's version"), "{err}");
    let (s, b) = get(&api.addr, "/readyz");
    assert_eq!((s, &b["status"]), (200, &serde_json::json!("ready")), "{b}");

    // A second run applies nothing new.
    let (code, err) = migrate(&db.owner_url());
    assert_eq!(code, Some(0), "{err}");
    assert!(!err.contains("applied "), "{err}");
    drop(api);
    db.drop_db().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn livez_does_not_need_the_database_and_readyz_does() {
    // Nothing listens on this port.
    let gone = format!("postgres://kernel_app:kernel_app@{}/none", free_addr());
    let api = api(&gone);
    assert_eq!(
        get(&api.addr, "/livez"),
        (200, serde_json::json!({"status": "live"}))
    );
    let (s, b) = get(&api.addr, "/readyz");
    assert_eq!(
        (s, b["code"].as_str()),
        (503, Some("ready.database_unreachable")),
        "{b}"
    );
}

#[test]
fn a_failing_migration_run_exits_non_zero() {
    let (code, err) = migrate(&format!("postgres://nobody:nothing@{}/none", free_addr()));
    assert_eq!(code, Some(1), "{err}");
    assert!(err.contains("migrations: "), "{err}");
}

/// The api binary refuses every request that did not come through the edge (no origin secret, a wrong one, two
/// values), on every kind of route: the API, the generic records edge, the test API and the fallback. With the
/// secret, the request reaches the next layer (here: no token, 401 or 404). The health probes need no secret.
#[tokio::test(flavor = "multi_thread")]
async fn the_api_refuses_requests_that_bypassed_the_edge() {
    let Some(db) = TestDb::new().await else {
        return;
    };
    let api = api(&db.app_url());
    let routes = [
        ("GET", "/v1/occurrences"),
        ("POST", "/v1/records/learner"),
        ("POST", "/test/clock"),
        ("GET", "/test/messages"),
        ("GET", "/no/such/route"),
    ];
    let wrong = ORIGIN_SECRET.replace('0', "1");
    for (m, p) in routes {
        for headers in [
            vec![],
            vec![(ORIGIN_HEADER, wrong.as_str())],
            vec![(ORIGIN_HEADER, ORIGIN_SECRET), (ORIGIN_HEADER, "forged")],
        ] {
            let (s, b) = request(&api.addr, m, p, &headers);
            assert_eq!(
                (s, b["code"].as_str()),
                (403, Some("edge.origin_refused")),
                "{m} {p} with {} header(s) went past the origin check: {b}",
                headers.len()
            );
        }
        let (s, b) = request(&api.addr, m, p, &[(ORIGIN_HEADER, ORIGIN_SECRET)]);
        assert!(
            s != 403 && b["code"] != "edge.origin_refused",
            "{m} {p} with the secret was refused: {s} {b}"
        );
    }
    for p in ["/livez", "/readyz"] {
        assert_eq!(get(&api.addr, p).0, 200, "{p} needs no origin secret");
    }
    drop(api);
    db.drop_db().await;
}

/// The api and the worker refuse to start as a role RLS does not hold: here the owner's (a superuser in the test
/// container) given as `DATABASE_URL` by mistake.
#[tokio::test(flavor = "multi_thread")]
async fn api_and_worker_refuse_to_start_as_the_owner() {
    let Some(db) = TestDb::new().await else {
        return;
    };
    for role in ["api", "worker"] {
        let mut child = server()
            .args(["--role", role])
            .env("AP_ORIGIN_HEADER", ORIGIN_HEADER)
            .env("AP_ORIGIN_SECRET", ORIGIN_SECRET)
            .env("DATABASE_URL", db.owner_url())
            .env("LISTEN", free_addr())
            .stderr(Stdio::piped())
            .spawn()
            .unwrap();
        let t = Instant::now();
        let status = loop {
            if let Some(s) = child.try_wait().unwrap() {
                break s;
            }
            if t.elapsed() > Duration::from_secs(20) {
                let _ = child.kill();
                let _ = child.wait();
                panic!("the {role} role started as the owner");
            }
            std::thread::sleep(Duration::from_millis(50));
        };
        let mut err = String::new();
        child
            .stderr
            .take()
            .unwrap()
            .read_to_string(&mut err)
            .unwrap();
        assert_eq!(status.code(), Some(2), "{role}: {err}");
        assert!(
            err.contains("database role: ") && err.contains("is a superuser"),
            "{role}: {err}"
        );
    }
    db.drop_db().await;
}

/// The worker binary drains on SIGTERM and exits 0 well within its grace period (ADR 027).
#[tokio::test(flavor = "multi_thread")]
async fn the_worker_drains_on_sigterm_and_exits() {
    let Some(db) = TestDb::new().await else {
        return;
    };
    let child = server()
        .args(["--role", "worker"])
        .env("DATABASE_URL", db.app_url())
        .env("AP_WORKER_GRACE_SECONDS", "5")
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    // Killed on drop, a failed assertion included.
    let mut proc = Api {
        child,
        addr: String::new(),
    };
    let child = &mut proc.child;
    // Its lines are read to the end, so it never blocks on a full pipe.
    let (line, lines) = mpsc::channel();
    let stderr = BufReader::new(child.stderr.take().unwrap());
    std::thread::spawn(move || {
        for l in stderr.lines().map_while(Result::ok) {
            let _ = line.send(l);
        }
    });
    // It says when its loop starts; however slow the machine, the signal is sent after that.
    let mut err = String::new();
    let t = Instant::now();
    while !err.ends_with("worker running\n") {
        let left = Duration::from_secs(60).saturating_sub(t.elapsed());
        match lines.recv_timeout(left) {
            Ok(l) => err += &format!("{l}\n"),
            Err(e) => panic!("the worker did not say it is running ({e}): {err}"),
        }
    }
    assert!(
        child.try_wait().unwrap().is_none(),
        "the worker stopped on its own: {err}"
    );
    let ok = Command::new("kill")
        .args(["-TERM", &child.id().to_string()])
        .status()
        .unwrap();
    assert!(ok.success());
    let t = Instant::now();
    let status = loop {
        if let Some(s) = child.try_wait().unwrap() {
            break s;
        }
        if t.elapsed() > Duration::from_secs(15) {
            panic!("the worker did not exit after SIGTERM");
        }
        std::thread::sleep(Duration::from_millis(50));
    };
    // Until its stderr closes.
    err.extend(lines.iter().map(|l| l + "\n"));
    assert_eq!(status.code(), Some(0), "{err}");
    assert!(err.contains("worker drained ("), "{err}");
    assert!(
        t.elapsed() < Duration::from_secs(10),
        "drain took {:?}",
        t.elapsed()
    );
    db.drop_db().await;
}

/// Forwards every connection on `listener` to `to`, from now on: a database that starts answering late.
fn forward(listener: TcpListener, to: String) {
    std::thread::spawn(move || {
        for c in listener.incoming() {
            let Ok(a) = c else { return };
            let Ok(b) = TcpStream::connect(&to) else {
                continue;
            };
            let (a2, b2) = (a.try_clone().unwrap(), b.try_clone().unwrap());
            std::thread::spawn(move || {
                let _ = std::io::copy(&mut &a2, &mut &b2);
            });
            std::thread::spawn(move || {
                let _ = std::io::copy(&mut &b, &mut &a);
            });
        }
    });
}

/// A database that does not answer at start-up is no way past the role check: the worker runs no round and the
/// api serves nothing but its probes until it answers, and then both refuse the owner's role (exit code 2).
#[tokio::test(flavor = "multi_thread")]
async fn api_and_worker_check_the_role_once_the_database_answers() {
    let Some(db) = TestDb::new().await else {
        return;
    };
    let owner = db.owner_url();
    let (head, rest) = owner.split_once('@').unwrap();
    let (real, name) = rest.split_once('/').unwrap();
    for role in ["api", "worker"] {
        // A port that refuses connections for now.
        let late = free_addr();
        let listen = free_addr();
        let child = server()
            .args(["--role", role])
            .env("AP_ORIGIN_HEADER", ORIGIN_HEADER)
            .env("AP_ORIGIN_SECRET", ORIGIN_SECRET)
            .env("DATABASE_URL", format!("{head}@{late}/{name}"))
            .env("LISTEN", &listen)
            .stderr(Stdio::piped())
            .spawn()
            .unwrap();
        // Killed on drop, a failed assertion included.
        let mut proc = Api {
            child,
            addr: listen.clone(),
        };
        let child = &mut proc.child;
        // Its first try must have failed before the database answers, however slowly it starts.
        let said = Said::by(child);
        let t = Instant::now();
        loop {
            assert!(
                child.try_wait().unwrap().is_none(),
                "the {role} role must wait for the database, not stop"
            );
            if said.so_far().contains("not checked yet") {
                break;
            }
            let err = said.so_far();
            assert!(
                t.elapsed() < Duration::from_secs(30),
                "the {role} role did not say that its role is unchecked: {err}"
            );
            std::thread::sleep(Duration::from_millis(50));
        }
        if role == "api" {
            wait_until_listening(&listen);
            let (s, b) = request(
                &listen,
                "GET",
                "/v1/occurrences",
                &[(ORIGIN_HEADER, ORIGIN_SECRET)],
            );
            assert_eq!(
                (s, b["code"].as_str(), b["params"]["database"].as_str()),
                (503, Some("ready.database_unreachable"), Some("unchecked")),
                "an unchecked api must serve nothing: {b}"
            );
            assert_eq!(get(&listen, "/livez").0, 200);
        }
        forward(TcpListener::bind(&late).unwrap(), real.to_string());
        let t = Instant::now();
        let status = loop {
            if let Some(s) = child.try_wait().unwrap() {
                break s;
            }
            if t.elapsed() > Duration::from_secs(20) {
                panic!("the {role} role kept running as the owner once the database answered");
            }
            std::thread::sleep(Duration::from_millis(50));
        };
        let err = said.all();
        assert_eq!(status.code(), Some(2), "{role}: {err}");
        assert!(
            err.contains("not checked yet") && err.contains("is a superuser"),
            "{role}: {err}"
        );
        if role == "worker" {
            assert!(!err.contains("jobs ") && !err.contains("outbox "), "{err}");
            assert!(!err.contains("worker running"), "{err}");
        }
    }
    db.drop_db().await;
}
