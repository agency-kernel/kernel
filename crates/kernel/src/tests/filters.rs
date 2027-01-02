//! Typed list filters (docs/filters.md), without a database: the contract check, the SQL the compiler emits
//! (shape, bound values, lint under real residuals), relative periods across daylight-saving changes, and how a
//! saved view degrades when the contract changes. Behaviour on real rows is in `crates/server/tests/records.rs`.
use std::collections::BTreeMap;

use chrono::{NaiveDate, TimeZone, Utc, Weekday};
use chrono_tz::Tz;
use kernel_api::{ActorId, ListQuery, TenantId};
use serde_json::{Value as J, json};
use uuid::Uuid;

use super::fixtures::NOW;
use crate::access::{AccessEngine, PrincipalInfo, Residual};
use crate::catalog::{Catalog, Table};
use crate::filter::{self, Calendar, Compiled, Period, local_midnight, period_days};
use crate::guardrails::lint;
use crate::query;
use crate::{KernelError, Limits};

fn learners() -> Table {
    Catalog::builtin().table("learners").unwrap().clone()
}

fn limits() -> filter::FilterLimits {
    Limits::declared().filter
}

fn code(e: KernelError) -> String {
    match e {
        KernelError::Invalid(r) | KernelError::Refused(r) => r.code,
        other => format!("{other:?}"),
    }
}

fn check(t: &Table, j: J) -> Result<filter::Plan, String> {
    let f = filter::parse(&j).map_err(code)?;
    filter::check(t, &f, &limits()).map_err(code)
}

fn calendar(zone: &str, now: chrono::DateTime<Utc>) -> Calendar {
    Calendar {
        now,
        zone: zone.parse().unwrap(),
        week_start: Weekday::Mon,
        spans: Default::default(),
    }
}

/// The page query for `j` on learners under `access`, every reference target seen through `target_view`.
fn sql_of(j: J, access: &Residual, target_view: &Residual) -> query::Built {
    let cat = Catalog::builtin();
    let t = cat.table("learners").unwrap();
    let plan = check(t, j).unwrap();
    let mut names = vec![];
    plan.targets(&mut names);
    let targets: BTreeMap<_, _> = names
        .into_iter()
        .map(|n| {
            let tt = cat.table(&n).unwrap();
            let v = if tt.exposed {
                target_view.clone()
            } else {
                Residual::Always
            };
            (n, (tt, v))
        })
        .collect();
    let c = Compiled {
        linked: vec![],
        plan,
        outer: t,
        counts: vec![],
        lookups: vec![],
        targets,
        calendar: Some(calendar("Europe/Paris", Utc::now())),
        internal_view: Residual::Always,
        self_view: None,
        related: Default::default(),
        related_lookups: Default::default(),
    };
    query::select_filtered(
        t,
        TenantId(Uuid::nil()),
        &ListQuery::default(),
        Some(&c),
        access,
        Limits::declared().list,
    )
    .unwrap()
}

#[test]
fn operators_follow_the_field_kind_and_the_contract() {
    let t = learners();
    let ops = |f: &str| filter::operators(&t, f);
    assert_eq!(ops("level"), ["eq", "in", "not_in"], "closed list");
    assert_eq!(ops("status"), ["eq", "in", "not_in"], "lifecycle field");
    assert_eq!(ops("site_id"), ["eq", "in", "not_in"], "reference");
    assert_eq!(
        ops("group_id"),
        ["eq", "in", "not_in", "is_empty", "is_not_empty"],
        "nullable reference"
    );
    assert_eq!(
        ops("birth_date"),
        ["range", "relative", "is_empty", "is_not_empty"]
    );
    assert_eq!(ops("created_at"), ["range", "relative"]);
    assert_eq!(ops("last_name"), ["contains"], "searchable, not filterable");
    assert!(ops("notes").is_empty(), "neither filterable nor searchable");
    assert!(ops("tenant_id").is_empty(), "the tenant is never a filter");
    assert!(ops("nope").is_empty());
    assert_eq!(ops("id"), ["in"], "a set of ids, on every entity (G-PCA-7)");
}

