//! The migration list (`migrate::MIGRATIONS`) is the folder `migrations/`, read here, so a branch adds a migration
//! as one new file and two branches adding one each never conflict on a hand-written list (lane P1: the merge queue
//! numbers placeholders at landing, tools/merge-queue/renumber.py).
//!
//! Order: numbered migrations (`NNNN_<name>.sql`) by name, then placeholders (`NEXT_<slug>.sql`, a branch's
//! migration the queue numbers when it lands) by name, then the placement upgrade (`9999_*`), which is last.
//! Whether that order is valid (numbers strictly increasing, slugs well formed, the upgrade last) is checked by
//! `tests::lint_kernel_sql::migration_list_is_the_folder`, not here.
//!
//! A placeholder never ships: a release build (the deploy image, `Dockerfile`) or a build of main in CI
//! (`GITHUB_REF` = `refs/heads/main`) with one stops here, unless `KERNEL_ALLOW_PLACEHOLDERS=1` (a local release build
//! of a branch). The `migrate` role refuses one at run time too (`migrate::migrate`).
use std::path::Path;

fn rank(name: &str) -> u8 {
    if name.starts_with("NEXT_") {
        1
    } else if name.starts_with("9999_") {
        2
    } else {
        0
    }
}

/// Why this build must not carry a placeholder migration (`None`: it may). `profile` is cargo's `PROFILE`, `git_ref`
/// the CI's `GITHUB_REF`, `allow` the override.
pub(crate) fn shipped(profile: &str, git_ref: &str, allow: bool) -> Option<&'static str> {
    if allow {
        None
    } else if profile == "release" {
        Some("a release build (the deploy image)")
    } else if git_ref == "refs/heads/main" {
        Some("a build of main")
    } else {
        None
    }
}

fn main() {
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("migrations");
    println!("cargo:rerun-if-changed=migrations");
    for v in ["PROFILE", "GITHUB_REF", "KERNEL_ALLOW_PLACEHOLDERS"] {
        println!("cargo:rerun-if-env-changed={v}");
    }
    let mut names: Vec<String> = std::fs::read_dir(&dir)
        .expect("crates/kernel/migrations")
        .map(|e| e.expect("read crates/kernel/migrations"))
        .map(|e| e.file_name().to_string_lossy().to_string())
        .filter(|n| n.ends_with(".sql"))
        .collect();
    for n in &names {
        // The name is spliced into generated Rust: only plain file-name characters.
        assert!(
            n.bytes()
                .all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'.'),
            "crates/kernel/migrations/{n}: a migration's file name is letters, digits, _ and ."
        );
    }
    let why = shipped(
        &std::env::var("PROFILE").unwrap_or_default(),
        &std::env::var("GITHUB_REF").unwrap_or_default(),
        std::env::var("KERNEL_ALLOW_PLACEHOLDERS").as_deref() == Ok("1"),
    );
    if let (Some(why), Some(n)) = (why, names.iter().find(|n| n.starts_with("NEXT_"))) {
        panic!(
            "crates/kernel/migrations/{n} is a placeholder in {why}: placeholders are numbered by the merge queue \
             when their branch lands and never ship (tools/merge-queue/renumber.py). Fix main through the queue \
             (rename it NNNN_<slug>.sql); KERNEL_ALLOW_PLACEHOLDERS=1 builds a branch locally."
        );
    }
    names.sort_by(|a, b| (rank(a), a).cmp(&(rank(b), b)));
    let body: String = names
        .iter()
        .map(|n| {
            format!(
                "    ({n:?}, include_str!(concat!(env!(\"CARGO_MANIFEST_DIR\"), \"/migrations/{n}\"))),\n"
            )
        })
        .collect();
    let out = Path::new(&std::env::var("OUT_DIR").unwrap()).join("migrations.rs");
    std::fs::write(out, format!("[\n{body}]")).unwrap();
}
