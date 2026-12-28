//! A platform value holds for every tenant, inside its key's declared bounds, on every running server, and only a
//! platform admin changes one. Refusals follow the positive case on the same data (GQ1).
use std::sync::Arc;

use kernel_api::{ActorId, ConfigKey, PortResult, RequestCtx, TenantId};
use serde_json::{Value as J, json};
use uuid::Uuid;

use crate::platform::Operator;
use crate::platform::audit::{AuditPage, AuditScope};
use crate::platform::values::PlatformValuesChange;
use crate::testkit::TestDb;
use crate::{FixedClock, Kernel, SettingsChange};

const ISS: &str = "https://id.example.test";
/// A `ceiling` key a tenant may lower.
const TOP: &str = "bulk.max_items";
const PAUSED: &str = "automations.paused";

fn code<T: std::fmt::Debug>(r: PortResult<T>) -> String {
    r.expect_err("refused").reason().code
}

async fn operator(db: &TestDb, k: &Kernel, role: &str) -> Operator {
    db.exec(&format!(
        "INSERT INTO platform_operators (id, issuer, subject, email, role)
         VALUES (gen_random_uuid(), '{ISS}', '{role}', '{role}@example.test', '{role}')"
    ))
    .await;
    k.operator_sign_in(ISS, role).await.expect("operator")
}

async fn admin(db: &TestDb) -> RequestCtx {
    let (t, a) = (TenantId(Uuid::new_v4()), ActorId(Uuid::new_v4()));
    db.add_tenant(t, true).await;
    let net = Uuid::new_v4();
    db.add_org(t, &[(net, None)]).await;
    db.bootstrap_member(t, a, net, "coordinator", &[net]).await;
    RequestCtx::user(t, a)
}

fn set(version: i64, values: &[(&str, Option<J>)]) -> PlatformValuesChange {
    PlatformValuesChange {
        version,
        values: values
            .iter()
            .map(|(k, v)| (k.to_string(), v.clone()))
            .collect(),
        reason: "load".into(),
    }
}

async fn setting(k: &Kernel, ctx: &RequestCtx, key: &'static str) -> J {
    k.k_setting(ctx, ConfigKey(key)).await.expect("setting")
}

