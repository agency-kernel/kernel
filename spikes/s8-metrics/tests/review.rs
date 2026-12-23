//! Checks added after the independent review of S8 (docs/lessons.d/s8-metrics.md). Each one was run against the code
//! before its fix and failed there (see RESULTS.md, "Review round").
use std::collections::BTreeSet;

use kernel::access::Residual;
use kernel_api::{ActorId, Dir, ListQuery, Op, Records, RequestCtx, TenantId, Value};
use s8_metrics::catalogue::Catalogue;
use s8_metrics::db::{self, Caller, Env};
use s8_metrics::model::Grain;
use s8_metrics::oracle::Oracle;
use s8_metrics::seed;
use s8_metrics::sql::{self, Mutation};
use serde_yaml_ng::Value as Y;
use sqlparser::dialect::PostgreSqlDialect;
use sqlparser::tokenizer::{Token, Tokenizer, Whitespace};
use uuid::Uuid;

fn read(path: &str) -> String {
    std::fs::read_to_string(format!("{}/{path}", env!("CARGO_MANIFEST_DIR"))).unwrap()
}

fn metric_files() -> Vec<String> {
    let dir = format!("{}/catalogue/metrics", env!("CARGO_MANIFEST_DIR"));
    let mut f: Vec<_> = std::fs::read_dir(dir)
        .unwrap()
        .map(|e| e.unwrap().path())
        .collect();
    f.sort();
    f.iter()
        .map(|p| std::fs::read_to_string(p).unwrap())
        .collect()
}

fn load(
    m: &manifest::Manifest,
    defs: &[String],
    lock: &str,
    allow_new: bool,
) -> Result<Catalogue, String> {
    Catalogue::load(m, &read("catalogue/entities.yaml"), defs, lock, allow_new)
        .map_err(|e| e.code.to_string())
}

/// The emitted SQL as a token shape: whitespace and comments dropped, string literal contents masked. Two
/// emissions with the same shape run the same statements.
fn shape(sql: &str) -> Vec<String> {
    let toks = Tokenizer::new(&PostgreSqlDialect {}, sql)
        .tokenize()
        .expect("tokenizes");
    toks.into_iter()
        .filter_map(|t| match t {
            Token::Whitespace(
                Whitespace::SingleLineComment { .. } | Whitespace::MultiLineComment(_),
            ) => None,
            Token::Whitespace(_) => None,
            Token::SingleQuotedString(_) => Some("'?'".into()),
            other => Some(other.to_string()),
        })
        .collect()
}

fn emitted(c: &Catalogue) -> Vec<String> {
    let mut out = shape(&sql::analytics_sql(c, &["public", "t_south"], &[]).unwrap());
    for m in &c.metrics {
        out.extend(shape(
            &sql::app_query(c, m, &Residual::Always, None, &[])
                .unwrap()
                .0,
        ));
    }
    out
}

fn string_leaves(v: &Y, path: &mut Vec<String>, out: &mut Vec<Vec<String>>) {
    match v {
        Y::String(_) => out.push(path.clone()),
        Y::Mapping(m) => {
            for (k, x) in m {
                path.push(k.as_str().unwrap().to_string());
                string_leaves(x, path, out);
                path.pop();
            }
        }
        Y::Sequence(s) => {
            for (i, x) in s.iter().enumerate() {
                path.push(format!("#{i}"));
                string_leaves(x, path, out);
                path.pop();
            }
        }
        _ => {}
    }
}

fn set(v: &mut Y, path: &[String], val: String) {
    let mut cur = v;
    for p in path {
        cur = match p.strip_prefix('#') {
            Some(i) => &mut cur.as_sequence_mut().unwrap()[i.parse::<usize>().unwrap()],
            None => cur.as_mapping_mut().unwrap().get_mut(p.as_str()).unwrap(),
        };
    }
    *cur = Y::String(val);
}

