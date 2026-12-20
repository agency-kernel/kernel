//! GO2 before any database: a migration that landed never changes. `generated/migrations.lock` records each
//! versioned migration's SHA-256 once (append-only, like `packs/*/automations.lock`); a changed or removed one, or
//! two migrations with the same number, fails here at test time, the same rule the `migrate` role enforces at deploy
//! time against `kernel_migrations`. `KERNEL_WRITE_GENERATED=1` (tools/regen.sh) appends new migrations only. A
//! placeholder (`NEXT_<slug>.sql`, lane P1) is never locked: it has not landed; the merge queue numbers it and appends
//! its line when it lands (tools/merge-queue/renumber.py).
//!
//! The lock alone could be edited along with the migration, so [`landed_migrations_are_unchanged_against_the_base`]
//! also checks against the commit the change lands on (the merge's first parent in the merge queue and pull request
//! CI, else `KERNEL_MIGRATIONS_BASE`, the merge base with `origin/main` or HEAD's parent): no migration file of the base is modified,
//! deleted or renamed, and the base's lock lines are the first lines of this lock.
use crate::migrate::checksum;

use super::lint_kernel_sql::placeholder_slug;
use super::migration_schema::versioned;

const LOCK_FILE: &str = "generated/migrations.lock";
const LOCK_HEADER: &str = "# <migration> <sha256>: written once when a migration is added, never edited (GO2). \
                           Appended by tools/regen.sh.\n";

/// The problems of `lock` against `migrations` (refusals, never fixed by rewriting) and the lock with any new
/// migration appended.
pub(crate) fn lock_check(lock: &str, migrations: &[(&str, &str)]) -> (Vec<String>, String) {
    let mut problems = vec![];
    let mut out = String::from(LOCK_HEADER);
    let mut locked = vec![];
    for line in lock
        .lines()
        .filter(|l| !l.starts_with('#') && !l.trim().is_empty())
    {
        let Some((name, sum)) = line.split_once(' ') else {
            problems.push(format!("{LOCK_FILE}: bad line {line:?}"));
            continue;
        };
        match migrations.iter().find(|(n, _)| *n == name) {
            None => problems.push(format!(
                "migration {name} was removed or renamed after it landed: landed migrations never change (GO2)"
            )),
            Some((_, sql)) if checksum(sql) != sum => problems.push(format!(
                "migration {name} changed after it was locked: put the change in a new migration (GO2). Only a \
                 migration this branch added (not in main's lock) may still be edited: then remove its line from \
                 {LOCK_FILE} and run tools/regen.sh; for a landed one the base check refuses that"
            )),
            Some(_) => {}
        }
        out.push_str(line);
        out.push('\n');
        locked.push(name.to_string());
    }
    let newest_locked = locked.iter().max().cloned();
    for (name, sql) in migrations {
        if placeholder_slug(name).is_some() {
            if locked.iter().any(|l| l == name) {
                problems.push(format!(
                    "{LOCK_FILE}: placeholder {name} is locked: a placeholder never is (the merge queue locks it \
                     under its number when it lands); remove its line"
                ));
            }
            continue;
        }
        if !locked.iter().any(|l| l == name) {
            if let Some(n) = newest_locked.as_deref().filter(|n| *name < *n) {
                problems.push(format!(
                    "migration {name} is new but sorts before the locked {n}: number it after the newest on main"
                ));
            }
            out.push_str(&format!("{name} {}\n", checksum(sql)));
        }
    }
    let mut numbers: Vec<&str> = migrations
        .iter()
        .filter(|(n, _)| placeholder_slug(n).is_none())
        .map(|(n, _)| n.split('_').next().unwrap_or(n))
        .collect();
    numbers.sort();
    for w in numbers.windows(2) {
        if w[0] == w[1] {
            problems.push(format!(
                "two migrations numbered {}: renumber yours after the newest on main",
                w[0]
            ));
        }
    }
    (problems, out)
}

#[test]
fn migrations_lock_is_current() {
    let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join(LOCK_FILE);
    let have = std::fs::read_to_string(&path).unwrap_or_default();
    let (problems, want) = lock_check(&have, versioned());
    assert!(problems.is_empty(), "{}", problems.join("\n"));
    if std::env::var("KERNEL_WRITE_GENERATED").as_deref() == Ok("1") {
        // `landed_migrations_are_unchanged_against_the_base` reads this file on another test thread: write only a
        // change, and through a rename, so it never sees a truncated lock (CI flake on 20 Dec, about 4% of runs).
        if have != want {
            let tmp = path.with_extension("lock.tmp");
            std::fs::write(&tmp, &want).unwrap_or_else(|e| panic!("write {LOCK_FILE}: {e}"));
            std::fs::rename(&tmp, &path).unwrap_or_else(|e| panic!("write {LOCK_FILE}: {e}"));
        }
        return;
    }
    assert!(
        have == want,
        "{LOCK_FILE} is stale (a migration was added): run tools/regen.sh"
    );
}

