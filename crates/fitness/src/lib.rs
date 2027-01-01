//! Fitness checks for the agreed rules (`docs/lessons.md`, `docs/guards.md`), as plain tests (`tests/`).
//!
//! Everything a check needs is read at test time: names from `packs/*/`, sources from the crates listed in
//! `allow.yaml` (`scope`), the generated migration and contracts from their committed files. Exceptions live only
//! in `allow.yaml`, each with a reason; a test fails on an entry that no longer matches anything, so the list
//! cannot rot. Every scanner is also run on a broken fixture (`fixtures/`) and must report it.
use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::{Path, PathBuf};

use serde_yaml_ng::Value as Yaml;

pub mod contract;

/// Repository root.
pub fn root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .ancestors()
        .nth(2)
        .expect("repo root")
        .to_path_buf()
}

pub fn read(p: &Path) -> String {
    fs::read_to_string(p).unwrap_or_else(|e| panic!("{}: {e}", p.display()))
}

pub fn yaml(p: &Path) -> Yaml {
    serde_yaml_ng::from_str(&read(p)).unwrap_or_else(|e| panic!("{}: {e}", p.display()))
}

/// Files under `dir` with one of `exts`, recursively, skipping build output and dependencies.
pub fn files(dir: &Path, exts: &[&str]) -> Vec<PathBuf> {
    let mut out = vec![];
    let Ok(rd) = fs::read_dir(dir) else {
        return out;
    };
    for e in rd.flatten() {
        let p = e.path();
        let name = e.file_name().to_string_lossy().to_string();
        if p.is_dir() {
            if !["target", "node_modules", "dist", "out", ".local"].contains(&name.as_str()) {
                out.extend(files(&p, exts));
            }
        } else if p.extension().is_some_and(|x| exts.iter().any(|e| x == *e)) {
            out.push(p);
        }
    }
    out.sort();
    out
}

/// Path relative to the repository root, with `/` separators.
pub fn rel(p: &Path) -> String {
    p.strip_prefix(root())
        .unwrap_or(p)
        .to_string_lossy()
        .replace('\\', "/")
}

// ---------------------------------------------------------------------------------------------------------------
// Names declared in packs (H1, H6, GA1).

/// Names a pack declares, by kind: `entity` (entity, table, access entity type), `status` (lifecycle states),
/// `command` (lifecycle commands),
/// `role` (Cedar roles, `*.roles` config values), `relationship` (participation roles, relationship types),
/// `site` (named sites), `target` (values of the targeting vocabulary, `targets.yaml`, H10).
#[derive(Debug, Default, Clone)]
pub struct PackNames {
    pub by_kind: BTreeMap<&'static str, BTreeSet<String>>,
    /// Identifiers declared in a registry, read as a whole: reason codes (`reasons.yaml`), config keys
    /// (`config-registry.yaml`) and route paths (`crates/server/routes.yaml`). A literal equal to one of them is a
    /// declared name (H2, GA4 check those registries), not a pack name written into code, even when it starts with
    /// an entity name (`series.rrule_invalid`, `/v1/periods`). Module effect ids named by blueprints
    /// (`effect: report.draft`) count too.
    pub declared: BTreeSet<String>,
}