/// M7: no definition string reaches the generated SQL unless it passed a strict grammar or is quoted. Every
/// string field of every definition gets hostile values (alone and appended to the real value); the definition
/// is refused, or the emitted SQL keeps exactly the shape of the clean emission.
#[test]
fn hostile_strings_never_change_the_emitted_sql() {
    let m = manifest::tutoring();
    let defs = metric_files();
    let clean = emitted(&load(m, &defs, "", true).unwrap());
    let hostile = [
        "\nDROP TABLE parties; --",
        "'; DROP TABLE parties; --",
        "*/ DROP TABLE parties; /*",
        "-- x",
        "x\" OR true OR \"",
        "$$; DROP TABLE parties; $$",
    ];
    let mut tried = 0;
    let mut accepted = 0;
    for (i, src) in defs.iter().enumerate() {
        let doc: Y = serde_yaml_ng::from_str(src).unwrap();
        let mut leaves = vec![];
        string_leaves(&doc, &mut vec![], &mut leaves);
        for path in leaves {
            let orig = {
                let mut cur = &doc;
                for p in &path {
                    cur = match p.strip_prefix('#') {
                        Some(n) => &cur.as_sequence().unwrap()[n.parse::<usize>().unwrap()],
                        None => cur.as_mapping().unwrap().get(p.as_str()).unwrap(),
                    };
                }
                cur.as_str().unwrap().to_string()
            };
            for h in hostile {
                for val in [h.to_string(), format!("{orig}{h}")] {
                    let mut d = doc.clone();
                    set(&mut d, &path, val.clone());
                    let mut all = defs.clone();
                    all[i] = serde_yaml_ng::to_string(&d).unwrap();
                    tried += 1;
                    if let Ok(c) = load(m, &all, "", true) {
                        accepted += 1;
                        assert_eq!(emitted(&c), clean, "{path:?} = {val:?} changed the SQL");
                    }
                }
            }
        }
    }
    println!("S8 hostile {{\"tried\": {tried}, \"accepted_unchanged\": {accepted}}}");
    assert!(tried > 300);
}

fn with_extra_state(entity_table: &str, state: &str) -> manifest::Manifest {
    let mut m = manifest::tutoring().clone();
    let b = m
        .blueprints
        .iter_mut()
        .find(|b| b.table == entity_table)
        .unwrap();
    let lc = b.lifecycle.as_mut().unwrap();
    let mut st = lc.states[0].clone();
    st.id = state.into();
    lc.states.push(st);
    m
}

/// M8: a definition's meaning also depends on what it reads from the pack. A new occurrence state changes every
/// occurrence metric's fingerprint, so each needs a new version.
#[test]
fn pack_changes_need_a_new_version() {
    let lock = read("catalogue/metrics.lock");
    let m = with_extra_state("occurrences", "rescheduled");
    let err = load(&m, &metric_files(), &lock, false).err();
    assert_eq!(err.as_deref(), Some("metric.changed_without_version"));
}

/// M9: the residual of a policy entity applies to its own table only, or through an explicit attribute map.
#[test]
fn policy_entity_on_another_table_needs_an_attribute_map() {
    let mut defs = metric_files();
    let i = defs
        .iter()
        .position(|s| s.contains("id: unassigned_learners"))
        .unwrap();
    let mut d: Y = serde_yaml_ng::from_str(&defs[i]).unwrap();
    d["access"].as_mapping_mut().unwrap().remove("attrs");
    defs[i] = serde_yaml_ng::to_string(&d).unwrap();
    assert_eq!(
        load(manifest::tutoring(), &defs, "", true).err().as_deref(),
        Some("metric.policy_entity_mismatch")
    );
}

/// M10: arithmetic, sums and distinct keys on a nullable field are refused (CEL errors where SQL drops rows).
#[test]
fn nullable_measures_are_refused() {
    let mut defs = metric_files();
    let i = defs
        .iter()
        .position(|s| s.contains("id: hours_per_tutor"))
        .unwrap();
    defs[i] = defs[i].replace(
        "occurrence.ends_at - occurrence.starts_at",
        "occurrence.ends_at - joined_at",
    );
    assert_eq!(
        load(manifest::tutoring(), &defs, "", true).err().as_deref(),
        Some("metric.arithmetic_on_nullable")
    );
    let mut defs = metric_files();
    let i = defs
        .iter()
        .position(|s| s.contains("id: active_learners"))
        .unwrap();
    defs[i] = defs[i].replace("field: beneficiary_id", "field: substitute_id");
    assert_eq!(
        load(manifest::tutoring(), &defs, "", true).err().as_deref(),
        Some("metric.nullable_measure")
    );
}

/// M11: the declared party fields cover every party reference the blueprints declare (access attributes typed
/// `User`). The check fails when one is dropped from `entities.yaml`.
#[test]
fn party_fields_cover_every_party_reference() {
    let ents = read("catalogue/entities.yaml");
    let gaps = |src: &str| -> Vec<String> {
        let c = Catalogue::load(manifest::tutoring(), src, &metric_files(), "", true).unwrap();
        s8_metrics::catalogue::party_field_gaps(&c)
    };
    assert!(gaps(&ents).is_empty(), "{:?}", gaps(&ents));
    let broken = ents.replace(
        "party_fields: [provider_id, beneficiary_id, substitute_id]",
        "party_fields: [provider_id, beneficiary_id]",
    );
    assert_eq!(gaps(&broken), vec!["occurrences.substitute_id".to_string()]);
}

