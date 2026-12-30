//! An operator reads a tenant's records only under a live support grant of their own: time-boxed, read-only, approved by
//! a second operator when it is long, seen and ended by the tenant's admins, and logged before it is read. Refusals follow
//! the positive case on the same data (GQ1).
use std::sync::Arc;

use kernel_api::{ActorId, PortResult, RecordId, RequestCtx, TenantId, Value};
use serde_json::json;
use uuid::Uuid;

use crate::platform::Operator;
use crate::platform::audit::AuditPage;
use crate::platform::support::{ROLE, SupportGrant};
use crate::platform::values::PlatformValuesChange;
use crate::testkit::TestDb;
use crate::{Browse, FixedClock, Kernel};

const ISS: &str = "https://id.example.test";
const NOTE: &str = "called home twice";
const ROUTE: &str = "/v1/platform/probe";

struct W {
    db: TestDb,
    k: Kernel,
    /// Two operators who may ask, and one who only looks.
    ann: Operator,
    ben: Operator,
    looker: Operator,
    admin: RequestCtx,
    /// An admin of one site of the same tenant.
    site_admin: RequestCtx,
    part: Uuid,
}

fn code<T: std::fmt::Debug>(r: PortResult<T>) -> String {
    r.map(|v| format!("allowed: {v:?}"))
        .unwrap_or_else(|e| e.reason().code)
}

async fn operator(db: &TestDb, k: &Kernel, name: &str, role: &str) -> Operator {
    db.exec(&format!(
        "INSERT INTO platform_operators (id, issuer, subject, email, role)
         VALUES (gen_random_uuid(), '{ISS}', '{name}', '{name}@example.test', '{role}')"
    ))
    .await;
    k.operator_sign_in(ISS, name).await.expect("operator")
}

async fn world() -> Option<W> {
    let db = TestDb::new().await?;
    let k = db.kernel(Arc::new(FixedClock(0)));
    let (t, a, b) = (
        TenantId(Uuid::new_v4()),
        ActorId(Uuid::new_v4()),
        ActorId(Uuid::new_v4()),
    );
    db.add_tenant(t, true).await;
    let (net, site) = (Uuid::new_v4(), Uuid::new_v4());
    db.add_org(t, &[(net, None), (site, Some(net))]).await;
    db.bootstrap_member(t, a, net, "coordinator", &[net]).await;
    db.bootstrap_member(t, b, site, "coordinator", &[site])
        .await;
    let part = Uuid::new_v4();
    db.exec(&format!(
        "INSERT INTO participations (tenant_id, id, occurrence_id, site_id, party_id, role, attendance_note)
         VALUES ('{t}', '{part}', gen_random_uuid(), '{site}', gen_random_uuid(), 'beneficiary', '{NOTE}')",
        t = t.0
    ))
    .await;
    db.exec(&format!(
        "INSERT INTO learners (tenant_id, id, site_id, first_name, last_name, level, status)
         VALUES ('{}', gen_random_uuid(), '{site}', 'Ada', 'Lane', 'high', 'active')",
        t.0
    ))
    .await;
    Some(W {
        ann: operator(&db, &k, "ann", "support").await,
        ben: operator(&db, &k, "ben", "platform_admin").await,
        looker: operator(&db, &k, "looker", "read_only").await,
        admin: RequestCtx::user(t, a),
        site_admin: RequestCtx::user(t, b),
        part,
        db,
        k,
    })
}

/// The pack's policies without its own rules that support only reads: what is left must hold alone.
fn open_policies() -> String {
    let p = &manifest::tutoring().policies;
    let rule = "forbid (principal in Role::\"support_reader\"";
    assert!(p.contains(rule), "the pack's own rules");
    p.replace(rule, "forbid (principal in Role::\"nobody\"")
}

impl W {
    fn t(&self) -> TenantId {
        self.admin.tenant
    }

    async fn ask(&self, by: &Operator, minutes: i64) -> SupportGrant {
        self.k
            .request_support(by, self.t(), minutes, "a wrong total")
            .await
            .expect("asked")
    }

    async fn read(&self, by: &Operator, g: Uuid) -> String {
        let id = RecordId(self.part);
        let r = self
            .k
            .support_get(by, self.t(), g, ROUTE, "participations", id)
            .await;
        r.map(|_| "read".into()).unwrap_or_else(|e| e.reason().code)
    }

