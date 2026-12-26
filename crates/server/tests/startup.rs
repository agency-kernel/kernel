//! Server start-up with external packs (`AP_PACKS_PATH`): the packs are loaded and validated before anything else,
//! a refused pack set stops the server with exit code 2 and the reason, and a good one lets start-up go on (here to
//! the missing `DATABASE_URL`, so no database is needed).
use std::io::Read;
use std::path::{Path, PathBuf};
use std::process::{Command, Output, Stdio};
use std::time::{Duration, Instant};

/// Every start-up here must stop on its own within seconds. A server that does not (a refusal removed, so it goes
/// on to serve or to wait for a database) is killed at this deadline and the test fails, instead of hanging.
const START_UP_DEADLINE: Duration = Duration::from_secs(30);

/// `Command::output` with [`START_UP_DEADLINE`]: kills the process and panics when it is still running then.
fn output_within(c: &mut Command) -> Output {
    let mut child = c
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    let pipe = |r: Option<Box<dyn Read + Send>>| {
        std::thread::spawn(move || {
            let mut v = vec![];
            if let Some(mut r) = r {
                let _ = r.read_to_end(&mut v);
            }
            v
        })
    };
    let out = pipe(child.stdout.take().map(|r| Box::new(r) as _));
    let err = pipe(child.stderr.take().map(|r| Box::new(r) as _));
    let start = Instant::now();
    let status = loop {
        if let Some(s) = child.try_wait().unwrap() {
            break s;
        }
        if start.elapsed() > START_UP_DEADLINE {
            let _ = child.kill();
            let _ = child.wait();
            let err = String::from_utf8_lossy(&err.join().unwrap()).to_string();
            panic!(
                "the server did not stop within {START_UP_DEADLINE:?}; killed it. stderr: {err}"
            );
        }
        std::thread::sleep(Duration::from_millis(20));
    };
    Output {
        status,
        stdout: out.join().unwrap(),
        stderr: err.join().unwrap(),
    }
}

fn fixture() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../tests/packs/facilities")
}

fn start(packs_path: &std::ffi::OsStr) -> (Option<i32>, String) {
    let out = output_within(
        Command::new(env!("CARGO_BIN_EXE_server"))
            .env("AP_PACKS_PATH", packs_path)
            .env("AP_ROLE", "api")
            .env("AP_ORIGIN_HEADER", "x-edge-origin")
            .env(
                "AP_ORIGIN_SECRET",
                "test-only-origin-secret-0123456789abcdef",
            )
            // A build without testkit signs in with the identity provider, which needs the client-address
            // header before the packs load (fix/signin-walls); set it so start-up reaches the database step.
            .env("AP_CLIENT_ADDRESS_HEADER", "cf-connecting-ip")
            .env_remove("DATABASE_URL"),
    );
    (
        out.status.code(),
        String::from_utf8_lossy(&out.stderr).into(),
    )
}

#[test]
fn a_good_external_pack_is_loaded_at_start_up() {
    let (code, err) = start(fixture().as_os_str());
    assert!(err.contains("pack tutoring (built in)"), "{err}");
    assert!(err.contains("pack facilities ("), "{err}");
    // Start-up went past the packs and stopped at the next step.
    assert!(err.contains("set DATABASE_URL"), "{err}");
    assert_eq!(code, Some(2));
}

#[test]
fn a_missing_pack_directory_stops_start_up_with_its_path() {
    let gone = std::env::temp_dir().join("server-startup-no-such-pack");
    let mut v = fixture().into_os_string();
    v.push(":");
    v.push(&gone);
    let (code, err) = start(&v);
    assert_eq!(code, Some(2), "{err}");
    assert!(err.starts_with("packs: "), "{err}");
    assert!(err.contains("server-startup-no-such-pack"), "{err}");
    assert!(!err.contains("set DATABASE_URL"), "{err}");
}

#[test]
fn a_duplicate_pack_id_stops_start_up() {
    let mut v = fixture().into_os_string();
    v.push(":");
    v.push(fixture());
    let (code, err) = start(&v);
    assert_eq!(code, Some(2), "{err}");
    assert!(err.contains("pack id facilities is defined twice"), "{err}");
}

/// A component without a role, or with an unknown one, does not start (ADR 027): it must not run as something else.
#[test]
fn no_role_or_an_unknown_role_stops_start_up() {
    for (args, env) in [
        (vec![], None),
        (vec!["--role", "all"], None),
        (vec![], Some("everything")),
    ] {
        let mut c = Command::new(env!("CARGO_BIN_EXE_server"));
        c.args(&args)
            .env_remove("AP_PACKS_PATH")
            .env("DATABASE_URL", "postgres://unused/none");
        match env {
            Some(v) => c.env("AP_ROLE", v),
            None => c.env_remove("AP_ROLE"),
        };
        let out = output_within(&mut c);
        let err = String::from_utf8_lossy(&out.stderr);
        assert_eq!(out.status.code(), Some(2), "{args:?} {env:?}: {err}");
        assert!(err.contains("role: "), "{err}");
        assert!(!err.contains("listening"), "{err}");
    }
}

