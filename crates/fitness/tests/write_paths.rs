//! Lesson cw-1 (planning step 4): conflict rules apply to every writer. A blueprint record is written by the
//! kernel's record paths only (`Kernel::s_create` and `Kernel::apply`), which check its record rules (own and
//! cross-record) and, for an update, take the version-checked row; every `Records` implementation (the kernel's,
//! a job's unit of work) reaches them, so routes, commands, batches, dry runs, automations, module timer jobs,
//! imports and seeds are all held to the same checks. Outside the kernel nothing reaches the database
//! (`only_the_kernel_reaches_the_database`). This scan refuses a new write path that skips them.
use std::collections::BTreeSet;

use fitness::*;

fn tables() -> BTreeSet<String> {
    PackNames::load(&root().join("packs"))
        .by_kind
        .get("entity")
        .cloned()
        .unwrap_or_default()
}

#[test]
fn cw1_every_blueprint_write_goes_through_the_record_paths() {
    let allow = AllowList::load();
    let tables = tables();
    assert!(
        tables.contains("occurrences"),
        "the scan reads the blueprint tables from the packs"
    );
    let found = scan_scope(&allow, "cw-1", |f, s| scan_write_paths(f, s, &tables));
    assert_none(
        "cw-1: a write that skips the record rules or the version",
        &allow.unallowed(&found),
    );
    // What the scan relies on is still there: the record builders take the token, and only the record writers
    // make it, each checking the rules; the kernel's `Records` writes reach the record paths.
    let query = rust_code(&read(&root().join("crates/kernel/src/query.rs")));
    for b in ["fn insert_with(", "fn update_with("] {
        let at = query
            .find(b)
            .unwrap_or_else(|| panic!("query.rs has no {b}"));
        let sig = &query[at..at + query[at..].find('{').unwrap()];
        assert!(
            sig.contains("&RecordWrite"),
            "{b} no longer takes a RecordWrite: update the scan"
        );
    }
    let integrity = rust_code(&read(&root().join("crates/kernel/src/integrity.rs")));
    assert!(
        integrity.contains("pub(crate) struct RecordWrite(());"),
        "RecordWrite is no longer a token only integrity.rs can make: update the scan"
    );
    let fns = rust_fns(&integrity);
    for f in ["insert_record", "apply"] {
        assert!(
            fns.iter()
                .any(|(n, a, z)| n == f && integrity[*a..*z].contains("RecordWrite(())")),
            "integrity.rs {f} no longer makes the record token: update the scan"
        );
    }
    assert!(
        rust_code(&read(&root().join("crates/kernel/src/records.rs")))
            .contains("impl Records for Kernel"),
        "the kernel's Records implementation moved: update the scan"
    );
}

/// Broken input: each way of skipping the checks is reported (review F2's bypasses included: lowercase SQL, a
/// schema, quotes, MERGE, COPY, SQL put together by concatenation); the record paths as written are not.
#[test]
fn cw1_a_write_path_that_skips_the_checks_is_reported() {
    let tables = BTreeSet::from(["occurrences".to_string()]);
    let clean = r#"
impl Kernel {
    async fn insert_record(&self) {
        let b = query::insert_with(t, tenant, &fields, &derived, &masks, &RecordWrite(()))?;
        self.check_record_rules(s, ctx, t, None, &rec).await?;
    }
    async fn apply(&self, cur: &Current) {
        let b = query::update_with(t, tenant, id, fields, &derived, edit, &m, &RecordWrite(()))?;
        // a comment naming RecordWrite(()) and "UPDATE occurrences" is not code
        self.check_record_rules(s, ctx, t, Some(cur), &rec).await?;
    }
    async fn jobs(&self) {
        let q = "UPDATE jobs SET state = $3 WHERE tenant_id = $1";
        let r = "SELECT 1 FROM occurrences FOR UPDATE";
        let u = "INSERT INTO deliveries (id) VALUES ($2) ON CONFLICT (id) DO UPDATE SET n = 1";
        let action = "update";
    }
}
impl Records for JobUnit<'_> {
    async fn create(&self) { self.kernel.s_create(self.session, ctx, entity, fields).await }
    async fn update(&self) { self.kernel.s_update(self.session, ctx, entity, id, fields).await }
    async fn list(&self) { self.kernel.k_list(ctx, entity, q).await }
    async fn dry_run(&self, _: &RequestCtx, _: Vec<Write>) -> R { Err(PortError::Internal("no dry run".into())) }
}
"#;
    let none = scan_write_paths("crates/kernel/src/integrity.rs", clean, &tables);
    assert!(none.is_empty(), "{none:#?}");
    let broken = r#"