#[test]
fn the_contract_refuses_what_it_does_not_declare() {
    let t = learners();
    let cases = [
        (
            json!({"field": "notes", "op": "eq", "value": "x"}),
            "list.not_filterable",
        ),
        (
            json!({"field": "tenant_id", "op": "eq", "value": Uuid::nil()}),
            "list.not_filterable",
        ),
        (
            json!({"field": "level; DROP TABLE learners", "op": "eq", "value": "x"}),
            "list.not_filterable",
        ),
        (
            json!({"field": "notes", "op": "contains", "value": "x"}),
            "filter.not_searchable",
        ),
        (
            json!({"field": "level", "op": "range", "from": "a"}),
            "filter.bad_operator",
        ),
        (
            json!({"field": "level", "op": "is_empty"}),
            "filter.bad_operator",
        ),
        (
            json!({"field": "level", "op": "like", "value": "x"}),
            "filter.bad_operator",
        ),
        (
            json!({"field": "level", "op": "eq", "value": "postgrad"}),
            "filter.not_an_option",
        ),
        (
            json!({"field": "status", "op": "in", "values": ["active", "deleted"]}),
            "filter.not_an_option",
        ),
        (
            json!({"field": "group_id", "op": "eq", "value": "not-a-uuid"}),
            "filter.bad_value",
        ),
        (
            json!({"field": "birth_date", "op": "range", "from": "2020-13-01"}),
            "filter.bad_value",
        ),
        (
            json!({"field": "created_at", "op": "relative", "span": "fortnight"}),
            "filter.bad_value",
        ),
        (
            json!({"field": "created_at", "op": "relative", "span": "next_days", "n": 0}),
            "filter.bad_value",
        ),
        (
            json!({"field": "created_at", "op": "relative", "span": "today", "n": 3}),
            "filter.malformed",
        ),
        // f-stats-period: `back` moves a calendar span by whole periods, 0 to 12; a day count takes none.
        (
            json!({"field": "created_at", "op": "relative", "span": "this_month", "back": 13}),
            "filter.bad_value",
        ),
        (
            json!({"field": "created_at", "op": "relative", "span": "this_year", "back": -1}),
            "filter.bad_value",
        ),
        (
            json!({"field": "created_at", "op": "relative", "span": "last_days", "n": 7, "back": 1}),
            "filter.malformed",
        ),
        (
            json!({"field": "level", "op": "eq", "value": "high", "extra": 1}),
            "filter.malformed",
        ),
        (
            json!({"field": "level", "op": "in", "values": []}),
            "filter.malformed",
        ),
        (json!({"and": []}), "filter.malformed"),
        (json!({"and": [], "or": []}), "filter.malformed"),
        (
            json!({"field": "birth_date", "op": "range"}),
            "filter.malformed",
        ),
        (json!("level=high"), "filter.malformed"),
    ];
    for (j, want) in cases {
        assert_eq!(check(&t, j.clone()).err().as_deref(), Some(want), "{j}");
    }
    let ok = json!({"and": [
        {"field": "level", "op": "in", "values": ["primary", "high"]},
        {"or": [{"field": "group_id", "op": "is_empty"}, {"field": "group_id", "op": "eq", "value": Uuid::nil()}]},
        {"field": "birth_date", "op": "range", "from": "2010-01-01"},
        {"field": "created_at", "op": "relative", "span": "last_days", "n": 30},
        {"field": "last_name", "op": "contains", "value": "dup"},
        {"field": "created_at", "op": "relative", "span": "last_3_months", "back": 12},
        {"field": "status", "op": "not_in", "values": ["archived"]},
    ]});
    assert!(check(&t, ok).is_ok());
}

#[test]
fn depth_terms_and_values_are_capped_by_declared_limits() {
    let t = learners();
    let lim = limits();
    let term = json!({"field": "level", "op": "eq", "value": "high"});
    // Nesting: `depth` groups pass, one more is refused.
    let nest = |n: u32| (0..n).fold(term.clone(), |acc, _| json!({ "and": [acc] }));
    assert!(check(&t, nest(lim.depth)).is_ok());
    assert_eq!(
        check(&t, nest(lim.depth + 1)).err().as_deref(),
        Some("filter.too_deep")
    );
    let many = |n: u32| json!({ "or": (0..n).map(|_| term.clone()).collect::<Vec<_>>() });
    assert!(check(&t, many(lim.terms)).is_ok());
    assert_eq!(
        check(&t, many(lim.terms + 1)).err().as_deref(),
        Some("filter.too_many_terms")
    );
    let vals = |n: u32| {
        json!({"field": "group_id", "op": "in",
            "values": (0..n).map(|_| Uuid::new_v4().to_string()).collect::<Vec<_>>()})
    };
    assert!(check(&t, vals(lim.values)).is_ok());
    assert_eq!(
        check(&t, vals(lim.values + 1)).err().as_deref(),
        Some("filter.too_many_values")
    );
    // Text values are capped too (review F4), on every operator that carries text.
    let long = "x".repeat(lim.value_len as usize + 1);
    let fits = "x".repeat(lim.value_len as usize);
    assert!(
        check(
            &t,
            json!({"field": "last_name", "op": "contains", "value": fits})
        )
        .is_ok()
    );
    for j in [
        json!({"field": "last_name", "op": "contains", "value": long}),
        json!({"field": "level", "op": "eq", "value": long}),
        json!({"field": "level", "op": "in", "values": ["high", long]}),
        json!({"field": "status", "op": "not_in", "values": [long]}),
    ] {
        assert_eq!(
            check(&t, j.clone()).err().as_deref(),
            Some("filter.value_too_long"),
            "{j}"
        );
    }
    // The limits are the declared keys, overlaid by the pack like any declared limit (H11).
    let reg = manifest::core_registry();
    let mut pack = BTreeMap::new();
    pack.insert("records.filter_max_terms".to_string(), json!(2));
    let lowered = Limits::from_config(reg, &pack).filter;
    assert_eq!(lowered.terms, 2);
    assert_eq!(
        filter::check(&t, &filter::parse(&many(3)).unwrap(), &lowered)
            .err()
            .map(code)
            .as_deref(),
        Some("filter.too_many_terms")
    );
}