/// The migrate role reads the owner URL only: the app role's `DATABASE_URL` is not a fallback.
#[test]
fn migrate_needs_the_owner_url() {
    let out = output_within(
        Command::new(env!("CARGO_BIN_EXE_server"))
            .args(["--role", "migrate"])
            .env_remove("AP_PACKS_PATH")
            .env_remove("MIGRATE_DATABASE_URL")
            .env("DATABASE_URL", "postgres://unused/none"),
    );
    let err = String::from_utf8_lossy(&out.stderr);
    assert_eq!(out.status.code(), Some(2), "{err}");
    assert!(err.contains("set MIGRATE_DATABASE_URL"), "{err}");
}

/// The api role does not start without the origin check configured (ADR 027): it would serve requests that bypassed
/// the edge. A secret that is too short is refused too.
#[test]
fn the_api_needs_the_origin_check_configured() {
    for (header, secret) in [
        (None, Some("test-only-origin-secret-0123456789abcdef")),
        (Some("x-edge-origin"), None),
        (Some("x-edge-origin"), Some("short")),
    ] {
        let mut c = Command::new(env!("CARGO_BIN_EXE_server"));
        c.args(["--role", "api"])
            .env_remove("AP_PACKS_PATH")
            .env("DATABASE_URL", "postgres://unused/none");
        match header {
            Some(h) => c.env("AP_ORIGIN_HEADER", h),
            None => c.env_remove("AP_ORIGIN_HEADER"),
        };
        match secret {
            Some(v) => c.env("AP_ORIGIN_SECRET", v),
            None => c.env_remove("AP_ORIGIN_SECRET"),
        };
        let out = output_within(&mut c);
        let err = String::from_utf8_lossy(&out.stderr);
        assert_eq!(out.status.code(), Some(2), "{header:?} {secret:?}: {err}");
        assert!(err.contains("origin: "), "{err}");
        assert!(!err.contains("listening"), "{err}");
    }
}

/// The api role signing in with the identity provider needs a valid client-address header name before anything
/// else (fix/signin-walls): missing, empty or invalid stops start-up before the database.
#[test]
fn the_api_role_does_not_start_without_a_client_address_header() {
    let start = |header: Option<&str>| {
        let mut c = Command::new(env!("CARGO_BIN_EXE_server"));
        c.env("AP_ROLE", "api")
            .env("AP_ORIGIN_HEADER", "x-edge-origin")
            .env(
                "AP_ORIGIN_SECRET",
                "test-only-origin-secret-0123456789abcdef",
            )
            .env("AP_OIDC_ISSUER", "https://issuer.invalid")
            .env_remove("AP_PACKS_PATH")
            .env_remove("DATABASE_URL");
        match header {
            Some(h) => c.env("AP_CLIENT_ADDRESS_HEADER", h),
            None => c.env_remove("AP_CLIENT_ADDRESS_HEADER"),
        };
        let out = output_within(&mut c);
        (
            out.status.code(),
            String::from_utf8_lossy(&out.stderr).into_owned(),
        )
    };
    for (header, says) in [
        (None, "set AP_CLIENT_ADDRESS_HEADER"),
        (Some(""), "AP_CLIENT_ADDRESS_HEADER is empty"),
        (Some("cf connecting ip"), "is not a valid header name"),
    ] {
        let (code, err) = start(header);
        assert_eq!(code, Some(2), "{header:?}: {err}");
        assert!(err.contains(says), "{header:?}: {err}");
        assert!(
            !err.contains("set DATABASE_URL"),
            "{header:?} stops before the database: {err}"
        );
    }
    let (code, err) = start(Some("CF-Connecting-IP"));
    assert_eq!(code, Some(2), "{err}");
    assert!(
        err.contains("set DATABASE_URL"),
        "a valid name goes on to the next step: {err}"
    );
    // The configured name (not a value) is logged once at start-up (lesson signin-9).
    assert_eq!(
        err.matches("sign-in: client address from header cf-connecting-ip")
            .count(),
        1,
        "the header name is logged once: {err}"
    );
}

