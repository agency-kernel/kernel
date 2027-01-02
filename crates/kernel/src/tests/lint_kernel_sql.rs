//! Every SQL text the kernel can send passes the lint: fixed statements, the migration, and builder output for
//! each operation under real residuals (always, coordinator scope with closure sub-select, tutor, parent, combined).
use kernel_api::{ActorId, Dir, ListQuery, Op, Record, TenantId, Utc, Value};
use uuid::Uuid;

use super::fixtures::NOW;
use super::harness::migration;
use crate::access::{AccessEngine, PrincipalInfo, Residual};
use crate::catalog::Catalog;
use crate::guardrails::{kernel_static_sql, lint};
use crate::query;

fn principals() -> Vec<PrincipalInfo> {
    let u = || Uuid::new_v4();
    // Every role held gets the scope and the children (each role's own entry), so scoped and unscoped roles mix.
    let p = |roles: &[&str], scope: Vec<Uuid>, children: Vec<Uuid>| PrincipalInfo {
        roles: roles.iter().map(|s| s.to_string()).collect(),
        scopes: roles
            .iter()
            .map(|r| (r.to_string(), scope.clone()))
            .collect(),
        children: roles
            .iter()
            .map(|r| (r.to_string(), children.clone()))
            .collect(),
        units: Default::default(),
        paired: Default::default(),
        ..Default::default()
    };
    vec![
        p(&["coordinator"], vec![u()], vec![]),
        p(&["coordinator"], vec![u(), u()], vec![]),
        p(&["tutor"], vec![], vec![]),
        p(&["parent"], vec![], vec![u(), u()]),
        p(&["tutor", "parent"], vec![], vec![u()]),
        p(&["coordinator", "tutor"], vec![u()], vec![]),
        // A narrow coordinator with a wider membership of another role (the role-scoped principal).
        PrincipalInfo {
            roles: vec!["coordinator".into(), "manager".into()],
            scopes: [
                ("coordinator".to_string(), vec![u()]),
                ("manager".to_string(), vec![u(), u()]),
            ]
            .into(),
            children: Default::default(),
            units: Default::default(),
            paired: Default::default(),
            ..Default::default()
        },
        p(&[], vec![], vec![]),
    ]
}