    async fn list(&self, by: &Operator, g: Uuid, entity: &str) -> PortResult<i64> {
        let b = Browse {
            limit: Some(10),
            ..Browse::default()
        };
        self.k
            .support_list(by, self.t(), g, ROUTE, entity, b)
            .await
            .map(|p| p.total)
    }
}

#[tokio::test]
async fn an_operator_reads_records_only_under_their_own_live_grant() {
    let Some(w) = world().await else { return };
    let g = w.ask(&w.ann, 30).await;
    assert_eq!((g.state.as_str(), g.needs_second), ("live", false));
    assert_eq!(w.read(&w.ann, g.id).await, "read");
    assert_eq!(w.list(&w.ann, g.id, "participations").await, Ok(1));
    assert_eq!(w.list(&w.ann, g.id, "memberships").await, Ok(2));

    // Another operator's grant, no grant, another tenant: one answer.
    assert_eq!(
        w.read(&w.ben, g.id).await,
        "platform.no_grant",
        "ANOTHER OPERATOR'S GRANT was used"
    );
    assert_eq!(w.read(&w.ann, Uuid::new_v4()).await, "platform.no_grant");
    let other = TenantId(Uuid::new_v4());
    for add in [false, true] {
        if add {
            w.db.add_tenant(other, true).await;
        }
        let id = RecordId(w.part);
        let r =
            w.k.support_get(&w.ann, other, g.id, ROUTE, "participations", id)
                .await;
        assert_eq!(code(r), "platform.no_grant", "ANOTHER TENANT opened");
    }
    // Someone whose role was lowered since they asked reads nothing.
    let lowered = w.ann.clone().with_role("read_only");
    assert_eq!(
        w.read(&lowered, g.id).await,
        "platform.not_allowed",
        "A READ-ONLY OPERATOR reads records"
    );

    // Over: moved to the past by the database's owner, as time would.
    w.db.exec(&format!(
        "UPDATE support_grants SET starts_at = now() - interval '31 minutes', ends_at = now() - interval '1 minute'
         WHERE id = '{}'",
        g.id
    ))
    .await;
    assert_eq!(
        w.read(&w.ann, g.id).await,
        "platform.no_grant",
        "A GRANT THAT IS OVER still opens"
    );
    let l = w.k.support_grants(&w.looker, Some(w.t())).await.unwrap();
    assert_eq!(l[0].state, "over");
    w.db.drop_db().await;
}

#[tokio::test]
async fn a_long_grant_waits_for_a_second_operator() {
    let Some(w) = world().await else { return };
    let g = w.ask(&w.ann, 31).await;
    assert_eq!(
        (g.state.as_str(), g.needs_second),
        ("waiting", true),
        "A LONG GRANT STARTED ALONE"
    );
    assert_eq!(
        w.read(&w.ann, g.id).await,
        "platform.no_grant",
        "A WAITING REQUEST opens"
    );
    let approve = |by: &Operator, id: Uuid| {
        let by = by.clone();
        let (k, t) = (&w.k, w.t());
        async move { k.countersign_support(&by, t, id, "checked").await }
    };
    assert_eq!(
        code(approve(&w.ann, g.id).await),
        "platform.own_request",
        "AN OPERATOR APPROVED THEIR OWN REQUEST"
    );
    assert_eq!(
        code(approve(&w.looker, g.id).await),
        "platform.not_allowed",
        "A READ-ONLY OPERATOR approved"
    );
    assert_eq!(w.read(&w.ann, g.id).await, "platform.no_grant");
    let ok = approve(&w.ben, g.id).await.expect("approved");
    assert_eq!(
        (ok.state.as_str(), ok.approved_by),
        ("live", Some(w.ben.id()))
    );
    assert_eq!(w.read(&w.ann, g.id).await, "read");
    assert_eq!(
        w.read(&w.ben, g.id).await,
        "platform.no_grant",
        "the one who approved reads too"
    );
    assert_eq!(
        code(approve(&w.ben, g.id).await),
        "platform.grant_not_waiting"
    );

    // A request nobody answered in time is void.
    let old = w.ask(&w.ann, 60).await;
    w.db.exec(&format!(
        "UPDATE support_grants SET lapses_at = now() - interval '1 minute' WHERE id = '{}'",
        old.id
    ))
    .await;
    assert_eq!(
        code(approve(&w.ben, old.id).await),
        "platform.grant_not_waiting",
        "A LAPSED REQUEST was approved"
    );

    // The bounds, and a platform that lowers them: every grant then needs a second operator.
    let ask = |m: i64| w.k.request_support(&w.ann, w.t(), m, "a wrong total");
    assert_eq!(code(ask(0).await), "field.below_min");
    assert_eq!(
        code(ask(481).await),
        "field.above_max",
        "A GRANT LONGER THAN THE LIMIT"
    );
    assert_eq!(
        code(w.k.request_support(&w.ann, w.t(), 5, " ").await),
        "field.missing"
    );
    assert_eq!(
        code(w.k.request_support(&w.looker, w.t(), 5, "look").await),
        "platform.not_allowed",
        "A READ-ONLY OPERATOR asked"
    );
    let before = w.ask(&w.ann, 90).await;
    let lower = PlatformValuesChange {
        version: 0,
        values: [
            ("support.grant_max_minutes".to_string(), Some(json!(60))),
            (
                "support.single_approval_max_minutes".to_string(),
                Some(json!(0)),
            ),
        ]
        .into(),
        reason: "tighter".into(),
    };
    w.k.set_platform_values(&w.ben, &lower).await.expect("set");
    assert_eq!(code(ask(61).await), "field.above_max");
    assert!(w.ask(&w.ann, 1).await.needs_second);
    assert_eq!(
        code(approve(&w.ben, before.id).await),
        "platform.grant_not_waiting",
        "a request above the new limit was approved"
    );
    w.db.drop_db().await;
}