impl PackNames {
    pub fn kind_of(&self, name: &str) -> Option<&'static str> {
        self.by_kind
            .iter()
            .find(|(_, s)| s.contains(name))
            .map(|(k, _)| *k)
    }
    pub fn all(&self) -> BTreeSet<String> {
        self.by_kind.values().flatten().cloned().collect()
    }
    /// Folded name (see [`fold`]) -> (declared name, kind).
    pub fn index(&self) -> BTreeMap<String, (String, &'static str)> {
        let mut m = BTreeMap::new();
        for (k, names) in &self.by_kind {
            for n in names {
                m.entry(fold(n)).or_insert((n.clone(), *k));
            }
        }
        m
    }
    /// The one extraction both scanners use: `crates/fitness/generated/pack-names.json` (the S4 renderer test reads
    /// it), `{ "<kind>": ["<name>", ...] }`, sorted. One name per line, so two branches that add a name of one kind
    /// merge, unless both names sort into the same place or one becomes the last of its kind next to the other (its
    /// comma changes the line before).
    pub fn to_json(&self) -> String {
        let kinds: Vec<String> = self
            .by_kind
            .iter()
            .map(|(k, names)| {
                let list: Vec<String> = names
                    .iter()
                    .map(|n| {
                        assert!(
                            n.chars()
                                .all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-'),
                            "pack name {n:?} is not an identifier"
                        );
                        format!("\"{n}\"")
                    })
                    .collect();
                format!("  \"{k}\": [\n    {}\n  ]", list.join(",\n    "))
            })
            .collect();
        format!("{{\n{}\n}}\n", kinds.join(",\n"))
    }
    fn add(&mut self, kind: &'static str, name: &str) {
        if !name.is_empty() {
            self.by_kind
                .entry(kind)
                .or_default()
                .insert(name.to_string());
        }
    }

    /// Reads every pack under `packs_dir` (each subfolder but `core`).
    pub fn load(packs_dir: &Path) -> Self {
        let mut n = PackNames::default();
        let role_re = regex::Regex::new(r#"Role::"([A-Za-z0-9_]+)""#).unwrap();
        // The reasons of `core/reasons.d/` (manifest `pack_folders`) are declared as those of `reasons.yaml` are.
        let reasons_d = files(&packs_dir.join("core/reasons.d"), &["yaml"]);
        let reasons_d = reasons_d.into_iter().map(|f| (f, "reasons", "code"));
        for (f, list, field) in [
            (packs_dir.join("core/reasons.yaml"), "reasons", "code"),
            (packs_dir.join("core/config-registry.yaml"), "keys", "key"),
            (
                packs_dir.join("../crates/server/routes.yaml"),
                "routes",
                "path",
            ),
        ]
        .into_iter()
        .chain(reasons_d)
        {
            if f.exists()
                && let Some(items) = yaml(&f)[list].as_sequence()
            {
                for i in items {
                    if let Some(v) = i[field].as_str() {
                        n.declared.insert(v.to_string());
                    }
                }
            }
        }
        let mut packs: Vec<PathBuf> = fs::read_dir(packs_dir)
            .unwrap_or_else(|e| panic!("{}: {e}", packs_dir.display()))
            .flatten()
            .map(|e| e.path())
            .filter(|p| p.is_dir())
            .collect();
        packs.sort();
        for pack in packs {
            for f in files(&pack.join("blueprints"), &["yaml"]) {
                let b = yaml(&f);
                collect_effects(&b, &mut n.declared);
                for k in ["entity", "table"] {
                    n.add("entity", b[k].as_str().unwrap_or(""));
                }
                n.add("entity", b["access"]["entity_type"].as_str().unwrap_or(""));
                if let Some(states) = b["lifecycle"]["states"].as_sequence() {
                    for s in states {
                        n.add("status", s["id"].as_str().unwrap_or(""));
                    }
                }
                // Lifecycle commands (`archive`, `reactivate`, ...): an edge or renderer never names one either.
                if let Some(c) = b["commands"].as_mapping() {
                    for k in c.keys() {
                        n.add("command", k.as_str().unwrap_or(""));
                    }
                }
                if let Some(p) = b["participants"].as_mapping() {
                    for k in p.keys() {
                        n.add("relationship", k.as_str().unwrap_or(""));
                    }
                }
            }
            for f in files(&pack.join("access"), &["cedar"]) {
                for c in role_re.captures_iter(&read(&f)) {
                    n.add("role", &c[1]);
                }
            }
            for f in files(&pack, &["yaml"]) {
                walk_named_lists(&yaml(&f), &mut n);
            }
            // Target values (H10): listed in `targets.yaml`, or a blueprint field's options it points to. Platform
            // values name client builds, which a renderer rightly knows about itself (`web` vs native), so they are
            // not pack names here.
            let tf = pack.join("targets.yaml");
            if tf.exists()
                && let Some(dims) = yaml(&tf)["dimensions"].as_mapping()
            {
                for (dim, src) in dims {
                    if dim.as_str() == Some("platform") {
                        continue;
                    }
                    for v in src["values"].as_sequence().into_iter().flatten() {
                        n.add("target", v.as_str().unwrap_or(""));
                    }
                    if let Some((entity, field)) =
                        src["field"].as_str().and_then(|f| f.split_once('.'))
                    {
                        let b = yaml(&pack.join("blueprints").join(format!("{entity}.yaml")));
                        for fd in b["fields"].as_sequence().into_iter().flatten() {
                            if fd["name"].as_str() == Some(field) {
                                for o in fd["rules"]["options"].as_sequence().into_iter().flatten()
                                {
                                    n.add("target", o.as_str().unwrap_or(""));
                                }
                            }
                        }
                    }
                }
            }
            let cfg = pack.join("config.yaml");
            if cfg.exists()
                && let Some(vals) = yaml(&cfg)["values"].as_mapping()
            {
                for (k, v) in vals {
                    if k.as_str().is_some_and(|k| k.ends_with(".roles"))
                        && let Some(list) = v.as_sequence()
                    {
                        for r in list {
                            n.add("role", r.as_str().unwrap_or(""));
                        }
                    }
                }
            }
        }
        n
    }
}

/// Module effect ids a blueprint declares (`effect: report.draft`): declared identifiers, read as a whole.
fn collect_effects(v: &Yaml, out: &mut BTreeSet<String>) {
    match v {
        Yaml::Mapping(m) => {
            for (k, x) in m {
                if k.as_str() == Some("effect")
                    && let Some(e) = x.as_str()
                {
                    out.insert(e.to_string());
                }
                collect_effects(x, out);
            }
        }
        Yaml::Sequence(s) => s.iter().for_each(|x| collect_effects(x, out)),
        _ => {}
    }
}

/// Lists named `roles`, `relationships`, `relationship_types` or `sites` anywhere in a pack file (items are names
/// or mappings with an `id`).
fn walk_named_lists(v: &Yaml, n: &mut PackNames) {
    match v {
        Yaml::Mapping(m) => {
            for (k, x) in m {
                let kind = match k.as_str() {
                    Some("roles") => Some("role"),
                    Some("relationships" | "relationship_types") => Some("relationship"),
                    Some("sites") => Some("site"),
                    _ => None,
                };
                if let (Some(kind), Some(items)) = (kind, x.as_sequence()) {
                    for i in items {
                        n.add(kind, i.as_str().or_else(|| i["id"].as_str()).unwrap_or(""));
                    }
                }
                walk_named_lists(x, n);
            }
        }
        Yaml::Sequence(s) => s.iter().for_each(|x| walk_named_lists(x, n)),
        _ => {}
    }
}

