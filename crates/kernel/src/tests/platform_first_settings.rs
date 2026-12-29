//! The settings an operator may give a new tenant are exactly the ones adding it takes, within the same bounds.
use std::sync::Arc;

use kernel_api::PortResult;
use manifest::Scope;
use serde_json::{Value as J, json};

use crate::platform::Operator;
use crate::platform::create::NewTenant;
use crate::platform::values::PlatformValuesChange;
use crate::testkit::TestDb;
use crate::{FixedClock, Kernel};

const ISS: &str = "https://id.example.test";
/// A `ceiling` key.
const TOP: &str = "bulk.max_items";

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

fn tenant(key: &str, v: J) -> NewTenant {
    NewTenant {
        name: "North".into(),
        environment: "test".into(),
        admin_email: "first@example.test".into(),
        settings: [(key.to_string(), v)].into(),
        reason: "signed".into(),
    }
}

#[tokio::test]
async fn the_list_is_what_adding_a_tenant_takes() {
    let Some(db) = TestDb::new().await else {
        return;
    };
    let m = manifest::tutoring();
    let k = db.kernel(Arc::new(FixedClock(0)));
    let by = operator(&db, &k, "platform_admin").await;
    let items = k.first_settings(&by).await.expect("the list");

    let of_tenants = || {
        m.registry
            .iter()
            .filter(|d| d.scopes.contains(&Scope::Tenant))
    };
    let confirmed = of_tenants().find(|d| d.confirm).expect("a confirmed list");
    let secret = of_tenants().find(|d| d.secret).expect("a secret key");
    let has = |key: &str| items.iter().any(|i| i.key == key);
    assert!(!has(&secret.key), "A SECRET OFFERED");
    assert!(
        !has(&confirmed.key),
        "OFFERED, and only the tenant's admin can confirm it"
    );
    assert!(
        !has("brand.pictures"),
        "A LOGO OFFERED before there is a picture"
    );
    let pictures = manifest::KeyType::Pictures;
    let want = of_tenants().filter(|d| !d.secret && !d.confirm && d.ty != pictures);
    assert!(items.iter().map(|i| &i.key).eq(want.map(|d| &d.key)));

    let refusal = |key: &str, v: J| k.tenant_value_refusal(key, &v).unwrap().map(|r| r.code);
    let (mut bounds, mut options) = (0, 0);
    for i in &items {
        if i.ty == "int" {
            for (edge, over) in [(i.min, -1), (i.max, 1)] {
                let edge = edge.unwrap_or_else(|| panic!("{} has no bound", i.key));
                assert_eq!(
                    refusal(&i.key, json!(edge)),
                    None,
                    "A BOUND REFUSED: {}",
                    i.key
                );
                let over = refusal(&i.key, json!(edge + over));
                assert!(over.is_some(), "A LOOSER BOUND IS TAKEN: {}", i.key);
                bounds += 1;
            }
        }
        // Alone, or with every other one: a module may need another.
        let one = |o: &String| match i.pairs {
            true => json!(format!("{o}=x")),
            false => json!(o),
        };
        let all: Vec<J> = i.options.iter().map(one).collect();
        for o in &all {
            let r = [o.clone(), json!([o]), json!(all)].map(|v| refusal(&i.key, v));
            let taken = r.iter().any(|x| x.is_none());
            assert!(taken, "A CHOICE NEVER TAKEN: {} {o}: {r:?}", i.key);
            options += 1;
        }
    }
    assert!(bounds > 0 && options > 0, "nothing was tested");
    db.drop_db().await;
}

/// An operator lowered a ceiling on another server: the list says what holds now, for the value and its bound.
#[tokio::test]
async fn the_list_follows_the_platforms_values() {
    let Some(db) = TestDb::new().await else {
        return;
    };
    let k = db.kernel(Arc::new(FixedClock(0)));
    let other = db.kernel(Arc::new(FixedClock(0)));
    let by = operator(&db, &k, "platform_admin").await;
    let top = async |k: &Kernel| {
        let l = k.first_settings(&by).await.expect("the list");
        l.into_iter().find(|i| i.key == TOP).expect("the key")
    };
    let before = top(&other).await;
    assert!(before.max > Some(2) && before.value != json!(2));
    let change = PlatformValuesChange {
        version: 0,
        values: [(TOP.to_string(), Some(json!(2)))].into(),
        reason: "load".into(),
    };
    k.set_platform_values(&by, &change).await.expect("lowered");
    let now = top(&other).await;
    assert_eq!(
        now.value,
        json!(2),
        "AN OLD VALUE is shown as what a new tenant gets"
    );
    assert_eq!(now.max, Some(2), "MORE THAN THE PLATFORM ALLOWS is offered");

    db.drop_db().await;
}

