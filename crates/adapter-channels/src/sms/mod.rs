//! SMS through an outside provider (c-sms-twilio): [`Gate`] is the channel's adapter and the only way to a provider.
//! A message leaves only over the tenant's own `sms` connection, to a number under a prefix the agency allows, and
//! never outside production. A provider is one [`Service`]. Nothing here logs a number or a text.
mod number;
mod service;
pub mod simulator;

use kernel_api::connections::{Connection, ConnectionState, Connections, Outcome};
use kernel_api::messaging::{
    ChannelMode, Channels, Environment, LookupFuture, Message, RESULT_UNKNOWN, Receipt, SendFuture,
    TextFormat,
};
use kernel_api::secrets::{SecretValue, Secrets};
use kernel_api::{ConfigKey, PortError, PortResult, Reason, RequestCtx, Settings};

pub use number::Mobile;
pub use service::{Failure, Line, Reply, Service, Sms};

use crate::key_present;
use crate::wording::Texts;

/// The connection kind (`packs/core/connections.yaml`).
pub const KIND: &str = "sms";
/// The calling code of numbers written the national way.
const COUNTRY: ConfigKey = ConfigKey("sms.country_code");
const ALLOWED: ConfigKey = ConfigKey("sms.allowed_prefixes");
const TEXT_MAX: ConfigKey = ConfigKey("sms.text_max");

pub struct Gate<P> {
    ports: P,
    texts: Box<dyn Texts>,
    services: Vec<Box<dyn Service>>,
}

fn later(code: &'static str) -> PortError {
    PortError::Unavailable(Reason::new(code))
}

fn not_connected() -> PortError {
    PortError::refused("sms.not_connected")
}

impl<P: Connections + Secrets + Settings> Gate<P> {
    pub fn new(ports: P, texts: Box<dyn Texts>, services: Vec<Box<dyn Service>>) -> Self {
        Self {
            ports,
            texts,
            services,
        }
    }

    /// The connection, its provider and key. A connection in testing is used too: who may get a message then is the
    /// dispatcher's rule. It is read again after the key, so a new key never goes to the provider it replaced; the
    /// message is then tried again later.
    async fn connected(
        &self,
        ctx: &RequestCtx,
    ) -> PortResult<(Connection, &dyn Service, SecretValue)> {
        let c = self.ports.connection(ctx, KIND).await?;
        let c = c.ok_or_else(not_connected)?;
        if c.state == ConnectionState::Off {
            return Err(not_connected());
        }
        let service = self
            .services
            .iter()
            .find(|s| s.declaration().id == c.provider)
            .ok_or_else(not_connected)?;
        let [name] = service.declaration().secrets else {
            return Err(PortError::Internal("an SMS service reads one key".into()));
        };
        let key = self.ports.secret_for(ctx, name).await?;
        let key = key.ok_or_else(not_connected)?;
        let again = self.ports.connection(ctx, KIND).await?;
        if again.is_none_or(|a| a.version != c.version || a.state == ConnectionState::Off) {
            return Err(later("sms.connection_changed"));
        }
        Ok((c, service.as_ref(), key))
    }

    async fn number(&self, ctx: &RequestCtx, msg: &Message) -> PortResult<Mobile> {
        let country = self.ports.setting(ctx, COUNTRY).await?;
        let allowed = self.ports.setting(ctx, ALLOWED).await?;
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
        let max = kernel_api::settings::int(&self.ports, ctx, TEXT_MAX).await?;
        if i64::try_from(text.chars().count()).map_or(true, |n| n > max) {
            return Err(PortError::refused("sms.text_too_long"));
        }
        Ok(text)
    }

    /// The answer for the dispatcher, and what it says of the connection.
    async fn settled<T>(
        &self,
        ctx: &RequestCtx,
        c: &Connection,
        reply: Result<T, Failure>,
    ) -> PortResult<T> {
        let failed = |code| Some(Outcome::Failed(Reason::new(code)));
        let outcome = match &reply {
            Ok(_) if c.state == ConnectionState::Failing => Some(Outcome::Succeeded),
            Err(Failure::KeyRefused) => failed("connection.key_refused"),
            Err(Failure::NotReached | Failure::NoAnswer) => failed("connection.no_answer"),
            Err(Failure::SenderRefused) => failed("sms.sender_refused"),
            // The connection works: this message, or this moment, does not.
            Ok(_)
            | Err(
                Failure::NumberRefused
                | Failure::MessageRefused
                | Failure::Busy
                | Failure::CannotTell,
            ) => None,
        };
        if let Some(o) = outcome
            && let Err(e) = self.ports.report(ctx, KIND, c.version, o).await
        {
            eprintln!("SMS: the connection's state was not updated: {e:?}");
        }
        reply.map_err(|f| match f {
            Failure::NumberRefused => PortError::refused("sms.refused"),
            Failure::MessageRefused => PortError::refused("sms.message_refused"),
            // It may have left: asked again, never sent again.
            Failure::NoAnswer | Failure::CannotTell => later(RESULT_UNKNOWN),
            Failure::SenderRefused => later("sms.sender_refused"),
            Failure::KeyRefused | Failure::Busy | Failure::NotReached => later("sms.unavailable"),
        })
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
            if msg.environment != Environment::Production {
                return Err(PortError::refused("messaging.live_outside_production"));
            }
            let sms = Sms {
                key: &msg.idempotency_key,
                to: self.number(ctx, msg).await?,
                text: self.text(ctx, msg).await?,
            };
            let (c, service, key) = self.connected(ctx).await?;
            let line = Line {
                settings: &c.settings,
                key: &key,
            };
            let reply = service.send(line, &sms).await;
            let provider_ref = self.settled(ctx, &c, reply).await?;
            Ok(Receipt { provider_ref })
        })
    }

    /// Whatever goes wrong here, it is still not known whether the message left.
    fn lookup<'a>(&'a self, ctx: &'a RequestCtx, key: &'a str) -> LookupFuture<'a> {
        Box::pin(async move {
            let unknown = |_| later(RESULT_UNKNOWN);
            let (c, service, secret) = self.connected(ctx).await.map_err(unknown)?;
            let line = Line {
                settings: &c.settings,
                key: &secret,
            };
            let reply = service.find(line, key).await;
            let found = self.settled(ctx, &c, reply).await.map_err(unknown)?;
            Ok(found.map(|provider_ref| Receipt { provider_ref }))
        })
    }
}

#[cfg(test)]
mod tests;
