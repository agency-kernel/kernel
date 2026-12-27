//! HubSpot does more than send an email, so an admin says yes to it first (ADR 037, c-email-hubspot). Nothing here
//! reaches HubSpot: the adapter's own tests cover the request.
#![cfg(feature = "testkit")]

use std::collections::BTreeMap;
use std::sync::Arc;

use adapter_email_hubspot::{DECLARATION, FOLLOWS, ID};
use kernel::SystemClock;
use kernel::connections::ConnectionPut;
use kernel::testkit::TestDb;
use kernel_api::connections::SettingValue;
use kernel_api::{ActorId, RequestCtx, TenantId, Uuid};

#[tokio::test]
async fn hubspot_is_not_used_before_an_admin_says_yes_to_what_it_follows() {
    let Some(db) = TestDb::new().await else {
        return;
    };
    let k = db
        .kernel(Arc::new(SystemClock))
        .with_manifest(manifest::tutoring())
        .with_providers(vec![DECLARATION])
        .unwrap();
    let (tenant, net) = (TenantId(Uuid::new_v4()), Uuid::new_v4());
    db.add_tenant(tenant, true).await;
    db.add_org_named(tenant, &[(net, None, "Network")]).await;
    let who = ActorId(Uuid::new_v4());
    db.bootstrap_member(tenant, who, net, "coordinator", &[net])
        .await;
    let admin = RequestCtx::user(tenant, who);
    let put = |yes: Option<bool>| {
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
    };
    for yes in [None, Some(false)] {
        let r = k.put_connection(&admin, "email", put(yes)).await;
        let code = r.map(|_| ()).map_err(|e| e.reason().code);
        assert_eq!(
            code,
            Err("connection.not_confirmed".into()),
            "HUBSPOT WAS SWITCHED ON WITHOUT A YES"
        );
    }
    let r = k.put_connection(&admin, "email", put(Some(true))).await;
    assert!(r.is_ok(), "{:?}", r.err());
    let kept = format!(
        "SELECT count(*) FROM trail WHERE tenant_id = '{}' AND action = 'connections.put' AND actor_id = '{}' \
         AND inputs->'settings'->>'{FOLLOWS}' = 'true'",
        tenant.0, who.0
    );
    assert_eq!(db.scalar(&kept).await, 1, "WHO SAID YES IS NOT KEPT");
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
