//! HubSpot does more than send an email, so an admin says yes to it first (ADR 037, c-email-hubspot). Nothing here
//! reaches HubSpot: the adapter's own tests cover the request.
#![cfg(feature = "testkit")]

use std::collections::BTreeMap;
use std::sync::Arc;

use adapter_email_hubspot::{DECLARATION, FOLLOWS, ID};
use kernel::connections::{ConnectionPut, ConnectionView};
use kernel::testkit::TestDb;
use kernel::{Kernel, SystemClock};
use kernel_api::connections::SettingValue;
use kernel_api::{ActorId, RequestCtx, TenantId, Uuid};
use serde_json::{Value as J, json};

fn kernel_of(db: &TestDb, pack: &'static manifest::Manifest) -> Kernel {
    let k = db.kernel(Arc::new(SystemClock)).with_manifest(pack);
    k.with_providers(vec![DECLARATION]).unwrap()
}

async fn agency(db: &TestDb) -> (Kernel, RequestCtx) {
    let k = kernel_of(db, manifest::tutoring());
    let (tenant, net) = (TenantId(Uuid::new_v4()), Uuid::new_v4());
    db.add_tenant(tenant, true).await;
    db.add_org_named(tenant, &[(net, None, "Network")]).await;
    let who = ActorId(Uuid::new_v4());
    db.bootstrap_member(tenant, who, net, "coordinator", &[net])
        .await;
    (k, RequestCtx::user(tenant, who))
}

/// HubSpot chosen, with or without the admin's yes.
fn yes_to(yes: Option<bool>) -> ConnectionPut {
    let text = |v: &str| SettingValue::Text(v.into());
    let mut settings = BTreeMap::from([
        ("sender_name".into(), text("Agency")),
        ("sender_address".into(), text("hello@agency.example.test")),
    ]);
    if let Some(y) = yes {
        settings.insert(FOLLOWS.into(), SettingValue::Bool(y));
    }
    ConnectionPut {
        provider: ID.into(),
        settings,
        off: None,
    }
}

#[tokio::test]
async fn hubspot_is_not_used_before_an_admin_says_yes_to_what_it_follows() {
    let Some(db) = TestDb::new().await else {
        return;
    };
    let (k, admin) = agency(&db).await;
    for yes in [None, Some(false)] {
        let r = k.put_connection(&admin, "email", yes_to(yes)).await;
        let code = r.map(|_| ()).map_err(|e| e.reason().code);
        assert_eq!(
            code,
            Err("connection.not_confirmed".into()),
            "HUBSPOT WAS SWITCHED ON WITHOUT A YES"
        );
    }
    let r = k.put_connection(&admin, "email", yes_to(Some(true))).await;
    assert!(r.is_ok(), "{:?}", r.err());
    let kept = format!(
        "SELECT count(*) FROM trail WHERE tenant_id = '{}' AND action = 'connections.put' AND actor_id = '{}' \
         AND inputs->'settings'->>'{FOLLOWS}' = 'true'",
        admin.tenant.0, admin.actor.0
    );
    assert_eq!(db.scalar(&kept).await, 1, "WHO SAID YES IS NOT KEPT");
    db.drop_db().await;
}