/// M12: the synthetic exclusion is the same in compiler and oracle: a row is dropped when any declared ref
/// names a synthetic party, even if the filter does not read the ref. Probe: learner participations, in
/// sessions where the tutor is synthetic.
#[tokio::test(flavor = "multi_thread")]
async fn synthetic_through_unread_refs() {
    let mut defs = metric_files();
    defs.push(
        "id: probe_learner_participations\nversion: 1\nowner: test\nlabel: metric.probe\ndescription: probe\n\
         population: { entity: participation, filter: \"role == 'beneficiary'\" }\nmeasure: { kind: count }\n\
         grains: [total]\naccess: { roles: [coordinator], policy_entity: Participation }\n"
            .into(),
    );
    let c = load(manifest::tutoring(), &defs, "", true).unwrap();
    let Some((env, _)) = Env::new(&c, &[]).await else {
        return;
    };
    let m = c
        .metrics
        .iter()
        .find(|m| m.def.id == "probe_learner_participations")
        .unwrap();
    let t = &seed::tenants()[0];
    let d = env.tenant_data(&c, t.id).await;
    let mut app = env.app().await;
    let who = Caller::single(Uuid::new_v4(), "coordinator", vec![t.root]);
    let a = db::app_eval(&mut app, &c, m, t.id, &who, Grain::Total, None, &[])
        .await
        .unwrap();
    assert_eq!(
        a,
        Oracle::new(&c, &d).eval(m, Grain::Total, None, None, false)
    );
    env.drop().await;
}

/// M13: BI follows tenant placement (ADR 003): a tenant in its own schema shows the same numbers in BI as in the
/// app, and a BI role cannot read the mapping table.
#[tokio::test(flavor = "multi_thread")]
async fn bi_follows_placement() {
    let c = Catalogue::load_default(false).unwrap();
    let Some((env, _)) = Env::new(&c, &[]).await else {
        return;
    };
    assert!(env.placement_gaps().await.is_empty());
    let t = seed::tenants()
        .into_iter()
        .find(|t| t.schema.is_some())
        .unwrap();
    let bi = env.bi_role("s8_bi_south_review", Some(t.id), None).await;
    assert!(
        bi.query("SELECT * FROM analytics.bi_access", &[])
            .await
            .is_err()
    );
    let mut app = env.app().await;
    let who = Caller::single(Uuid::new_v4(), "coordinator", vec![t.root]);
    let mut bad = BTreeSet::new();
    for m in &c.metrics {
        let g = *m.def.grains.iter().max().unwrap();
        let a = db::app_eval(&mut app, &c, m, t.id, &who, g, None, &[])
            .await
            .unwrap();
        let b = db::bi_eval(&bi, m, g, None).await.unwrap();
        assert!(!a.is_empty(), "{}", m.def.id);
        if a != b {
            bad.insert(m.def.id.clone());
        }
    }
    assert!(bad.is_empty(), "BI differs for the moved tenant: {bad:?}");
    // A tenant placed in a new schema after the install is a gap until the views are regenerated.
    let late = Uuid::new_v4();
    env.owner()
        .await
        .batch_execute(&format!(
            "SELECT kernel_create_tenant_schema('t_late'); CREATE TABLE t_late.parties (LIKE public.parties INCLUDING ALL); SELECT kernel_protect('t_late.parties'::regclass); INSERT INTO public.tenants (id, name, placement, schema_name) VALUES ('{late}', 'late', 'own_schema', 't_late');"
        ))
        .await
        .unwrap();
    assert_eq!(env.placement_gaps().await, vec![late]);
    // Mapping a BI role onto it now would give an empty dashboard: refused until the views cover it.
    let o = env.owner().await;
    let refused = db::map_bi_role(&o, "s8_bi_late_review", late, None).await;
    assert_eq!(
        refused.map_err(|e| e.code),
        Err("metric.placement_gap"),
        "a BI role was mapped onto a tenant the views do not cover"
    );
    let unknown = db::map_bi_role(&o, "s8_bi_late_review", Uuid::new_v4(), None).await;
    assert_eq!(unknown.map_err(|e| e.code), Err("metric.unknown_tenant"));
    env.install(&c, &[]).await;
    assert!(env.placement_gaps().await.is_empty());
    db::map_bi_role(&o, "s8_bi_late_review", late, None)
        .await
        .expect("mapped once the views cover the tenant");
    env.drop().await;
}