#[test]
fn a_changed_removed_or_duplicate_migration_is_refused() {
    let a = ("0001_a.sql", "CREATE TABLE a ();");
    let b = ("0002_b.sql", "CREATE TABLE b ();");
    let (p, lock) = lock_check("", &[a, b]);
    assert!(p.is_empty(), "{p:?}");
    assert_eq!(lock_check(&lock, &[a, b]), (vec![], lock.clone()));
    // A new migration is appended, the old lines kept.
    let c = ("0003_c.sql", "CREATE TABLE c ();");
    let (p, more) = lock_check(&lock, &[a, b, c]);
    assert!(p.is_empty() && more.starts_with(&lock) && more.contains("0003_c.sql"));
    // An edited landed migration.
    let (p, _) = lock_check(&lock, &[a, ("0002_b.sql", "CREATE TABLE b (x int);")]);
    assert!(
        p.iter()
            .any(|m| m.contains("migration 0002_b.sql changed after it was locked")),
        "an edited landed migration must be refused: {p:?}"
    );
    // A removed or renamed one.
    let (p, _) = lock_check(&lock, &[a]);
    assert!(
        p.iter().any(|m| m.contains("0002_b.sql was removed")),
        "{p:?}"
    );
    // A new migration numbered below a locked one.
    let (p, _) = lock_check(&more, &[a, ("0001_z.sql", ""), b, c]);
    assert!(
        p.iter()
            .any(|m| m.contains("0001_z.sql is new but sorts before the locked 0003_c.sql")),
        "{p:?}"
    );
    // A placeholder is not locked (the queue locks it under its number), and it is not a duplicate number.
    let next = ("NEXT_d.sql", "CREATE TABLE d ();");
    let (p, with_next) = lock_check(&more, &[a, b, c, next, ("NEXT_e.sql", "")]);
    assert!(p.is_empty(), "{p:?}");
    assert_eq!(with_next, more, "a placeholder must not be locked");
    // Locked with its right checksum, so only the placeholder rule can refuse it.
    let locked = format!("{more}NEXT_d.sql {}\n", checksum(next.1));
    let (p, _) = lock_check(&locked, &[a, b, c, next]);
    assert!(
        p.iter()
            .any(|m| m.contains("placeholder NEXT_d.sql is locked")),
        "a locked placeholder must be refused: {p:?}"
    );
    // Two branches both took 0003.
    let (p, _) = lock_check(&more, &[a, b, c, ("0003_d.sql", "")]);
    assert!(
        p.iter().any(|m| m.contains("two migrations numbered 0003")),
        "{p:?}"
    );
}

/// The base problems: `changed` is `git diff --name-status --diff-filter=MDR <base>` over `migrations/` (status, path),
/// `base_lock` the base's lock (empty when it has none), `lock` this tree's.
pub(crate) fn base_problems(
    changed: &str,
    base_lock: &str,
    lock: &str,
    header_only: &[&str],
) -> Vec<String> {
    let mut problems: Vec<String> = changed
        .lines()
        .filter(|l| !l.trim().is_empty())
        // Only while the base has no lock (the one landing that introduces it): 0002 may have its leading comment
        // rewritten to say it is frozen, its statements byte for byte the same (`header_only_change`).
        .filter(|l| {
            !(base_lock.trim().is_empty()
                && l.starts_with('M')
                && header_only.iter().any(|h| l.ends_with(&format!("/{h}"))))
        })
        // The placement upgrade is repeatable: it runs again on every deploy, its record refreshed.
        .filter(|l| !l.ends_with("/9999_placement_schemas.sql"))
        .map(|l| {
            format!(
                "{} on the base and {} here: a landed migration never changes (GO2); put the change in a new \
                 migration",
                l.split_whitespace().last().unwrap_or(l),
                match l.chars().next() {
                    Some('D') => "deleted",
                    Some('R') => "renamed",
                    _ => "modified",
                }
            )
        })
        .collect();
    let entries = |s: &str| -> Vec<String> {
        s.lines()
            .filter(|l| !l.starts_with('#') && !l.trim().is_empty())
            .map(str::to_string)
            .collect()
    };
    let (base, here) = (entries(base_lock), entries(lock));
    if !here.starts_with(&base) {
        problems.push(format!(
            "{LOCK_FILE}: the base's lines must stay the first lines, unchanged (append only, GO2)"
        ));
    }
    problems
}

/// The two texts differ only in their leading comment lines (the statements, from the first non-comment line on,
/// are byte for byte the same; `git show` drops the final newline, so it is ignored).
pub(crate) fn header_only_change(base: &str, here: &str) -> bool {
    let body = |s: &str| -> String {
        s.lines()
            .skip_while(|l| l.starts_with("--"))
            .collect::<Vec<_>>()
            .join("\n")
    };
    body(base) == body(here)
}

fn git(args: &[&str]) -> Option<String> {
    let out = std::process::Command::new("git")
        .arg("-C")
        .arg(env!("CARGO_MANIFEST_DIR"))
        .args(args)
        .output()
        .ok()?;
    out.status
        .success()
        .then(|| String::from_utf8_lossy(&out.stdout).trim().to_string())
}