// ---------------------------------------------------------------------------------------------------------------
// Rust source: string literals outside comments and test modules.

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Lit {
    pub line: usize,
    pub text: String,
}

/// Production part of a Rust file: everything before an inline `#[cfg(test)] mod … {`.
pub fn production(src: &str) -> &str {
    let re =
        regex::Regex::new(r"(?m)^\s*#\[cfg\(test\)\]\s*\n\s*(pub(\(crate\))?\s+)?mod\s+\w+\s*\{")
            .unwrap();
    match re.find(src) {
        Some(m) => &src[..m.start()],
        None => src,
    }
}

/// Replaces comments with spaces (keeping line breaks), so scans never match comment text.
pub fn strip_comments(src: &str) -> String {
    let mut out = String::with_capacity(src.len());
    let mut it = src.chars().peekable();
    let (mut in_str, mut raw_hashes): (bool, Option<usize>) = (false, None);
    while let Some(c) = it.next() {
        if in_str {
            out.push(c);
            match raw_hashes {
                None if c == '\\' => {
                    if let Some(n) = it.next() {
                        out.push(n);
                    }
                }
                None if c == '"' => in_str = false,
                Some(h) if c == '"' => {
                    let mut k = 0;
                    while k < h && it.peek() == Some(&'#') {
                        out.push(it.next().unwrap());
                        k += 1;
                    }
                    if k == h {
                        in_str = false;
                        raw_hashes = None;
                    }
                }
                _ => {}
            }
            continue;
        }
        match c {
            '/' if it.peek() == Some(&'/') => {
                for n in it.by_ref() {
                    if n == '\n' {
                        out.push('\n');
                        break;
                    }
                }
            }
            '/' if it.peek() == Some(&'*') => {
                it.next();
                let mut depth = 1;
                let mut prev = ' ';
                for n in it.by_ref() {
                    if n == '\n' {
                        out.push('\n');
                    }
                    if prev == '/' && n == '*' {
                        depth += 1;
                    } else if prev == '*' && n == '/' {
                        depth -= 1;
                        if depth == 0 {
                            break;
                        }
                    }
                    prev = if prev == '*' && n == '/' { ' ' } else { n };
                }
                out.push(' ');
            }
            '"' => {
                in_str = true;
                // A raw string started with r#…": count the hashes already written.
                let tail: String = out.chars().rev().take_while(|x| *x == '#').collect();
                let before = out.chars().rev().nth(tail.len());
                raw_hashes = (before == Some('r')).then_some(tail.len());
                out.push(c);
            }
            '\'' => {
                // Char literal ('x', '\n', '\'') or lifetime ('a). A char literal's content is blanked to `_`
                // so that a quote in it ('"') never opens a string for the literal scan.
                out.push(c);
                let mut look = it.clone();
                match (look.next(), look.next()) {
                    (Some('\\'), _) => {
                        it.next();
                        it.next();
                        for n in it.by_ref() {
                            if n == '\'' {
                                break;
                            }
                        }
                        out.push_str("_'");
                    }
                    (Some(_), Some('\'')) => {
                        it.next();
                        it.next();
                        out.push_str("_'");
                    }
                    _ => {}
                }
            }
            _ => out.push(c),
        }
    }
    out
}

/// String literals of a Rust source (comments and inline test modules excluded), with their line.
pub fn rust_literals(src: &str) -> Vec<Lit> {
    let code = strip_comments(production(src));
    let re = regex::Regex::new(r#"(?s)r(#*)"(.*?)"(#*)|b?"((?:[^"\\]|\\.)*)""#).unwrap();
    let mut out = vec![];
    for c in re.captures_iter(&code) {
        let m = c.get(0).unwrap();
        // A raw string's closing hashes must match its opening ones; the lazy match makes that true for the
        // strings this repo uses (no raw string contains `"` followed by fewer hashes).
        let text = c.get(2).or_else(|| c.get(4)).map_or("", |x| x.as_str());
        let line = code[..m.start()].matches('\n').count() + 1;
        out.push(Lit {
            line,
            text: text.to_string(),
        });
    }
    out
}

/// Code without comments, string contents kept, test modules cut: what the line-based scans read.
pub fn rust_code(src: &str) -> String {
    strip_comments(production(src))
}

// ---------------------------------------------------------------------------------------------------------------
// Findings and the allow-list.

#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub struct Finding {
    pub rule: String,
    pub file: String,
    pub line: usize,
    /// The literal or the offending code, trimmed.
    pub what: String,
    pub detail: String,
}

impl std::fmt::Display for Finding {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(
            f,
            "{} {}:{}: {} ({})",
            self.rule, self.file, self.line, self.what, self.detail
        )
    }
}

#[derive(Debug, Clone)]
pub struct AllowEntry {
    pub rule: String,
    pub file: String,
    /// H1: the pack name (matched like the scan, case- and number-insensitive). Other rules: the offending code
    /// exactly as the finding reports it.
    pub what: String,
    /// How many findings this entry covers (default 1): a later, unrelated use in the same file is not covered.
    pub max: usize,
    pub reason: String,
}