/// What the pack says, not only what the platform declares: each field against its literal.
#[tokio::test]
async fn each_field_says_what_a_new_tenant_has() {
    let Some(db) = TestDb::new().await else {
        return;
    };
    let k = db.kernel(Arc::new(FixedClock(0)));
    let by = operator(&db, &k, "platform_admin").await;
    let items = k.first_settings(&by).await.expect("the list");
    let of = |key: &str| items.iter().find(|i| i.key == key).expect("the key");
    let modules = of("modules.enabled");
    let pack = [
        "scheduling",
        "roster",
        "matching",
        "reporting",
        "onboarding",
    ];
    assert_eq!(modules.value, json!(pack), "NOT WHAT THE PACK GIVES");
    for id in pack {
        assert!(modules.options.iter().any(|o| o == id), "NOT OFFERED: {id}");
    }
    assert!(
        !of("automations.paused").options.is_empty(),
        "NO AUTOMATION is offered"
    );
    assert_eq!(of("occurrence.late_alert_minutes").unit, Some("minutes"));
    assert!(of("sms.country_code").format.is_some(), "A FORMAT NOT TOLD");
    let list = of("tenant.default_language").member_of.as_deref();
    assert_eq!(list, Some("tenant.languages"), "A LINKED KEY NOT TOLD");
    db.drop_db().await;
}

/// A ceiling lowered or raised on another server counts at once where a tenant is added, though that server read none
/// since: no list before the write here.
#[tokio::test]
async fn a_tenant_is_added_within_the_bounds_that_hold_now() {
    let Some(db) = TestDb::new().await else {
        return;
    };
    let k = db.kernel(Arc::new(FixedClock(0)));
    let by = operator(&db, &k, "platform_admin").await;
    let other = db.kernel(Arc::new(FixedClock(0)));
    other.platform_values(&by).await.expect("read before");
    let set = async |version, v: i64| {
        let change = PlatformValuesChange {
            version,
            values: [(TOP.to_string(), Some(json!(v)))].into(),
            reason: "load".into(),
        };
        k.set_platform_values(&by, &change).await.expect("set");
    };
    set(0, 2).await;
    let r = other.create_tenant(&by, &tenant(TOP, json!(3))).await;
    assert!(r.is_err(), "ADDED ABOVE the platform's ceiling");
    assert_eq!(code(r), "config.out_of_range");
    let r = other.create_tenant(&by, &tenant(TOP, json!(2))).await;
    r.expect("the ceiling itself is taken");
    set(1, 5).await;
    let mut more = tenant(TOP, json!(5));
    more.name = "South".into();
    let r = other.create_tenant(&by, &more).await;
    r.expect("a raised ceiling is taken at once");
    db.drop_db().await;
}

/// A default language outside the languages given with it: refused as the tenant's own admin would be, and nothing stays.
#[tokio::test]
async fn linked_settings_must_agree_when_a_tenant_is_added() {
    let Some(db) = TestDb::new().await else {
        return;
    };
    let k = db.kernel(Arc::new(FixedClock(0)));
    let by = operator(&db, &k, "platform_admin").await;
    const LIST: &str = "tenant.languages";
    let mut new = tenant(LIST, json!(["fr"]));
    let r = k.create_tenant(&by, &new).await;
    assert!(
        r.is_err(),
        "ADDED WITH a default language it does not offer"
    );
    assert_eq!(code(r), "config.not_member");
    let left = k.tenants(&by).await.expect("tenants");
    assert!(left.is_empty(), "A REFUSED TENANT STAYS");
    let own = "tenant.default_language".to_string();
    new.settings.insert(own, json!("fr"));
    k.create_tenant(&by, &new).await.expect("both agree");
    db.drop_db().await;
}

/// Only who may add a tenant asks what to give it.
#[tokio::test]
async fn only_who_adds_tenants_reads_the_list() {
    let Some(db) = TestDb::new().await else {
        return;
    };
    let k = db.kernel(Arc::new(FixedClock(0)));
    let admin = operator(&db, &k, "platform_admin").await;
    assert!(!k.first_settings(&admin).await.expect("the list").is_empty());
    for role in ["support", "read_only"] {
        let by = operator(&db, &k, role).await;
        let r = k.first_settings(&by).await;
        assert!(r.is_err(), "READ BY {role}, who adds no tenant");
        assert_eq!(code(r), "platform.not_allowed");
    }
    db.drop_db().await;
}