/// Hostile values never change the SQL text: only the bound parameters differ.
#[test]
fn injection_attempts_get_the_same_sql_shape() {
    let hostile = [
        "'; DROP TABLE learners; --",
        "\" OR 1=1 --",
        "%_\\",
        "$1",
        ") OR (tenant_id <> $1",
        "\u{0}",
        "café 💥",
    ];
    let shapes = |v: &str| {
        vec![
            json!({"field": "last_name", "op": "contains", "value": v}),
            json!({"and": [
                {"field": "last_name", "op": "contains", "value": v},
                {"or": [{"field": "group_id", "op": "is_empty"},
                        {"field": "group_id", "op": "in", "values": [Uuid::new_v4()]}]},
            ]}),
        ]
    };
    for (i, benign) in shapes("dupont").into_iter().enumerate() {
        let want = sql_of(benign, &Residual::Always, &Residual::Always);
        for h in hostile {
            let got = sql_of(shapes(h)[i].clone(), &Residual::Always, &Residual::Always);
            assert_eq!(got.sql, want.sql, "value {h:?} changed the SQL");
            assert!(
                want.sql.contains(h) || !got.sql.contains(h),
                "value {h:?} reached the SQL text"
            );
            assert!(
                got.params
                    .iter()
                    .any(|p| *p == crate::db::Param::Text(query::like_pattern(h))),
                "value {h:?} is not a bound parameter"
            );
        }
    }
    // Hostile values on closed lists, references and dates are refused before any SQL exists.
    let t = learners();
    for h in hostile {
        for (field, op) in [("level", "eq"), ("group_id", "eq"), ("birth_date", "range")] {
            let j = if op == "range" {
                json!({"field": field, "op": op, "from": h})
            } else {
                json!({"field": field, "op": op, "value": h})
            };
            assert!(check(&t, j).is_err(), "{field} accepted {h:?}");
        }
    }
}

/// A reference term matches only targets the caller can see: the target's view residual is in the SQL.
#[test]
fn reference_terms_are_bounded_by_the_target_view() {
    let eng = AccessEngine::builtin().unwrap();
    let cat = Catalog::builtin();
    let cohorts = cat.table("cohorts").unwrap();
    let p = PrincipalInfo::single("coordinator", vec![Uuid::new_v4()], vec![]);
    let view = eng
        .residual(
            cohorts.access.as_ref().unwrap(),
            TenantId(Uuid::nil()),
            ActorId(Uuid::new_v4()),
            &p,
            "view",
            NOW,
        )
        .unwrap();
    assert!(matches!(view, Residual::Conditional(_)), "{view:?}");
    let b = sql_of(
        json!({"field": "group_id", "op": "eq", "value": Uuid::new_v4()}),
        &Residual::Always,
        &view,
    );
    assert!(
        b.sql
            .contains("group_id IN (SELECT id FROM cohorts WHERE tenant_id = $1 AND ("),
        "{}",
        b.sql
    );
    assert!(
        b.sql.contains("org_closure"),
        "the cohort scope is applied: {}",
        b.sql
    );
    // Nothing visible: the term matches nothing, it does not fail (a hidden id is like a missing one).
    let none = sql_of(
        json!({"field": "group_id", "op": "not_in", "values": [Uuid::new_v4()]}),
        &Residual::Always,
        &Residual::Never,
    );
    assert!(none.sql.contains("(group_id IS NULL OR NOT (group_id = ANY($2) AND group_id IN (SELECT id FROM cohorts WHERE tenant_id = $1 AND false)))"), "{}", none.sql);
    // Org units are records (the pack's org-unit entity): a site term is bounded by the caller's org reach,
    // the org-unit view, like any reference (S64).
    let site = sql_of(
        json!({"field": "site_id", "op": "eq", "value": Uuid::new_v4()}),
        &Residual::Always,
        &Residual::Always,
    );
    assert!(
        site.sql
            .contains("site_id IN (SELECT id FROM org_units WHERE tenant_id = $1)"),
        "{}",
        site.sql
    );
    // A reference term without its target's residual does not render (fail closed).
    let plan = check(
        &learners(),
        json!({"field": "group_id", "op": "eq", "value": Uuid::nil()}),
    )
    .unwrap();
    let c = Compiled {
        linked: vec![],
        plan,
        outer: &learners(),
        counts: vec![],
        lookups: vec![],
        targets: BTreeMap::new(),
        calendar: None,
        internal_view: Residual::Always,
        self_view: None,
        related: Default::default(),
        related_lookups: Default::default(),
    };
    let mut binder = query::Binder::new(TenantId(Uuid::nil()));
    assert!(matches!(c.render(&mut binder), Err(KernelError::Forbidden)));
}

