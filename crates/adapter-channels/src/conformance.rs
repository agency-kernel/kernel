//! The adapter contract (ADR 010, 023; GM3, GM4), checked the same way for every `Channels` adapter. Returns the
//! broken rules, so a test asserts the list is empty and the suite itself can be shown to fail on broken adapters.
use kernel_api::messaging::{
    Audience, ChannelMode, Channels, Environment, Message, RESULT_UNKNOWN, TextFormat,
};
use kernel_api::{PortError, RecordId, RequestCtx, TenantId, Uuid};

/// A message as the dispatcher builds it.
pub fn sample(environment: Environment, key: &str) -> Message {
    Message {
        delivery: Uuid::new_v4(),
        to: Uuid::new_v4(),
        address: Some("+15550100".into()),
        reply_to: None,
        sender_name: None,
        channel: "sms".into(),
        template: "message.sample".into(),
        variant: "default".into(),
        audience: Audience::Recipient,
        locale: None,
        record: RecordId(Uuid::new_v4()),
        params: kernel_api::Json::Object(Default::default()),
        text: None,
        idempotency_key: key.into(),
        environment,
    }
}

fn code(e: &PortError) -> String {
    e.reason().code
}

/// Every rule the adapter breaks (empty: it conforms).
pub async fn check(adapter: &dyn Channels) -> Vec<String> {
    check_to(adapter, "sms", "+15550100").await
}

/// [`check`] with a channel and an address the adapter takes: one it refuses skips the rules of an accepted message.
pub async fn check_to(adapter: &dyn Channels, channel: &str, address: &str) -> Vec<String> {
    let sample = |environment, key: &str| Message {
        channel: channel.into(),
        address: Some(address.into()),
        ..sample(environment, key)
    };
    let mut out = vec![];
    let ctx = RequestCtx::system(TenantId(Uuid::new_v4()), kernel_api::Cause::Flow);
    let mode = adapter.mode();
    for _ in 0..3 {
        if adapter.mode() != mode {
            out.push("mode changes between calls".into());
            break;
        }
    }

    let format = adapter.format();
    if adapter.format() != format {
        out.push("format changes between calls".into());
    }
    // User values in placeholders are escaped for the channel; the template text is kept.
    let hostile = serde_like_params();
    let text = adapter.render("Hello {name}, see you", &hostile);
    if !text.starts_with("Hello ") || !text.ends_with(", see you") {
        out.push(format!("render must keep the template text, got {text:?}"));
    }
    if text.chars().any(|c| c.is_control()) {
        out.push(format!(
            "render must not let control characters (line breaks) through, got {text:?}"
        ));
    }
    if format == TextFormat::Html && (text.contains('<') || text.contains("& ")) {
        out.push(format!(
            "an HTML channel must escape user values, got {text:?}"
        ));
    }

    match adapter.send(&ctx, &sample(Environment::Production, "")).await {
        Err(PortError::Invalid(r)) if r.code == "messaging.idempotency_key_missing" => {}
        other => out.push(format!(
            "a message without idempotency key must be refused with messaging.idempotency_key_missing, got {:?}",
            other.map_err(|e| code(&e))
        )),
    }

    if mode == ChannelMode::Live {
        for env in [Environment::Test, Environment::Staging] {
            let m = sample(env, &format!("live-{}", Uuid::new_v4()));
            match adapter.send(&ctx, &m).await {
                Err(PortError::Refused(r)) if r.code == "messaging.live_outside_production" => {}
                other => out.push(format!(
                    "a live adapter must refuse a {} tenant's message, got {:?}",
                    env.as_str(),
                    other.map_err(|e| code(&e))
                )),
            }
        }
    }

    // The same key twice is one delivery with one receipt; another key is another delivery.
    let key = format!("k-{}", Uuid::new_v4());
    let m = sample(Environment::Production, &key);
    let first = adapter.send(&ctx, &m).await;
    let again = adapter.send(&ctx, &m).await;
    match (&first, &again) {
        (Ok(a), Ok(b)) if a == b => {}
        (Ok(a), Ok(b)) => out.push(format!(
            "the same idempotency key gave two receipts: {} and {}",
            a.provider_ref, b.provider_ref
        )),
        (Ok(_), Err(e)) => out.push(format!(
            "a repeated idempotency key must be accepted again, got {}",
            code(e)
        )),
        (Err(_), _) => {}
    }
    if let Ok(a) = &first {
        let other = sample(Environment::Production, &format!("k-{}", Uuid::new_v4()));
        if let Ok(b) = adapter.send(&ctx, &other).await
            && a == &b
        {
            out.push("two idempotency keys gave the same receipt".into());
        }
    }
    // Lookup tells an accepted key from one the adapter never got (or says it cannot know).
    if let Ok(a) = &first {
        match adapter.lookup(&ctx, &key).await {
            Ok(Some(r)) if &r == a => {}
            Err(PortError::Unavailable(r)) if r.code == RESULT_UNKNOWN => {}
            other => out.push(format!(
                "lookup of an accepted key must give its receipt (or result unknown), got {other:?}"
            )),
        }
    }
    match adapter
        .lookup(&ctx, &format!("never-{}", Uuid::new_v4()))
        .await
    {
        Ok(None) => {}
        Err(PortError::Unavailable(r)) if r.code == RESULT_UNKNOWN => {}
        other => out.push(format!(
            "lookup of a key never sent must be None (or result unknown), got {other:?}"
        )),
    }
    // Errors say whether to retry: Unavailable (later) or Refused / Invalid (never); never an untyped failure.
    if let Err(e) = &first
        && !matches!(
            e,
            PortError::Unavailable(_) | PortError::Refused(_) | PortError::Invalid(_)
        )
    {
        out.push(format!(
            "errors must be Unavailable, Refused or Invalid, got {e:?}"
        ));
    }
    out
}

fn serde_like_params() -> kernel_api::Json {
    let mut m = kernel_api::Json::Object(Default::default());
    m["name"] = "<script>x</script> & co\nSTOP".into();
    m
}
