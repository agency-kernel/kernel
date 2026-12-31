//! Email through an outside provider (c-email-smtp): [`EmailGate`] is the channel's adapter and the only way to a
//! provider. A message leaves only over the tenant's own `email` connection, from the sender that connection names,
//! and never outside production. A provider is one [`Service`] of [`Email`]. Nothing here logs an address or a text.
//!
//! The HTML part is made of the finished text, so a value of a record can never be markup. Around it stands the agency's
//! own look ([`Looks`]).
mod address;
mod look;
pub mod simulator;

use kernel_api::connections::{Connections, SettingDecl, SettingType, Trial};
use kernel_api::messaging::{ChannelMode, Channels, LookupFuture, Message, SendFuture, TextFormat};
use kernel_api::secrets::Secrets;
use kernel_api::{ConfigKey, PortError, PortResult, RequestCtx, Settings};

pub use crate::provider::{Failure, Line, Reply, Service};
pub use address::Address;
pub use look::{Logo, Look, LookFuture, Looks};

use crate::provider::{Codes, Link};
use crate::trial::{NotTried, RECIPIENTS, Tried, list};
use crate::wording::Texts;
use crate::{key_present, live_only};

/// The connection kind (`packs/core/connections.yaml`).
pub const KIND: &str = "email";
/// The settings every email provider declares: who the agency's messages are from.
pub const SENDER_NAME: &str = "sender_name";
pub const SENDER_ADDRESS: &str = "sender_address";
pub const SENDER: [SettingDecl; 2] = [sender(SENDER_NAME), sender(SENDER_ADDRESS)];

const fn sender(name: &'static str) -> SettingDecl {
    SettingDecl {
        name,
        ty: SettingType::Text,
        required: true,
        routes_credential: false,
        retest: true,
    }
}

const CODES: Codes = Codes {
    not_connected: "email.not_connected",
    changed: "email.connection_changed",
    refused: "email.refused",
    message_refused: "email.message_refused",
    no_template: "email.no_template",
    sender_refused: "email.sender_refused",
    unavailable: "email.unavailable",
};

/// One message. No `Debug`: the text may say something about a person.
pub struct Email {
    /// The same for every try of one message.
    pub key: String,
    pub from_name: String,
    pub from: Address,
    pub to: Address,
    /// Where an answer goes, when not to the sender.
    pub reply_to: Option<Address>,
    /// One line.
    pub subject: String,
    pub text: String,
    pub html: String,
    /// The provider's own template the agency named for this message, for a provider that writes messages from them.
    pub template: Option<String>,
    /// The picture the HTML part shows (`cid:` [`logo_id`]), sent with the message: a reader's mailbox fetches nothing.
    pub logo: Option<Logo>,
}

/// The logo's name inside a message from this address.
pub fn logo_id(from: &Address) -> String {
    let host = from.expose().split_once('@').map_or("", |(_, h)| h);
    format!("logo@{host}")
}

impl Email {
    /// The text as HTML paragraphs, to stand inside a provider's own page: a value in it can never be markup.
    pub fn paragraphs(&self) -> String {
        look::paragraphs(&self.text)
    }
}

/// `message=template` pairs: the provider's own template for a message of the pack.
const TEMPLATES: ConfigKey = ConfigKey("email.provider_templates");

pub struct EmailGate<P> {
    link: Link<P, Email>,
    texts: Box<dyn Texts>,
    looks: Box<dyn Looks>,
}

impl Tried for Email {
    const READS: &'static [ConfigKey] = &[RECIPIENTS, TEMPLATES];