/// What no code may loosen is held by the database, whatever the app role sends.
#[tokio::test]
async fn the_database_refuses_a_grant_that_breaks_the_rules() {
    let Some(w) = world().await else { return };
    let g = w.ask(&w.ann, 60).await;
    let start = "starts_at = now(), ends_at = now() + interval '60 minutes'";
    let (ann, ben) = (w.ann.id(), w.ben.id());
    for (set, want) in [
        (
            format!("approved_by = '{ann}', approved_email = 'x', {start}"),
            "23514",
        ),
        (start.to_string(), "23514"),
        (
            format!(
                "approved_by = '{ben}', approved_email = 'x', starts_at = now(), ends_at = now() + interval '61 minutes'"
            ),
            "23514",
        ),
        ("minutes = 480".into(), "42501"),
        ("needs_second = false".into(), "42501"),
        (format!("requested_by = '{ben}'"), "42501"),
        (
            format!("approved_by = '{ben}', approved_email = 'x', {start}"),
            "allowed",
        ),
    ] {
        let tx = w.k.begin(w.t(), true).await.expect("transaction");
        let sql = format!(
            "UPDATE public.support_grants SET {set} WHERE id = '{}'",
            g.id
        );
        let r = tx.raw().batch_execute(&sql).await;
        let got = r.err().map_or("allowed".into(), |e| {
            e.code().map(|c| c.code().to_string()).unwrap_or_default()
        });
        assert_eq!(got, want, "THE DATABASE TOOK a grant with {set}");
        let _ = tx.rollback().await;
    }
    w.db.drop_db().await;
}