#[test]
fn builder_output_and_fixed_sql_pass_the_lint() {
    let cat = Catalog::builtin();
    let tenant_tables = cat.tenant_table_names();
    let eng = AccessEngine::builtin().unwrap();
    let t = cat.table("occurrences").unwrap();
    let map = t.access.as_ref().unwrap();
    let (tenant, actor) = (TenantId(Uuid::new_v4()), ActorId(Uuid::new_v4()));
    let mut residuals = vec![Residual::Always];
    let mut conditional = 0;
    for p in principals() {
        for a in crate::access::ACTIONS {
            let r = eng.residual(map, tenant, actor, &p, a, NOW).unwrap();
            conditional += matches!(r, Residual::Conditional(_)) as usize;
            residuals.push(r);
        }
    }
    assert!(
        conditional >= 10,
        "the sample must exercise real residuals, got {conditional}"
    );

    let q = ListQuery::default()
        .filter("starts_at", Op::Lt, Value::Time(Utc::now()))
        .filter("status", Op::Eq, Value::Text("planned".into()))
        .order("starts_at", Dir::Desc)
        .limit(20);
    let mut rec = Record::new();
    rec.insert("title".into(), Value::Text("x".into()));
    rec.insert("status".into(), Value::Text("done".into()));
    let id = Uuid::new_v4();
    let mut sqls: Vec<String> = vec![];
    // An insert must carry every required field (`field.missing` otherwise).
    let mut full = rec.clone();
    for f in ["site_id", "provider_id", "beneficiary_id"] {
        full.insert(f.into(), Value::Uuid(Uuid::new_v4()));
    }
    for f in ["starts_at", "ends_at"] {
        full.insert(f.into(), Value::Time(Utc::now()));
    }
    sqls.push(
        query::insert_with(
            t,
            tenant,
            &full,
            &Record::new(),
            &[],
            &crate::integrity::RecordWrite::for_tests(),
        )
        .unwrap()
        .0
        .sql,
    );
    // What times a filter an agency chooses (ADR 039): a field of the list, and one of a linked record.
    let units = cat.table("org_units").unwrap();
    for r in residuals.iter().filter(|r| **r != Residual::Never) {
        let linked = query::Probed::Linked {
            by: "site_id",
            far: units,
            field: "name",
            view: r,
        };
        for what in [query::Probed::Column("title"), linked] {
            sqls.push(query::filter_probe(t, tenant, &what, r).unwrap().sql);
        }
        sqls.push(
            query::select_list(t, tenant, &q, r, crate::Limits::declared().list)
                .unwrap()
                .sql,
        );
        sqls.push(query::select_by_id(t, tenant, id, r).unwrap().sql);
        sqls.push(query::exists_by_id(t, tenant, id, r).unwrap().sql);
        sqls.push(
            query::update_with(
                t,
                tenant,
                id,
                &rec,
                &Record::new(),
                r,
                &[],
                &crate::integrity::RecordWrite::for_tests(),
            )
            .unwrap()
            .sql,
        );
    }
    // Generic browse (back-office lists): search, offset, totals, grouped counts and per-row edit flags, on every
    // table that has an access map and a text column, under that table's real residuals.
    let mut browsed = 0;
    for bt in cat.tables().filter(|bt| bt.access.is_some()) {
        let Some(text) = bt
            .columns
            .iter()
            .find(|c| c.ty == crate::catalog::SqlType::Text && !c.kernel_owned)
        else {
            continue;
        };
        let mut rs = vec![Residual::Always];
        for p in principals() {
            for a in crate::access::ACTIONS {
                let r = eng
                    .residual(bt.access.as_ref().unwrap(), tenant, actor, &p, a, NOW)
                    .unwrap();
                if r != Residual::Never {
                    rs.push(r);
                }
            }
        }
        let mut bq = ListQuery::default().order(text.name, Dir::Asc).limit(25);
        bq.search = Some((vec![text.name.to_string()], "50%_off\\".into()));
        bq.offset = Some(50);
        for r in &rs {
            sqls.push(
                query::select_list(bt, tenant, &bq, r, crate::Limits::declared().list)
                    .unwrap()
                    .sql,
            );
            sqls.push(
                query::count_list(bt, tenant, &bq, None, r, &[], &[])
                    .unwrap()
                    .sql,
            );
            sqls.push(
                query::count_grouped(bt, tenant, &bq, None, r, text.name, &[], &[])
                    .unwrap()
                    .sql,
            );
            sqls.push(query::ids_matching(bt, tenant, &[id], r).unwrap().sql);
            sqls.push(
                query::ids_matching_without(bt, tenant, &[id], r, "provider_id")
                    .unwrap()
                    .sql,
            );
        }
        browsed += 1;
    }
    assert!(browsed >= 2, "browse builders linted on {browsed} tables");
    // Read model: lookup sub-selects (selected and sorted on) under every residual of the looked-up table (G73).
    let (mut looked, mut masked) = (0, 0);
    for bt in cat.tables().filter(|bt| !bt.lookups.is_empty()) {
        for c in &bt.lookups {
            let rel = cat.table(c.table).unwrap();
            let mut rs = vec![Residual::Always];
            for p in principals() {
                rs.push(
                    eng.residual(rel.access.as_ref().unwrap(), tenant, actor, &p, "view", NOW)
                        .unwrap(),
                );
            }
            for r in rs {
                // An internal field is masked by the same kind of residual (G-PCW-8): lint that SQL too.
                let internal = c.internal.then(|| r.clone());
                let lookups = [query::Lookup {
                    name: c.name,
                    table: rel,
                    by: c.by,
                    on: c.on,
                    field: c.field,
                    ty: c.ty,
                    view: r,
                    named: vec![],
                    shared: None,
                    list: c.list,
                    internal,
                }];
                let mut b = query::Binder::new(tenant);
                if let Some(like) = query::lookup_like(&lookups[0], bt, "%a%", &mut b).unwrap() {
                    // A search reads through the mask of an internal field, as the column does: no row is found by what
                    // its reader is not shown.
                    if let Some(Residual::Conditional(_)) = &lookups[0].internal {
                        assert!(
                            like.contains("CASE WHEN"),
                            "SEARCHED PAST ITS MASK: {}: {like}",
                            c.name
                        );
                        masked += 1;
                    }
                    let (id, t, tc) = (bt.id_column, bt.name, bt.tenant_column);
                    sqls.push(format!("SELECT {id} FROM {t} WHERE {tc} = $1 AND {like}"));
                }
                let lq = ListQuery::default().order(c.name, Dir::Asc);
                let lim = crate::Limits::declared().list;
                sqls.push(
                    query::select_list_with(
                        bt,
                        tenant,
                        &lq,
                        None,
                        &Residual::Always,
                        lim,
                        &[],
                        &[],
                        &lookups,
                    )
                    .unwrap()
                    .sql,
                );
            }
            looked += 1;
        }
    }
    assert!(looked >= 2, "lookups linted: {looked}");
    assert!(masked >= 1, "no lookup of an internal field was searched");
    // Read model: count sub-selects (selected, filtered and sorted on) under every residual of the related
    // table, label copies on insert and update, and the label cascade.
    let mut counted = 0;
    for bt in cat.tables().filter(|bt| !bt.counts.is_empty()) {
        for c in &bt.counts {
            let rel = cat.table(c.table).unwrap();
            let mut rs = vec![Residual::Always];
            for p in principals() {
                let r = eng
                    .residual(rel.access.as_ref().unwrap(), tenant, actor, &p, "view", NOW)
                    .unwrap();
                rs.push(r);
            }
            // The listed table's own residuals (its view for every principal), paired with the related ones.
            let views: Vec<Residual> = principals()
                .iter()
                .map(|p| {
                    eng.residual(bt.access.as_ref().unwrap(), tenant, actor, p, "view", NOW)
                        .unwrap()
                })
                .collect();
            // Through a list (G24): the list table's residuals, paired with the related ones.
            let via = c.through.as_ref().map(|th| cat.table(th.table).unwrap());
            let mut ths = vec![Residual::Always];
            if let Some(via) = via {
                for p in principals() {
                    ths.push(
                        eng.residual(via.access.as_ref().unwrap(), tenant, actor, &p, "view", NOW)
                            .unwrap(),
                    );
                }
            }
            // The record a row belongs to: its residuals, paired in the same way.
            let inside = c.belongs_to.as_ref().map(|w| cat.table(w.table).unwrap());
            let mut ins = vec![Residual::Always, Residual::Never];
            if let Some(of) = inside {
                for p in principals() {
                    ins.push(
                        eng.residual(of.access.as_ref().unwrap(), tenant, actor, &p, "view", NOW)
                            .unwrap(),
                    );
                }
            }
            for (i, r) in rs.into_iter().enumerate() {
                let count = query::Count {
                    name: c.name,
                    table: rel,
                    by: c.by,
                    on: c.on,
                    where_in: &c.where_in,
                    from: c
                        .from_today
                        .map(|f| (f, chrono::Utc::now().date_naive(), chrono::Utc::now())),
                    in_span: c.in_span.map(|(f, _)| {
                        let day = (chrono::Utc::now().date_naive(), chrono::Utc::now());
                        (
                            f,
                            (i % 2 == 0).then_some(query::Days { from: day, to: day }),
                        )
                    }),
                    within: c.within,
                    at_least: &c.at_least,
                    meets: c.meets.as_ref().map(|of| {
                        let seen = |name| {
                            let (table, p) = (
                                cat.table(name).unwrap(),
                                &principals()[i % principals().len()],
                            );
                            let map = table.access.as_ref().unwrap();
                            let view = eng.residual(map, tenant, actor, p, "view", NOW).unwrap();
                            (table, view)
                        };
                        let (table, view) = seen(of.table);
                        query::Meets {
                            table,
                            of,
                            view,
                            person: of.person.as_ref().map(|p| seen(p.table)),
                            today: chrono::Utc::now().date_naive(),
                        }
                    }),
                    view: r,
                    belongs_to: c.belongs_to.as_ref().map(|w| query::BelongsTo {
                        table: inside.unwrap(),
                        on: w.on,
                        where_in: &w.where_in,
                        view: ins[i % ins.len()].clone(),
                    }),
                    through: c.through.as_ref().map(|th| query::Through {
                        table: via.unwrap(),
                        by: th.by,
                        list: th.list,
                        view: ths[i % ths.len()].clone(),
                    }),
                    measure: query::Measure::Rows,
                };
                // Sums, ratios, fills and ages (G-PCA2-1, G-PCW-41) render their own SQL: a ratio or a fill over this count twice.
                let measure = match &c.measure {
                    crate::catalog::Measure::Rows => query::Measure::Rows,
                    crate::catalog::Measure::SumMinutes { from, to } => {
                        query::Measure::SumMinutes { from, to }
                    }
                    crate::catalog::Measure::SumOf { of } => query::Measure::SumOf { of },
                    crate::catalog::Measure::Ratio { .. } => {
                        query::Measure::Ratio(Box::new(count.clone()), Box::new(count.clone()))
                    }
                    crate::catalog::Measure::Fill { over_default, .. } => query::Measure::Fill {
                        of: Box::new(count.clone()),
                        over: Box::new(count.clone()),
                        room: Some(Box::new(count.clone())),
                        over_default: *over_default,
                    },
                    crate::catalog::Measure::MonthsSince { of } => query::Measure::MonthsSince {
                        of,
                        today: chrono::NaiveDate::from_ymd_opt(2026, 12, 18).unwrap(),
                    },
                    crate::catalog::Measure::DaysToFirst { from, to } => {
                        query::Measure::DaysToFirst { from, to }
                    }
                    crate::catalog::Measure::Distinct { of, with } => {
                        query::Measure::Distinct { of, with }
                    }
                };
                let count = query::Count { measure, ..count };
                let cq = ListQuery::default()
                    .filter(c.name, Op::Ge, Value::Int(1))
                    .order(c.name, Dir::Desc);
                let counts = [count];
                for own in [Residual::Always, views[i % views.len()].clone()] {
                    if own == Residual::Never {
                        continue;
                    }
                    let lim = crate::Limits::declared().list;
                    sqls.push(
                        query::select_list_with(
                            bt,
                            tenant,
                            &cq,
                            None,
                            &own,
                            lim,
                            &counts,
                            &[],
                            &[],
                        )
                        .unwrap()
                        .sql,
                    );
                    sqls.push(
                        query::count_list(bt, tenant, &cq, None, &own, &counts, &[])
                            .unwrap()
                            .sql,
                    );
                }
                counted += 1;
            }
        }
    }
    assert!(counted >= 2, "count sub-selects linted {counted} times");
    let mut labelled = 0;
    for bt in cat.tables().filter(|bt| !bt.labels.is_empty()) {
        let mut derived = Record::new();
        let mut set = Record::new();
        for l in &bt.labels {
            // A display label is text; a label copying a field (G8) has that field's type: a value of the column's
            // own type, whichever it is.
            use crate::catalog::SqlType;
            let ty = bt.columns.iter().find(|c| c.name == l.column).map(|c| c.ty);
            let v = match ty.expect("a label is a column") {
                SqlType::Uuid => Value::Uuid(id),
                SqlType::Text => Value::Text("x".into()),
                SqlType::Int8 => Value::Int(1),
                SqlType::Numeric(_) => Value::Decimal("1".into()),
                SqlType::Bool => Value::Bool(true),
                SqlType::Timestamptz => Value::Time(chrono::Utc::now()),
                SqlType::Date => Value::Date(chrono::Utc::now().date_naive()),
                SqlType::Jsonb => Value::Json(serde_json::json!("x")),
                SqlType::Bytea => unreachable!("a label never copies a file's bytes"),
            };
            derived.insert(l.column.into(), v.clone());
            set.insert(l.of.into(), Value::Uuid(id));
            sqls.push(
                query::set_label(bt, tenant, l.column, l.of, id, &v)
                    .unwrap()
                    .sql,
            );
        }
        // Labels masked for each reader (under every principal's view of each target): projection, search,
        // filter, grouping and the returned row of a write.
        for p in principals() {
            let masks: Vec<query::LabelMask> = bt
                .labels
                .iter()
                .map(|l| {
                    let target = cat.table(l.target).unwrap();
                    query::LabelMask {
                        column: l.column,
                        of: l.of,
                        target,
                        view: eng
                            .residual(
                                target.access.as_ref().unwrap(),
                                tenant,
                                actor,
                                &p,
                                "view",
                                NOW,
                            )
                            .unwrap(),
                        internal: false,
                        row: None,
                        full: None,
                    }
                })
                .collect();
            let l0 = bt.labels[0].column;
            let mut lq = ListQuery::default()
                .filter(l0, Op::Eq, Value::Text("x".into()))
                .order(l0, Dir::Asc);
            lq.search = Some((vec![l0.to_string()], "x".into()));
            let lim = crate::Limits::declared().list;
            sqls.push(
                query::select_list_with(
                    bt,
                    tenant,
                    &lq,
                    None,
                    &Residual::Always,
                    lim,
                    &[],
                    &masks,
                    &[],
                )
                .unwrap()
                .sql,
            );
            sqls.push(
                query::count_grouped(bt, tenant, &lq, None, &Residual::Always, l0, &[], &masks)
                    .unwrap()
                    .sql,
            );
            sqls.push(
                query::select_by_id_masked(bt, tenant, id, &Residual::Always, &masks)
                    .unwrap()
                    .sql,
            );
            sqls.push(
                query::update_with(
                    bt,
                    tenant,
                    id,
                    &set,
                    &derived,
                    &Residual::Always,
                    &masks,
                    &crate::integrity::RecordWrite::for_tests(),
                )
                .unwrap()
                .sql,
            );
        }
        sqls.push(
            query::update_with(
                bt,
                tenant,
                id,
                &set,
                &derived,
                &Residual::Always,
                &[],
                &crate::integrity::RecordWrite::for_tests(),
            )
            .unwrap()
            .sql,
        );
        labelled += 1;
    }
    assert!(labelled >= 2, "label builders linted on {labelled} tables");
    let since = chrono::DateTime::UNIX_EPOCH;
    sqls.push(crate::automations::told(t, tenant, "x", "engagement_id", actor.0, since).sql);
    // Internal fields (ADR 004 field masks) masked on the row itself, under every principal's `view_internal`:
    // projection, search, filter, grouping and sorting.
    let mut masked = 0;
    let mut both = 0;
    for bt in cat.tables().filter(|bt| !bt.internal.is_empty()) {
        for p in principals() {
            let view = eng
                .residual(
                    bt.access.as_ref().unwrap(),
                    tenant,
                    actor,
                    &p,
                    "view_internal",
                    NOW,
                )
                .unwrap();
            let masks: Vec<query::LabelMask> = bt
                .internal
                .iter()
                .map(|c| query::LabelMask {
                    column: c,
                    of: bt.id_column,
                    target: bt,
                    view: view.clone(),
                    internal: true,
                    row: None,
                    full: None,
                })
                .collect();
            // A text internal field callers may filter on, for the filter, search, grouping and sort statements;
            // a table with none (the participation's staff note is not filterable) still lints its masked
            // projection and detail read.
            let text = bt
                .internal
                .iter()
                .find(|c| {
                    bt.column(c)
                        .is_some_and(|c| c.ty == crate::catalog::SqlType::Text)
                        && bt.list.filter.iter().any(|f| f == *c)
                })
                .copied();
            let lim = crate::Limits::declared().list;
            // Under Always and under the principal's own `view` residual: a conditional view combined with a
            // conditional `view_internal` puts both residuals' parameters in one statement.
            let seen = eng
                .residual(bt.access.as_ref().unwrap(), tenant, actor, &p, "view", NOW)
                .unwrap();
            if matches!(seen, Residual::Conditional(_)) && matches!(view, Residual::Conditional(_))
            {
                both += 1;
            }
            for v in [Residual::Always, seen] {
                if v == Residual::Never {
                    continue;
                }
                // The masked projection: a plain page and the detail read.
                sqls.push(
                    query::select_list_with(
                        bt,
                        tenant,
                        &ListQuery::default(),
                        None,
                        &v,
                        lim,
                        &[],
                        &masks,
                        &[],
                    )
                    .unwrap()
                    .sql,
                );
                sqls.push(
                    query::select_by_id_masked(bt, tenant, id, &v, &masks)
                        .unwrap()
                        .sql,
                );
                let Some(text) = text else {
                    continue;
                };
                let mut lq = ListQuery::default()
                    .filter(text, Op::Eq, Value::Text("x".into()))
                    .order(text, Dir::Desc);
                lq.search = Some((vec![text.to_string()], "x".into()));
                sqls.push(
                    query::select_list_with(bt, tenant, &lq, None, &v, lim, &[], &masks, &[])
                        .unwrap()
                        .sql,
                );
                sqls.push(
                    query::count_grouped(bt, tenant, &lq, None, &v, text, &[], &masks)
                        .unwrap()
                        .sql,
                );
                // The typed filter's leaf on the internal field, ANDed with the caller's `view_internal`, inside
                // the view residual.
                let f =
                    crate::filter::parse(&serde_json::json!({ "field": text, "op": "is_empty" }))
                        .unwrap();
                let c = crate::filter::Compiled {
                    linked: vec![],
                    plan: crate::filter::check(bt, &f, &crate::Limits::declared().filter).unwrap(),
                    outer: bt,
                    counts: vec![],
                    lookups: vec![],
                    targets: Default::default(),
                    calendar: None,
                    internal_view: view.clone(),
                    self_view: None,
                    related: Default::default(),
                    related_lookups: Default::default(),
                };
                sqls.push(
                    query::select_list_with(
                        bt,
                        tenant,
                        &ListQuery::default(),
                        Some(&c),
                        &v,
                        lim,
                        &[],
                        &masks,
                        &[],
                    )
                    .unwrap()
                    .sql,
                );
            }
        }
        masked += 1;
    }
    assert!(masked >= 2, "internal masks linted on {masked} tables");
    // A field the tenant added, of each type, on the rows where one of its readers reads it.
    let mut own_terms = 0;
    for p in principals() {
        let v = eng.residual(map, tenant, actor, &p, "view", NOW).unwrap();
        for (ty, term) in [
            (
                "text",
                serde_json::json!({ "op": "contains", "value": "x" }),
            ),
            ("int", serde_json::json!({ "op": "range", "from": 1 })),
            ("decimal", serde_json::json!({ "op": "eq", "value": "1.5" })),
            (
                "date",
                serde_json::json!({ "op": "range", "from": "2026-01-01" }),
            ),
            ("bool", serde_json::json!({ "op": "eq", "value": true })),
            ("choice", serde_json::json!({ "op": "in", "values": [id] })),
            (
                "choices",
                serde_json::json!({ "op": "contains_any", "values": [id] }),
            ),
        ] {
            let mut j = term;
            j["field"] = serde_json::json!("x.own");
            let Ok(crate::filter::Filter::Term(x)) = crate::filter::parse(&j) else {
                panic!("{j}");
            };
            let own = crate::filter::Own {
                values: "tenant_field_values",
                code: "own".into(),
                readers: vec![Residual::Never, v.clone()],
            };
            let lim = &crate::Limits::declared().filter;
            let c = crate::filter::Compiled {
                plan: crate::filter::Plan::Leaf(
                    crate::filter::check_own(&x, ty, own, lim).unwrap(),
                ),
                outer: t,
                counts: vec![],
                lookups: vec![],
                targets: Default::default(),
                calendar: None,
                internal_view: Residual::Never,
                self_view: None,
                related: Default::default(),
                related_lookups: Default::default(),
                linked: vec![],
            };
            let all = ListQuery::default();
            let q =
                query::count_list_of(t, tenant, &all, Some(&c), &Residual::Always, &[], &[], None);
            sqls.push(q.unwrap().sql);
            own_terms += 1;
        }
    }
    assert!(own_terms > 0);
    assert!(
        both >= 1,
        "a conditional view with a conditional view_internal linted {both} times"
    );
    // Reference checks (`ref:` fields): internal targets such as the org closure are read under Always.
    let closure = cat.table("org_closure").unwrap();
    sqls.push(
        query::exists_by_id(closure, tenant, id, &Residual::Always)
            .unwrap()
            .sql,
    );
    // Saved views: the reader's own and role-shared views (list and one locked), the insert, update and delete.
    let sv = cat.table("saved_views").unwrap();
    let roles = vec!["coordinator".to_string()];
    for one in [None, Some(id)] {
        sqls.push(
            query::select_views(sv, tenant, "learners", id, &roles, one, 10)
                .unwrap()
                .sql,
        );
    }
    let mut view = Record::new();
    view.insert("entity".into(), Value::Text("learners".into()));
    view.insert("name".into(), Value::Text("x".into()));
    view.insert("owner_id".into(), Value::Uuid(id));
    view.insert("definition".into(), Value::Json(serde_json::json!({})));
    sqls.push(query::insert(sv, tenant, &view).unwrap().0.sql);
    sqls.push(
        query::update(sv, tenant, id, &view, &Residual::Always)
            .unwrap()
            .sql,
    );
    sqls.push(query::delete_by_id(sv, tenant, id).unwrap().sql);
    // Messaging: the outbox insert (duplicates ignored by the unique index) and the reads of the dispatcher.
    let d = cat.table("deliveries").unwrap();
    let mut row = Record::new();
    row.insert("flow".into(), Value::Text("occurrence".into()));
    sqls.push(query::ignoring_duplicates(query::insert(d, tenant, &row).unwrap().0).sql);
    // Durable jobs: the insert of a planned job (duplicates ignored by the unique key).
    let j = cat.table("jobs").unwrap();
    let mut job = Record::new();
    job.insert("job_key".into(), Value::Text("ev/x".into()));
    sqls.push(query::ignoring_duplicates(query::insert(j, tenant, &job).unwrap().0).sql);
    let cp = cat.table("contact_points").unwrap();
    let q2 = ListQuery::default()
        .filter("party_id", Op::Eq, Value::Uuid(id))
        .filter("verified", Op::Eq, Value::Bool(true));
    sqls.push(
        query::select_list(
            cp,
            tenant,
            &q2,
            &Residual::Always,
            crate::Limits::declared().list,
        )
        .unwrap()
        .sql,
    );
    let q3 = ListQuery::default()
        .filter("reached_id", Op::Eq, Value::Uuid(id))
        .filter("sent_at", Op::Gt, Value::Time(Utc::now()))
        .order("sent_at", Dir::Asc);
    sqls.push(
        query::select_list(
            d,
            tenant,
            &q3,
            &Residual::Always,
            crate::Limits::declared().list,
        )
        .unwrap()
        .sql,
    );
    for sql in &sqls {
        let v = lint::lint(sql, &tenant_tables);
        assert!(v.is_empty(), "{sql}\n=> {v:?}");
        assert!(
            sql.contains("tenant_id = $1")
                || sql.contains("(tenant_id, id") && sql.contains("VALUES ($1,"),
            "{sql}"
        );
    }
    // It reads no table, and holds for this transaction only.
    let limit = query::time_limit(tenant, 100).sql;
    assert!(lint::lint(&limit, &tenant_tables).is_empty(), "{limit}");
    assert!(
        limit.contains("$2, true)"),
        "THIS TRANSACTION ONLY: {limit}"
    );
    for sql in kernel_static_sql() {
        let v = lint::lint(sql, &tenant_tables);
        assert!(v.is_empty(), "{sql}\n=> {v:?}");
    }
    assert!(
        lint::lint_tokens(&migration()).is_empty(),
        "{:?}",
        lint::lint_tokens(&migration())
    );
}