    fn tried(trial: &Trial, line: &Line<'_>) -> Result<Self, NotTried> {
        let to = list(&trial.settings, RECIPIENTS).find_map(Address::parse);
        let from = Address::parse(line.text(SENDER_ADDRESS)).ok_or(NotTried::NoSender)?;
        // Any the agency named: each shows the text it is given.
        let named = list(&trial.settings, TEMPLATES).find_map(|p| p.split_once('='));
        let name = one_line(line.text(SENDER_NAME));
        Ok(Self {
            key: trial.key.clone(),
            to: to.ok_or(NotTried::NoRecipient)?,
            reply_to: None,
            subject: one_line(&trial.subject),
            // The connection is what is tried, not the agency's look.
            html: Look::default().html(&trial.text, &name, &from),
            text: trial.text.clone(),
            template: named.map(|(_, template)| template.to_string()),
            logo: None,
            from_name: name,
            from,
        })
    }
}

/// On one line: a line break would end the header it stands in.
fn one_line(text: &str) -> String {
    let words = text.split(|c: char| c.is_whitespace() || c.is_control());
    let words: Vec<&str> = words.filter(|w| !w.is_empty()).collect();
    words.join(" ")
}

impl<P: Connections + Secrets + Settings> EmailGate<P> {
    pub fn new(
        ports: P,
        texts: Box<dyn Texts>,
        looks: Box<dyn Looks>,
        services: Vec<Box<dyn Service<Email>>>,
    ) -> Self {
        let link = Link {
            ports,
            kind: KIND,
            codes: CODES,
            services,
        };
        Self { link, texts, looks }
    }

    async fn provider_template(
        &self,
        ctx: &RequestCtx,
        msg: &Message,
    ) -> PortResult<Option<String>> {
        let named = self.link.ports.setting(ctx, TEMPLATES).await?;
        let mut pairs = named.as_array().into_iter().flatten();
        Ok(pairs.find_map(|p| {
            let (message, template) = p.as_str()?.split_once('=')?;
            (message == msg.template).then(|| template.to_string())
        }))
    }
}

impl<P: Connections + Secrets + Settings> Channels for EmailGate<P> {
    fn mode(&self) -> ChannelMode {
        ChannelMode::Live
    }

    /// How values are put in the text; the whole text is escaped again for the HTML part.
    fn format(&self) -> TextFormat {
        TextFormat::Plain
    }

    fn send<'a>(&'a self, ctx: &'a RequestCtx, msg: &'a Message) -> SendFuture<'a> {
        Box::pin(async move {
            key_present(msg)?;
            live_only(msg)?;
            let to = msg.address.as_deref().and_then(Address::parse);
            let to = to.ok_or_else(|| PortError::invalid("email.address_invalid"))?;
            // One that is no address is left out: an answer then goes to the agency.
            let reply_to = msg.reply_to.as_deref().and_then(Address::parse);
            let template = self.texts.template(msg);
            let template = template.ok_or_else(|| PortError::invalid("email.no_text"))?;
            let mut values = template.values(&msg.params);
            // The agency's own wording comes filled in; the subject is the pack's either way.
            let text = match &msg.text {
                Some(own) => own.clone(),
                None => self.render(&template.text, &values),
            };
            let template_id = self.provider_template(ctx, msg).await?;
            let look = self.looks.look(ctx).await;
            self.link
                .send(ctx, |line| {
                    let from_name = one_line(line.text(SENDER_NAME));
                    let from = Address::parse(line.text(SENDER_ADDRESS));
                    let from = from.ok_or(Failure::SenderRefused)?;
                    values["sender"] = from_name.clone().into();
                    let subject = self.render(&template.subject, &values);
                    Ok(Email {
                        key: msg.idempotency_key.clone(),
                        to,
                        reply_to,
                        subject: one_line(&subject),
                        html: look.html(&text, &from_name, &from),
                        text: look.plain(text),
                        logo: look.logo,
                        from,
                        from_name,
                        template: template_id,
                    })
                })
                .await
        })
    }

    fn lookup<'a>(&'a self, ctx: &'a RequestCtx, key: &'a str) -> LookupFuture<'a> {
        self.link.lookup(ctx, key)
    }
}

#[cfg(test)]
mod tests;