#[tokio::test]
async fn a_support_read_is_masked_whatever_the_tenant_publishes() {
    let Some(w) = world().await else { return };
    let g = w.ask(&w.ann, 30).await;
    let note = async |g: Uuid| {
        let id = RecordId(w.part);
        let r =
            w.k.support_get(&w.ann, w.t(), g, ROUTE, "participations", id)
                .await
                .expect("read");
        r.get("attendance_note").cloned()
    };
    assert_eq!(note(g.id).await, Some(Value::Null));
    // Not in the support role's view: the pack's policies decide, and nothing says that it exists.
    let all = Browse::default();
    let own = w.k.browse(&w.admin, "learners", all).await.expect("theirs");
    assert_eq!(own.total, 1, "the tenant has a learner");
    assert_eq!(w.list(&w.ann, g.id, "learners").await, Ok(0));

    let wider = format!(
        "{}\n@id(\"wider\")\npermit (principal in Role::\"support_reader\", action in [Action::\"edit\", \
         Action::\"view_internal\"], resource is Participation) when {{ resource.tenant == principal.tenant }};\n\
         permit (principal in Role::\"support_reader\", action == Action::\"view\", resource is Learner) \
         when {{ resource.tenant == principal.tenant }};",
        open_policies()
    );
    // A pack's own rule the start-up check did not catch: the session still answers no to all but reading.
    let mut open = w.db.kernel(Arc::new(FixedClock(0)));
    open.access = Arc::new(open.access.with_policies(&wider).expect("policies"));
    let id = RecordId(w.part);
    let r = open
        .support_get(&w.ann, w.t(), g.id, ROUTE, "participations", id)
        .await
        .expect("read");
    assert_eq!(
        r.get("attendance_note"),
        Some(&Value::Null),
        "THE PACK SHOWED an internal field to support"
    );
    w.k.publish_policies(&w.admin, &wider)
        .await
        .expect("published");
    assert_eq!(
        note(g.id).await,
        Some(Value::Null),
        "AN INTERNAL FIELD shown to support"
    );
    assert_eq!(
        w.list(&w.ann, g.id, "learners").await,
        Ok(0),
        "THE TENANT WIDENED what support reads"
    );
    assert_eq!(w.list(&w.ann, g.id, "participations").await, Ok(1));
    // The tenant may show less, and then it is less.
    let none = manifest::tutoring()
        .policies
        .replace("Role::\"support_reader\"", "Role::\"nobody\"");
    w.k.publish_policies(&w.admin, &none)
        .await
        .expect("published");
    assert_eq!(w.list(&w.ann, g.id, "participations").await, Ok(0));
    w.db.drop_db().await;
}

/// `t` publishes a filter that lets its sessions list look inside the programme's name, which the pack does not.
pub(super) async fn enable_programme_name(db: &TestDb, t: TenantId) {
    let live = serde_json::json!({ "format": "screen-overlays/1", "filters": [{ "page": "page.sessions", "node": "filters",
        "items": [{ "id": "f_a", "field": "programme_label", "look": "text", "op": "contains" },
            { "id": "f_b", "field": "site_id.name", "look": "text", "op": "contains" }] }] });
    db.exec(&format!(
        "INSERT INTO ui_overlays (tenant_id, id, draft, live, version)
         VALUES ('{}', gen_random_uuid(), '{live}', '{live}', 1)",
        t.0
    ))
    .await;
}

pub(super) fn by_programme_name() -> Browse {
    by_name("programme_label")
}

pub(super) fn by_name(field: &str) -> Browse {
    let has = crate::filter::Term {
        field: field.into(),
        op: crate::filter::TermOp::Contains("math".into()),
    };
    Browse {
        filter: Some(crate::filter::Filter::Term(has)),
        ..Browse::default()
    }
}

/// ADR 039 decision 5: a support read filters as the agency's list does, in the session of its grant.
#[tokio::test]
async fn a_support_read_takes_the_agencys_filters() {
    let Some(w) = world().await else { return };
    let g = w.ask(&w.ann, 30).await;
    let list = async |b: Browse| {
        let r =
            w.k.support_list(&w.ann, w.t(), g.id, ROUTE, "occurrences", b)
                .await;
        r.map(|p| p.total).map_err(|e| e.reason().code)
    };
    assert_eq!(
        list(by_programme_name()).await,
        Err("filter.not_searchable".into()),
        "a filter no agency published"
    );
    let linked = || by_name("site_id.name");
    assert_eq!(list(linked()).await, Err("filter.not_searchable".into()));
    enable_programme_name(&w.db, w.t()).await;
    for b in [by_programme_name(), linked()] {
        assert_eq!(list(b).await, Ok(0), "SUPPORT REFUSED the agency's filter");
    }
    w.db.drop_db().await;
}

