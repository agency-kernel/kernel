//! SMS through Twilio (c-sms-twilio part 2): one request for each message, and what each answer means. The gate of
//! `adapter_channels::sms` decides whether a message may leave. Tested on a local fake server only: written from what
//! is known of Twilio's API, never run against it.
//!
//! Twilio takes no key that makes a repeated request one message, and cannot be asked for a message by our key. So a
//! lost answer stays unknown here ([`Failure::CannotTell`]): the message is not sent again, and only a delivery receipt
//! can settle it.
use adapter_channels::http::{self, Client, StatusCode, Url};
use adapter_channels::sms::{Failure, KIND, Line, Reply, Service, Sms};
use kernel_api::connections::{ProviderDecl, SettingDecl, SettingType};
use kernel_api::{ConfigKey, Json};

pub const ID: &str = "twilio";
/// The account's auth token.
pub const TOKEN: ConfigKey = ConfigKey("sms.twilio_token");
/// The account's public id (`AC...`).
pub const ACCOUNT: &str = "account_sid";
/// Who the SMS is from: a number, a name of letters and digits, or a messaging service (`MG...`).
pub const SENDER: &str = "sender";
const HOST: &str = "api.twilio.com";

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
    templates: None,
};

#[derive(Clone)]
pub struct Twilio {
    base: Url,
    http: Client,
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
        let http = http::client()?;
        let base = Url::parse(base).map_err(|e| format!("SMS: address: {e}"))?;
        Ok(Self { base, http })
    }

    async fn post(&self, line: Line<'_>, sms: &Sms) -> Result<String, Failure> {
        let (account, sender) = (line.text(ACCOUNT), line.text(SENDER));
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
        let request = self
            .http
            .post(url)
            .basic_auth(account, Some(line.key.expose()))
            .header("content-type", "application/x-www-form-urlencoded")
            .body(form.query().unwrap_or_default().to_string());
        let answer = http::send(request).await?;
        // Two fields are read of an answer; its words are never kept.
        let said: Json = serde_json::from_slice(&answer.body).unwrap_or_default();
        if answer.status.is_success() {
            // An acceptance without its reference is a lost answer.
            return match said["sid"].as_str() {
                Some(sid) if is_sid(sid, "SM") || is_sid(sid, "MM") => Ok(sid.into()),
                _ => Err(Failure::NoAnswer),
            };
        }
        Err(refusal(answer.status, said["code"].as_i64()))
    }
}

/// `AC`, `MG`, `SM`..., then 32 hexadecimal digits.
fn is_sid(v: &str, kind: &str) -> bool {
    v.strip_prefix(kind)
        .is_some_and(|r| r.len() == 32 && r.bytes().all(|b| b.is_ascii_hexdigit()))
}

/// What a refusal means: whether anything may have left by its status, then Twilio's own error code.
fn refusal(status: StatusCode, code: Option<i64>) -> Failure {
    // Whatever the code says with it.
    if let Some(f) = http::unread(status) {
        return f;
    }
    match code {
        // Not a number, no country allowed for it, unsubscribed, no way to it, not a mobile.
        Some(21211 | 21214 | 21217 | 21408 | 21610 | 21612 | 21614) => Failure::AddressRefused,
        // The sender: not a number, not the account's, not one that may send.
        Some(21212 | 21603 | 21606 | 21659 | 21660 | 21701..=21705) => Failure::SenderRefused,
        Some(20003 | 20005) => Failure::KeyRefused,
        // Too many requests, or the sender's queue is full: it passes.
        Some(20429 | 21611) => Failure::Busy,
        _ => match status {
            // The address names nothing but the account, so "not found" is an account that is not there.
            StatusCode::UNAUTHORIZED | StatusCode::FORBIDDEN | StatusCode::NOT_FOUND => {
                Failure::KeyRefused
            }
            // It does not say what for: cut, too long, or not Twilio's own words (a proxy). Nothing left, so it waits.
            _ if code.is_none() => Failure::Busy,
            _ => Failure::MessageRefused,
        },
    }
}

impl Service<Sms> for Twilio {
    fn declaration(&self) -> ProviderDecl {
        DECLARATION
    }

    fn send<'a>(&'a self, line: Line<'a>, sms: &'a Sms) -> Reply<'a, String> {
        Box::pin(self.post(line, sms))
    }

    fn find<'a>(&'a self, _: Line<'a>, _: &'a str) -> Reply<'a, Option<String>> {
        Box::pin(async { Err(Failure::CannotTell) })
    }
}

#[cfg(test)]
mod tests;