#[tokio::test]
async fn a_platform_value_reaches_every_tenant_on_every_server() {
    let Some(db) = TestDb::new().await else {
        return;
    };
    let k = db.kernel(Arc::new(FixedClock(0)));
    let other = db.kernel(Arc::new(FixedClock(0)));
    let by = operator(&db, &k, "platform_admin").await;
    let ctx = admin(&db).await;
    let before = setting(&other, &ctx, TOP).await.as_i64().unwrap();
    let own = SettingsChange {
        version: 0,
        values: [(TOP.to_string(), Some(json!(before - 1)))].into(),
        reason: None,
        ..Default::default()
    };
    k.change_settings(&ctx, own, false).await.expect("tenant's");
    assert_eq!(setting(&other, &ctx, TOP).await, json!(before - 1));

    // Lowered for everyone: the tenant's higher value no longer holds. A flow is stopped in the same change.
    let flows = &k.config.as_ref().unwrap().automations;
    let mut can_stop = flows.ids.difference(&flows.always);
    let flow = can_stop.next().expect("a flow that can stop").clone();
    let change = set(0, &[(TOP, Some(json!(2))), (PAUSED, Some(json!([flow])))]);
    let doc = k.set_platform_values(&by, &change).await.expect("set");
    assert_eq!(doc.version, 1);
    let item = doc.items.iter().find(|i| i.key == TOP).unwrap();
    assert!(item.set && item.ceiling && item.editable && item.value == json!(2));
    assert_eq!(
        setting(&k, &ctx, TOP).await,
        json!(2),
        "THE CEILING ignored"
    );
    // Background work reads it inside its own transaction, by the other path.
    let tx = k.begin(ctx.tenant, false).await.unwrap();
    let inside = k.setting_in(&tx, ctx.tenant, ConfigKey(TOP)).await.unwrap();
    tx.commit().await.unwrap();
    assert_eq!(inside, json!(2), "THE CEILING ignored in a transaction");
    // A server that only answers requests has no such round: it learns it from the request itself.
    let api = db.kernel(Arc::new(FixedClock(0)));
    assert_eq!(
        setting(&api, &ctx, PAUSED).await,
        json!([flow]),
        "AN API SERVER never learns"
    );
    // The other server learns it with its next round of background work.
    other.tenant_ids().await.unwrap();
    assert_eq!(
        setting(&other, &ctx, PAUSED).await,
        json!([flow]),
        "A STOPPED FLOW runs on at another server"
    );
    assert_eq!(setting(&other, &ctx, TOP).await, json!(2));

    // Taken away: the default holds, and the tenant's own value under it.
    let undo = set(1, &[(TOP, None), (PAUSED, None)]);
    k.set_platform_values(&by, &undo).await.expect("undone");
    assert_eq!(setting(&k, &ctx, TOP).await, json!(before - 1));
    assert_eq!(setting(&k, &ctx, PAUSED).await, json!([]));

    let log = k
        .platform_audit(&by, AuditScope::Platform, AuditPage::default())
        .await
        .unwrap();
    let mut told: Vec<_> = log
        .iter()
        .filter(|e| e.object == TOP)
        .map(|e| (e.from.clone(), e.to.clone(), e.reason.clone(), e.actor))
        .collect();
    told.reverse();
    let two = Some(json!(2));
    assert_eq!(
        told,
        [
            (None, two.clone(), "load".into(), by.id()),
            (two, None, "load".into(), by.id())
        ],
        "PLATFORM CHANGE without its audit row"
    );
    assert_eq!(log.len(), 4, "one row per key and change");
    db.drop_db().await;
}

#[tokio::test]
async fn a_platform_value_out_of_bounds_or_by_another_role_is_refused() {
    let Some(db) = TestDb::new().await else {
        return;
    };
    let k = db.kernel(Arc::new(FixedClock(0)));
    let by = operator(&db, &k, "platform_admin").await;
    let good = set(0, &[(TOP, Some(json!(3)))]);
    k.set_platform_values(&by, &good).await.expect("set");
    for role in ["support", "read_only"] {
        let o = operator(&db, &k, role).await;
        assert_eq!(k.platform_values(&o).await.expect("the list").version, 1);
        assert_eq!(
            k.set_platform_values(&o, &set(1, &[(TOP, Some(json!(4)))]))
                .await
                .map(|d| d.version)
                .map_err(|e| e.reason().code),
            Err("platform.not_allowed".into()),
            "A PLATFORM VALUE SET by a {role} operator"
        );
    }
    assert_eq!(
        k.platform_values(&by.clone().with_role("owner"))
            .await
            .map(|d| d.version)
            .map_err(|e| e.reason().code),
        Err("platform.not_allowed".into()),
        "the values answered a role without the view action"
    );
    let max = k.decl(TOP).unwrap().1.max.unwrap();
    for (key, v, want) in [
        (TOP, json!(max + 1), "config.out_of_range"),
        (TOP, json!("many"), "config.bad_value"),
        (PAUSED, json!(["nothing.here"]), "config.unknown_flow"),
        ("modules.enabled", json!(["nope"]), "module.unknown"),
        ("no.such_key", json!(1), "config.undeclared_key"),
        (
            "kernel.list_limit_max",
            json!(100),
            "platform.value_read_at_start",
        ),
        (
            "identity.jwks_cache_seconds",
            json!(600),
            "platform.value_read_at_start",
        ),
    ] {
        // With a good value beside it: all or none.
        let c = set(
            1,
            &[(key, Some(v)), ("bulk.create_max_items", Some(json!(5)))],
        );
        assert_eq!(
            k.set_platform_values(&by, &c)
                .await
                .map(|d| d.version)
                .map_err(|e| e.reason().code),
            Err(want.into()),
            "A PLATFORM VALUE OUT OF BOUNDS was set: {key}"
        );
    }
    let mut c = set(1, &[(TOP, Some(json!(4)))]);
    c.reason = " ".into();
    assert_eq!(code(k.set_platform_values(&by, &c).await), "field.missing");
    assert_eq!(
        code(k.set_platform_values(&by, &set(0, &[(TOP, None)])).await),
        "record.stale"
    );
    // Two at once from the same version, on two servers: one wins, the other is told.
    let other = db.kernel(Arc::new(FixedClock(0)));
    let (x, y) = (
        set(1, &[(TOP, Some(json!(5)))]),
        set(1, &[(TOP, Some(json!(6)))]),
    );
    let two = tokio::join!(
        k.set_platform_values(&by, &x),
        other.set_platform_values(&by, &y)
    );
    let won = [two.0.is_ok(), two.1.is_ok()];
    assert_eq!(won.iter().filter(|w| **w).count(), 1, "{two:?}");
    let rows =
        "SELECT (SELECT count(*) FROM platform_values) * 10 + (SELECT count(*) FROM audit_log)";
    assert_eq!(db.scalar(rows).await, 22, "a refused change left a row");
    db.drop_db().await;
}

