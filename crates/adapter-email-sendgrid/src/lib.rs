//! Email through SendGrid (c-email-sendgrid): one request for each message, and what each answer means. The gate of
//! `adapter_channels::email` decides whether a message may leave. Tested on a local fake server only: written from what
//! is known of SendGrid's API, never run against it.
//!
//! SendGrid takes no key that makes a repeated request one message, and cannot be asked for a message by our key. So a
//! lost answer stays unknown here ([`Failure::CannotTell`]): the message is not sent again.
//!
//! **It follows nobody.** SendGrid can count who opens a message and rewrite its links to see who clicks; both are
//! switched off in every request, whatever the account says: the reader may be a minor or their parent.
use adapter_channels::email::{
    Address, Email, Failure, KIND, Line, Reply, SENDER, Service, logo_id,
};
use adapter_channels::http::{self, Client, StatusCode, Url};
use base64::Engine;
use base64::engine::general_purpose::STANDARD;
use kernel_api::connections::{ProviderDecl, SettingDecl, SettingType, SettingValue};
use kernel_api::{ConfigKey, Json};
use serde::Deserialize;
use serde_json::json;

pub const ID: &str = "sendgrid";
pub const KEY: ConfigKey = ConfigKey("email.sendgrid_key");
/// Whether the agency's account is one of SendGrid's European region. An account of one region does not exist in the
/// other. A yes or a no, so the console refuses anything else when it is written.
pub const EU: &str = "eu_account";
const EU_HOST: &str = "api.eu.sendgrid.com";
const GLOBAL_HOST: &str = "api.sendgrid.com";
pub const DECLARATION: ProviderDecl = ProviderDecl {
    kind: KIND,
    id: ID,
    settings: &[
        SettingDecl {
            name: EU,
            ty: SettingType::Bool,
            required: true,
            // The key goes there.
            routes_credential: true,
            retest: true,
        },
        SENDER[0],
        SENDER[1],
    ],
    secrets: &[KEY.0],
    hosts: &[EU_HOST, GLOBAL_HOST],
    templates: None,
};

#[derive(Clone)]
pub struct SendGrid {
    /// A fake SendGrid on this machine, for tests.
    fake: Option<u16>,
    http: Client,
}

impl SendGrid {
    pub fn new() -> Result<Self, String> {
        Self::with(None)
    }

    /// Sends to a fake on this machine instead, `/<host>` before the path. Any other address would get the key.
    pub fn on_loopback(port: u16) -> Result<Self, String> {
        Self::with(Some(port))
    }

    fn with(fake: Option<u16>) -> Result<Self, String> {
        let http = http::client()?;
        Ok(Self { fake, http })
    }

    fn address(&self, eu: bool) -> Option<Url> {
        let host = if eu { EU_HOST } else { GLOBAL_HOST };
        let base = match self.fake {
            Some(port) => format!("http://127.0.0.1:{port}/{host}"),
            None => format!("https://{host}"),
        };
        Url::parse(&format!("{base}/v3/mail/send")).ok()
    }

    async fn post(&self, line: Line<'_>, mail: &Email) -> Result<String, Failure> {
        // Without the answer the key goes nowhere.
        let Some(SettingValue::Bool(eu)) = line.settings.get(EU) else {
            return Err(Failure::KeyRefused);
        };
        let url = self.address(*eu).ok_or(Failure::KeyRefused)?;
        let request = self
            .http
            .post(url)
            .bearer_auth(line.key.expose())
            .header("content-type", "application/json")
            .body(request(mail).to_string());
        let answer = http::send(request).await?;
        if answer.status.is_success() {
            let id = answer.headers.get("x-message-id");
            let id = id.and_then(|v| v.to_str().ok()).filter(|v| is_ref(v));
            // An acceptance without its reference is a lost answer.
            return id.map(String::from).ok_or(Failure::NoAnswer);
        }
        let said: Said = serde_json::from_slice(&answer.body).unwrap_or_default();
        Err(refusal(answer.status, &said))
    }
}

fn request(mail: &Email) -> Json {
    let one = |a: &Address| json!({ "email": a.expose() });
    let mut body = json!({
        "personalizations": [{ "to": [one(&mail.to)] }],
        "from": { "email": mail.from.expose(), "name": mail.from_name },
        "subject": mail.subject,
        // In this order: the plain text comes first.
        "content": [
            { "type": "text/plain", "value": mail.text },
            { "type": "text/html", "value": mail.html },
        ],
        "tracking_settings": {
            "click_tracking": { "enable": false, "enable_text": false },
            "open_tracking": { "enable": false },
            "subscription_tracking": { "enable": false },
            "ganalytics": { "enable": false },
        },
    });
    if let Some(a) = &mail.reply_to {
        body["reply_to"] = one(a);
    }
    // The picture the HTML shows by this name: part of the message, not a file beside it.
    if let Some(logo) = &mail.logo {
        body["attachments"] = json!([{
            "content": STANDARD.encode(&logo.bytes),
            "type": logo.mime,
            "filename": logo.mime.replace('/', "."),
            "disposition": "inline",
            "content_id": logo_id(&mail.from),
        }]);
    }
    body
}

/// A reference as SendGrid makes them: it is stored, so nothing else is taken for one.
fn is_ref(v: &str) -> bool {
    let fits = |b: u8| b.is_ascii_alphanumeric() || b"-_.".contains(&b);
    (8..=100).contains(&v.len()) && v.bytes().all(fits)
}

/// The one thing read of a refusal: which field it is about. Its words are never kept.
#[derive(Default, Deserialize)]
#[serde(default)]
struct Said {
    errors: Vec<About>,
}

#[derive(Default, Deserialize)]
#[serde(default)]
struct About {
    field: Option<String>,
}

fn refusal(status: StatusCode, said: &Said) -> Failure {
    let about = |field: &str| {
        let of = |f: &str| f == field || f.starts_with(&format!("{field}."));
        said.errors
            .iter()
            .any(|e| e.field.as_deref().is_some_and(of))
    };
    if let Some(f) = http::unread(status) {
        return f;
    }
    match status {
        StatusCode::UNAUTHORIZED => Failure::KeyRefused,
        // An address or a domain the account has not proven, or a key that may not send.
        StatusCode::FORBIDDEN if about("from") => Failure::SenderRefused,
        StatusCode::FORBIDDEN => Failure::KeyRefused,
        StatusCode::BAD_REQUEST if about("from") => Failure::SenderRefused,
        StatusCode::BAD_REQUEST if about("personalizations") => Failure::AddressRefused,
        // The address of the service itself is wrong: no message is at fault.
        StatusCode::NOT_FOUND => Failure::KeyRefused,
        // It does not say what for: cut, too long, no field named, or not SendGrid's own words (a proxy). Nothing left,
        // so it waits.
        _ if said.errors.iter().all(|e| e.field.is_none()) => Failure::Busy,
        _ => Failure::MessageRefused,
    }
}

impl Service<Email> for SendGrid {
    fn declaration(&self) -> ProviderDecl {
        DECLARATION
    }

    fn send<'a>(&'a self, line: Line<'a>, mail: &'a Email) -> Reply<'a, String> {
        Box::pin(self.post(line, mail))
    }

    fn find<'a>(&'a self, _: Line<'a>, _: &'a str) -> Reply<'a, Option<String>> {
        Box::pin(async { Err(Failure::CannotTell) })
    }
}

#[cfg(test)]
mod tests;