/// M14: the BI tenant wall is doubled: with the view's tenant filter removed, row security on the tables still
/// keeps a BI role to its tenant, even when it forges the kernel's tenant settings.
#[tokio::test(flavor = "multi_thread")]
async fn bi_tenant_wall_holds_without_the_view_filter() {
    let c = Catalogue::load_default(false).unwrap();
    let Some((env, _)) = Env::new(&c, &[Mutation::ViewNoTenantFilter]).await else {
        return;
    };
    let ts = seed::tenants();
    let bi = env.bi_role("s8_bi_north_wall", Some(ts[0].id), None).await;
    let m = &c.metrics[0];
    let q = format!(
        "SELECT DISTINCT tenant_id FROM analytics.{}",
        m.facts_name()
    );
    let ids: Vec<Uuid> = bi
        .query(&q, &[])
        .await
        .unwrap()
        .iter()
        .map(|r| r.get(0))
        .collect();
    assert_eq!(ids, vec![ts[0].id]);
    let forged = format!(
        "BEGIN; SELECT set_config('app.tenant_id', '{}', true), set_config('app.tenant_at', extract(epoch FROM now())::text, true);",
        ts[1].id
    );
    bi.batch_execute(&forged).await.unwrap();
    let ids: Vec<Uuid> = bi
        .query(&q, &[])
        .await
        .unwrap()
        .iter()
        .map(|r| r.get(0))
        .collect();
    bi.batch_execute("COMMIT").await.unwrap();
    assert_eq!(
        ids,
        vec![ts[0].id],
        "forged tenant settings widened a BI role"
    );
    env.drop().await;
}

/// M15 (one translator): the compiler renders the residual with the kernel's public renderer, through its own
/// attribute map. This differential check holds the result to the kernel's list path: for every tenant and
/// coordinator scope, the rows the compiled residual admits are exactly the rows the list path returns, on each
/// policy entity a metric is built on.
#[tokio::test(flavor = "multi_thread")]
async fn residual_translator_matches_the_kernel_list_path() {
    let c = Catalogue::load_default(false).unwrap();
    let Some((env, _)) = Env::new(&c, &[]).await else {
        return;
    };
    let mut app = env.app().await;
    let mut checked = 0;
    let mut seen = BTreeSet::new();
    for m in &c.metrics {
        let table = c.entity(&m.entity).table.clone();
        if !seen.insert(table.clone()) || !m.def.access.attrs.is_empty() {
            continue;
        }
        for t in seed::tenants() {
            for units in [vec![t.root], vec![t.region], vec![t.sites[0]], vec![]] {
                let who = Caller::single(Uuid::new_v4(), "coordinator", units.clone());
                app.directory
                    .insert(TenantId(t.id), ActorId(who.actor), who.principal());
                let mine = db::residual_ids(&mut app, &c, m, t.id, &who).await.unwrap();
                let ctx = RequestCtx::user(TenantId(t.id), ActorId(who.actor));
                let mut theirs = vec![];
                let mut last: Option<Uuid> = None;
                loop {
                    let mut q = ListQuery::default().order("id", Dir::Asc).limit(500);
                    if let Some(l) = last {
                        q = q.filter("id", Op::Gt, Value::Uuid(l));
                    }
                    let page = app.kernel.list(&ctx, &table, q).await.unwrap();
                    for r in &page {
                        theirs.push(kernel_api::read::uuid(r, "id").unwrap());
                    }
                    if page.len() < 500 {
                        break;
                    }
                    last = theirs.last().copied();
                }
                assert_eq!(mine, theirs, "{table} {} {units:?}", t.name);
                checked += mine.len();
            }
        }
    }
    println!("S8 residual-differential {{\"rows_compared\": {checked}}}");
    assert!(checked > 0);
    env.drop().await;
}

/// A copy of the pack with `edit` applied to the fields of the blueprint on `table`.
fn with_fields(table: &str, edit: impl FnOnce(&mut Vec<manifest::Field>)) -> manifest::Manifest {
    let mut m = manifest::tutoring().clone();
    let b = m.blueprints.iter_mut().find(|b| b.table == table).unwrap();
    edit(&mut b.fields);
    m
}

fn fingerprints(c: &Catalogue) -> Vec<(String, String)> {
    c.metrics
        .iter()
        .map(|m| (m.def.id.clone(), m.fingerprint.clone()))
        .collect()
}

