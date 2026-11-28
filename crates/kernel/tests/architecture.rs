//! Architecture checks (ADR 003 "one door", ADR 014 fitness functions), run as plain tests in CI.
use std::fs;
use std::path::{Path, PathBuf};

use kernel::guardrails::lint::lint_tokens;

fn crates_dir() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .unwrap()
        .to_path_buf()
}

fn files(dir: &Path, ext: &str, out: &mut Vec<PathBuf>) {
    for e in fs::read_dir(dir).unwrap().flatten() {
        let p = e.path();
        if p.is_dir() {
            if p.file_name().is_some_and(|n| n != "target") {
                files(&p, ext, out);
            }
        } else if p.extension().is_some_and(|x| x == ext) {
            out.push(p);
        }
    }
}

/// Dependency names declared in a Cargo.toml (all dependency tables).
fn deps(manifest: &Path) -> Vec<String> {
    let mut v = vec![];
    let mut in_deps = false;
    for line in fs::read_to_string(manifest).unwrap().lines() {
        let l = line.trim();
        if l.starts_with('[') {
            in_deps = l.contains("dependencies");
            continue;
        }
        if in_deps
            && !l.starts_with('#')
            && let Some((name, _)) = l.split_once('=')
        {
            v.push(name.trim().split('.').next().unwrap().to_string());
        }
    }
    v
}

const DB_CRATES: [&str; 8] = [
    "tokio-postgres",
    "postgres",
    "deadpool-postgres",
    "deadpool",
    "sqlx",
    "diesel",
    "sea-orm",
    "bb8-postgres",
];

/// Crates that assemble the application (they construct the kernel; they hold no SQL either).
const HOSTS: [&str; 1] = ["server"];

#[test]
fn only_the_kernel_reaches_the_database() {
    let root = crates_dir();
    let mut checked = 0;
    for e in fs::read_dir(&root).unwrap().flatten() {
        let name = e.file_name().to_string_lossy().to_string();
        let manifest = e.path().join("Cargo.toml");
        if name == "kernel" || !manifest.exists() {
            continue;
        }
        checked += 1;
        let d = deps(&manifest);
        for bad in DB_CRATES {
            assert!(
                !d.iter().any(|x| x == bad),
                "{name} depends on {bad}: only the kernel may"
            );
        }
        // The host binary wires the kernel to the modules; nothing else may depend on it.
        assert!(
            HOSTS.contains(&name.as_str()) || !d.iter().any(|x| x == "kernel"),
            "{name} depends on the kernel: depend on kernel-api ports instead"
        );
        let mut srcs = vec![];
        files(&e.path().join("src"), "rs", &mut srcs);
        for f in srcs {
            let text = fs::read_to_string(&f).unwrap();
            for needle in [
                "SELECT ",
                "INSERT INTO",
                "UPDATE ",
                "DELETE FROM",
                "set_config",
                "tokio_postgres",
                "search_path",
            ] {
                assert!(
                    !text.contains(needle),
                    "{} contains `{needle}`: SQL lives in the kernel",
                    f.display()
                );
            }
        }
    }
    assert!(checked >= 3, "expected kernel-api, a module and an adapter");
}

#[test]
fn kernel_api_has_no_database_types() {
    let d = deps(&crates_dir().join("kernel-api/Cargo.toml"));
    for x in &d {
        assert!(
            ["uuid", "chrono", "serde_json", "thiserror"].contains(&x.as_str()),
            "kernel-api must stay small: {x}"
        );
    }
}

#[test]
fn the_database_layer_is_private() {
    let lib = fs::read_to_string(crates_dir().join("kernel/src/lib.rs")).unwrap();
    assert!(
        lib.lines().any(|l| l.trim() == "mod db;"),
        "db must be a private module"
    );
    assert!(
        !lib.contains("pub mod db")
            && !lib.contains("pub use db")
            && !lib.contains("pub use crate::db")
    );
    let mut srcs = vec![];
    files(&crates_dir().join("kernel/src"), "rs", &mut srcs);
    for f in srcs {
        let text = fs::read_to_string(&f).unwrap();
        for l in text.lines() {
            let l = l.trim();
            // A public item mentioning driver types would leak them through the kernel's API.
            if l.starts_with("pub ") && !l.starts_with("pub(crate)") {
                for t in ["tokio_postgres", "deadpool", "Client", "Pool", "Row"] {
                    assert!(
                        !l.contains(t),
                        "{}: public item mentions {t}: {l}",
                        f.display()
                    );
                }
            }
        }
    }
}