#[test]
fn builder_refuses_what_modules_may_not_do() {
    let cat = Catalog::builtin();
    let t = cat.table("occurrences").unwrap();
    let tenant = TenantId(Uuid::new_v4());
    let mut rec = Record::new();
    rec.insert("tenant_id".into(), Value::Uuid(Uuid::new_v4()));
    assert!(
        query::insert_with(
            t,
            tenant,
            &rec,
            &Record::new(),
            &[],
            &crate::integrity::RecordWrite::for_tests()
        )
        .is_err(),
        "modules never stamp the tenant"
    );
    let mut rec = Record::new();
    rec.insert("title; DROP TABLE x".into(), Value::Text("x".into()));
    assert!(
        query::insert_with(
            t,
            tenant,
            &rec,
            &Record::new(),
            &[],
            &crate::integrity::RecordWrite::for_tests()
        )
        .is_err(),
        "field names come from the catalog only"
    );
    let mut rec = Record::new();
    rec.insert("title".into(), Value::Int(3));
    assert!(
        query::insert_with(
            t,
            tenant,
            &rec,
            &Record::new(),
            &[],
            &crate::integrity::RecordWrite::for_tests()
        )
        .is_err(),
        "values are type-checked"
    );
    let q = ListQuery::default().filter("tenant_id", Op::Eq, Value::Uuid(Uuid::new_v4()));
    assert!(
        query::select_list(
            t,
            tenant,
            &q,
            &Residual::Always,
            crate::Limits::declared().list
        )
        .is_err(),
        "the tenant is not a filter"
    );
    let mut rec = Record::new();
    rec.insert("updated_at".into(), Value::Time(Utc::now()));
    assert!(
        query::update_with(
            t,
            tenant,
            Uuid::new_v4(),
            &rec,
            &Record::new(),
            &Residual::Always,
            &[],
            &crate::integrity::RecordWrite::for_tests()
        )
        .is_err(),
        "kernel-owned column"
    );
    // The plain builders are for kernel tables: a blueprint record is written through the record paths only, which
    // check its record rules and version (lesson cw-1). The same write passes on the record builders.
    let mut ok = Record::from([("title".to_string(), Value::Text("x".into()))]);
    assert!(
        query::update_with(
            t,
            tenant,
            Uuid::new_v4(),
            &ok,
            &Record::new(),
            &Residual::Always,
            &[],
            &crate::integrity::RecordWrite::for_tests()
        )
        .is_ok()
    );
    assert!(
        matches!(
            query::update(t, tenant, Uuid::new_v4(), &ok, &Residual::Always),
            Err(crate::KernelError::Config(_))
        ),
        "a plain update wrote a blueprint record"
    );
    for f in ["site_id", "provider_id", "beneficiary_id"] {
        ok.insert(f.into(), Value::Uuid(Uuid::new_v4()));
    }
    for f in ["starts_at", "ends_at"] {
        ok.insert(f.into(), Value::Time(Utc::now()));
    }
    ok.insert("status".into(), Value::Text("planned".into()));
    let made = query::insert_with(
        t,
        tenant,
        &ok,
        &Record::new(),
        &[],
        &crate::integrity::RecordWrite::for_tests(),
    );
    assert!(made.is_ok(), "{:?}", made.err());
    assert!(
        matches!(
            query::insert(t, tenant, &ok),
            Err(crate::KernelError::Config(_))
        ),
        "a plain insert wrote a blueprint record"
    );
    let q = ListQuery::default().limit(1_000_000);
    let b = query::select_list(
        t,
        tenant,
        &q,
        &Residual::Always,
        crate::Limits::declared().list,
    )
    .unwrap();
    assert_eq!(
        b.params.last(),
        Some(&crate::db::Param::Int8(
            crate::Limits::declared().list.max as i64
        ))
    );
}