/// A copy of the pack where the blueprint on `table` carries one more access attribute (`topic`, on its text field
/// `field`) and `policy` is added to the pack's Cedar policies (with `replace` applied to them first).
fn with_access_attr(
    (table, field): (&str, &str),
    policy: &str,
    replace: (&str, &str),
) -> manifest::Manifest {
    let mut m = manifest::tutoring().clone();
    let b = m.blueprints.iter_mut().find(|b| b.table == table).unwrap();
    b.access.as_mut().unwrap().attrs.insert(
        "topic".into(),
        manifest::AttrDecl {
            field: field.into(),
            ref_type: None,
            kind: Some(manifest::AttrKind::String),
            closure: None,
        },
    );
    assert!(m.policies.contains(replace.0), "{}", replace.0);
    m.policies = m.policies.replacen(replace.0, replace.1, 1);
    m.policies.push_str(policy);
    m
}

/// fp-1: a fingerprint covers only what its metric reads. A new column on any table a metric reads, or a change to
/// a column no metric reads, leaves every locked fingerprint (and the committed lock) as it is.
#[test]
fn unrelated_columns_change_no_fingerprint() {
    // Fresh fingerprints (no lock), so the check holds whatever the committed lock says; the committed lock is
    // held to these by `catalogue_loads_locked_and_generated_file_is_fresh`.
    let base = load(manifest::tutoring(), &metric_files(), "", true).unwrap();
    let mut cases: Vec<(String, manifest::Manifest)> = Vec::new();
    for e in base.entities.values() {
        let Some(bp) = manifest::tutoring().blueprint_for_table(&e.table) else {
            continue;
        };
        let mut f = bp.fields.iter().find(|f| f.nullable).unwrap().clone();
        f.name = "unrelated_note".into();
        f.ty = manifest::FieldType::Text;
        cases.push((
            format!("new column on {}", e.table),
            with_fields(&e.table, |fs| fs.push(f)),
        ));
    }
    // `left_at` is on a table attendance_rate reads, but no metric reads the column itself.
    cases.push((
        "participations.left_at retyped".into(),
        with_fields("participations", |fs| {
            let f = fs.iter_mut().find(|f| f.name == "left_at").unwrap();
            f.ty = manifest::FieldType::Text;
            f.nullable = false;
        }),
    ));
    // A new access attribute only another role's policy reads (the metrics are for coordinators; the pack gives
    // managers no occurrence rule yet).
    cases.push((
        "an access attribute only managers' policies read".into(),
        with_access_attr(
            ("occurrences", "title"),
            "\npermit (principal in Role::\"manager\", action == Action::\"view\", resource is Occurrence)\n\
             when { resource.tenant == principal.tenant && resource.topic == \"maths\" };\n",
            ("", ""),
        ),
    ));
    assert!(cases.len() >= 5, "{cases:?}", cases = cases.len());
    for (what, m) in &cases {
        let got = load(m, &metric_files(), "", true).map(|c| fingerprints(&c));
        assert_eq!(
            got.as_ref().ok(),
            Some(&fingerprints(&base)),
            "an unrelated column changed a fingerprint ({what}): {got:?}"
        );
    }
    // The spike-local table too: a new column in the entity view is not an input either.
    let entities = read("catalogue/entities.yaml").replace(
        "        - { name: synthetic, type: bool }\n",
        "        - { name: synthetic, type: bool }\n        - { name: nickname, type: text, nullable: true }\n",
    );
    assert_ne!(entities, read("catalogue/entities.yaml"));
    let got = Catalogue::load(manifest::tutoring(), &entities, &metric_files(), "", true)
        .map(|c| fingerprints(&c))
        .map_err(|e| e.code);
    assert_eq!(
        got.as_ref().ok(),
        Some(&fingerprints(&base)),
        "an unrelated column changed a fingerprint (new column on parties): {got:?}"
    );
}

