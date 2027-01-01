//! Email through HubSpot's transactional single send (c-email-hubspot). The gate of `adapter_channels::email` decides
//! whether a message may leave. Tested on a local fake server only: written from HubSpot's public documentation, never
//! run against it. No contact is synced here: that is `adapter-crm-hubspot`.
//!
//! HubSpot writes an email from a template made in the agency's account, so the agency names one for each message
//! (`email.provider_templates`). The pack's words stay the message: the template shows them as `custom.subject` and
//! `custom.body`, the second as HTML. In the text of a page neither can be markup.
//!
//! An email is taken first and sent later: an accepted one can still fail at HubSpot, as with every other provider.
//! HubSpot sends at most one email for a `sendId`, but cannot be asked for one: a lost answer stays unknown.
use adapter_channels::email::{Email, Failure, KIND, Line, Reply, SENDER, Service};
use adapter_channels::http::{self, Client, StatusCode, Url};
use kernel_api::connections::{
    ProviderDecl, SettingDecl, SettingType, TemplateNames, template_number,
};
use kernel_api::{ConfigKey, Json};
use serde::Deserialize;
use serde_json::json;

pub const ID: &str = "hubspot-email";
/// Not the token of the CRM: one that may only send emails.
pub const TOKEN: ConfigKey = ConfigKey("email.hubspot_token");
/// The admin's yes to what HubSpot does beside sending (`connection.confirm.<name>`): it follows opens and clicks, and
/// adds every recipient to the agency's contacts. Without it the server does not switch HubSpot on (ADR 037).
pub const FOLLOWS: &str = "hubspot_follows";
/// HubSpot's templates are numbered.
const TEMPLATES: TemplateNames = TemplateNames {
    key: "email.provider_templates",
    numbered: true,
};
const HOST: &str = "api.hubapi.com";
const PATH: &str = "/marketing/v3/transactional/single-email/send";

pub const DECLARATION: ProviderDecl = ProviderDecl {
    kind: KIND,
    id: ID,
    settings: &[
        SENDER[0],
        SENDER[1],
        SettingDecl {
            name: FOLLOWS,
            ty: SettingType::Confirmed,
            required: true,
            routes_credential: false,
            retest: false,
        },
    ],
    secrets: &[TOKEN.0],
    hosts: &[HOST],
    templates: Some(TEMPLATES),
};

#[derive(Clone)]
pub struct HubSpot {
    url: Url,
    http: Client,
}

impl HubSpot {
    pub fn new() -> Result<Self, String> {
        Self::with_base(&format!("https://{HOST}"))
    }

    /// A fake HubSpot on this machine, for tests. Any other address would get the token.
    pub fn on_loopback(port: u16) -> Result<Self, String> {
        Self::with_base(&format!("http://127.0.0.1:{port}"))
    }

    fn with_base(base: &str) -> Result<Self, String> {
        let http = http::client()?;
        let url = Url::parse(&format!("{base}{PATH}"));
        let url = url.map_err(|e| format!("email: address: {e}"))?;
        Ok(Self { url, http })
    }

    async fn post(&self, line: Line<'_>, mail: &Email) -> Result<String, Failure> {
        let template = mail.template.as_deref().and_then(template_number);
        let body = request(mail, template.ok_or(Failure::NoTemplate)?);
        let request = self
            .http
            .post(self.url.clone())
            .bearer_auth(line.key.expose())
            .header("content-type", "application/json")
            .body(body.to_string());
        let answer = http::send(request).await?;
        let said: Option<Said> = serde_json::from_slice(&answer.body).ok();
        if !answer.status.is_success() {
            let says_why = said.is_some_and(|s| s.category.is_some());
            return Err(refusal(answer.status, says_why));
        }
        let said = said.ok_or(Failure::NoAnswer)?;
        if let Some(f) = said.send_result.as_deref().and_then(not_sent) {
            return Err(f);
        }
        if matches!(said.status, None | Some(Status::Other)) {
            return Err(Failure::NoAnswer);
        }
        // An acceptance without its reference is a lost answer.
        let id = said.status_id.filter(|v| is_ref(v));
        id.ok_or(Failure::NoAnswer)
    }
}