/// Session-level settings anywhere in the repository's SQL or Rust string literals (R2, R3).
#[test]
fn no_session_level_settings_anywhere() {
    let mut sql = vec![];
    files(&crates_dir(), "sql", &mut sql);
    for f in &sql {
        let v = lint_tokens(&fs::read_to_string(f).unwrap());
        assert!(v.is_empty(), "{}: {v:?}", f.display());
    }
    // The kernel's own context statements live in SQL (`tenant_ctx`), so the SQL scan above must have seen them.
    assert!(
        sql.iter().any(|f| fs::read_to_string(f)
            .unwrap()
            .contains("set_config('search_path'")),
        "the kernel's own set_config calls must be scanned"
    );
    let mut rs = vec![];
    files(&crates_dir(), "rs", &mut rs);
    let mut allowed = vec![];
    for f in &rs {
        for line in fs::read_to_string(f).unwrap().lines() {
            if line.contains("lint-allow") && !f.ends_with("architecture.rs") {
                allowed.push(format!(
                    "{}: {}",
                    f.strip_prefix(crates_dir()).unwrap().display(),
                    line.trim()
                ));
                continue;
            }
            if !(line.contains("set_config(") || line.contains("\"SET ")) {
                continue;
            }
            // The lint's own messages and test inputs are not SQL the system sends.
            if f.ends_with("architecture.rs")
                || f.ends_with("lint_rules.rs")
                || f.ends_with("guardrails/lint.rs")
            {
                continue;
            }
            let Some(a) = line.find('"') else { continue };
            let b = line.rfind('"').filter(|b| *b > a).unwrap_or(line.len());
            let lit = line[a + 1..b].trim_end_matches('\\');
            let v = lint_tokens(lit);
            assert!(v.is_empty(), "{}: {lit}\n=> {v:?}", f.display());
        }
    }
    // `lint-allow` is an explicit list: adding one means adding it here, in review.
    allowed.sort();
    let want: Vec<String> = LINT_ALLOW.iter().map(|s| s.to_string()).collect();
    assert_eq!(allowed, want, "lint-allow lines changed; update LINT_ALLOW");
}

/// Every line that may skip the session-setting lint, with why. These are the pool-leak test's deliberate
/// leftovers: it plants session-level settings to prove `current_tenant()` ignores them.
const LINT_ALLOW: [&str; 2] = [
    "kernel/src/tests/pool_leak.rs: \"SELECT set_config('app.tenant_at', extract(epoch FROM now())::text, false)\"; // lint-allow",
    "kernel/src/tests/pool_leak.rs: const LEFTOVER_TENANT: &str = \"SELECT set_config('app.tenant_id', $1, false)\"; // lint-allow",
];

/// The allow list cannot hide a violation by accident: each allowed line really is a violation, and the check
/// above refuses an unlisted `lint-allow`.
#[test]
fn lint_allow_entries_are_real_violations() {
    for l in LINT_ALLOW {
        let a = l.find('"').unwrap();
        let b = l.rfind('"').unwrap();
        assert!(
            !lint_tokens(&l[a + 1..b]).is_empty(),
            "{l} is not a violation: drop it from the list"
        );
    }
}

/// ADR 023: the test API exists only in builds with the `testkit` feature. Its routes live in `testapi.rs`, which is
/// declared and mounted only under `#[cfg(feature = "testkit")]`, and the testkit crates are optional.
#[test]
fn test_api_is_only_compiled_with_the_testkit_feature() {
    let dir = crates_dir().join("server");
    let manifest = fs::read_to_string(dir.join("Cargo.toml")).unwrap();
    for l in manifest
        .lines()
        .filter(|l| l.starts_with("testkit") && l.contains("workspace"))
    {
        assert!(
            l.contains("optional = true"),
            "server: {l} must be optional"
        );
    }
    let mut srcs = vec![];
    files(&dir.join("src"), "rs", &mut srcs);
    let mut mounts = 0;
    for f in srcs.iter().filter(|f| !f.ends_with("testapi.rs")) {
        let text = fs::read_to_string(f).unwrap();
        assert!(
            !text.contains("\"/test/"),
            "{}: test routes belong in testapi.rs",
            f.display()
        );
        let lines: Vec<&str> = text.lines().map(str::trim).collect();
        for (i, l) in lines.iter().enumerate() {
            let mentions =
                l.contains("testapi") || l.contains("testkit::") || l.contains("test_clock");
            if !mentions || l.starts_with("//") {
                continue;
            }
            // The item (or statement) must be gated by the line right above it.
            let gated = i > 0 && lines[i - 1].contains("cfg(feature = \"testkit\")");
            assert!(
                gated,
                "{}:{}: `{l}` is not under #[cfg(feature = \"testkit\")]",
                f.display(),
                i + 1
            );
            mounts += 1;
        }
    }
    assert!(
        mounts >= 2,
        "expected the gated module declaration and mount"
    );
}
