//! Push through the tenant's provider (ADR 045 decision 3): [`Gate`] is the `push` channel's adapter and the only way to
//! a provider. A push leaves only over the tenant's own `push` connection, never outside production. A provider is one
//! [`Service`]: `push-simulator` here, Firebase in its own crate. Nothing here logs a token or a text.
mod service;
pub mod simulator;

use kernel_api::connections::{Connection, ConnectionState, Connections, Outcome};
use kernel_api::messaging::{
    ChannelMode, Channels, LookupFuture, Message, RESULT_UNKNOWN, Receipt, SendFuture, TextFormat,
};
use kernel_api::secrets::{SecretValue, Secrets};
use kernel_api::{PortError, PortResult, Reason, RequestCtx};

pub use service::{Failure, Line, Push, Reply, Service};

use crate::key_present;
use crate::wording::Texts;

/// The connection kind (`packs/core/connections.yaml`).
pub const KIND: &str = "push";
/// The provider no longer knows the token: that device is gone. The dispatcher deletes it (ADR 045 decision 4).
pub const DEVICE_GONE: &str = "push.device_gone";

pub struct Gate<P> {
    ports: P,
    texts: Box<dyn Texts>,
    services: Vec<Box<dyn Service>>,
}

fn later(code: &'static str) -> PortError {
    PortError::Unavailable(Reason::new(code))
}

fn not_connected() -> PortError {
    PortError::refused("push.not_connected")
}

impl<P: Connections + Secrets> Gate<P> {
    pub fn new(ports: P, texts: Box<dyn Texts>, services: Vec<Box<dyn Service>>) -> Self {
        Self {
            ports,
            texts,
            services,
        }
    }

    /// The connection, its provider and key (none for a provider that declares no secret). A connection in testing is
    /// used too. It is read again after the key, so a new key never goes to the provider it replaced.
    async fn connected(
        &self,
        ctx: &RequestCtx,
    ) -> PortResult<(Connection, &dyn Service, Option<SecretValue>)> {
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
        let key = match service.declaration().secrets {
            [] => None,
            [name] => Some(
                self.ports
                    .secret_for(ctx, name)
                    .await?
                    .ok_or_else(not_connected)?,
            ),
            _ => return Err(PortError::Internal("a push service reads one key".into())),
        };
        let again = self.ports.connection(ctx, KIND).await?;
        if again.is_none_or(|a| a.version != c.version || a.state == ConnectionState::Off) {
            return Err(later("messaging.provider_unavailable"));
        }
        Ok((c, service.as_ref(), key))
    }

    /// The title and text (ADR 045 decision 5): the agency's name as the title (none: the phone shows the app's), and
    /// the agency's own wording, filled in, or else the pack's. A template's name is staff wording: never on a lock
    /// screen.
    fn words(&self, msg: &Message) -> PortResult<(String, String)> {
        let template = self.texts.template(msg);
        let no_text = || {
            let r = Reason::new("messaging.no_variant").with("template", msg.template.as_str());
            PortError::Invalid(r)
        };
        let text = match (&msg.text, &template) {
            (Some(own), _) => own.clone(),
            (None, Some(t)) => self.render(&t.text, &t.values(&msg.params)),
            (None, None) => return Err(no_text()),
        };
        let title = msg.sender_name.clone().unwrap_or_default();
        Ok((title, text))
    }

    /// The answer for the dispatcher, and what it says of the connection. A gone device is the device's fault, not the
    /// connection's: the connection does not become `failing` (ADR 045 decision 4).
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
            Ok(_) | Err(Failure::DeviceGone | Failure::Refused | Failure::Busy) => None,
        };
        if let Some(o) = outcome
            && let Err(e) = self.ports.report(ctx, KIND, c.version, o).await
        {
            eprintln!("push: the connection's state was not updated: {e:?}");
        }
        reply.map_err(|f| match f {
            Failure::DeviceGone => PortError::refused(DEVICE_GONE),
            Failure::Refused => PortError::refused("messaging.provider_refused"),
            // It may have left: asked again, never sent again.
            Failure::NoAnswer => later(RESULT_UNKNOWN),
            Failure::KeyRefused | Failure::Busy | Failure::NotReached => {
                later("messaging.provider_unavailable")
            }
        })
    }
}

impl<P: Connections + Secrets> Channels for Gate<P> {
    fn mode(&self) -> ChannelMode {
        ChannelMode::Live
    }

    fn format(&self) -> TextFormat {
        TextFormat::Plain
    }

    fn send<'a>(&'a self, ctx: &'a RequestCtx, msg: &'a Message) -> SendFuture<'a> {
        Box::pin(async move {
            key_present(msg)?;
            if msg.environment != kernel_api::messaging::Environment::Production {
                return Err(PortError::refused("messaging.live_outside_production"));
            }
            let Some(token) = msg.address.as_deref() else {
                return Err(PortError::invalid("messaging.address_missing"));
            };
            let (title, text) = self.words(msg)?;
            let push = Push {
                key: &msg.idempotency_key,
                token,
                title,
                text,
                delivery: msg.delivery.to_string(),
            };
            let (c, service, key) = self.connected(ctx).await?;
            let line = Line {
                settings: &c.settings,
                key: key.as_ref(),
            };
            let reply = service.send(line, &push).await;
            let provider_ref = self.settled(ctx, &c, reply).await?;
            Ok(Receipt { provider_ref })
        })
    }

    /// Whatever goes wrong here, it is still not known whether the push left.
    fn lookup<'a>(&'a self, ctx: &'a RequestCtx, key: &'a str) -> LookupFuture<'a> {
        Box::pin(async move {
            let unknown = |_| later(RESULT_UNKNOWN);
            let (c, service, secret) = self.connected(ctx).await.map_err(unknown)?;
            let line = Line {
                settings: &c.settings,
                key: secret.as_ref(),
            };
            // An answer to "did it leave?" says nothing of the connection: only a send lifts `failing`.
            let found = match service.find(line, key).await {
                Ok(found) => found,
                Err(f) => self.settled(ctx, &c, Err(f)).await.map_err(unknown)?,
            };
            Ok(found.map(|provider_ref| Receipt { provider_ref }))
        })
    }
}

#[cfg(test)]
mod tests;