/// A tenant's client diagnostics, like its records, only under the operator's own live grant (owner decision O,
/// 26 Dec): no other tenant's, newest hour first, a week back by the kernel's clock unless asked, from the start of the
/// `since` hour (a report keeps only its hour), at most the limit with `more` past it, logged before they are read.
#[tokio::test]
/// Paging inside one hour (pre-review of kmob/client-diagnostics-4): more reports than the list max in one hour, read
/// one page at a time from `next`, come each once, newest id first, whatever the page size.
async fn diagnostics_of_one_hour_page_past_the_list_max() {
    let Some(mut w) = world().await else { return };
    w.k.limits.list.max = 2;
    let ids: Vec<Uuid> = (0..5).map(|_| Uuid::new_v4()).collect();
    for id in &ids {
        w.db.exec(&format!(
            "INSERT INTO client_diagnostics (tenant_id, id, kind, client, app_version, platform, message, hour)
             VALUES ('{}', '{id}', 'crash', 'web', '1', 'web', '{id}', '1970-01-01 00:00Z')",
            w.t().0
        ))
        .await;
    }
    let mut want: Vec<String> = ids.iter().map(Uuid::to_string).collect();
    want.sort_by(|a, b| b.cmp(a));
    let g = w.ask(&w.ann, 30).await;
    let first = crate::DiagnosticsFilter {
        limit: Some(2),
        ..Default::default()
    };
    let p =
        w.k.support_diagnostics(&w.ann, w.t(), g.id, ROUTE, first)
            .await
            .expect("a page");
    let shown: Vec<&str> = p
        .items
        .iter()
        .map(|r| r["message"].as_str().unwrap())
        .collect();
    assert_eq!(
        shown,
        want[..2],
        "DIAGNOSTICS: NEWEST ID FIRST WITHIN AN HOUR"
    );
    for limit in [1, 2] {
        let (mut seen, mut after) = (Vec::new(), None);
        for _ in 0..10 {
            let f = crate::DiagnosticsFilter {
                limit: Some(limit),
                after,
                ..Default::default()
            };
            let p =
                w.k.support_diagnostics(&w.ann, w.t(), g.id, ROUTE, f)
                    .await
                    .expect("a page");
            seen.extend(
                p.items
                    .iter()
                    .map(|r| r["message"].as_str().unwrap().to_string()),
            );
            after = p.next;
            if after.is_none() {
                break;
            }
        }
        assert_eq!(
            seen, want,
            "DIAGNOSTICS: ONE HOUR PAGES REPORT BY REPORT (limit {limit})"
        );
    }
}