#[derive(Debug, Clone)]
pub struct Scope {
    pub rule: String,
    pub dirs: Vec<String>,
    pub exclude: Vec<(String, String)>,
}

/// `allow.yaml`: per rule the sources it scans (`scope`) and the explicit exceptions (`allow`).
pub struct AllowList {
    pub scopes: Vec<Scope>,
    pub entries: Vec<AllowEntry>,
    pub extra: Yaml,
}

impl AllowList {
    pub fn load() -> Self {
        Self::from_yaml(yaml(&root().join("crates/fitness/allow.yaml")))
    }

    pub fn from_yaml(y: Yaml) -> Self {
        let s = |v: &Yaml| v.as_str().unwrap_or("").to_string();
        let mut scopes = vec![];
        if let Some(m) = y["scope"].as_mapping() {
            for (rule, v) in m {
                scopes.push(Scope {
                    rule: s(rule),
                    dirs: v["dirs"]
                        .as_sequence()
                        .map(|d| d.iter().map(s).collect())
                        .unwrap_or_default(),
                    exclude: v["exclude"]
                        .as_sequence()
                        .map(|d| d.iter().map(|e| (s(&e["path"]), s(&e["reason"]))).collect())
                        .unwrap_or_default(),
                });
            }
        }
        let entries = y["allow"]
            .as_sequence()
            .map(|a| {
                a.iter()
                    .map(|e| AllowEntry {
                        rule: s(&e["rule"]),
                        file: s(&e["file"]),
                        what: s(&e["what"]),
                        max: e["max"].as_u64().map_or(1, |m| m as usize),
                        reason: s(&e["reason"]),
                    })
                    .collect()
            })
            .unwrap_or_default();
        Self {
            scopes,
            entries,
            extra: y,
        }
    }

    pub fn scope(&self, rule: &str) -> &Scope {
        self.scopes
            .iter()
            .find(|s| s.rule == rule)
            .unwrap_or_else(|| panic!("allow.yaml has no scope for {rule}"))
    }

    /// Files a rule scans: its dirs, minus its excluded paths.
    pub fn files(&self, rule: &str, exts: &[&str]) -> Vec<PathBuf> {
        let sc = self.scope(rule);
        let mut out = vec![];
        for d in &sc.dirs {
            let p = root().join(d);
            if p.is_file() {
                out.push(p);
            } else {
                assert!(p.is_dir(), "allow.yaml scope {rule}: {d} does not exist");
                out.extend(files(&p, exts));
            }
        }
        out.retain(|f| {
            let r = rel(f);
            !sc.exclude
                .iter()
                .any(|(x, _)| r == *x || r.starts_with(&format!("{x}/")))
        });
        out
    }

    /// Findings not covered by the allow-list: each entry covers at most `max` findings, in file order.
    pub fn unallowed(&self, findings: &[Finding]) -> Vec<Finding> {
        let mut left: Vec<usize> = self.entries.iter().map(|e| e.max).collect();
        let mut sorted = findings.to_vec();
        sorted.sort();
        sorted
            .into_iter()
            .filter(|f| {
                match self
                    .entries
                    .iter()
                    .enumerate()
                    .position(|(i, e)| left[i] > 0 && matches(e, f))
                {
                    Some(i) => {
                        left[i] -= 1;
                        false
                    }
                    None => true,
                }
            })
            .collect()
    }

    /// Entries of `rules` that match none of `findings` (stale).
    pub fn stale(&self, rules: &[&str], findings: &[Finding]) -> Vec<AllowEntry> {
        self.entries
            .iter()
            .filter(|e| rules.contains(&e.rule.as_str()))
            .filter(|e| !findings.iter().any(|f| matches(e, f)))
            .cloned()
            .collect()
    }

    /// `crates/*/src` folders that `rule` neither scans nor lists under `unscanned` with a reason.
    pub fn unaccounted_crates(&self, rule: &str, crates_dir: &Path) -> Vec<String> {
        let sc = self.scope(rule);
        let unscanned: Vec<(String, String)> = self.extra["unscanned"]
            .as_sequence()
            .map(|u| {
                u.iter()
                    .map(|e| {
                        (
                            e["path"].as_str().unwrap_or("").to_string(),
                            e["reason"].as_str().unwrap_or("").to_string(),
                        )
                    })
                    .collect()
            })
            .unwrap_or_default();
        let mut out = vec![];
        let mut dirs: Vec<PathBuf> = fs::read_dir(crates_dir)
            .map(|r| r.flatten().map(|e| e.path().join("src")).collect())
            .unwrap_or_default();
        dirs.sort();
        for d in dirs.into_iter().filter(|d| d.is_dir()) {
            let r = format!(
                "crates/{}/src",
                d.parent().unwrap().file_name().unwrap().to_string_lossy()
            );
            let listed = unscanned
                .iter()
                .any(|(p, why)| *p == r && why.trim().len() >= 10);
            if !sc.dirs.contains(&r) && !listed {
                out.push(r);
            }
        }
        out
    }
}

fn matches(e: &AllowEntry, f: &Finding) -> bool {
    e.rule == f.rule
        && e.file == f.file
        && if f.rule == "H1" {
            fold(&e.what) == fold(&f.what)
        } else {
            f.what == e.what
        }
}