fn request(mail: &Email, template: u64) -> Json {
    // It is a mail's subject line, where an escape would be read as it is; a template may show it in its page too. So
    // the two characters that start and end a tag are left out instead. Quotes stay, French needs them: a template must
    // not put the subject inside an attribute.
    let subject: String = mail
        .subject
        .chars()
        .filter(|c| !"<>".contains(*c))
        .collect();
    // Characters that would end the name, or start a second address, are left out.
    let name: String = mail
        .from_name
        .chars()
        .filter(|c| !"\"<>\\,;:@()[]".contains(*c))
        .collect();
    let from = match name.trim() {
        "" => mail.from.expose().to_string(),
        name => format!("{name} <{}>", mail.from.expose()),
    };
    let mut body = json!({
        "emailId": template,
        "message": {
            "to": mail.to.expose(),
            "from": from,
            "sendId": mail.key,
        },
        "customProperties": { "subject": subject, "body": mail.paragraphs() },
    });
    if let Some(a) = &mail.reply_to {
        body["message"]["replyTo"] = json!([a.expose()]);
    }
    body
}

/// A reference as HubSpot makes them: it is stored, so nothing else is taken for one.
fn is_ref(v: &str) -> bool {
    let fits = |b: u8| b.is_ascii_alphanumeric() || b"-_.".contains(&b);
    (8..=100).contains(&v.len()) && v.bytes().all(fits)
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Said {
    status_id: Option<String>,
    status: Option<Status>,
    /// What a refusal is about. Its presence tells HubSpot's own words from a proxy's page; it is never kept.
    category: Option<String>,
    /// Absent while the email waits to be sent.
    send_result: Option<String>,
}

/// How far HubSpot is with an email it took.
#[derive(Deserialize)]
#[serde(rename_all = "UPPERCASE")]
enum Status {
    Pending,
    Processing,
    Complete,
    /// Cancelled, or a word nobody knows here: it is not taken for sent.
    #[serde(other)]
    Other,
}

fn refusal(status: StatusCode, says_why: bool) -> Failure {
    if let Some(f) = http::unread(status) {
        return f;
    }
    match status {
        StatusCode::UNAUTHORIZED | StatusCode::FORBIDDEN => Failure::KeyRefused,
        // It does not say what for: cut, too long, or not HubSpot's own words. Nothing left, so it waits.
        _ if !says_why => Failure::Busy,
        _ => Failure::MessageRefused,
    }
}

/// What HubSpot says of an email it did not send; `None` when it was sent, or will be.
fn not_sent(said: &str) -> Option<Failure> {
    Some(match said {
        "SENT" | "QUEUED" => return None,
        "THROTTLED" | "PORTAL_OVER_LIMIT" => Failure::Busy,
        "PORTAL_SUSPENDED" | "PORTAL_EXPIRED" | "EMAIL_DISABLED" => Failure::KeyRefused,
        "INVALID_FROM_ADDRESS" | "UNCONFIGURED_SENDING_DOMAIN" => Failure::SenderRefused,
        "INVALID_TO_ADDRESS"
        | "BLOCKED_DOMAIN"
        | "BLOCKED_ADDRESS"
        | "PREVIOUSLY_BOUNCED"
        | "PREVIOUSLY_UNSUBSCRIBED_MESSAGE"
        | "PREVIOUSLY_UNSUBSCRIBED_PORTAL"
        | "PREVIOUS_SPAM" => Failure::AddressRefused,
        "VALIDATION_FAILED" | "MISSING_CONTENT" | "MISSING_TEMPLATE_PROPERTIES" => {
            Failure::MessageRefused
        }
        // It had this `sendId` already (`IDEMPOTENT_IGNORE`, `IDEMPOTENT_FAIL`), so the first one may have left; or a
        // result nobody knows here, which does not say that the message is at fault.
        _ => Failure::NoAnswer,
    })
}

impl Service<Email> for HubSpot {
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