#[tokio::test]
async fn an_operator_reads_diagnostics_only_under_their_own_live_grant() {
    let Some(mut w) = world().await else { return };
    // A list max of 2 here: a read never returns more, whatever limit it asks.
    w.k.limits.list.max = 2;
    let other = TenantId(Uuid::new_v4());
    w.db.add_tenant(other, true).await;
    // The kernel's clock reads 1970-01-01 00:00 UTC here (FixedClock(0)).
    for (t, kind, message, hour) in [
        (w.t(), "crash", "render failed", "1970-01-01 00:00Z"),
        (w.t(), "call", "the provider said no", "1969-12-31 22:00Z"),
        (w.t(), "crash", "eight days old", "1969-12-24 00:00Z"),
        (
            other,
            "crash",
            "a crash of another agency",
            "1970-01-01 00:00Z",
        ),
    ] {
        w.db.exec(&format!(
            "INSERT INTO client_diagnostics (tenant_id, id, kind, client, app_version, platform, message, hour)
             VALUES ('{}', gen_random_uuid(), '{kind}', 'web', '1', 'web', '{message}', '{hour}')",
            t.0
        ))
        .await;
    }
    let g = w.ask(&w.ann, 30).await;
    let at = |secs: i64| chrono::DateTime::from_timestamp(secs, 0);
    let read = |by: &Operator, g: Uuid, f: crate::DiagnosticsFilter| {
        let k = &w.k;
        let (by, t) = (by.clone(), w.t());
        async move {
            k.support_diagnostics(&by, t, g, ROUTE, f).await.map(|p| {
                let m = p
                    .items
                    .iter()
                    .map(|r| r["message"].as_str().unwrap().to_string());
                (m.collect::<Vec<_>>(), p.more)
            })
        }
    };
    let f = |kind: Option<&str>, since: Option<i64>, limit: Option<u32>| crate::DiagnosticsFilter {
        kind: kind.map(str::to_string),
        since: since.and_then(at),
        limit,
        after: None,
    };
    let page =
        |l: &[&str], more: bool| Ok((l.iter().map(|m| m.to_string()).collect::<Vec<_>>(), more));
    // Sorted, with `more`: what was read whatever its order (more is false: nothing hidden by the list max of 2).
    let sorted = |r: PortResult<(Vec<String>, bool)>| {
        let (mut l, more) = r.expect("read");
        l.sort();
        (l, more)
    };
    let both = ["render failed", "the provider said no"];
    let three_hours = -3 * 3600;
    assert_eq!(
        sorted(read(&w.ann, g.id, f(None, Some(three_hours), None)).await),
        (both.map(String::from).to_vec(), false),
        "DIAGNOSTICS: SINCE FILTERS"
    );
    let week = read(&w.ann, g.id, f(None, None, None)).await;
    assert_eq!(
        sorted(week.clone()),
        (both.map(String::from).to_vec(), false),
        "DIAGNOSTICS: A WEEK BACK BY THE KERNEL'S CLOCK, ONLY THE GRANT'S TENANT"
    );
    assert_eq!(week, page(&both, false), "DIAGNOSTICS: NEWEST FIRST");
    assert_eq!(
        read(&w.ann, g.id, f(Some("call"), None, None)).await,
        page(&["the provider said no"], false),
        "DIAGNOSTICS: THE KIND FILTERS"
    );
    assert_eq!(
        read(&w.ann, g.id, f(None, Some(30 * 60), None)).await,
        page(&["render failed"], false),
        "DIAGNOSTICS: A SINCE INSIDE AN HOUR READS THAT HOUR"
    );
    let ten_days = -10 * 24 * 3600;
    assert_eq!(
        read(&w.ann, g.id, f(Some("crash"), Some(ten_days), None)).await,
        page(&["render failed", "eight days old"], false),
        "DIAGNOSTICS: AN EARLIER SINCE READS FURTHER BACK"
    );
    assert_eq!(
        read(&w.ann, g.id, f(None, Some(ten_days), Some(u32::MAX)))
            .await
            .map(|(l, _)| l),
        Ok(both.map(String::from).to_vec()),
        "DIAGNOSTICS: NEVER ABOVE THE LIST MAX"
    );
    let (one, more) = read(&w.ann, g.id, f(None, Some(ten_days), Some(1)))
        .await
        .expect("read");
    assert_eq!(one, ["render failed"], "DIAGNOSTICS: THE LIMIT HOLDS");
    assert!(more, "DIAGNOSTICS: MORE PAST THE LIMIT IS SAID");
    // Paged one at a time from `next`: every report comes, newest first, each once (rev8 #359: past the list max
    // the older ones could not be reached).
    let (mut seen, mut after) = (Vec::new(), None);
    for _ in 0..5 {
        let mut q = f(None, Some(ten_days), Some(1));
        q.after = after;
        let p =
            w.k.support_diagnostics(&w.ann, w.t(), g.id, ROUTE, q)
                .await
                .expect("a page");
        seen.extend(
            p.items
                .iter()
                .map(|r| r["message"].as_str().unwrap().to_string()),
        );
        assert_eq!(
            p.next.is_some(),
            p.more,
            "DIAGNOSTICS: NEXT IS GIVEN WHEN THERE ARE MORE"
        );
        after = p.next;
        if after.is_none() {
            break;
        }
    }
    assert_eq!(
        seen,
        ["render failed", "the provider said no", "eight days old"],
        "DIAGNOSTICS: EVERY REPORT IS REACHED PAGE BY PAGE"
    );
    let mut gone = f(None, Some(ten_days), None);
    gone.after = Some(Uuid::new_v4());
    let p =
        w.k.support_diagnostics(&w.ann, w.t(), g.id, ROUTE, gone)
            .await
            .expect("read");
    assert!(
        p.items.is_empty() && !p.more,
        "a report no longer there ends the list"
    );
    assert_eq!(
        read(&w.ann, g.id, f(None, None, Some(0))).await,
        page(&["render failed"], true),
        "a limit of 0 reads one"
    );
    let bad = read(&w.ann, g.id, f(Some("nope"), None, None)).await;
    assert_eq!(code(bad), "diagnostics.invalid");

    // Another operator's grant, none, a lowered role, a grant over: nothing.
    let any = || f(None, None, None);
    assert_eq!(code(read(&w.ben, g.id, any()).await), "platform.no_grant");
    assert_eq!(
        code(read(&w.ann, Uuid::new_v4(), any()).await),
        "platform.no_grant"
    );
    let lowered = w.ann.clone().with_role("read_only");
    assert_eq!(
        code(read(&lowered, g.id, any()).await),
        "platform.not_allowed"
    );
    // Counted in the table: the tenant's log is a list, held to the max of 2 set here.
    let count = format!(
        "SELECT count(*) FROM public.audit_log WHERE tenant_id = '{}' AND action = 'support.read' AND object = '{ROUTE}'",
        w.t().0
    );
    let reads = w.db.scalar(&count).await;
    assert_eq!(
        reads, 12,
        "DIAGNOSTICS: EACH SUPPORT READ HAS ITS AUDIT ROW, A REFUSED ONE NONE"
    );
    w.db.exec(&format!(
        "UPDATE support_grants SET starts_at = now() - interval '31 minutes', ends_at = now() - interval '1 minute'
         WHERE id = '{}'",
        g.id
    ))
    .await;
    assert_eq!(
        code(read(&w.ann, g.id, any()).await),
        "platform.no_grant",
        "DIAGNOSTICS: A GRANT THAT IS OVER STILL OPENS THEM"
    );
    w.db.drop_db().await;
}

