//! SMS through Twilio (c-sms-twilio part 2): one request for each message, and what each answer means. The gate of
//! `adapter_channels::sms` decides whether a message may leave. Tested on a local fake server only: written from what
//! is known of Twilio's API, never run against it.
//!
//! Twilio takes no key that makes a repeated request one message, and cannot be asked for a message by our key. So a
//! lost answer stays unknown here ([`Failure::CannotTell`]): the message is not sent again, and only a delivery receipt
//! can settle it.
use std::time::Duration;

use adapter_channels::sms::{Failure, KIND, Line, Reply, Service, Sms};
use kernel_api::ConfigKey;
use kernel_api::connections::{ProviderDecl, SettingDecl, SettingType, SettingValue};
use reqwest::{StatusCode, Url};
use serde::Deserialize;

pub const ID: &str = "twilio";
/// The account's auth token.
pub const TOKEN: ConfigKey = ConfigKey("sms.twilio_token");
/// The account's public id (`AC...`).
pub const ACCOUNT: &str = "account_sid";
/// Who the SMS is from: a number, a name of letters and digits, or a messaging service (`MG...`).
pub const SENDER: &str = "sender";
const HOST: &str = "api.twilio.com";
const TIMEOUT: Duration = Duration::from_secs(10);

const fn setting(name: &'static str, routes_credential: bool) -> SettingDecl {
    SettingDecl {
        name,
        ty: SettingType::Text,
        required: true,
        routes_credential,
        retest: true,
    }
}

pub const DECLARATION: ProviderDecl = ProviderDecl {
    kind: KIND,
    id: ID,
    // Another account needs its own token.
    settings: &[setting(ACCOUNT, true), setting(SENDER, false)],
    secrets: &[TOKEN.0],
    hosts: &[HOST],
};

pub struct Twilio {
    base: Url,
    http: reqwest::Client,
}

impl Twilio {
    pub fn new() -> Result<Self, String> {
        Self::with_base(&format!("https://{HOST}"))
    }

    /// A fake Twilio on this machine, for tests. Any other address is refused: it would get the account's token.
    pub fn on_loopback(port: u16) -> Result<Self, String> {
        Self::with_base(&format!("http://127.0.0.1:{port}"))
    }

    fn with_base(base: &str) -> Result<Self, String> {
        let http = reqwest::Client::builder()
            .redirect(reqwest::redirect::Policy::none())
            .timeout(TIMEOUT)
            .build()
            .map_err(|e| format!("SMS: HTTP client: {e}"))?;
        let base = Url::parse(base).map_err(|e| format!("SMS: address: {e}"))?;
        Ok(Self { base, http })
    }

    async fn post(&self, line: Line<'_>, sms: &Sms<'_>) -> Result<String, Failure> {
        let text = |name: &str| match line.settings.get(name) {
            Some(SettingValue::Text(v)) => v.trim(),
            _ => "",
        };
        let (account, sender) = (text(ACCOUNT), text(SENDER));
        // It becomes a part of the address, and names whose token this is.
        if !is_sid(account, "AC") {
            return Err(Failure::KeyRefused);
        }
        let from = if is_sid(sender, "MG") {
            "MessagingServiceSid"
        } else {
            "From"
        };
        let mut url = self.base.clone();
        url.set_path(&format!("/2010-04-01/Accounts/{account}/Messages.json"));
        // Encoded as a form's fields are.
        let mut form = Url::parse("form:").map_err(|_| Failure::NotReached)?;
        form.query_pairs_mut()
            .append_pair("To", sms.to.expose())
            .append_pair(from, sender)
            .append_pair("Body", &sms.text);
        let sent = self
            .http
            .post(url)
            .basic_auth(account, Some(line.key.expose()))
            .header("content-type", "application/x-www-form-urlencoded")
            .body(form.query().unwrap_or_default().to_string())
            .send()
            .await;
        let answer = match sent {
            Ok(a) => a,
            Err(e) if e.is_connect() => return Err(Failure::NotReached),
            Err(_) => return Err(Failure::NoAnswer),
        };
        let status = answer.status();
        // A refusal is a refusal, readable or not; an acceptance without its reference is a lost answer.
        let body = answer.bytes().await.unwrap_or_default();
        let said: Said = serde_json::from_slice(&body).unwrap_or_default();
        if status.is_success() {
            return match said.sid {
                Some(sid) if is_sid(&sid, "SM") || is_sid(&sid, "MM") => Ok(sid),
                _ => Err(Failure::NoAnswer),
            };
        }
        Err(refusal(status, said.code))
    }
}

/// `AC`, `MG`, `SM`..., then 32 hexadecimal digits.
fn is_sid(v: &str, kind: &str) -> bool {
    v.strip_prefix(kind)
        .is_some_and(|r| r.len() == 32 && r.bytes().all(|b| b.is_ascii_hexdigit()))
}

/// The two fields read of an answer; its words are never kept.
#[derive(Default, Deserialize)]
#[serde(default)]
struct Said {
    sid: Option<String>,
    code: Option<i64>,
}

/// What a refusal means, by Twilio's error code first.
fn refusal(status: StatusCode, code: Option<i64>) -> Failure {
    match code {
        // Not a number, no country allowed for it, unsubscribed, no way to it, not a mobile.
        Some(21211 | 21214 | 21217 | 21408 | 21610 | 21612 | 21614) => Failure::NumberRefused,
        // The sender: not a number, not the account's, not one that may send.
        Some(21212 | 21603 | 21606 | 21659 | 21660 | 21701..=21705) => Failure::SenderRefused,
        Some(20003 | 20005) => Failure::KeyRefused,
        Some(20429) => Failure::Busy,
        _ => match status {
            StatusCode::UNAUTHORIZED | StatusCode::FORBIDDEN => Failure::KeyRefused,
            StatusCode::TOO_MANY_REQUESTS => Failure::Busy,
            s if s.is_client_error() => Failure::MessageRefused,
            // A server error, or a redirect: nobody knows how far the message got.
            _ => Failure::NoAnswer,
        },
    }
}

impl Service for Twilio {
    fn declaration(&self) -> ProviderDecl {
        DECLARATION
    }

    fn send<'a>(&'a self, line: Line<'a>, sms: &'a Sms<'a>) -> Reply<'a, String> {
        Box::pin(self.post(line, sms))
    }

    fn find<'a>(&'a self, _: Line<'a>, _: &'a str) -> Reply<'a, Option<String>> {
        Box::pin(async { Err(Failure::CannotTell) })
    }
}