/// Fails with one line per finding.
pub fn assert_none(what: &str, findings: &[Finding]) {
    assert!(
        findings.is_empty(),
        "{what}: {} finding(s)\n{}",
        findings.len(),
        findings
            .iter()
            .map(|f| format!("  {f}"))
            .collect::<Vec<_>>()
            .join("\n")
    );
}

// ---------------------------------------------------------------------------------------------------------------
// Scanners. Each takes a file's text, so tests can feed fixtures.

/// Identifier words of a text: runs of letters, digits, `_` and `-`, with camelCase split into snake case and
/// `-` read as `_` (so `fail-closed` stays one word, `fail_closed`, and never matches a state `closed`).
/// `"/occurrences/{id}"` gives `occurrences`, `id`; `"role:tutor"` gives `role`, `tutor`; `"homeVisit"` gives
/// `home_visit`.
pub fn words(text: &str) -> Vec<String> {
    let mut out = vec![];
    let mut cur = String::new();
    let mut prev_lower = false;
    for c in text.chars() {
        if c.is_ascii_alphanumeric() || c == '_' || c == '-' {
            if c.is_ascii_uppercase() && prev_lower {
                cur.push('_');
            }
            prev_lower = c.is_ascii_lowercase() || c.is_ascii_digit();
            cur.push(if c == '-' {
                '_'
            } else {
                c.to_ascii_lowercase()
            });
        } else {
            prev_lower = false;
            if !cur.is_empty() {
                out.push(std::mem::take(&mut cur));
            }
        }
    }
    if !cur.is_empty() {
        out.push(cur);
    }
    out.into_iter()
        .map(|w| w.trim_matches('_').to_string())
        .filter(|w| !w.is_empty())
        .collect()
}

/// Case- and number-insensitive form of a name or word: lower case, last part singular
/// (`Coordinators` -> `coordinator`, `home_visits` -> `home_visit`, `deliveries` -> `delivery`). Applied to both
/// the pack names and the words, so irregular forms (`series`) still meet themselves.
pub fn fold(w: &str) -> String {
    let w = w.to_ascii_lowercase().replace('-', "_");
    if let Some(stem) = w.strip_suffix("ies") {
        return format!("{stem}y");
    }
    for end in ["sses", "xes", "ches", "shes"] {
        if w.ends_with(end) {
            return w[..w.len() - 2].to_string();
        }
    }
    match w.strip_suffix('s') {
        Some(stem) if !stem.ends_with('s') && !stem.is_empty() => stem.to_string(),
        _ => w,
    }
}

/// H1 / GA1: a pack name as any identifier word of a string literal, whatever its case or number.
pub fn scan_names(file: &str, src: &str, names: &PackNames) -> Vec<Finding> {
    let index = names.index();
    let mut out = vec![];
    for l in rust_literals(src) {
        if names.declared.contains(&l.text) {
            continue;
        }
        let mut seen = BTreeSet::new();
        for w in words(&l.text) {
            if let Some((name, kind)) = index.get(&fold(&w))
                && seen.insert(name.clone())
            {
                out.push(Finding {
                    rule: "H1".into(),
                    file: file.into(),
                    line: l.line,
                    what: w.clone(),
                    detail: format!("{kind} name {name} declared in a pack, in {:?}", l.text),
                });
            }
        }
    }
    out
}

/// H6: a comparison of a role, type, status or state value with a string literal, whatever the literal
/// (behaviour differences are named flags in config, never checks on names).
pub fn scan_comparisons(file: &str, src: &str) -> Vec<Finding> {
    let subject = r"[A-Za-z_][A-Za-z0-9_\.\(\)]*?(role|roles|entity|entity_type|kind|type_name|status|state)\b[\(\)\.a-z_]*";
    let lit = r#""[^"]*""#;
    let res = [
        format!(r"{subject}\s*(==|!=)\s*{lit}"),
        format!(r"{lit}\s*(==|!=)\s*{subject}"),
        format!(r"matches!\(\s*{subject}\s*,\s*{lit}"),
        format!(r"match\s+{subject}\s*\{{\s*{lit}\s*=>"),
        format!(r"{subject}\.(contains|starts_with|ends_with)\(\s*&?{lit}"),
    ];
    let res: Vec<regex::Regex> = res.iter().map(|r| regex::Regex::new(r).unwrap()).collect();
    let code = rust_code(src);
    let mut out = vec![];
    for re in &res {
        for m in re.find_iter(&code) {
            out.push(Finding {
                rule: "H6".into(),
                file: file.into(),
                line: code[..m.start()].matches('\n').count() + 1,
                what: m.as_str().split_whitespace().collect::<Vec<_>>().join(" "),
                detail: "comparison of a role, type or status with a literal".into(),
            });
        }
    }
    out.sort();
    out.dedup();
    out
}

