//! Email through an outside provider (c-email-smtp): [`EmailGate`] is the channel's adapter and the only way to a
//! provider. A message leaves only over the tenant's own `email` connection, from the sender that connection names,
//! and never outside production. A provider is one [`Service`] of [`Email`]. Nothing here logs an address or a text.
//!
//! The HTML part is made of the finished text, so a value of a record can never be markup.
mod address;
pub mod simulator;

use kernel_api::connections::{Connections, SettingDecl, SettingType};
use kernel_api::messaging::{
    ChannelMode, Channels, LookupFuture, Message, SendFuture, TextFormat, render,
};
use kernel_api::secrets::Secrets;
use kernel_api::{Json, PortError, RequestCtx, Settings};

pub use crate::provider::{Failure, Line, Reply, Service};
pub use address::Address;

use crate::provider::{Codes, Link};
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
}

pub struct EmailGate<P> {
    link: Link<P, Email>,
    texts: Box<dyn Texts>,
}

/// On one line: a line break would end the header it stands in.
fn one_line(text: &str) -> String {
    let words = text.split(|c: char| c.is_whitespace() || c.is_control());
    let words: Vec<&str> = words.filter(|w| !w.is_empty()).collect();
    words.join(" ")
}

/// `text` as HTML: a blank line starts a paragraph, and every character shows as itself.
fn html(text: &str) -> String {
    let line = |l: &str| {
        let mut one = Json::Object(Default::default());
        one["l"] = l.into();
        render("{l}", &one, TextFormat::Html)
    };
    let mut out = String::from("<!doctype html><html><body>");
    for p in text.split("\n\n").filter(|p| !p.trim().is_empty()) {
        let lines: Vec<String> = p.trim().lines().map(line).collect();
        out.push_str(&format!("<p>{}</p>", lines.join("<br>")));
    }
    out.push_str("</body></html>");
    out
}

impl<P: Connections + Secrets + Settings> EmailGate<P> {
    pub fn new(ports: P, texts: Box<dyn Texts>, services: Vec<Box<dyn Service<Email>>>) -> Self {
        let link = Link {
            ports,
            kind: KIND,
            codes: CODES,
            services,
        };
        Self { link, texts }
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
            self.link
                .send(ctx, |line| {
                    let from_name = one_line(line.text(SENDER_NAME));
                    let from = Address::parse(line.text(SENDER_ADDRESS));
                    let from = from.ok_or(Failure::SenderRefused)?;
                    values["sender"] = from_name.clone().into();
                    let subject = self.render(&template.subject, &values);
                    Ok(Email {
                        key: msg.idempotency_key.clone(),
                        from_name,
                        from,
                        to,
                        reply_to,
                        subject: one_line(&subject),
                        html: html(&text),
                        text,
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