/// fp-2: what a metric reads is part of its fingerprint even where the SQL does not show it. Retyping a column
/// attendance_rate reads, a new value in the closed list of one, or a coordinators' view policy that starts reading
/// another access attribute leaves attendance_rate's compiled SQL byte-identical, and the lock still refuses; so does
/// an edited filter.
#[test]
fn read_inputs_change_the_fingerprint() {
    // A lock of fresh fingerprints, so the check holds whatever the committed lock says.
    let base = load(manifest::tutoring(), &metric_files(), "", true).unwrap();
    let lock = base.lock_text();
    let sql_of = |c: &Catalogue, id: &str| {
        let m = c.metrics.iter().find(|m| m.def.id == id).unwrap();
        let mut bare = m.clone();
        bare.fingerprint.clear();
        (
            sql::views(c, &bare, &["public"], &[]).unwrap(),
            sql::app_query(c, m, &Residual::Always, None, &[])
                .unwrap()
                .0,
        )
    };
    let retyped: [(&str, manifest::Manifest); 3] = [
        (
            "participations.joined_at retyped",
            with_fields("participations", |fs| {
                fs.iter_mut().find(|f| f.name == "joined_at").unwrap().ty =
                    manifest::FieldType::Text
            }),
        ),
        (
            "a new participation role (the closed list of participations.role)",
            {
                let mut m = manifest::tutoring().clone();
                let b = m
                    .blueprints
                    .iter_mut()
                    .find(|b| b.table == "occurrences")
                    .unwrap();
                b.participants
                    .insert("observer".into(), vec!["substitute_id".into()]);
                m
            },
        ),
        (
            "the coordinators' participation view starts reading an access attribute",
            with_access_attr(
                ("participations", "role"),
                "",
                (
                    "resource is Participation)\nwhen { resource.tenant == principal.tenant && resource.site in Role::\"coordinator\".scope };",
                    "resource is Participation)\nwhen { resource.tenant == principal.tenant && resource.site in Role::\"coordinator\".scope && resource.topic != \"observer\" };",
                ),
            ),
        ),
    ];
    for (what, m) in &retyped {
        let fresh = load(m, &metric_files(), "", true).unwrap();
        assert_eq!(
            sql_of(&fresh, "attendance_rate"),
            sql_of(&base, "attendance_rate"),
            "{what}: the case needs SQL the change does not touch"
        );
        assert_eq!(
            load(m, &metric_files(), &lock, false).err().as_deref(),
            Some("metric.changed_without_version"),
            "a read input changed without a new version ({what})"
        );
    }
    let mut defs = metric_files();
    let i = defs
        .iter()
        .position(|s| s.contains("id: attendance_rate"))
        .unwrap();
    defs[i] = defs[i].replace("'beneficiary_absent'", "'provider_absent'");
    assert_eq!(
        load(manifest::tutoring(), &defs, &lock, false)
            .err()
            .as_deref(),
        Some("metric.changed_without_version"),
        "an edited filter kept its version"
    );
}

/// fp-3: the read set is complete. Every `alias.column` the emitted SQL names (both targets, the app query with a
/// coordinator's residual) is in the metric's read set for the table that alias stands for. A column the compiler
/// starts reading without adding it to `fingerprint::reads` fails here.
#[test]
fn read_set_covers_every_column_the_sql_names() {
    let c = load(manifest::tutoring(), &metric_files(), "", true).unwrap();
    let engine = kernel::access::AccessEngine::from_manifest(manifest::tutoring()).unwrap();
    let p = kernel::access::PrincipalInfo::single("coordinator", vec![Uuid::new_v4()], vec![]);
    let mut checked = 0;
    for m in &c.metrics {
        let reads = s8_metrics::fingerprint::reads(&c, m).unwrap();
        let r = engine
            .residual(
                &m.policy_map,
                TenantId(Uuid::new_v4()),
                ActorId(Uuid::new_v4()),
                &p,
                "view",
                0,
            )
            .unwrap();
        let sqls = [
            sql::views(&c, m, &["public"], &[]).unwrap(),
            sql::app_query(&c, m, &r, m.def.dimensions.first().map(String::as_str), &[])
                .unwrap()
                .0,
        ];
        for q in sqls {
            let toks: Vec<String> = Tokenizer::new(&PostgreSqlDialect {}, &q)
                .tokenize()
                .unwrap()
                .into_iter()
                .filter(|t| !matches!(t, Token::Whitespace(_)))
                .map(|t| t.to_string())
                .collect();
            // alias -> table, from `FROM|JOIN [schema.]table alias`.
            let mut alias = std::collections::BTreeMap::new();
            for (i, t) in toks.iter().enumerate() {
                if !matches!(t.to_ascii_uppercase().as_str(), "FROM" | "JOIN") {
                    continue;
                }
                let (table, a) = match toks.get(i + 2).map(String::as_str) {
                    Some(".") => (&toks[i + 3], toks.get(i + 4)),
                    _ => (&toks[i + 1], toks.get(i + 2)),
                };
                if let Some(a) = a {
                    alias.insert(a.clone(), table.clone());
                }
            }
            for w in toks.windows(3) {
                let [a, dot, col] = w else { unreachable!() };
                let Some(table) = alias.get(a) else { continue };
                if dot != "." {
                    continue;
                }
                let Some(e) = c.entities.values().find(|e| &e.table == table) else {
                    continue; // config_values (the zone), closure tables: not entity columns
                };
                let read = reads.columns.get(&e.name).is_some_and(|s| s.contains(col));
                assert!(
                    read,
                    "{}: the SQL reads {table}.{col} (alias {a}) outside the read set {:?}",
                    m.def.id, reads.columns
                );
                checked += 1;
            }
        }
    }
    println!("S8 read set {{\"column_refs_checked\": {checked}}}");
    assert!(checked > 100, "{checked}");
}