/// Row f-video-livekit (review rev1 #14): a partial or invalid video setup stops the api and the worker at start-up,
/// before the database, instead of failing every video call later; with none of the three set they go on.
#[test]
fn a_partial_or_invalid_video_setup_stops_start_up() {
    let start = |role: &str, vars: &[(&str, &str)]| {
        let mut c = Command::new(env!("CARGO_BIN_EXE_server"));
        c.env("AP_ROLE", role)
            .env("AP_ORIGIN_HEADER", "x-edge-origin")
            .env(
                "AP_ORIGIN_SECRET",
                "test-only-origin-secret-0123456789abcdef",
            )
            .env_remove("AP_PACKS_PATH")
            .env("AP_CLIENT_ADDRESS_HEADER", "x-client-ip")
            .env_remove("AP_OIDC_ISSUER")
            .env_remove("DATABASE_URL");
        for v in [
            "AP_LIVEKIT_URL",
            "AP_LIVEKIT_API_KEY",
            "AP_LIVEKIT_API_SECRET",
        ] {
            c.env_remove(v);
        }
        for (k, v) in vars {
            c.env(k, v);
        }
        let out = output_within(&mut c);
        (
            out.status.code(),
            String::from_utf8_lossy(&out.stderr).into_owned(),
        )
    };
    let full = |url: &'static str| {
        [
            ("AP_LIVEKIT_URL", url),
            ("AP_LIVEKIT_API_KEY", "key"),
            (
                "AP_LIVEKIT_API_SECRET",
                "test-secret-at-least-32-bytes-long-0123",
            ),
        ]
    };
    for role in ["api", "worker"] {
        for (vars, says) in [
            (&full("https://video.example.test")[..1], "go together"),
            (&full("https://video.example.test")[..2], "go together"),
            (&full("http://video.example.test")[..], "video:"),
        ] {
            let (code, err) = start(role, vars);
            assert_eq!(code, Some(2), "{role} {vars:?}: {err}");
            assert!(
                err.contains(says),
                "VIDEO SETUP NOT CHECKED AT START-UP: {role} {vars:?}: {err}"
            );
            assert!(
                !err.contains("DATABASE_URL"),
                "{role} {vars:?} stops before the database: {err}"
            );
        }
        // A probe that can fail: a full, valid setup and none at all both go on to the database.
        for vars in [&full("https://video.example.test")[..], &[][..]] {
            let (code, err) = start(role, vars);
            assert!(
                err.contains("DATABASE_URL"),
                "{role} {vars:?} reaches the database: {code:?} {err}"
            );
        }
    }
}

/// A family code key that is set but invalid stops start-up with its reason, never the key itself (f-family-code,
/// config/env.yaml AP_FAMILY_CODE_KEY); a valid one and none at all go on past it.
#[test]
fn an_invalid_family_code_key_stops_start_up() {
    let start = |role: &str, key: Option<&str>, issuer: Option<&str>| {
        let mut c = Command::new(env!("CARGO_BIN_EXE_server"));
        match issuer {
            Some(i) => c.env("AP_OIDC_ISSUER", i),
            None => c.env_remove("AP_OIDC_ISSUER"),
        };
        c.env("AP_ROLE", role)
            .env("AP_ORIGIN_HEADER", "x-edge-origin")
            .env(
                "AP_ORIGIN_SECRET",
                "test-only-origin-secret-0123456789abcdef",
            )
            .env_remove("AP_PACKS_PATH")
            .env("AP_CLIENT_ADDRESS_HEADER", "x-client-ip")
            .env_remove("AP_SECRETS_KEYS")
            .env("DATABASE_URL", "postgres://unused/none");
        match key {
            Some(k) => c.env("AP_FAMILY_CODE_KEY", k),
            None => c.env_remove("AP_FAMILY_CODE_KEY"),
        };
        let out = output_within(&mut c);
        (
            out.status.code(),
            String::from_utf8_lossy(&out.stderr).into_owned(),
        )
    };
    for role in ["api", "worker"] {
        for (key, says) in [("nope!", "not base64"), ("AAEC", "not 32 bytes")] {
            let (code, err) = start(role, Some(key), None);
            assert_eq!(code, Some(2), "{role} {key}: {err}");
            assert!(
                err.contains("AP_FAMILY_CODE_KEY") && err.contains(says),
                "AN INVALID FAMILY CODE KEY DOES NOT STOP START-UP: {role} {key}: {err}"
            );
            assert!(!err.contains(key), "{role}: the key is not printed: {err}");
        }
    }
    // A probe that can fail: with a valid key or none, the api goes on to its sign-in setup (here one that stops
    // it: the worker has no later check that stops it without a database, so it would run on).
    for key in [Some("AAECAwQFBgcICQoLDA0ODxAREhMUFRYXGBkaGxwdHh8="), None] {
        let (code, err) = start("api", key, Some("not-a-url"));
        assert!(
            code == Some(2) && err.contains("sign-in: ") && !err.contains("AP_FAMILY_CODE_KEY"),
            "api {key:?} goes past the family code key: {code:?} {err}"
        );
    }
}