/// H11: numeric limits written as literals: `.limit(n)`, `.take(n)`, `LIMIT n` in SQL text, `clamp(a, n)`,
/// and constants named like limits. 0 and 1 are not limits (single-row reads, emptiness).
pub fn scan_limits(file: &str, src: &str) -> Vec<Finding> {
    let res = [
        r"\.(limit|take|truncate)\(\s*([0-9][0-9_]*)\s*\)",
        r"(?i)\bLIMIT\s+([0-9][0-9_]*)",
        r"\.clamp\(\s*[^,]+,\s*([0-9][0-9_]*)\s*\)",
        r"const\s+[A-Z0-9_]*(MAX|MIN|LIMIT|CAP|PAGE|BATCH|SIZE|TIMEOUT|RETRIES)[A-Z0-9_]*\s*:\s*[ui](8|16|32|64|128|size)\s*=\s*([0-9][0-9_]*)",
    ];
    let code = rust_code(src);
    let mut out = vec![];
    for r in res {
        let re = regex::Regex::new(r).unwrap();
        for c in re.captures_iter(&code) {
            let m = c.get(0).unwrap();
            let n = c.iter().flatten().last().unwrap().as_str().replace('_', "");
            if n == "0" || n == "1" {
                continue;
            }
            out.push(Finding {
                rule: "H11".into(),
                file: file.into(),
                line: code[..m.start()].matches('\n').count() + 1,
                what: m.as_str().split_whitespace().collect::<Vec<_>>().join(" "),
                detail: "numeric limit as a literal: make it a declared config key".into(),
            });
        }
    }
    out
}

/// H9: struct fields typed as untyped JSON (`serde_json::Value`, or an alias `Json`).
pub fn scan_json_fields(file: &str, src: &str) -> Vec<Finding> {
    let code = rust_code(src);
    let start = regex::Regex::new(r"\bstruct\s+\w+[^;{]*\{").unwrap();
    let field = regex::Regex::new(
        r"(?m)^\s*(pub(\([a-z]+\))?\s+)?[a-z_][a-z0-9_]*\s*:\s*[^,\n]*\b(serde_json::Value|Json)\b[^,\n]*,?\s*$",
    )
    .unwrap();
    let mut out = vec![];
    for s in start.find_iter(&code) {
        // The struct body: up to the matching brace.
        let body_start = s.end();
        let mut depth = 1;
        let mut end = body_start;
        for (i, ch) in code[body_start..].char_indices() {
            match ch {
                '{' => depth += 1,
                '}' => {
                    depth -= 1;
                    if depth == 0 {
                        end = body_start + i;
                        break;
                    }
                }
                _ => {}
            }
        }
        for m in field.find_iter(&code[body_start..end]) {
            let at = body_start + m.start();
            out.push(Finding {
                rule: "H9".into(),
                file: file.into(),
                line: code[..at].matches('\n').count()
                    + 1
                    + m.as_str().chars().take_while(|c| *c == '\n').count(),
                what: m.as_str().trim().to_string(),
                detail: "untyped JSON field: give it a type or a declared schema".into(),
            });
        }
    }
    out
}

/// Runs `scan` over every file in `rule`'s scope.
pub fn scan_scope(
    allow: &AllowList,
    rule: &str,
    scan: impl Fn(&str, &str) -> Vec<Finding>,
) -> Vec<Finding> {
    allow
        .files(rule, &["rs"])
        .iter()
        .flat_map(|f| scan(&rel(f), &read(f)))
        .collect()
}

// ---------------------------------------------------------------------------------------------------------------
// Write paths (lesson cw-1): every write of a blueprint record goes through the kernel's record paths, which check
// the record rules (own and cross-record) and the version, for every writer (API, commands, batches, automations,
// job units, imports and seeds through `Records`).

/// Functions of Rust code (comments already stripped): name and byte range of `fn name … { … }`. String contents
/// are skipped while matching braces; a declaration without a body (`fn f();`) is left out.
pub fn rust_fns(code: &str) -> Vec<(String, usize, usize)> {
    let re = regex::Regex::new(r"\bfn\s+(\w+)").unwrap();
    let b = code.as_bytes();
    let mut out = vec![];
    for c in re.captures_iter(code) {
        let m = c.get(0).unwrap();
        let mut i = m.end();
        while i < b.len() && b[i] != b'{' && b[i] != b';' {
            i += 1;
        }
        if i >= b.len() || b[i] == b';' {
            continue;
        }
        if let Some(end) = block_end(code, i) {
            out.push((c[1].to_string(), m.start(), end));
        }
    }
    out
}

/// End (exclusive) of the brace block opening at `open`, skipping string literals (raw ones included). Char
/// literals are already blanked by `strip_comments`.
pub fn block_end(code: &str, open: usize) -> Option<usize> {
    let b = code.as_bytes();
    let (mut depth, mut i) = (0usize, open);
    while i < b.len() {
        match b[i] {
            b'"' => {
                // A raw string: `r`, then hashes, then the quote.
                let mut h = 0;
                while i > h && b[i - 1 - h] == b'#' {
                    h += 1;
                }
                let raw = i > h && b[i - 1 - h] == b'r';
                i += 1;
                while i < b.len() {
                    if !raw && b[i] == b'\\' {
                        i += 2;
                        continue;
                    }
                    if b[i] == b'"'
                        && (!raw || b[i + 1..].iter().take(h).filter(|c| **c == b'#').count() == h)
                    {
                        i += if raw { h } else { 0 };
                        break;
                    }
                    i += 1;
                }
            }
            b'{' => depth += 1,
            b'}' => {
                depth -= 1;
                if depth == 0 {
                    return Some(i + 1);
                }
            }
            _ => {}
        }
        i += 1;
    }
    None
}

/// The kernel's record paths: what a `Records` implementation's writes must reach.
pub const RECORD_PATHS: [&str; 9] = [
    "s_create",
    "s_update",
    "s_command",
    "s_batch",
    "k_create",
    "k_update",
    "k_command",
    "k_batch",
    "k_dry_run",
];