/// Every filter shape, under real residuals of every principal kind, passes the SQL lint (S1).
#[test]
fn compiled_filters_pass_the_sql_lint_under_real_residuals() {
    let eng = AccessEngine::builtin().unwrap();
    let cat = Catalog::builtin();
    let tenant_tables = cat.tenant_table_names();
    let u = Uuid::new_v4;
    let principals = [
        (vec!["coordinator"], vec![u()]),
        (vec!["coordinator"], vec![u(), u()]),
        (vec!["manager"], vec![]),
        (vec!["tutor"], vec![]),
        (vec![], vec![]),
    ];
    let all = json!({"and": [
        {"field": "level", "op": "in", "values": ["primary", "high"]},
        {"field": "status", "op": "not_in", "values": ["archived"]},
        {"or": [{"field": "group_id", "op": "is_empty"},
                {"field": "group_id", "op": "in", "values": [u()]},
                {"and": [{"field": "site_id", "op": "eq", "value": u()},
                         {"field": "birth_date", "op": "range", "from": "2010-01-01", "to": "2012-01-01"}]}]},
        {"field": "created_at", "op": "relative", "span": "this_week"},
        {"field": "birth_date", "op": "relative", "span": "next_days", "n": 30},
        {"field": "last_name", "op": "contains", "value": "50%_off\\"},
        {"field": "birth_date", "op": "is_not_empty"},
    ]});
    let (learners, cohorts) = (
        cat.table("learners").unwrap(),
        cat.table("cohorts").unwrap(),
    );
    let mut checked = 0;
    for (roles, scope) in principals {
        let p = PrincipalInfo {
            roles: roles.iter().map(|r| r.to_string()).collect(),
            scopes: roles
                .iter()
                .map(|r| (r.to_string(), scope.clone()))
                .collect(),
            children: Default::default(),
            units: Default::default(),
            paired: Default::default(),
            ..Default::default()
        };
        let r = |t: &Table| {
            eng.residual(
                t.access.as_ref().unwrap(),
                TenantId(u()),
                ActorId(u()),
                &p,
                "view",
                NOW,
            )
            .unwrap()
        };
        let (lv, cv) = (r(learners), r(cohorts));
        if lv == Residual::Never {
            continue;
        }
        for built in [sql_of(all.clone(), &lv, &cv), {
            let plan = check(learners, all.clone()).unwrap();
            let c = Compiled {
                linked: vec![],
                plan,
                outer: learners,
                counts: vec![],
                lookups: vec![],
                targets: BTreeMap::from([
                    ("cohorts".to_string(), (cohorts, cv.clone())),
                    (
                        "org_units".to_string(),
                        (cat.table("org_units").unwrap(), Residual::Always),
                    ),
                ]),
                calendar: Some(calendar("America/New_York", Utc::now())),
                internal_view: Residual::Always,
                self_view: None,
                related: Default::default(),
                related_lookups: Default::default(),
            };
            query::count_grouped(
                learners,
                TenantId(u()),
                &ListQuery::default(),
                Some(&c),
                &lv,
                "level",
                &[],
                &[],
            )
            .unwrap()
        }] {
            let v = lint::lint(&built.sql, &tenant_tables);
            assert!(v.is_empty(), "{}\n=> {v:?}", built.sql);
            assert!(
                built.sql.matches("tenant_id = $1").count() >= 3,
                "{}",
                built.sql
            );
            checked += 1;
        }
    }
    assert!(checked >= 6, "linted {checked} statements");
}

