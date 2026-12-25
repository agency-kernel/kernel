//! An agency's own message texts (`messaging.texts`) on a real database: each agency sends its own words, the pack's
//! where it has none, and a text that could not be sent is refused when it is set.
use serde_json::{Value as J, json};

use super::notify_recipients::{Agency, W, world};
use crate::config_versions::ConfigDraft;
use kernel_api::{ActorId, PortError, RequestCtx};

const T: &str = "message.report.write_now";

fn texts(channel: &str, language: &str, text: &str) -> J {
    json!({ T: { "default": { channel: { language: text } } } })
}

async fn set(w: &W, a: &Agency, v: J) -> Result<(), PortError> {
    let ctx = RequestCtx::user(a.id, a.admin);
    w.k.set_tenant_setting(&ctx, "messaging.texts", v).await
}

/// The words the tutor of one new session gets.
async fn told(w: &W, a: &Agency) -> Option<String> {
    let s = w.session(a).await;
    w.db.bootstrap_member(a.id, ActorId(s.provider), a.here, "tutor", &[])
        .await;
    w.told(a).await;
    let mut sent = w.captured(a).await;
    assert_eq!(sent.len(), 1, "{sent:?}");
    sent.remove(0).text
}

#[tokio::test]
async fn each_agency_sends_its_own_words() {
    let Some(w) = world("[{ field: provider_id }]").await else {
        return;
    };
    let [own, other, standard] = [w.agency().await, w.agency().await, w.agency().await];
    set(&w, &own, texts("in_app", "en", "Notes for {title}, please"))
        .await
        .unwrap();
    set(&w, &other, texts("in_app", "en", "{title}: report due"))
        .await
        .unwrap();
    assert_eq!(
        told(&w, &own).await.as_deref(),
        Some("Notes for Maths, please"),
        "the agency's own words"
    );
    assert_eq!(
        told(&w, &other).await.as_deref(),
        Some("Maths: report due"),
        "the other agency's own words"
    );
    assert_eq!(told(&w, &standard).await, None, "no words of its own");
    // Another channel's text is not this one's; taking the entry out is the return to standard.
    set(&w, &own, texts("sms", "en", "SMS {title}"))
        .await
        .unwrap();
    assert_eq!(told(&w, &own).await, None, "back to the pack's text");
    w.db.drop_db().await;
}

#[tokio::test]
async fn a_text_that_could_not_be_sent_is_refused() {
    let Some(w) = world("[{ field: provider_id }]").await else {
        return;
    };
    let a = w.agency().await;
    let ctx = RequestCtx::user(a.id, a.admin);
    let code = |r: Result<(), PortError>| r.err().map(|e| e.reason().code);
    let long = "x".repeat(1001);
    for (v, want) in [
        (
            texts("in_app", "en", "Hi {name}"),
            "messaging.text_unknown_variable",
        ),
        (
            texts("in_app", "en", "Hi {title"),
            "messaging.text_unknown_variable",
        ),
        (
            texts("in_app", "en", "title}"),
            "messaging.text_unknown_variable",
        ),
        (texts("in_app", "en", "  "), "messaging.text_empty"),
        (texts("in_app", "en", &long), "messaging.text_too_long"),
        (texts("pigeon", "en", "Hi"), "messaging.text_unknown"),
        (texts("in_app", "xx", "Hi"), "messaging.text_unknown"),
        (
            json!({ "message.nope": { "default": {} } }),
            "messaging.text_unknown",
        ),
        (json!({ T: { "nope": {} } }), "messaging.text_unknown"),
        (json!({ T: "Hi" }), "config.bad_value"),
        (
            json!({ "message.identity.code": { "default": { "sms": { "en": "Welcome" } } } }),
            "messaging.text_lacks_variable",
        ),
    ] {
        assert_eq!(
            code(set(&w, &a, v.clone()).await).as_deref(),
            Some(want),
            "a text set directly: {v}"
        );
        let draft = ConfigDraft {
            base_version: 0,
            changes: [("messaging.texts".to_string(), Some(v.clone()))].into(),
        };
        let draft = w.k.save_config_draft(&ctx, draft).await.map(|_| ());
        assert_eq!(code(draft).as_deref(), Some(want), "a text in a draft: {v}");
    }
    w.db.drop_db().await;
}