/// The functions that may make a `RecordWrite` (the token the record builders take): the one insert and the one
/// update of a blueprint record, each checking the record rules on the row it writes, and the test constructor.
pub const RECORD_WRITERS: [&str; 3] = ["insert_record", "apply", "for_tests"];

/// SQL write keywords, matched in any case: the statement and the table it names (schema and quotes dropped), or
/// nothing when the table is not in the literal (SQL put together by concatenation). `FOR UPDATE`, `FOR NO KEY
/// UPDATE` and `ON CONFLICT DO UPDATE` lock or resolve a conflict, they do not name a target.
pub fn sql_writes(text: &str) -> Vec<(String, Option<String>)> {
    let re = regex::Regex::new(
        r#"(?i)\b(insert\s+into|update|delete\s+from|merge\s+into|copy|truncate(?:\s+table)?)\b(\s*)(?:only\s+)?(?:"?\w+"?\s*\.\s*)?"?(\{[^}]*\}|\w+)?"#,
    )
    .unwrap();
    // Escaped quotes of a literal's source text are quotes of the SQL.
    let text = &text.replace("\\\"", "\"");
    let mut out = vec![];
    for c in re.captures_iter(text) {
        let m = c.get(0).unwrap();
        let before = text[..m.start()].trim_end().to_ascii_lowercase();
        if ["for", "key", "do"].iter().any(|w| before.ends_with(w)) {
            continue;
        }
        let kw = c[1]
            .split_whitespace()
            .collect::<Vec<_>>()
            .join(" ")
            .to_ascii_uppercase();
        match c.get(3).map(|t| t.as_str().to_string()) {
            Some(t) => out.push((kw, Some(t.to_ascii_lowercase()))),
            // A keyword at the end of the literal, followed by a space: the table comes from elsewhere.
            None if !c[2].is_empty() && m.end() == text.len() => out.push((kw, None)),
            None => {}
        }
    }
    out
}

/// Write paths of one kernel source that could skip the record rules or the version check (rule `cw-1`). The
/// record builders (`insert_with`, `update_with`) take a `RecordWrite`, which only `integrity.rs` can make (private
/// field, checked by the compiler); this scan holds what the compiler cannot:
/// - a `RecordWrite` made outside [`RECORD_WRITERS`], or a record writer that does not check the record rules;
/// - in `query.rs`, a builder for others (`insert`, `update`, `delete_by_id`) that does not refuse blueprint
///   tables (`kernel_table`), or the private SQL builders called from anything but the four public ones;
/// - a read-model rewrite (`set_label`) outside `query.rs` (allowed by entry: it writes label columns only);
/// - a SQL write in a string literal, in any case, naming a blueprint table (`tables`), a table chosen at run time
///   (`{…}`), or none (the statement is put together by concatenation);
/// - an `impl Records for …` whose create, update, command, batch or dry run reaches none of [`RECORD_PATHS`]
///   (one that only refuses, `Err` without calling through `self`, writes nothing and passes).
pub fn scan_write_paths(file: &str, src: &str, tables: &BTreeSet<String>) -> Vec<Finding> {
    let code = rust_code(src);
    let fns = rust_fns(&code);
    let line = |pos: usize| code[..pos].matches('\n').count() + 1;
    let enclosing = |pos: usize| {
        fns.iter()
            .filter(|(_, a, z)| *a <= pos && pos < *z)
            .max_by_key(|(_, a, _)| *a)
    };
    let mut out = vec![];
    let found = |pos: usize, what: String, detail: &str| Finding {
        rule: "cw-1".into(),
        file: file.into(),
        line: line(pos),
        what,
        detail: detail.into(),
    };
    let builders = file.ends_with("query.rs");
    let token = regex::Regex::new(r"\bRecordWrite\s*\(\s*\(\s*\)\s*\)").unwrap();
    for m in token.find_iter(&code) {
        if code[..m.start()].trim_end().ends_with("struct") {
            continue;
        }
        match enclosing(m.start()) {
            Some((f, a, z)) if RECORD_WRITERS.contains(&f.as_str()) => {
                if f != "for_tests" && !code[*a..*z].contains("check_record_rules(") {
                    out.push(found(
                        m.start(),
                        format!("{f}: RecordWrite"),
                        "a record writer that does not check the record rules on the row it writes",
                    ));
                }
            }
            Some((f, _, _)) => out.push(found(
                m.start(),
                format!("{f}: RecordWrite"),
                "a RecordWrite made outside the record writers (insert_record, apply)",
            )),
            None => out.push(found(
                m.start(),
                "RecordWrite".into(),
                "a RecordWrite made outside any function",
            )),
        }
    }
    let call = regex::Regex::new(r"\b(insert_sql|update_sql|delete_by_id|set_label)\s*\(").unwrap();
    for c in call.captures_iter(&code) {
        let m = c.get(0).unwrap();
        let name = &c[1];
        let defined = code[..m.start()].trim_end().ends_with("fn");
        let Some((f, a, z)) = enclosing(m.start()) else {
            continue;
        };
        let body = &code[*a..*z];
        let why = match (builders, name, defined) {
            (true, "delete_by_id", true) if !body.contains("kernel_table(") => {
                "a delete builder must refuse blueprint tables (kernel_table)"
            }
            (true, "insert_sql" | "update_sql", false)
                if !["insert", "insert_with", "update", "update_with"].contains(&f.as_str()) =>
            {
                "the SQL builders are reached through insert, update (kernel tables) and the record builders only"
            }
            (true, "insert_sql" | "update_sql", false)
                if ["insert", "update"].contains(&f.as_str())
                    && !body.contains("kernel_table(") =>
            {
                "a builder that writes for others must refuse blueprint tables (kernel_table)"
            }
            (false, "set_label", false) => {
                "a read-model rewrite outside the builders: allowed only by an entry with its reason"
            }
            _ => continue,
        };
        out.push(found(m.start(), format!("{f}: {name}"), why));
    }
    if !builders {
        for lit in rust_literals(src) {
            for (kw, t) in sql_writes(&lit.text) {
                let what = match &t {
                    Some(t) if t.starts_with('{') || tables.contains(t) => format!("{kw} {t}"),
                    Some(_) => continue,
                    None => format!("{kw} ?"),
                };
                out.push(Finding {
                    rule: "cw-1".into(),
                    file: file.into(),
                    line: lit.line,
                    what,
                    detail: "SQL writing a blueprint table, one chosen at run time or one added by concatenation, outside the record paths".into(),
                });
            }
        }
    }
    let imp = regex::Regex::new(r"\bimpl\b[^{;]*\bRecords\s+for\b[^{]*\{").unwrap();
    for m in imp.find_iter(&code) {
        let Some(end) = block_end(&code, m.end() - 1) else {
            continue;
        };
        for (f, a, z) in fns.iter().filter(|(_, a, _)| *a > m.start() && *a < end) {
            let body = &code[*a..*z];
            // A write that only refuses (no call through `self`, an `Err` answer) writes nothing.
            let refuses = body.contains("Err(") && !body.contains("self.");
            if ["create", "update", "command", "batch", "dry_run"].contains(&f.as_str())
                && !refuses
                && !RECORD_PATHS.iter().any(|p| body.contains(&format!("{p}(")))
            {
                out.push(found(
                    *a,
                    format!("impl Records: {f}"),
                    "a Records write that does not go through the kernel's record paths",
                ));
            }
        }
    }
    out
}

