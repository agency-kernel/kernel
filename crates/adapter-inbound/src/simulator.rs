//! A stand-in provider: signs like the common webhook schemes (HMAC-SHA256 over the time and the raw body), so every
//! wall of the entry is tested and shown without an outside account. Header `x-signature: t=<unix seconds>,v1=<hex>`,
//! signed text `<t>.<body>`, body `{ "id", "kind", "data" }`.
use kernel_api::inbound::InboundMessage;
use kernel_api::secrets::SecretValue;
use kernel_api::{ConfigKey, DateTime, Utc};
use ring::hmac;
use serde::Deserialize;

use crate::{InboundRequest, InboundVerifier, NotGenuine, Refused};

pub const PROVIDER: &str = "simulator";
const SECRET_KEY: ConfigKey = ConfigKey("inbound.simulator_secret");
pub const SECRET: &str = SECRET_KEY.0;
pub const HEADER: &str = "x-signature";

pub struct Simulator;

#[derive(Deserialize)]
struct Body {
    id: String,
    kind: String,
    #[serde(default)]
    data: serde_json::Value,
}

fn key(secret: &str) -> hmac::Key {
    hmac::Key::new(hmac::HMAC_SHA256, secret.as_bytes())
}

fn signed_text(at: i64, body: &[u8]) -> Vec<u8> {
    [format!("{at}.").as_bytes(), body].concat()
}

/// The header value the simulated provider sends with `body`.
pub fn sign(secret: &str, at: DateTime<Utc>, body: &[u8]) -> String {
    let t = at.timestamp();
    let tag = hmac::sign(&key(secret), &signed_text(t, body));
    let hex: String = tag.as_ref().iter().map(|b| format!("{b:02x}")).collect();
    format!("t={t},v1={hex}")
}

fn unhex(s: &str) -> Option<Vec<u8>> {
    if !s.is_ascii() || !s.len().is_multiple_of(2) {
        return None;
    }
    (0..s.len())
        .step_by(2)
        .map(|i| u8::from_str_radix(&s[i..i + 2], 16).ok())
        .collect()
}

fn parts(header: &str) -> Option<(i64, Vec<u8>)> {
    let (t, v1) = header.strip_prefix("t=")?.split_once(",v1=")?;
    Some((t.parse().ok()?, unhex(v1)?))
}

impl InboundVerifier for Simulator {
    fn provider(&self) -> &'static str {
        PROVIDER
    }

    fn secret_name(&self) -> &'static str {
        SECRET
    }

    fn verify(
        &self,
        secret: &SecretValue,
        request: &InboundRequest<'_>,
    ) -> Result<InboundMessage, Refused> {
        let unsigned = || Refused::NotGenuine(NotGenuine::Unsigned);
        let (t, tag) = request
            .header(HEADER)
            .and_then(parts)
            .ok_or_else(unsigned)?;
        let signed_at = DateTime::from_timestamp(t, 0).ok_or_else(unsigned)?;
        hmac::verify(&key(secret.expose()), &signed_text(t, request.body), &tag)
            .map_err(|_| Refused::NotGenuine(NotGenuine::BadSignature))?;
        let b: Body = serde_json::from_slice(request.body).map_err(|_| Refused::Malformed)?;
        Ok(InboundMessage {
            id: b.id,
            kind: b.kind,
            signed_at,
            data: b.data,
        })
    }
}
