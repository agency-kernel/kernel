//! Writes `generated/analytics.sql` and `catalogue/metrics.lock` from the catalogue. `--check` fails when either
//! is stale (the generated file is committed and never edited by hand). The committed file is for a database whose
//! tenants all live in the shared schema; the installer regenerates it for the placement schemas it finds.
//! `--relock` rewrites every fingerprint for a change of the fingerprint scheme itself (`src/fingerprint.rs`). It
//! refuses unless the lock names an older scheme, the lock and the definitions hold the same `(id, version)`s, and
//! every entry still matches its definition under the scheme the lock was written with: a relock never carries a
//! definition change.
use std::path::Path;

use s8_metrics::catalogue::Catalogue;
use s8_metrics::fingerprint::{self, SCHEME};

fn fail(msg: String) -> ! {
    eprintln!("{msg}");
    std::process::exit(2)
}

/// Loads the definitions against no lock, then checks them against the old-scheme lock before it is rewritten.
fn relock_lock(dir: &Path, lock_text: &str) -> Catalogue {
    let old =
        fingerprint::parse_lock(lock_text).unwrap_or_else(|e| fail(format!("lock refused: {e}")));
    let dir = dir.join("catalogue");
    let read = |p: std::path::PathBuf| std::fs::read_to_string(p).unwrap();
    let mut files: Vec<_> = std::fs::read_dir(dir.join("metrics"))
        .unwrap()
        .map(|e| e.unwrap().path())
        .filter(|p| p.extension().is_some_and(|x| x == "yaml"))
        .collect();
    files.sort();
    let defs: Vec<String> = files.into_iter().map(read).collect();
    let cat = Catalogue::load(
        manifest::tutoring(),
        &read(dir.join("entities.yaml")),
        &defs,
        "",
        true,
    )
    .unwrap_or_else(|e| fail(format!("catalogue refused: {e}")));
    let scheme = fingerprint::check_relock(&cat, &old)
        .unwrap_or_else(|e| fail(format!("relock refused: {e}")));
    for m in &cat.metrics {
        let was = &old.entries[&(m.def.id.clone(), m.def.version)];
        println!(
            "relock {} v{}: {was} (scheme {scheme}) -> {} (scheme {SCHEME})",
            m.def.id, m.def.version, m.fingerprint
        );
    }
    cat
}

fn main() {
    let check = std::env::args().any(|a| a == "--check");
    let relock = std::env::args().any(|a| a == "--relock");
    let dir = Path::new(env!("CARGO_MANIFEST_DIR"));
    let lock_path = dir.join("catalogue/metrics.lock");
    let cat = if relock {
        relock_lock(
            dir,
            &std::fs::read_to_string(&lock_path).unwrap_or_default(),
        )
    } else {
        Catalogue::load_default(!check).unwrap_or_else(|e| fail(format!("catalogue refused: {e}")))
    };
    let sql = s8_metrics::sql::analytics_sql(&cat, &["public"], &[]).unwrap();
    let outs = [
        (dir.join("generated/analytics.sql"), sql),
        (lock_path, cat.lock_text()),
    ];
    let mut stale = false;
    for (p, text) in outs {
        let cur = std::fs::read_to_string(&p).unwrap_or_default();
        if cur != text {
            if check {
                eprintln!("stale: {}", p.display());
                stale = true;
            } else {
                std::fs::write(&p, text).unwrap();
            }
        }
    }
    if stale {
        std::process::exit(1)
    }
}