/// The list offers what a value may be made of, also for a key that names automations or modules: all of what is
/// offered is taken, and nothing else is.
#[tokio::test]
async fn the_list_offers_the_automations_and_modules_a_value_may_name() {
    let Some(db) = TestDb::new().await else {
        return;
    };
    let k = db.kernel(Arc::new(FixedClock(0)));
    let by = operator(&db, &k, "platform_admin").await;
    let doc = k.platform_values(&by).await.expect("the list");
    let offered = |key: &str| {
        let v = doc.items.iter().find(|v| v.key == key);
        v.unwrap_or_else(|| panic!("no {key}")).options.clone()
    };
    let m = manifest::tutoring();
    let always: Vec<&str> = m.always_running().collect();
    let flows = m.automations.automations.iter().map(|a| a.id.as_str());
    let flows: std::collections::BTreeSet<_> = flows.filter(|id| !always.contains(id)).collect();
    assert!(!always.is_empty(), "nothing always runs: not tested");
    let modules: Vec<_> = m.modules.iter().map(|x| &x.id).collect();
    for key in [PAUSED, "automations.shadow"] {
        let one = offered(key)
            .into_iter()
            .find(|id| always.contains(&id.as_str()));
        assert_eq!(one, None, "A SWITCH for what always runs: {key}");
        assert!(
            offered(key).iter().eq(flows.iter().copied()),
            "NOT THE PACK'S AUTOMATIONS: {key}"
        );
    }
    assert!(
        !modules.is_empty() && offered("modules.enabled").iter().eq(modules),
        "NOT THE PACK'S MODULES"
    );
    let every = [PAUSED, "automations.shadow", "modules.enabled"];
    let every = every.map(|key| (key, Some(json!(offered(key)))));
    k.set_platform_values(&by, &set(0, &every))
        .await
        .expect("what the list offers is taken");
    // Another key keeps its declared choices, but for one whose entries are `role:id`: a bare role is refused.
    let mut declared = 0;
    for v in doc
        .items
        .iter()
        .filter(|v| !every.iter().any(|e| e.0 == v.key))
    {
        let d = k.decl(&v.key).unwrap().1;
        if d.role_entries() {
            assert!(v.options.is_empty(), "A CHOICE NEVER TAKEN: {}", v.key);
        } else {
            assert_eq!(v.options, d.allowed, "NOT THE DECLARED CHOICES: {}", v.key);
            declared += v.options.len();
        }
    }
    assert!(declared > 0 && !k.decl("access.hidden_types").unwrap().1.allowed.is_empty());
    // A pairs key with a format (a platform's oldest version) still offers its choices.
    let min = doc
        .items
        .iter()
        .find(|v| v.key == "client.min_version")
        .unwrap();
    assert_eq!(
        min.options,
        ["web", "ios", "android"],
        "THE PLATFORMS ARE NOT OFFERED"
    );
    db.drop_db().await;
}