/// fp-4: the lock names its fingerprint scheme. A lock of an older scheme is refused at load (never compared, never
/// rewritten silently); `emit --relock` rewrites it only when every entry still matches its definition under the
/// scheme it was written with, for exactly the same versions.
#[test]
fn old_scheme_locks_are_refused_and_relocked_deliberately() {
    use s8_metrics::fingerprint::{self, Lock, SCHEME, check_relock, parse_lock};
    let fresh = |defs: &[String]| load(manifest::tutoring(), defs, "", true).unwrap();
    let c = fresh(&metric_files());
    // The lock as scheme 1 wrote it: no scheme line, scheme-1 fingerprints.
    let scheme1: String = c
        .metrics
        .iter()
        .map(|m| {
            let fp = fingerprint::fingerprint(&c, m, 1).unwrap();
            format!("{} {} {fp}\n", m.def.id, m.def.version)
        })
        .collect();
    let old = parse_lock(&scheme1).unwrap();
    assert_eq!(old.scheme, Some(1));
    assert_eq!(
        load(manifest::tutoring(), &metric_files(), &scheme1, false)
            .err()
            .as_deref(),
        Some("metric.lock_scheme_changed"),
        "an old-scheme lock was compared with new-scheme fingerprints"
    );
    assert_eq!(check_relock(&c, &old), Ok(1));
    let code = |r: Result<u32, s8_metrics::catalogue::Refusal>| r.err().map(|e| e.code);
    // A definition changed alongside the scheme: the relock refuses.
    let mut defs = metric_files();
    let i = defs
        .iter()
        .position(|s| s.contains("id: active_learners"))
        .unwrap();
    defs[i] = defs[i].replace(
        "status == 'done'",
        "status in ['done', 'beneficiary_absent']",
    );
    assert_eq!(
        code(check_relock(&fresh(&defs), &old)),
        Some("metric.changed_without_version"),
        "a relock carried a definition change"
    );
    // A version added or dropped under the relock: refused.
    let mut fewer = old.clone();
    fewer.entries.pop_first();
    assert_eq!(
        code(check_relock(&c, &fewer)),
        Some("metric.relock_versions_differ")
    );
    // Nothing to relock under the current scheme.
    let current = Lock {
        scheme: Some(SCHEME),
        ..old.clone()
    };
    assert_eq!(
        code(check_relock(&c, &current)),
        Some("metric.relock_same_scheme")
    );
    // The committed lock is the current scheme, and a scheme line can only open the lock.
    assert_eq!(
        parse_lock(&read("catalogue/metrics.lock")).unwrap().scheme,
        Some(SCHEME)
    );
    assert!(parse_lock("a 1 ff\nscheme 2\n").is_err());
}

/// The six definitions plus `extra` (sessions_held under another id and roles).
fn with_probe_metric(id: &str, roles: &str) -> Vec<String> {
    let mut defs = metric_files();
    let base = defs
        .iter()
        .find(|s| s.contains("id: sessions_held"))
        .unwrap()
        .clone();
    let mut d: Y = serde_yaml_ng::from_str(&base).unwrap();
    d["id"] = Y::String(id.into());
    d["access"]["roles"] = serde_yaml_ng::from_str(roles).unwrap();
    defs.push(serde_yaml_ng::to_string(&d).unwrap());
    defs
}

fn fingerprint_of(m: &manifest::Manifest, defs: &[String], id: &str) -> String {
    let c = load(m, defs, "", true).unwrap_or_else(|e| panic!("{e}"));
    c.metrics
        .iter()
        .find(|x| x.def.id == id)
        .unwrap()
        .fingerprint
        .clone()
}

