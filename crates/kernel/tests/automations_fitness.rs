//! Fitness checks of the automation code (AGENTS rule 2, lessons H1 and H11): the kernel's automation and job code
//! names no entity, table, field, state, command, role, principal or automation of the pack (they come from
//! `automations.yaml` and the blueprints), and holds no numeric limit outside a documented named constant (limits
//! are declared config keys, `automations.*`). Each scan is shown failing on a broken sample.
use std::collections::BTreeSet;
use std::fs;
use std::path::{Path, PathBuf};

fn automation_sources() -> Vec<(PathBuf, String)> {
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("src/automations");
    let mut out = vec![];
    for e in fs::read_dir(&dir).unwrap().flatten() {
        let p = e.path();
        if p.extension().is_some_and(|x| x == "rs") {
            out.push((p.clone(), production_code(&fs::read_to_string(&p).unwrap())));
        }
    }
    assert!(
        out.len() >= 3,
        "automation sources not found in {}",
        dir.display()
    );
    out
}

/// The file without its test module and without comment lines.
fn production_code(src: &str) -> String {
    let cut = src.find("#[cfg(test)]\nmod tests").unwrap_or(src.len());
    src[..cut]
        .lines()
        .filter(|l| !l.trim_start().starts_with("//"))
        .collect::<Vec<_>>()
        .join("\n")
}

/// String literals of a source text (no escapes needed for this code base's literals).
fn literals(src: &str) -> Vec<String> {
    let mut out = vec![];
    let mut rest = src;
    while let Some(i) = rest.find('"') {
        let after = &rest[i + 1..];
        let Some(j) = after.find('"') else { break };
        out.push(after[..j].to_string());
        rest = &after[j + 1..];
    }
    out
}

/// Names the pack owns. The kernel's own vocabulary (its tables, their columns, the job states) is not the
/// pack's, even where a word is the same (a job is `done` like an occurrence can be).
fn pack_names() -> BTreeSet<String> {
    let m = manifest::tutoring();
    let mut names = BTreeSet::new();
    for b in &m.blueprints {
        names.insert(b.entity.clone());
        names.insert(b.table.clone());
        names.extend(b.fields.iter().map(|f| f.name.clone()));
        names.extend(b.commands.keys().cloned());
        if let Some(lc) = &b.lifecycle {
            names.extend(lc.states.iter().map(|s| s.id.clone()));
        }
    }
    for p in &m.automations.principals {
        names.insert(p.id.clone());
        names.insert(p.role());
    }
    for a in &m.automations.automations {
        names.insert(a.id.clone());
    }
    for part in m.policies.split("Role::\"").skip(1) {
        if let Some(r) = part.split('"').next() {
            names.insert(r.to_string());
        }
    }
    let kernel: BTreeSet<String> = kernel::catalog::Catalog::builtin()
        .tables()
        .filter(|t| !t.exposed)
        .flat_map(|t| {
            std::iter::once(t.name.to_string()).chain(t.columns.iter().map(|c| c.name.to_string()))
        })
        .chain(JOB_STATES.iter().map(|s| s.to_string()))
        .collect();
    names.retain(|n| !kernel.contains(n));
    names
}

/// The job states (migrations/0004_automations.sql, 0005_jobs_follow_ups.sql), the kernel's vocabulary.
const JOB_STATES: [&str; 6] = ["pending", "running", "held", "done", "skipped", "dead"];

fn hardcoded_names(src: &str, names: &BTreeSet<String>) -> Vec<String> {
    literals(src)
        .into_iter()
        .filter(|l| names.contains(l))
        .collect()
}

/// Integer literals of 2 or more outside `const` items: a limit or threshold belongs in declared config.
fn numeric_limits(src: &str) -> Vec<String> {
    let mut out = vec![];
    for line in src.lines() {
        let l = line.trim_start();
        if l.starts_with("const ")
            || l.starts_with("pub(crate) const ")
            || l.starts_with("pub const ")
        {
            continue;
        }
        // Drop string literals first: digits inside text are not limits. SQL placeholders (`$5`) are dropped too:
        // a statement continued on the next line has no opening quote there.
        let code: String = l.split('"').step_by(2).collect::<Vec<_>>().join(" ");
        let code: String = code
            .split('$')
            .enumerate()
            .map(|(i, part)| {
                if i == 0 {
                    part
                } else {
                    part.trim_start_matches(|c: char| c.is_ascii_digit())
                }
            })
            .collect::<Vec<_>>()
            .join(" ");
        for tok in code.split(|c: char| !(c.is_ascii_alphanumeric() || c == '_')) {
            let digits = tok.trim_end_matches(|c: char| c.is_ascii_alphabetic() || c == '_');
            if !digits.is_empty()
                && tok.starts_with(|c: char| c.is_ascii_digit())
                && digits.replace('_', "").parse::<u64>().is_ok_and(|v| v >= 2)
            {
                out.push(l.to_string());
            }
        }
    }
    out
}

#[test]
fn automation_code_names_nothing_the_pack_owns() {
    let names = pack_names();
    assert!(
        names.contains("occurrences")
            && names.contains("cancel")
            && names.contains("system_planning")
    );
    for (path, src) in automation_sources() {
        let hits = hardcoded_names(&src, &names);
        assert!(hits.is_empty(), "{}: {hits:?}", path.display());
    }
}

#[test]
fn automation_code_has_no_numeric_limits() {
    for (path, src) in automation_sources() {
        let hits = numeric_limits(&src);
        assert!(hits.is_empty(), "{}: {hits:?}", path.display());
    }
}

/// The scans can fail: a hard-coded table, command and role, and a literal batch size are caught; comments,
/// tests and named constants are not.
#[test]
fn fitness_scans_catch_hard_coding() {
    let broken = r#"
fn f() { let t = "occurrences"; run("cancel"); if role == "system_planning" { take(500) } }
     AND state = $4 RETURNING id";
// a comment naming "occurrences" is fine
const SEARCH_DAYS: u32 = 9;
#[cfg(test)]
mod tests { fn t() { let x = "occurrences"; let n = 42; } }
"#;
    let code = production_code(broken);
    assert_eq!(
        hardcoded_names(&code, &pack_names()),
        ["occurrences", "cancel", "system_planning"]
    );
    assert_eq!(numeric_limits(&code).len(), 1);
}
