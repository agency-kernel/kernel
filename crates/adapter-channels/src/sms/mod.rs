//! SMS through an outside provider (c-sms-twilio): [`Gate`] is the channel's adapter and the only way to a provider.
//! A message leaves only over the tenant's own `sms` connection, to a number under a prefix the agency allows, and
//! never outside production. A provider is one [`Service`] of [`Sms`]. Nothing here logs a number or a text.
mod number;
pub mod simulator;

use kernel_api::connections::{Connections, Trial};
use kernel_api::messaging::{ChannelMode, Channels, LookupFuture, Message, SendFuture, TextFormat};
use kernel_api::secrets::Secrets;
use kernel_api::{ConfigKey, PortError, PortResult, RequestCtx, Settings};

pub use crate::provider::{Failure, Line, Reply, Service};
pub use number::Mobile;

use crate::provider::{Codes, Link};
use crate::trial::{NotTried, RECIPIENTS, Tried, list};
use crate::wording::Texts;
use crate::{key_present, live_only};

/// The connection kind (`packs/core/connections.yaml`).
pub const KIND: &str = "sms";
/// The calling code of numbers written the national way.
const COUNTRY: ConfigKey = ConfigKey("sms.country_code");
const ALLOWED: ConfigKey = ConfigKey("sms.allowed_prefixes");
const TEXT_MAX: ConfigKey = ConfigKey("sms.text_max");

const CODES: Codes = Codes {
    not_connected: "sms.not_connected",
    changed: "sms.connection_changed",
    refused: "sms.refused",
    message_refused: "sms.message_refused",
    // No SMS provider has templates.
    no_template: "sms.message_refused",
    sender_refused: "sms.sender_refused",
    unavailable: "sms.unavailable",
};

/// One message. No `Debug`: the text may say something about a person.
pub struct Sms {
    /// The same for every try of one message.
    pub key: String,
    pub to: Mobile,
    pub text: String,
}

impl Tried for Sms {
    const READS: &'static [ConfigKey] = &[RECIPIENTS, COUNTRY, ALLOWED];

    fn tried(trial: &Trial, _: &Line<'_>) -> Result<Self, NotTried> {
        let country = trial.settings.get(COUNTRY.0).and_then(|v| v.as_str());
        let allowed: Vec<String> = list(&trial.settings, ALLOWED).map(String::from).collect();
        // Under the agency's prefixes, as every other number.
        let to = list(&trial.settings, RECIPIENTS)
            .find_map(|n| Mobile::parse(n, country.unwrap_or_default(), &allowed).ok());
        Ok(Self {
            key: trial.key.clone(),
            to: to.ok_or(NotTried::NoRecipient)?,
            text: trial.text.clone(),
        })
    }
}

pub struct Gate<P> {
    link: Link<P, Sms>,
    texts: Box<dyn Texts>,
}

impl<P: Connections + Secrets + Settings> Gate<P> {
    pub fn new(ports: P, texts: Box<dyn Texts>, services: Vec<Box<dyn Service<Sms>>>) -> Self {
        let link = Link {
            ports,
            kind: KIND,
            codes: CODES,
            services,
        };
        Self { link, texts }
    }

    async fn number(&self, ctx: &RequestCtx, msg: &Message) -> PortResult<Mobile> {
        let country = self.link.ports.setting(ctx, COUNTRY).await?;
        let allowed = self.link.ports.setting(ctx, ALLOWED).await?;
        let allowed = allowed.as_array().into_iter().flatten();
        let allowed: Vec<String> = allowed
            .filter_map(|x| x.as_str().map(String::from))
            .collect();
        let typed = msg.address.as_deref().unwrap_or_default();
        Mobile::parse(typed, country.as_str().unwrap_or_default(), &allowed)
    }

    async fn text(&self, ctx: &RequestCtx, msg: &Message) -> PortResult<String> {
        // The agency's own wording comes filled in; without one, the pack's.
        let text = match &msg.text {
            Some(own) => own.clone(),
            None => {
                let template = self.texts.template(msg);
                let template = template.ok_or_else(|| PortError::invalid("sms.no_text"))?;
                self.render(&template.text, &template.values(&msg.params))
            }
        };
        let max = kernel_api::settings::int(&self.link.ports, ctx, TEXT_MAX).await?;
        if i64::try_from(text.chars().count()).map_or(true, |n| n > max) {
            return Err(PortError::refused("sms.text_too_long"));
        }
        Ok(text)
    }
}

impl<P: Connections + Secrets + Settings> Channels for Gate<P> {
    fn mode(&self) -> ChannelMode {
        ChannelMode::Live
    }

    fn format(&self) -> TextFormat {
        TextFormat::Plain
    }

    fn send<'a>(&'a self, ctx: &'a RequestCtx, msg: &'a Message) -> SendFuture<'a> {
        Box::pin(async move {
            key_present(msg)?;
            live_only(msg)?;
            let sms = Sms {
                key: msg.idempotency_key.clone(),
                to: self.number(ctx, msg).await?,
                text: self.text(ctx, msg).await?,
            };
            self.link.send(ctx, |_| Ok(sms)).await
        })
    }

    fn lookup<'a>(&'a self, ctx: &'a RequestCtx, key: &'a str) -> LookupFuture<'a> {
        self.link.lookup(ctx, key)
    }
}

#[cfg(test)]
mod tests;