/// The commit this tree lands on: `KERNEL_MIGRATIONS_BASE`, else the first parent of a merge HEAD (the merge queue
/// and pull request CI build target + branch), else the merge base with `origin/main`, else HEAD's parent.
fn base() -> Option<String> {
    if let Ok(b) = std::env::var("KERNEL_MIGRATIONS_BASE") {
        return git(&["rev-parse", "--verify", &format!("{b}^{{commit}}")]);
    }
    let parents = git(&["rev-list", "--parents", "-n", "1", "HEAD"])?;
    let parents: Vec<&str> = parents.split_whitespace().skip(1).collect();
    if parents.len() == 2 {
        return Some(parents[0].to_string());
    }
    // A push run checks out the branch alone (one commit per lane branch): its parent is the base.
    git(&["merge-base", "HEAD", "origin/main"]).or_else(|| parents.first().map(|p| p.to_string()))
}

#[test]
fn landed_migrations_are_unchanged_against_the_base() {
    let Some(base) = base() else {
        assert!(
            std::env::var("KERNEL_REQUIRE_DB").is_err(),
            "no base commit to check landed migrations against (set KERNEL_MIGRATIONS_BASE)"
        );
        eprintln!("skipped: no base commit (set KERNEL_MIGRATIONS_BASE or fetch origin/main)");
        return;
    };
    let changed = git(&[
        "diff",
        "--name-status",
        "--diff-filter=MDR",
        &base,
        "--",
        "migrations/",
    ])
    .expect("git diff against the base");
    let base_lock =
        git(&["show", &format!("{base}:crates/kernel/{LOCK_FILE}")]).unwrap_or_default();
    let lock =
        std::fs::read_to_string(std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join(LOCK_FILE))
            .unwrap_or_default();
    let zero_two = "0002_tenant_tables.sql";
    let base_02 = git(&[
        "show",
        &format!("{base}:crates/kernel/migrations/{zero_two}"),
    ]);
    let here_02 = std::fs::read_to_string(
        std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("migrations")
            .join(zero_two),
    )
    .unwrap_or_default();
    let header_only: Vec<&str> = match base_02 {
        Some(b) if header_only_change(&b, &here_02) => vec![zero_two],
        _ => vec![],
    };
    let problems = base_problems(&changed, &base_lock, &lock, &header_only);
    assert!(
        problems.is_empty(),
        "against {base}:\n{}",
        problems.join("\n")
    );
}

#[test]
fn an_edited_landed_migration_is_refused_against_the_base() {
    let lock = "# h\n0001_a.sql 11\n0002_b.sql 22\n";
    assert!(base_problems("", lock, &format!("{lock}0003_c.sql 33\n"), &[]).is_empty());
    assert!(
        base_problems(
            "M\tcrates/kernel/migrations/9999_placement_schemas.sql",
            lock,
            lock,
            &[]
        )
        .is_empty()
    );
    // The migration and its lock line edited together.
    let p = base_problems(
        "M\tcrates/kernel/migrations/0002_b.sql",
        lock,
        "# h\n0001_a.sql 11\n0002_b.sql 99\n",
        &[],
    );
    assert!(
        p.iter()
            .any(|m| m.contains("0002_b.sql on the base and modified here")),
        "a landed migration edited with its lock line must be refused: {p:?}"
    );
    assert!(p.iter().any(|m| m.contains("append only")), "{p:?}");
    let p = base_problems("D\tcrates/kernel/migrations/0001_a.sql", lock, lock, &[]);
    assert!(p.iter().any(|m| m.contains("deleted here")), "{p:?}");
}

#[test]
fn only_the_frozen_header_of_0002_may_change_and_only_once() {
    let base =
        "-- GENERATED\n-- regenerated until the first deploy\n\nCREATE TABLE a ();\nSELECT 1;\n";
    let frozen = "-- GENERATED, now frozen\n\nCREATE TABLE a ();\nSELECT 1;\n";
    assert!(header_only_change(base.trim_end(), frozen));
    assert!(!header_only_change(
        base,
        "-- frozen\n\nCREATE TABLE a (b int);\nSELECT 1;\n"
    ));
    let m = "M\tcrates/kernel/migrations/0002_tenant_tables.sql";
    // The landing that introduces the lock: the base has none, a header-only edit of 0002 passes.
    assert!(
        base_problems(
            m,
            "",
            "0002_tenant_tables.sql 1\n",
            &["0002_tenant_tables.sql"]
        )
        .is_empty()
    );
    // Any later landing: the base has a lock, the same edit is refused.
    let p = base_problems(
        m,
        "0002_tenant_tables.sql 1\n",
        "0002_tenant_tables.sql 1\n",
        &["0002_tenant_tables.sql"],
    );
    assert!(
        p.iter().any(|m| m.contains("modified here")),
        "a header edit of 0002 after the lock landed must be refused: {p:?}"
    );
    // Without a header-only change, refused even with no lock on the base.
    assert!(!base_problems(m, "", "", &[]).is_empty());
}