/// A key read once at start keeps the host's value after the first version: a server restarted with another value runs
/// with it, says so in the list, and goes on doing so once it has read the version.
#[tokio::test]
async fn a_key_read_at_start_stays_the_hosts() {
    const LEEWAY: &str = "identity.token_leeway_seconds";
    let Some(db) = TestDb::new().await else {
        return;
    };
    let host = |v: i64| {
        let k = db.kernel(Arc::new(FixedClock(0)));
        k.with_platform_setting(LEEWAY, json!(v)).expect("host's")
    };
    let k = host(10);
    let by = operator(&db, &k, "platform_admin").await;
    let c = set(0, &[(TOP, Some(json!(3)))]);
    k.set_platform_values(&by, &c).await.expect("first version");

    let restarted = host(20);
    let at_start = |k: &Kernel, key| k.setting_at_start(ConfigKey(key));
    assert_eq!(at_start(&restarted, LEEWAY).unwrap(), json!(20));
    let doc = restarted.platform_values(&by).await.expect("the list");
    assert_eq!(doc.version, 1);
    let item = doc.items.iter().find(|i| i.key == LEEWAY).unwrap();
    assert_eq!(
        (&item.value, item.set, item.editable),
        (&json!(20), true, false),
        "A VALUE READ AT START frozen by the first version"
    );
    assert_eq!(at_start(&restarted, LEEWAY).unwrap(), json!(20));
    let held =
        "SELECT count(*) FROM platform_values WHERE config ? 'identity.token_leeway_seconds'";
    assert_eq!(db.scalar(held).await, 0, "a version holds it");

    // Only a key listed as read at start is read that way: another one would stay editable without effect.
    assert!(at_start(&k, TOP).is_err(), "AN EDITABLE KEY READ AT START");
    db.drop_db().await;
}

/// A secret key's platform value is the host's alone (ADR 034): no operator sets one, and neither the first version,
/// which starts from the host's values, nor a later one, nor the log, nor the list repeats it.
#[tokio::test]
async fn no_version_holds_a_secret() {
    let Some(db) = TestDb::new().await else {
        return;
    };
    const HIDDEN: &str = "bulk.create_max_items";
    let ctx = admin(&db).await;
    let plain = db.kernel(Arc::new(FixedClock(0)));
    let by = operator(&db, &plain, "platform_admin").await;
    let mut m = manifest::tutoring().clone();
    let d = m.registry.iter_mut().find(|d| d.key == HIDDEN);
    d.expect("the key").secret = true;
    let k = db.kernel_on(Arc::new(FixedClock(0)), &m);
    let k = k.with_platform_setting(HIDDEN, json!(37)).expect("host's");
    let k = k.with_platform_setting(TOP, json!(9)).expect("host's");
    for v in [Some(json!(38)), None] {
        assert_eq!(
            k.set_platform_values(&by, &set(0, &[(HIDDEN, v)]))
                .await
                .map(|d| d.version)
                .map_err(|e| e.reason().code),
            Err("platform.value_secret".into()),
            "A SECRET SET as a platform value"
        );
    }
    let doc = k.platform_values(&by).await.expect("the list");
    let item = doc.items.iter().find(|i| i.key == HIDDEN).unwrap();
    assert!(item.secret && item.set);
    let editable = item.editable;
    assert_eq!((&item.value, &item.default), (&J::Null, &J::Null));
    let stored = |n: i64, v: i64| {
        format!(
            "SELECT count(*) FROM platform_values WHERE version = {n} AND (config->>'{HIDDEN}')::int = {v}"
        )
    };
    let c = set(0, &[(PAUSED, Some(json!([])))]);
    k.set_platform_values(&by, &c).await.expect("first version");
    assert_eq!(
        db.scalar(&stored(1, 37)).await,
        0,
        "A HOST SECRET COPIED into a version"
    );
    assert!(!editable, "a secret shown as editable");
    assert_eq!(
        setting(&k, &ctx, HIDDEN).await,
        json!(37),
        "THE HOST'S SECRET LOST with the first version"
    );
    assert_eq!(
        setting(&k, &ctx, TOP).await,
        json!(9),
        "the rest is carried"
    );

    // Kept in the clear by a server on which the key was not secret yet: the next version drops it.
    let c = set(1, &[(HIDDEN, Some(json!(36)))]);
    plain.set_platform_values(&by, &c).await.expect("plain key");
    assert_eq!(db.scalar(&stored(2, 36)).await, 1);
    let c = set(2, &[(TOP, Some(json!(8)))]);
    k.set_platform_values(&by, &c).await.expect("next version");
    assert_eq!(
        db.scalar(&stored(3, 36)).await,
        0,
        "A SECRET REPEATED in the next version"
    );
    db.drop_db().await;
}