/// Lesson msg-15: the migration list is the folder (`build.rs` reads it), in order, and the placement upgrade is last
/// (it brings own-schema placements up to every earlier migration). A file numbered after the upgrade, two files with
/// one number or a malformed placeholder fails here.
#[test]
fn migration_list_is_the_folder() {
    let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("migrations");
    let mut files: Vec<String> = std::fs::read_dir(&dir)
        .unwrap()
        .flatten()
        .map(|e| e.file_name().to_string_lossy().to_string())
        .filter(|n| n.ends_with(".sql"))
        .collect();
    files.sort();
    let listed: Vec<String> = crate::migrate::MIGRATIONS
        .iter()
        .map(|(n, _)| n.to_string())
        .collect();
    let mut sorted = listed.clone();
    sorted.sort();
    assert_eq!(
        sorted, files,
        "crate::migrate::MIGRATIONS must list every file of migrations/"
    );
    assert_eq!(check_list(&listed), Ok(()));
    for &(n, text) in crate::migrate::MIGRATIONS {
        let on_disk = std::fs::read_to_string(dir.join(n)).unwrap();
        assert_eq!(on_disk, text, "{n}");
    }
    let list = |l: &[&str]| -> Vec<String> { l.iter().map(|s| s.to_string()).collect() };
    // The check can fail: a migration numbered after the placement upgrade.
    let mut late = listed.clone();
    late.push("99991_late.sql".into());
    assert!(check_list(&late).is_err());
    // And can fail on the order: two files with one number, a file without a number, a number that goes back.
    for bad in [
        &["0001_a.sql", "0001_b.sql", "9999_placement_schemas.sql"][..],
        &["0001_a.sql", "b.sql", "9999_placement_schemas.sql"],
        &["0002_a.sql", "0001_b.sql", "9999_placement_schemas.sql"],
        &["0001_a.sql", "01_b.sql", "9999_placement_schemas.sql"],
    ] {
        assert!(check_list(&list(bad)).is_err(), "{bad:?} must be refused");
    }
    // Placeholders (lane P1): after the numbered migrations, before the upgrade, a lowercase slug each.
    let ok = list(&[
        "0001_a.sql",
        "NEXT_b.sql",
        "NEXT_c_d.sql",
        "9999_placement_schemas.sql",
    ]);
    assert_eq!(check_list(&ok), Ok(()));
    for bad in [
        &["NEXT_b.sql", "0001_a.sql", "9999_placement_schemas.sql"][..],
        &["0001_a.sql", "NEXT_.sql", "9999_placement_schemas.sql"],
        &["0001_a.sql", "NEXT_B.sql", "9999_placement_schemas.sql"],
        &["0001_a.sql", "NEXT_b-c.sql", "9999_placement_schemas.sql"],
        &["0001_a.sql", "9999_placement_schemas.sql", "NEXT_b.sql"],
    ] {
        let e = check_list(&list(bad));
        assert!(e.is_err(), "{bad:?} must be refused");
    }
}