fn with_policies(from: &str, to: &str) -> manifest::Manifest {
    let mut m = manifest::tutoring().clone();
    assert!(m.policies.contains(from), "{from}");
    m.policies = m.policies.replacen(from, to, 1);
    m
}

/// fp-6: the access rule itself is an input, whichever caller attributes it needs. A parent's view of occurrences
/// reads the resource only once the caller has children; changing what it reads changes the fingerprint. A metric
/// whose roles see nothing is refused (no rule to fingerprint).
#[test]
fn access_rules_are_fingerprinted_whatever_the_caller() {
    let defs = with_probe_metric("parents_sessions", "[parent]");
    let before = fingerprint_of(manifest::tutoring(), &defs, "parents_sessions");
    let m = with_policies(
        "Role::\"parent\".children.contains(resource.beneficiary) };",
        "Role::\"parent\".children.contains(resource.provider) };",
    );
    assert_ne!(
        fingerprint_of(&m, &defs, "parents_sessions"),
        before,
        "a children-based rule changed without a fingerprint change"
    );
    assert_eq!(
        load(
            manifest::tutoring(),
            &with_probe_metric("nobodys_sessions", "[nobody]"),
            "",
            true
        )
        .err()
        .as_deref(),
        Some("metric.roles_see_nothing"),
        "a metric its roles can never see was fingerprinted"
    );
}

/// fp-6, for the caller sets added since (`units`, `paired`): a rule that reads the resource only once the caller
/// holds one of them is an input too.
#[test]
fn rules_on_units_and_pairs_are_fingerprinted() {
    let defs = with_probe_metric("tutors_sessions", "[tutor]");
    for (set, attr) in [("units", "site"), ("paired", "beneficiary")] {
        // Both rules see nothing for a caller whose set is empty, so only a probe holding it tells them apart.
        let print = |and: &str| {
            let m = with_policies(
                "resource.provider == principal };",
                &format!("Role::\"tutor\".{set}.contains(resource.{attr}){and} }};"),
            );
            fingerprint_of(&m, &defs, "tutors_sessions")
        };
        assert_ne!(
            print(""),
            print(" && resource.provider == principal"),
            "a rule on the caller's {set} changed without a fingerprint change"
        );
    }
}

/// fp-5: the canonical residual does not depend on the order of its parts or the numbering of its placeholders,
/// and still tells different conditions apart.
#[test]
fn canonical_residuals_ignore_order_only() {
    use kernel::access::SqlParam::Text;
    use s8_metrics::fingerprint::canonical_residual;
    let (x, y) = (Text("x".into()), Text("y".into()));
    let a = canonical_residual(
        "((b.tenant_id = $1) AND ((b.site_id = $2) OR (b.party_id = $3)))",
        &[x.clone(), y.clone()],
    )
    .unwrap();
    let b = canonical_residual(
        "(((b.party_id = $2) OR ($3 = b.site_id)) AND (b.tenant_id = $1))",
        &[y.clone(), x.clone()],
    )
    .unwrap();
    assert_eq!(
        a, b,
        "the same residual in another order canonicalised differently"
    );
    for other in [
        canonical_residual(
            "((b.tenant_id = $1) AND ((b.site_id = $2) OR (b.party_id = $3)))",
            &[y.clone(), x.clone()],
        ),
        canonical_residual(
            "((b.tenant_id = $1) AND ((b.site_id = $2) AND (b.party_id = $3)))",
            &[x.clone(), y.clone()],
        ),
        canonical_residual(
            "((b.tenant_id = $1) AND (NOT ((b.site_id = $2) OR (b.party_id = $3))))",
            &[x.clone(), y.clone()],
        ),
    ] {
        assert_ne!(other.unwrap(), a, "different residuals canonicalised alike");
    }
}

/// fp-6: flipping the coordinators' occurrence condition reads the same attributes and the same columns, and still
/// changes the fingerprint of every metric scoped by it.
#[test]
fn flipped_access_conditions_change_the_fingerprint() {
    let base = load(manifest::tutoring(), &metric_files(), "", true).unwrap();
    let m = with_policies(
        "resource.site in Role::\"coordinator\".scope };",
        "!(resource.site in Role::\"coordinator\".scope) };",
    );
    let flipped = load(&m, &metric_files(), "", true).unwrap();
    for (a, b) in base.metrics.iter().zip(&flipped.metrics) {
        if a.def.access.policy_entity == "Occurrence" && a.def.access.attrs.is_empty() {
            assert_ne!(
                a.fingerprint, b.fingerprint,
                "a flipped access condition kept its fingerprint ({})",
                a.def.id
            );
        }
    }
}