#[tokio::test]
async fn each_support_read_is_logged_first_and_the_tenants_admins_see_and_end_it() {
    let Some(w) = world().await else { return };
    let g = w.ask(&w.ann, 30).await;
    assert_eq!(w.read(&w.ann, g.id).await, "read");
    // A read that finds nothing leaves its row too; one without a grant is no read.
    let id = RecordId(Uuid::new_v4());
    let miss =
        w.k.support_get(&w.ann, w.t(), g.id, ROUTE, "participations", id)
            .await;
    assert!(miss.is_err());
    assert_eq!(w.read(&w.ben, g.id).await, "platform.no_grant");
    let log =
        w.k.tenant_audit(&w.admin, AuditPage::default())
            .await
            .unwrap();
    let reads: Vec<_> = log.iter().filter(|e| e.action == "support.read").collect();
    assert_eq!(reads.len(), 2, "A SUPPORT READ without its audit row");
    for e in reads {
        assert_eq!(
            (e.actor, e.object.as_str(), e.reason.as_str(), e.to.clone()),
            (
                w.ann.id(),
                ROUTE,
                "a wrong total",
                Some(json!({ "grant": g.id }))
            )
        );
    }

    // The tenant's own admin sees it; an admin of one site, and another tenant's admin, do not.
    let seen = w.k.tenant_support_grants(&w.admin).await.expect("the list");
    assert_eq!((seen.len(), seen[0].id), (1, g.id));
    let end = |c: &RequestCtx| {
        let c = *c;
        let (k, id) = (&w.k, g.id);
        async move { k.end_tenant_support(&c, id, None).await }
    };
    assert_eq!(
        code(w.k.tenant_support_grants(&w.site_admin).await),
        "access.not_admin",
        "A SITE'S ADMIN sees the grants"
    );
    assert_eq!(
        code(end(&w.site_admin).await),
        "access.not_admin",
        "A SITE'S ADMIN ended a grant"
    );
    let (t2, a2) = (TenantId(Uuid::new_v4()), ActorId(Uuid::new_v4()));
    w.db.add_tenant(t2, true).await;
    let net = Uuid::new_v4();
    w.db.add_org(t2, &[(net, None)]).await;
    w.db.bootstrap_member(t2, a2, net, "coordinator", &[net])
        .await;
    let foreign = RequestCtx::user(t2, a2);
    assert!(
        w.k.tenant_support_grants(&foreign)
            .await
            .unwrap()
            .is_empty()
    );
    assert!(end(&foreign).await.is_err(), "another tenant's grant ended");
    assert_eq!(w.read(&w.ann, g.id).await, "read");

    let over = end(&w.admin).await.expect("ended");
    assert_eq!(
        (over.state.as_str(), over.ended_by_operator),
        ("revoked", Some(false))
    );
    assert_eq!(
        w.read(&w.ann, g.id).await,
        "platform.no_grant",
        "AN ENDED GRANT still opens"
    );
    assert!(end(&w.admin).await.is_err(), "ended twice");

    // An operator takes back a waiting request; nobody can then approve it.
    let g = w.ask(&w.ann, 60).await;
    w.k.end_support(&w.ann, w.t(), g.id, "solved")
        .await
        .expect("taken back");
    assert_eq!(
        code(w.k.countersign_support(&w.ben, w.t(), g.id, "ok").await),
        "platform.grant_not_waiting"
    );
    let log =
        w.k.tenant_audit(&w.admin, AuditPage::default())
            .await
            .unwrap();
    let ends: Vec<_> = log.iter().filter(|e| e.action == "support.end").collect();
    assert_eq!(ends.len(), 2, "one row per end");
    assert!(ends.iter().any(|e| !e.by_operator && e.reason_generated));

    // A suspended tenant is closed to support as to everyone.
    let g = w.ask(&w.ann, 30).await;
    w.k.set_tenant_suspended(&w.ben, w.t(), true, "unpaid")
        .await
        .expect("suspended");
    assert_eq!(w.read(&w.ann, g.id).await, "platform.no_grant");
    w.db.drop_db().await;
}