/// The slug of a placeholder migration (`NEXT_<slug>.sql`, lane P1), when `f` is one. Any name starting with `NEXT_`
/// is meant as one: a malformed slug is refused, not read as a numbered migration.
pub(crate) fn placeholder_slug(f: &str) -> Option<&str> {
    f.strip_prefix("NEXT_")?.strip_suffix(".sql")
}

/// Every migration is numbered (a numeric prefix and an underscore, the prefixes strictly increasing in list order:
/// no two share a number and a new numbered file can only go after the newest), or a placeholder
/// `NEXT_<slug>.sql` (slug: lowercase letters, digits, `_`) after every numbered one, which the merge queue numbers
/// when its branch lands (tools/merge-queue/renumber.py); the placement upgrade is last, nothing after it.
fn check_list(files: &[String]) -> Result<(), String> {
    let mut prev: Option<u64> = None;
    let mut placeholder = false;
    let (last, versioned) = files.split_last().ok_or("no migration")?;
    for f in versioned {
        if f.starts_with("NEXT_") {
            let slug = placeholder_slug(f).unwrap_or("");
            if slug.is_empty()
                || !slug
                    .bytes()
                    .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'_')
            {
                return Err(format!(
                    "migration {f}: a placeholder is NEXT_<slug>.sql, the slug lowercase letters, digits and _"
                ));
            }
            placeholder = true;
            continue;
        }
        let n = f
            .split_once('_')
            .filter(|(d, _)| !d.is_empty() && d.bytes().all(|b| b.is_ascii_digit()))
            .and_then(|(d, _)| d.parse::<u64>().ok())
            .ok_or_else(|| format!("migration {f} has no numeric prefix"))?;
        if placeholder || prev.is_some_and(|p| n <= p) {
            return Err(format!(
                "migration {f}: numeric prefixes must strictly increase (unique, in order), before any placeholder"
            ));
        }
        prev = Some(n);
    }
    if last.as_str() == "9999_placement_schemas.sql" {
        Ok(())
    } else {
        Err(format!(
            "last migration is {last:?}, not the placement upgrade"
        ))
    }
}