/// G-PCW-18: an `exists` term on a related set, under real residuals of the outer and the child table, passes the
/// SQL lint, and its subquery is bound to the request's tenant itself (RLS is a second wall, not the only one).
#[test]
fn an_exists_term_passes_the_sql_lint_and_keeps_its_tenant_bound() {
    let eng = AccessEngine::builtin().unwrap();
    let cat = Catalog::builtin();
    let tenant_tables = cat.tenant_table_names();
    let u = Uuid::new_v4;
    let (people, windows) = (
        cat.table("individuals").unwrap(),
        cat.table("availabilities").unwrap(),
    );
    let f = json!({"and": [
        {"field": "kind", "op": "eq", "value": "tutor"},
        {"field": "availability", "op": "exists", "where": {"and": [
            {"field": "weekday", "op": "eq", "value": "mon"},
            {"field": "start_minute", "op": "range", "to": 600},
        ]}},
    ]});
    let mut checked = 0;
    for (role, scope) in [
        ("coordinator", vec![u()]),
        ("manager", vec![]),
        ("tutor", vec![]),
    ] {
        let p = PrincipalInfo {
            roles: [role.to_string()].into(),
            scopes: [(role.to_string(), scope)].into(),
            children: Default::default(),
            units: Default::default(),
            paired: Default::default(),
            groups: Default::default(),
            areas: Default::default(),
            // How far the role reads people is the agency's (k-read-scopes): its own sites.
            reads: [(role.to_string(), vec!["site".to_string()])].into(),
            hides: Default::default(),
            rights: Default::default(),
        };
        let r = |t: &Table| {
            eng.residual(
                t.access.as_ref().unwrap(),
                TenantId(u()),
                ActorId(u()),
                &p,
                "view",
                NOW,
            )
            .unwrap()
        };
        let (pv, wv) = (r(people), r(windows));
        if pv == Residual::Never || wv == Residual::Never {
            continue;
        }
        let c = Compiled {
            plan: check(people, f.clone()).unwrap(),
            outer: people,
            counts: vec![],
            lookups: vec![],
            targets: BTreeMap::new(),
            calendar: None,
            internal_view: Residual::Always,
            self_view: None,
            related: BTreeMap::from([("availabilities", wv)]),
            related_lookups: Default::default(),
            linked: vec![],
        };
        let built = query::select_filtered(
            people,
            TenantId(Uuid::nil()),
            &ListQuery::default(),
            Some(&c),
            &pv,
            Limits::declared().list,
        )
        .unwrap();
        assert!(
            built
                .sql
                .contains("FROM availabilities AS _ex WHERE _ex.tenant_id = $1 AND"),
            "EXISTS TENANT: the subquery is not bound to the tenant: {}",
            built.sql
        );
        let v = lint::lint(&built.sql, &tenant_tables);
        assert!(v.is_empty(), "{}\n=> {v:?}", built.sql);
        checked += 1;
    }
    assert!(checked >= 2, "linted {checked} statements");
}

/// k-search-related: a word looked for on the child rows is held to the tenant and to the reader's own view of them, the
/// name looked up on such a row too, and passes the SQL lint.
#[test]
fn a_search_through_a_related_set_passes_the_sql_lint() {
    let cat = Catalog::builtin();
    let table = |n: &str| cat.table(n).unwrap();
    let (sessions, on_it, people) = (
        table("occurrences"),
        table("participations"),
        table("individuals"),
    );
    let name = on_it.lookups.iter().find(|c| c.name == "party_label");
    let name = name.unwrap();
    let eng = AccessEngine::builtin().unwrap();
    let staff = PrincipalInfo {
        roles: ["coordinator".to_string()].into(),
        scopes: [("coordinator".to_string(), vec![Uuid::nil()])].into(),
        reads: [("coordinator".to_string(), vec!["site".to_string()])].into(),
        ..Default::default()
    };
    let seen = |t: &Table| {
        let (of, who) = (TenantId(Uuid::nil()), ActorId(Uuid::nil()));
        let map = t.access.as_ref().unwrap();
        let r = eng.residual(map, of, who, &staff, "view", NOW).unwrap();
        assert!(matches!(r, Residual::Conditional(_)), "{}", t.name);
        r
    };
    let words = filter::search_terms(&["participants.party_label".to_string()], "zoe");
    let mut c = Compiled {
        plan: filter::check_search(sessions, &words, &limits())
            .unwrap()
            .unwrap(),
        outer: sessions,
        counts: vec![],
        lookups: vec![],
        targets: BTreeMap::new(),
        calendar: None,
        internal_view: Residual::Always,
        self_view: None,
        related: BTreeMap::from([("participations", seen(on_it))]),
        related_lookups: BTreeMap::from([(
            "participations",
            vec![query::Lookup {
                name: name.name,
                table: people,
                by: name.by,
                on: name.on,
                field: name.field,
                ty: name.ty,
                view: seen(people),
                named: vec![],
                shared: None,
                list: false,
                internal: None,
            }],
        )]),
        linked: vec![],
    };
    let build = |c: &Compiled| {
        query::select_filtered(
            sessions,
            TenantId(Uuid::nil()),
            &ListQuery::default(),
            Some(c),
            &Residual::Always,
            Limits::declared().list,
        )
    };
    let sql = build(&c).unwrap().sql;
    for part in [
        "FROM participations AS participations WHERE participations.tenant_id = $1 AND",
        "FROM individuals AS _lk WHERE _lk.tenant_id = $1 AND",
    ] {
        assert!(sql.contains(part), "SEARCH TENANT: {part}: {sql}");
    }
    let v = lint::lint(&sql, &cat.tenant_table_names());
    assert!(v.is_empty(), "{sql}\n=> {v:?}");
    c.related_lookups.clear();
    assert!(
        build(&c).is_err(),
        "a name nobody asked the reader's view of"
    );
}