/// Every table the pack lets the support role read at all. A rule for any member reaches this role too: one that opens
/// another table changes this list, in review.
#[tokio::test]
async fn the_support_role_reads_only_these_tables() {
    let Some(db) = TestDb::new().await else {
        return;
    };
    let k = db.kernel(Arc::new(FixedClock(0)));
    let who = crate::access::PrincipalInfo::single("support_reader", vec![], vec![]);
    let (tenant, actor) = (TenantId(Uuid::new_v4()), ActorId(Uuid::new_v4()));
    let mut seen = vec![];
    for t in k.catalog.tables() {
        let Some(map) = t.access.as_ref() else {
            continue;
        };
        for action in ["view", "view_self", "view_summary"] {
            let r = k.access.residual(map, tenant, actor, &who, action, 0);
            if r.expect("residual") != crate::access::Residual::Never {
                seen.push(format!("{action} {}", t.name));
            }
        }
    }
    seen.sort();
    // Of `notification_settings` and `vsc_reports` a rule gives a member their own rows, and an operator has none.
    let known = [
        "view media_items",
        "view memberships",
        "view notification_settings",
        "view occurrences",
        "view option_lists",
        "view option_values",
        "view org_units",
        "view participations",
        "view periods",
        "view programmes",
        "view ref_items",
        "view series",
        "view service_types",
        "view vsc_reports",
    ];
    assert_eq!(seen, known, "SUPPORT READS another table");
    db.drop_db().await;
}

/// A pack whose support role may do more than read does not start.
#[tokio::test]
async fn a_support_role_that_does_more_than_read_stops_start_up() {
    let Some(db) = TestDb::new().await else {
        return;
    };
    let with = |role: &str, more: &str| {
        let mut k = db.kernel(Arc::new(FixedClock(0)));
        let cfg = k.config.as_mut().expect("config");
        cfg.pack.insert(ROLE.0.into(), json!(role));
        let policies = match more {
            "" => manifest::tutoring().policies.clone(),
            _ => format!("{}\n{more}", open_policies()),
        };
        k.access = Arc::new(k.access.with_policies(&policies).expect("policies"));
        k.check_support_role().map_err(|e| e.to_string())
    };
    assert_eq!(with("support_reader", ""), Ok(()));
    assert_eq!(with("", ""), Ok(()));
    let grant = |action: &str| {
        format!(
            "permit (principal in Role::\"support_reader\", action == Action::\"{action}\", resource is Participation)
             when {{ resource.tenant == principal.tenant }};"
        )
    };
    for action in ["edit", "create", "view_internal", "self_update", "erase"] {
        let e = with("support_reader", &grant(action))
            .err()
            .unwrap_or_default();
        assert!(
            e.contains(&format!("support_reader may {action} participations")),
            "A SUPPORT ROLE THAT MAY {action} starts: {e:?}"
        );
    }
    let e = with("coordinator", "").err().unwrap_or_default();
    assert!(
        e.contains("coordinator is in admin.roles"),
        "AN ADMIN ROLE as the support role starts: {e:?}"
    );
    let e = with("tutor", "").err().unwrap_or_default();
    assert!(e.contains("is in access.role_order"), "{e:?}");

    // Without one the pack allows no support access. Neither the platform nor a tenant can name a role.
    let mut k = db.kernel(Arc::new(FixedClock(0)));
    let by = operator(&db, &k, "op", "platform_admin").await;
    let set = PlatformValuesChange {
        version: 0,
        values: [(ROLE.0.to_string(), Some(json!("manager")))].into(),
        reason: "x".into(),
    };
    assert_eq!(
        code(k.set_platform_values(&by, &set).await),
        "config.undeclared_key",
        "THE PLATFORM NAMED the support role"
    );
    let cfg = k.config.as_mut().expect("config");
    cfg.pack.remove(ROLE.0);
    let t = TenantId(Uuid::new_v4());
    db.add_tenant(t, true).await;
    assert_eq!(
        code(k.request_support(&by, t, 5, "look").await),
        "platform.no_support_role"
    );
    db.drop_db().await;
}