/// G-PCB-19 (bundle-3 review): a reader who may see none of the counted rows (view `Never`, or their module off)
/// counts none of them; a distinct count then reads only the listed row's own people, never the related table.
#[test]
fn a_distinct_count_under_never_reads_only_the_rows_own_people() {
    let cat = Catalog::builtin();
    let occ = cat.table("occurrences").expect("occurrences");
    let c = occ
        .counts
        .iter()
        .find(|c| c.name == "expected_count")
        .expect("the tutoring pack's expected_count");
    let rel = cat.table(c.table).unwrap();
    let (of, with) = match &c.measure {
        crate::catalog::Measure::Distinct { of, with } => (*of, with.as_slice()),
        m => panic!("expected_count is a distinct count: {m:?}"),
    };
    let render = |measure: query::Measure| {
        let count = query::Count {
            name: c.name,
            table: rel,
            by: c.by,
            on: c.on,
            where_in: &c.where_in,
            from: None,
            in_span: None,
            within: None,
            at_least: &[],
            meets: None,
            view: Residual::Never,
            belongs_to: None,
            through: None,
            measure,
        };
        query::count_expr(
            &count,
            occ,
            &mut query::Binder::new(TenantId(Uuid::new_v4())),
        )
        .unwrap()
    };
    let sql = render(query::Measure::Distinct { of, with });
    assert!(
        !sql.contains(rel.name) && sql.contains("count(DISTINCT") && sql.contains("provider_id"),
        "G-PCB-19 under Never a distinct count reads the row's own people only: {sql}"
    );
    assert_eq!(
        render(query::Measure::Rows),
        "0::int8",
        "G-PCB-19 under Never a plain count is 0"
    );
}