/// The history of platform values is append-only for the app role.
#[tokio::test]
async fn no_path_rewrites_the_platform_values() {
    let Some(db) = TestDb::new().await else {
        return;
    };
    let k = db.kernel(Arc::new(FixedClock(0)));
    let by = operator(&db, &k, "platform_admin").await;
    let ctx = admin(&db).await;
    let c = set(0, &[(TOP, Some(json!(3)))]);
    k.set_platform_values(&by, &c).await.expect("set");
    for sql in [
        "UPDATE public.platform_values SET config = '{}'",
        "DELETE FROM public.platform_values",
        "TRUNCATE public.platform_values",
    ] {
        let tx = k.begin(ctx.tenant, true).await.expect("transaction");
        let e = tx.raw().batch_execute(sql).await.err();
        let denied = e.is_some_and(|e| e.code().is_some_and(|c| c.code() == "42501"));
        assert!(denied, "PLATFORM HISTORY REWRITTEN: {sql}");
        let _ = tx.rollback().await;
    }
    db.drop_db().await;
}

/// k-deploy-refresh: the platform's oldest app version reaches every agency; a value that is not a version is refused,
/// and no agency sets its own.
#[tokio::test]
async fn the_oldest_app_version_is_set_for_the_platform_only() {
    let Some(db) = TestDb::new().await else {
        return;
    };
    const MIN: &str = "client.min_version";
    let k = db.kernel(Arc::new(FixedClock(0)));
    let by = operator(&db, &k, "platform_admin").await;
    let ctx = admin(&db).await;
    assert_eq!(setting(&k, &ctx, MIN).await, json!([]));
    assert_eq!(
        code(
            k.set_platform_values(&by, &set(0, &[(MIN, Some(json!(["web=2.x"])))]))
                .await
        ),
        "config.bad_value",
        "VERSION: A VALUE THAT IS NOT A VERSION IS SET"
    );
    k.set_platform_values(&by, &set(0, &[(MIN, Some(json!(["web=2.1.0"])))]))
        .await
        .expect("set");
    assert_eq!(
        setting(&k, &ctx, MIN).await,
        json!(["web=2.1.0"]),
        "VERSION: THE PLATFORM'S OLDEST VERSION DOES NOT REACH AN AGENCY"
    );
    let own = SettingsChange {
        version: 0,
        values: [(MIN.to_string(), Some(json!([])))].into(),
        reason: None,
        ..Default::default()
    };
    assert!(
        k.change_settings(&ctx, own, false).await.is_err(),
        "VERSION: AN AGENCY LETS AN OLDER APP IN"
    );
    assert_eq!(setting(&k, &ctx, MIN).await, json!(["web=2.1.0"]));
}