fn utc(s: &str) -> chrono::DateTime<Utc> {
    chrono::DateTime::parse_from_rfc3339(s)
        .unwrap()
        .with_timezone(&Utc)
}

fn bounds(zone: &str, now: &str, p: Period) -> (chrono::DateTime<Utc>, chrono::DateTime<Utc>) {
    let tz: Tz = zone.parse().unwrap();
    let today = utc(now).with_timezone(&tz).date_naive();
    let (a, z) = period_days(p, today, Weekday::Mon).unwrap();
    (
        local_midnight(tz, a).unwrap(),
        local_midnight(tz, z).unwrap(),
    )
}

/// Relative periods are local days: across a daylight-saving change a week is 167 or 169 hours, and "today"
/// follows the tenant's zone, not UTC.
#[test]
fn relative_periods_follow_the_tenant_zone_across_dst() {
    // Paris leaves summer time on Sunday 25 Oct 2026 (03:00 → 02:00).
    let (a, z) = bounds("Europe/Paris", "2026-10-24T12:00:00Z", Period::ThisWeek);
    assert_eq!(a, utc("2026-10-18T22:00:00Z"), "Monday 19 Oct, 00:00 CEST");
    assert_eq!(z, utc("2026-10-25T23:00:00Z"), "Monday 26 Oct, 00:00 CET");
    assert_eq!((z - a).num_hours(), 169);
    // Spring forward (29 Mar 2026, 02:00 → 03:00): the next 30 days are 719 hours.
    let (a, z) = bounds("Europe/Paris", "2026-03-20T10:00:00Z", Period::NextDays(30));
    assert_eq!(a, utc("2026-03-19T23:00:00Z"));
    assert_eq!(z, utc("2026-04-18T22:00:00Z"));
    assert_eq!((z - a).num_hours(), 30 * 24 - 1);
    // New York falls back on 1 Nov 2026; at 02:00 UTC on 2 Nov it is still 1 Nov there.
    let (a, z) = bounds("America/New_York", "2026-11-02T02:00:00Z", Period::Today);
    assert_eq!(a, utc("2026-11-01T04:00:00Z"));
    assert_eq!(z, utc("2026-11-02T05:00:00Z"));
    assert_eq!((z - a).num_hours(), 25);
    // The last 7 days end with today, in the zone (Tokyo is a day ahead of UTC late in the evening).
    let (a, z) = bounds("Asia/Tokyo", "2026-11-26T20:00:00Z", Period::LastDays(7));
    assert_eq!(a, utc("2026-11-20T15:00:00Z"));
    assert_eq!(z, utc("2026-11-27T15:00:00Z"));
    // Where summer time starts at midnight the day begins at 01:00 (Santiago, 6 Sep 2026).
    let tz: Tz = "America/Santiago".parse().unwrap();
    let d = NaiveDate::from_ymd_opt(2026, 9, 6).unwrap();
    assert!(
        tz.from_local_datetime(&d.and_hms_opt(0, 0, 0).unwrap())
            .earliest()
            .is_none(),
        "midnight is in the gap"
    );
    assert_eq!(local_midnight(tz, d).unwrap(), utc("2026-09-06T04:00:00Z"));
    // Months and the week start come from the calendar (a Sunday-first tenant).
    let today = NaiveDate::from_ymd_opt(2026, 11, 26).unwrap();
    assert_eq!(
        period_days(Period::ThisWeek, today, Weekday::Sun).unwrap(),
        (
            NaiveDate::from_ymd_opt(2026, 11, 22).unwrap(),
            NaiveDate::from_ymd_opt(2026, 11, 29).unwrap()
        )
    );
    assert_eq!(
        period_days(Period::ThisMonth, today, Weekday::Mon).unwrap(),
        (
            NaiveDate::from_ymd_opt(2026, 11, 1).unwrap(),
            NaiveDate::from_ymd_opt(2026, 12, 1).unwrap()
        )
    );
    assert!(
        period_days(Period::NextDays(u32::MAX), today, Weekday::Mon).is_none(),
        "overflow is refused"
    );
}

