//! Messaging fitness checks (ADR 006 amendment 2, S17, GM8): recipient resolution and dispatch read contact points
//! only. Nothing in the messaging code or the channel adapters names a login identifier or the identity side.
use std::fs;
use std::path::{Path, PathBuf};

/// Words that only identity code uses: login fields, accounts, the synthetic login domain.
const IDENTITY_WORDS: [&str; 8] = [
    "login",
    "account",
    "identity",
    "auth::",
    "jwt",
    "zitadel",
    ".invalid",
    "email_verified",
];

fn crates_dir() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .unwrap()
        .to_path_buf()
}

fn rs_files(dir: &Path, out: &mut Vec<PathBuf>) {
    let Ok(rd) = fs::read_dir(dir) else { return };
    for e in rd.flatten() {
        let p = e.path();
        if p.is_dir() {
            rs_files(&p, out);
        } else if p.extension().is_some_and(|x| x == "rs") {
            out.push(p);
        }
    }
}

/// Code lines (not comments) that mention an identity word.
fn identity_reads(src: &str) -> Vec<String> {
    src.lines()
        .filter(|l| !l.trim_start().starts_with("//"))
        .filter(|l| {
            let l = l.to_lowercase();
            IDENTITY_WORDS.iter().any(|w| l.contains(w))
        })
        .map(|l| l.trim().to_string())
        .collect()
}

#[test]
fn messaging_reads_no_login_identifiers() {
    let mut files = vec![];
    rs_files(&crates_dir().join("kernel/src/messaging"), &mut files);
    rs_files(&crates_dir().join("adapter-channels/src"), &mut files);
    assert!(files.len() >= 5, "messaging sources not found: {files:?}");
    for f in &files {
        let hits = identity_reads(&fs::read_to_string(f).unwrap());
        assert!(hits.is_empty(), "{}: {hits:?}", f.display());
    }
}

/// The check can fail: a resolver that falls back to the login email is caught.
#[test]
fn identity_scan_catches_login_fallbacks() {
    let broken = "let to = cp.or(account.login_email);\n// a comment about login is fine";
    assert_eq!(identity_reads(broken).len(), 1);
}