/// Every email without a template of HubSpot's is refused, so an admin reads which those are where they choose HubSpot,
/// before they switch it on: nobody could sign up any more.
#[tokio::test]
async fn an_admin_reads_which_messages_have_no_template_yet() {
    const CODE: &str = "message.identity.code";
    const LATE: &str = "message.occurrence.provider_late";
    const FAMILY: &str = "message.occurrence.cancelled_family";
    // It goes to the address the inviter typed, whatever the agency moved.
    const INVITED: &str = "message.invitation.online";
    let Some(db) = TestDb::new().await else {
        return;
    };
    let (k, admin) = agency(&db).await;
    let (_, other) = agency(&db).await;
    let left = |v: &ConnectionView| {
        let [one] = v.templates.as_slice() else {
            panic!("NOTHING IS SAID OF THE TEMPLATES: {v:?}")
        };
        assert_eq!(
            (one.provider.as_str(), one.key.as_str()),
            (ID, "email.provider_templates")
        );
        let of = |m: &kernel::connections::MissingTemplate| (m.message.clone(), m.required);
        one.missing.iter().map(of).collect::<Vec<_>>()
    };
    let has = |v: &ConnectionView, m: &str| left(v).iter().any(|(x, _)| x == m);
    let read = async |ctx: &RequestCtx| {
        let all = k.connection_views(ctx).await.unwrap();
        let none = |v: &&ConnectionView| v.kind != "email" && !v.templates.is_empty();
        assert!(!all.iter().any(|v| none(&v)));
        all.into_iter().find(|v| v.kind == "email").unwrap()
    };
    let set = async |key: &str, v: J| k.set_tenant_setting(&admin, key, v).await.unwrap();

    let v = read(&admin).await;
    assert_eq!(v.provider, None);
    let all = left(&v);
    assert!(all.contains(&(CODE.to_string(), true)), "{all:?}");
    assert!(
        all.is_sorted_by_key(|(_, required)| !required),
        "WHAT NOBODY CAN DO WITHOUT IS NOT SAID FIRST: {all:?}"
    );
    assert!(has(&v, FAMILY), "AN EMAIL WITHOUT A TEMPLATE IS NOT SAID");
    assert!(!has(&v, LATE), "A MESSAGE THAT IS NO EMAIL IS ASKED FOR");
    assert!(has(&v, INVITED));
    // Every one of them is sent: by a step, or by the kernel (the code).
    let m = manifest::tutoring();
    let sent: Vec<&str> = m
        .flow_steps()
        .iter()
        .map(|s| s.notify.template.as_str())
        .collect();
    for (x, _) in &all {
        assert!(sent.contains(&x.as_str()) || x == CODE, "NOTHING SENDS {x}");
    }

    // The answer to the change itself says it too.
    let v = k.put_connection(&admin, "email", yes_to(Some(true))).await;
    assert!(has(&v.unwrap(), CODE), "SWITCHED ON WITHOUT A WORD");

    set(
        "email.provider_templates",
        json!([format!("{CODE}=11"), format!("{FAMILY}=welcome")]),
    )
    .await;
    let v = read(&admin).await;
    assert!(!has(&v, CODE), "A NAMED TEMPLATE IS STILL ASKED FOR");
    assert!(has(&v, FAMILY), "A NAME HUBSPOT CANNOT USE COUNTS AS ONE");
    assert!(
        has(&read(&other).await, CODE),
        "ANOTHER AGENCY'S TEMPLATE COUNTS"
    );

    set("messaging.off", json!([FAMILY])).await;
    let v = read(&admin).await;
    assert!(!has(&v, FAMILY), "A MESSAGE NOBODY SENDS IS ASKED FOR");
    // One the pack has made required since is sent again, whatever the agency's list still holds.
    let mut pack = m.clone();
    let family = pack
        .messaging
        .templates
        .iter_mut()
        .find(|t| t.key == FAMILY);
    family.unwrap().required = true;
    let k2 = kernel_of(&db, Box::leak(Box::new(pack)));
    let all = k2.connection_views(&admin).await.unwrap();
    let v = all.iter().find(|v| v.kind == "email").unwrap();
    assert!(has(v, FAMILY), "A REQUIRED MESSAGE COUNTS AS SWITCHED OFF");
    let moved = json!({ LATE: { "in_app": "email" }, INVITED: { "email": "sms" } });
    set("messaging.channels", moved).await;
    let v = read(&admin).await;
    assert!(
        has(&v, INVITED),
        "AN INVITATION STILL GOES BY EMAIL AND IS NOT SAID"
    );
    assert!(
        has(&v, LATE),
        "A MESSAGE THE AGENCY MOVED TO EMAIL IS NOT SAID"
    );
    db.drop_db().await;
}

/// The words name each thing the admin says yes to, in both languages of the pack.
#[test]
fn the_words_name_the_opens_the_clicks_and_the_contacts() {
    let key = format!("connection.confirm.{FOLLOWS}");
    let m = manifest::tutoring();
    for (lang, words) in [
        ("en", ["opens", "clicks", "contacts"]),
        ("fr", ["ouvre", "clique", "contacts"]),
    ] {
        let text = m.label_in(&key, Some(lang)).unwrap();
        for w in words {
            assert!(text.contains(w), "THE ADMIN IS NOT TOLD OF \"{w}\": {text}");
        }
    }
}