/// f-stats-period: the year, the three calendar months ending this one, and a calendar span moved back by whole
/// periods (what a dashboard compares the current period with), in local days; `back` survives a round trip.
#[test]
fn calendar_spans_and_the_periods_before_them() {
    let d = |y, m, dd| NaiveDate::from_ymd_opt(y, m, dd).unwrap();
    let span = |p| period_days(p, d(2026, 3, 31), Weekday::Mon).unwrap();
    use filter::CalendarSpan as C;
    assert_eq!(
        span(Period::ThisYear),
        (d(2026, 1, 1), d(2027, 1, 1)),
        "PERIODS: THIS YEAR"
    );
    assert_eq!(
        span(Period::Last3Months),
        (d(2026, 1, 1), d(2026, 4, 1)),
        "PERIODS: LAST 3 MONTHS"
    );
    // A month back from March is February, whatever its length; three months back from Jan-Mar is Oct-Dec.
    assert_eq!(
        span(Period::Earlier(C::Month, 1)),
        (d(2026, 2, 1), d(2026, 3, 1)),
        "PERIODS: MONTH BACK"
    );
    assert_eq!(
        span(Period::Earlier(C::ThreeMonths, 1)),
        (d(2025, 10, 1), d(2026, 1, 1)),
        "PERIODS: 3 MONTHS BACK"
    );
    assert_eq!(
        span(Period::Earlier(C::Year, 2)),
        (d(2024, 1, 1), d(2025, 1, 1)),
        "PERIODS: YEAR BACK"
    );
    // Tuesday 31 Mar 2026: this week is Mon 30 Mar; the week before starts Mon 23 Mar.
    assert_eq!(
        span(Period::Earlier(C::Week, 1)),
        (d(2026, 3, 23), d(2026, 3, 30)),
        "PERIODS: WEEK BACK"
    );
    assert_eq!(
        span(Period::Earlier(C::Day, 1)),
        (d(2026, 3, 30), d(2026, 3, 31)),
        "PERIODS: DAY BACK"
    );
    // In the tenant's zone: late on 31 Dec UTC it is already the new year in Tokyo.
    let (a, z) = bounds(
        "Asia/Tokyo",
        "2026-12-31T20:00:00Z",
        Period::Earlier(C::Year, 1),
    );
    assert_eq!(
        (a, z),
        (utc("2025-12-31T15:00:00Z"), utc("2026-12-31T15:00:00Z")),
        "PERIODS: ZONE"
    );
    // `back` is written back as sent, and 0 is the current span.
    let j = json!({"field": "created_at", "op": "relative", "span": "this_week", "back": 3});
    assert_eq!(filter::to_json(&filter::parse(&j).unwrap()), j);
    let now = json!({"field": "created_at", "op": "relative", "span": "this_week", "back": 0});
    let plain = json!({"field": "created_at", "op": "relative", "span": "this_week"});
    assert_eq!(filter::to_json(&filter::parse(&now).unwrap()), plain);
}

/// A stored filter read against a changed contract keeps what still applies and says what it dropped.
#[test]
fn a_filter_degrades_when_its_fields_leave_the_contract() {
    let mut t = learners();
    let f = filter::parse(&json!({"and": [
        {"field": "level", "op": "eq", "value": "high"},
        {"or": [{"field": "mode", "op": "eq", "value": "remote"}, {"field": "old_field", "op": "eq", "value": "x"}]},
        {"or": [{"field": "old_field", "op": "is_empty"}]},
    ]}))
    .unwrap();
    t.list.filter.retain(|x| x != "level");
    t.columns.retain(|c| c.name != "notes");
    let (kept, why) = filter::degrade(&t, &f, &limits());
    assert_eq!(
        kept.map(|k| filter::to_json(&k)),
        Some(json!({"and": [{"or": [{"field": "mode", "op": "eq", "value": "remote"}]}]}))
    );
    let got: Vec<(String, String, String)> = why
        .iter()
        .map(|r| {
            (
                r.code.clone(),
                r.params["field"].to_string(),
                r.params["cause"].to_string(),
            )
        })
        .collect();
    assert_eq!(
        got,
        [
            (
                "view.filter_dropped".into(),
                "\"level\"".into(),
                "\"list.not_filterable\"".into()
            ),
            (
                "view.filter_dropped".into(),
                "\"old_field\"".into(),
                "\"list.not_filterable\"".into()
            ),
            (
                "view.filter_dropped".into(),
                "\"old_field\"".into(),
                "\"list.not_filterable\"".into()
            ),
        ]
    );
    // A removed option value degrades the same way.
    let f = filter::parse(&json!({"field": "mode", "op": "in", "values": ["remote"]})).unwrap();
    t.rules
        .get_mut("mode")
        .unwrap()
        .options
        .retain(|o| o != "remote");
    let (kept, why) = filter::degrade(&t, &f, &limits());
    assert!(kept.is_none());
    assert_eq!(why[0].code, "view.filter_dropped");
    assert_eq!(why[0].params["cause"], json!("filter.not_an_option"));
    // Limits lowered since the view was saved: the whole filter goes, with one reason.
    let f = filter::parse(&json!({"or": [
        {"field": "mode", "op": "eq", "value": "in_person"},
        {"field": "mode", "op": "eq", "value": "in_person"},
    ]}))
    .unwrap();
    let low = filter::FilterLimits {
        terms: 1,
        ..limits()
    };
    let (kept, why) = filter::degrade(&t, &f, &low);
    assert!(kept.is_none());
    assert_eq!(why.len(), 1);
    assert_eq!(why[0].code, "view.filter_over_limit");
}