impl Kernel {
    async fn import(&self) {
        let b = query::insert_with(t, tenant, &fields, &derived, &masks, &RecordWrite(()))?;
    }
    async fn apply(&self) {
        let b = query::update_with(t, tenant, id, fields, &derived, edit, &m, &RecordWrite(()))?;
    }
    async fn relabel(&self) {
        let b = query::set_label(t, tenant, "x_label", "x_id", id, &v)?;
    }
    async fn seed(&self) {
        let a = "insert into occurrences (tenant_id, id) values ($1, $2)";
        let b = "UPDATE public.occurrences SET title = $2";
        let c = "DELETE FROM \"occurrences\" WHERE id = $2";
        let d = "MERGE INTO occurrences o USING x ON true WHEN MATCHED THEN DELETE";
        let e = "COPY occurrences FROM STDIN";
        let f = format!("UPDATE {} SET title = $2", t.name);
        let g = "UPDATE ".to_string() + name + " SET title = $2";
    }
}
impl kernel_api::Records for Bypass {
    async fn create(&self) { self.raw_insert(ctx, entity, fields).await }
    async fn batch(&self) { self.kernel.s_batch(self.session, ctx, writes).await }
    async fn update(&self) { self.raw_update(ctx)?; Err(PortError::Internal("done".into())) }
}
"#;
    let found = scan_write_paths("crates/kernel/src/x.rs", broken, &tables);
    let what: Vec<&str> = found.iter().map(|f| f.what.as_str()).collect();
    for want in [
        "import: RecordWrite",
        "apply: RecordWrite",
        "relabel: set_label",
        "INSERT INTO occurrences",
        "UPDATE occurrences",
        "DELETE FROM occurrences",
        "MERGE INTO occurrences",
        "COPY occurrences",
        "UPDATE {}",
        "UPDATE ?",
        "impl Records: create",
        "impl Records: update",
    ] {
        assert!(what.contains(&want), "{want} not reported: {what:#?}");
    }
    assert_eq!(found.len(), 12, "{what:#?}");
    // In the builders' file: a builder that writes for others without refusing blueprint tables, a delete builder
    // without it, and the private SQL builder reached from elsewhere; the guarded ones pass.
    let builders = r#"
pub(crate) fn insert(t: &Table) -> R { kernel_table(t)?; insert_sql(t, tenant, fields, &Record::new(), &[]) }
pub(crate) fn update(t: &Table) -> R { update_sql(t, tenant, id, fields, &Record::new(), access, &[]) }
pub(crate) fn insert_with(t: &Table, _: &RecordWrite) -> R { insert_sql(t, tenant, fields, derived, masks) }
pub(crate) fn sneaky(t: &Table) -> R { insert_sql(t, tenant, fields, derived, masks) }
fn insert_sql(t: &Table) -> R { let s = format!("INSERT INTO {} ({})", t.name, c); }
pub(crate) fn delete_by_id(t: &Table) -> R { let s = format!("DELETE FROM {} {w}", t.name); }
"#;
    let found = scan_write_paths("crates/kernel/src/query.rs", builders, &tables);
    let what: Vec<&str> = found.iter().map(|f| f.what.as_str()).collect();
    assert_eq!(
        what,
        [
            "update: update_sql",
            "sneaky: insert_sql",
            "delete_by_id: delete_by_id"
        ],
        "{found:#?}"
    );
}

/// The function splitter skips braces inside strings (format strings, raw strings) and declarations without a body.
#[test]
fn functions_are_split_past_braces_in_strings() {
    let code = "trait T { fn decl(&self); }\nfn a() { let s = \"{\"; let r = r#\"}\"#; }\nfn b() { x() }\n";
    let fns = rust_fns(code);
    let names: Vec<&str> = fns.iter().map(|(n, _, _)| n.as_str()).collect();
    assert_eq!(names, ["a", "b"]);
    let (_, a, z) = &fns[0];
    assert!(code[*a..*z].ends_with("}\"#; }"), "{}", &code[*a..*z]);
}

/// Lesson cw-2: every check that feeds a write's refusal list returns all its refusals; one that returns a `Result`
/// (through `keep`) is allowed only by entry, for a check that refuses at most once per write.
#[test]
fn cw2_refusal_lists_are_fed_whole() {
    let allow = AllowList::load();
    let found = scan_scope(&allow, "cw-2", scan_refusal_lists);
    assert_none(
        "cw-2: a per-field check feeding the refusal list answers its first refusal only",
        &allow.unallowed(&found),
    );
    // Broken input: a keep of a per-field check is reported; a list extended whole is not.
    let src = "fn s_update() {\n    bad.extend(subjects_fixed(t, &fields));\n    keep(&mut bad, variants_fixed(t, &fields))?;\n    keep(&mut bad, crate::lifecycle::other(t))?;\n}\n";
    let what: Vec<String> = scan_refusal_lists("crates/kernel/src/x.rs", src)
        .into_iter()
        .map(|f| f.what)
        .collect();
    assert_eq!(
        what,
        ["keep: variants_fixed", "keep: crate::lifecycle::other"]
    );
}