/// Checks that feed a write's refusal list one result at a time (rule `cw-2`): `keep(&mut bad, check(...))` turns a
/// `Result` into at most one refusal, so a per-field check behind it answers its first field only (review F5 of
/// branch `feat/conflict-rules-every-writer`). Each one is reported as `keep: <check>`; only checks that can refuse
/// once per write (the version a write carries) are allowed, by entry.
pub fn scan_refusal_lists(file: &str, src: &str) -> Vec<Finding> {
    let code = rust_code(src);
    let re = regex::Regex::new(r"\bkeep\s*\(\s*&mut\s+\w+\s*,\s*([\w:]+)\s*\(").unwrap();
    re.captures_iter(&code)
        .map(|c| {
            let m = c.get(0).unwrap();
            Finding {
                rule: "cw-2".into(),
                file: file.into(),
                line: code[..m.start()].matches('\n').count() + 1,
                what: format!("keep: {}", &c[1]),
                detail: "a check feeding the refusal list must return every refusal (a Vec), not the first".into(),
            }
        })
        .collect()
}

// ---------------------------------------------------------------------------------------------------------------
// Mutation ids cited in the rule tables (S13): a lesson that names a mutation the runner does not have claims a check
// that does not exist.

/// Every mutation id a rules document cites: kebab-case names in backticks right after "mutation" or "mutations"
/// (a list joined by commas, "and" or "or"), as (line, id). A trailing `*` is a prefix (`target-*`). Spike-internal
/// mutations (CamelCase names) and checks named by a path are not ids of the registry `tests/mutations.d` and are skipped.
pub fn cited_mutations(text: &str) -> Vec<(usize, String)> {
    let list =
        regex::Regex::new(r"mutations?\s+((?:`[^`]+`(?:,\s*and\s+|,\s*|\s+and\s+|\s+or\s+)?)+)")
            .unwrap();
    let tick = regex::Regex::new(r"`([^`]+)`").unwrap();
    let id = regex::Regex::new(r"^[a-z0-9]+(-[a-z0-9]+)*(-\*|(-[a-z0-9]+))$").unwrap();
    let mut out = vec![];
    for (n, line) in text.lines().enumerate() {
        for m in list.captures_iter(line) {
            for t in tick.captures_iter(&m[1]) {
                if id.is_match(&t[1]) {
                    out.push((n + 1, t[1].to_string()));
                }
            }
        }
    }
    out
}

/// Cited ids (see [`cited_mutations`]) that match no id of `ids`.
pub fn missing_mutations(file: &str, text: &str, ids: &BTreeSet<String>) -> Vec<Finding> {
    cited_mutations(text)
        .into_iter()
        .filter(|(_, c)| match c.strip_suffix('*') {
            Some(prefix) => !ids.iter().any(|i| i.starts_with(prefix)),
            None => !ids.contains(c),
        })
        .map(|(line, c)| Finding {
            rule: "S13".into(),
            file: file.into(),
            line,
            what: c,
            detail: "cited as a mutation but missing from tests/mutations.d".into(),
        })
        .collect()
}