#[test]
fn a_saved_view_degrades_columns_sort_and_filter_but_never_fails() {
    let mut t = learners();
    let stored = json!({
        "filter": {"and": [{"field": "level", "op": "eq", "value": "high"}, {"field": "mode", "op": "eq", "value": "remote"}]},
        "columns": ["last_name", "notes", "first_name", "notes"],
        "sort": {"field": "level", "dir": "desc"},
    });
    let (d, why) = crate::views::degrade_definition(&t, &stored, &limits());
    assert!(
        why.iter().any(|r| r.code == "view.column_dropped"),
        "duplicate column: {why:?}"
    );
    assert_eq!(d.columns, ["last_name", "notes", "first_name"]);
    t.columns.retain(|c| c.name != "notes");
    t.list.sort.retain(|s| s != "level");
    t.list.filter.retain(|s| s != "level");
    let (d, why) = crate::views::degrade_definition(&t, &stored, &limits());
    assert_eq!(d.columns, ["last_name", "first_name"]);
    assert_eq!(d.sort, None);
    assert_eq!(
        crate::views::definition_json(&d)["filter"],
        json!({"and": [{"field": "mode", "op": "eq", "value": "remote"}]})
    );
    let codes: Vec<&str> = why.iter().map(|r| r.code.as_str()).collect();
    assert_eq!(
        codes,
        [
            "view.filter_dropped",
            "view.column_dropped",
            "view.column_dropped",
            "view.sort_dropped"
        ]
    );
    // Garbage in storage (a hand edit, an old format) still opens, with reasons.
    let (d, why) = crate::views::degrade_definition(
        &t,
        &json!({"filter": "level=high", "columns": "x", "sort": 3}),
        &limits(),
    );
    assert_eq!(d, crate::views::Definition::default());
    assert_eq!(why.len(), 2, "{why:?}");
}

#[test]
fn filters_round_trip_through_their_wire_form() {
    let j = json!({"and": [
        {"field": "level", "op": "in", "values": ["primary", "high"]},
        {"or": [{"field": "group_id", "op": "is_empty"}, {"field": "group_id", "op": "not_in", "values": [Uuid::nil()]}]},
        {"field": "birth_date", "op": "range", "to": "2012-01-01"},
        {"field": "created_at", "op": "relative", "span": "next_days", "n": 30},
        {"field": "last_name", "op": "contains", "value": "dup"},
    ]});
    assert_eq!(filter::to_json(&filter::parse(&j).unwrap()), j);
}

/// A list that searches a looked-up name beside its own fields (k-search-sources): each word is looked for in every
/// field, and pays for one term, so a search takes as many words as a list that searches one field.
#[test]
fn a_search_over_a_lookup_pays_one_term_a_word() {
    let src = manifest::tutoring_sources();
    let files = src.files.iter().map(|(p, x)| match *p {
        p if p == "packs/tutoring/blueprints/org_unit.yaml" => {
            (p, x.replace("search: [name]", "search: [name, site_city]"))
        }
        p => (p, x.to_string()),
    });
    let files: Vec<_> = files.collect();
    let m = manifest::Manifest::from_sources(&manifest::Sources {
        files: files.iter().map(|(p, x)| (*p, x.as_str())).collect(),
    })
    .expect("patched pack");
    let cat = Catalog::from_manifest(&m);
    let t = cat.table("org_units").unwrap();
    let words = |n: usize| filter::search_terms(&t.list.search, &vec!["north"; n].join("  "));
    let most = limits().terms as usize;
    let Ok(Some(filter::Plan::All(plan))) = filter::check_search(t, &words(most), &limits()) else {
        panic!("SEARCH WORDS: the most words a search takes are refused");
    };
    assert_eq!(plan.len(), most, "every word holds");
    for word in plan {
        let filter::Plan::Any(fields) = word else {
            panic!("a word is looked for in any of the fields");
        };
        assert_eq!(fields.len(), 2, "its own field and the looked-up one");
    }
    assert!(filter::check_search(t, &words(most + 1), &limits()).is_err());
    let long = "n".repeat(limits().value_len as usize + 1);
    let long = filter::check_search(t, &filter::search_terms(&t.list.search, &long), &limits());
    assert!(long.is_ok(), "SEARCH WORDS: a long word is refused");
    assert_eq!(filter::check_search(t, &words(0), &limits()).unwrap(), None);
}
