//! Sessions in a person's own calendar (ADR 049): [`Gate`] is the only way to one. An entry leaves only while the
//! agency's `calendar` connection is proven, with its time, its kind and what the agency chose to show. A removal needs
//! the connection alone. A calendar provider is one [`Service`]. Nothing here logs or keeps a value.
mod service;
pub mod simulator;

use kernel_api::calendar::{Calendar, CalendarEntry};
use kernel_api::connections::{Connection, ConnectionState, Connections, Outcome};
use kernel_api::secrets::{SecretValue, Secrets};
use kernel_api::{ActorId, ConfigKey, PortError, PortResult, Reason, RequestCtx, Settings, Uuid};

pub use service::{Account, Event, Failure, Reply, Service};

/// The connection kind (`packs/core/connections.yaml`).
pub const KIND: &str = "calendar";
/// What an entry shows besides its time and kind; each choice is confirmed (ADR 049 point 5).
const SHOWS: ConfigKey = ConfigKey("calendar_sync.shows");
const TITLE: &str = "title";
const PLACE: &str = "place";

pub struct Gate<P> {
    ports: P,
    services: Vec<Box<dyn Service>>,
}

fn not_connected() -> PortError {
    PortError::refused("calendar_sync.not_connected")
}

impl<P: Connections + Secrets + Settings> Gate<P> {
    pub fn new(ports: P, services: Vec<Box<dyn Service>>) -> Self {
        Self { ports, services }
    }

    /// Whether the title leaves, and the place.
    async fn shows(&self, ctx: &RequestCtx) -> PortResult<(bool, bool)> {
        let v = self.ports.setting(ctx, SHOWS).await?;
        let chosen = |what| v.as_array().is_some_and(|l| l.iter().any(|x| x == what));
        Ok((chosen(TITLE), chosen(PLACE)))
    }

    /// The proven connection and its provider.
    async fn proven(&self, ctx: &RequestCtx) -> PortResult<(Connection, &dyn Service)> {
        let c = self.ports.connection(ctx, KIND).await?;
        let c = c.ok_or_else(not_connected)?;
        if !matches!(c.state, ConnectionState::On | ConnectionState::Failing) {
            return Err(not_connected());
        }
        let service = self
            .services
            .iter()
            .find(|s| s.declaration().id == c.provider);
        let service = service.ok_or_else(not_connected)?;
        Ok((c, service.as_ref()))
    }

    /// The same with its key. The connection is read again after the key: a key replaced in between is not proven, and
    /// is not used.
    async fn connected(
        &self,
        ctx: &RequestCtx,
    ) -> PortResult<(Connection, &dyn Service, SecretValue)> {
        let (c, service) = self.proven(ctx).await?;
        let [name] = service.declaration().secrets else {
            return Err(PortError::Internal(
                "a calendar service reads one key".into(),
            ));
        };
        let key = self.ports.secret_for(ctx, name).await?;
        let key = key.ok_or_else(not_connected)?;
        let again = self.ports.connection(ctx, KIND).await?;
        if again.is_none_or(|a| a.version != c.version || a.state == ConnectionState::Off) {
            return Err(not_connected());
        }
        Ok((c, service, key))
    }

    /// The answer for the caller, and what it says of the agency's connection.
    async fn settled(
        &self,
        ctx: &RequestCtx,
        c: &Connection,
        reply: Result<(), Failure>,
    ) -> PortResult<()> {
        let failed = |code| Some(Outcome::Failed(Reason::new(code)));
        let outcome = match reply {
            Ok(()) if c.state == ConnectionState::Failing => Some(Outcome::Succeeded),
            Err(Failure::KeyRefused) => failed("connection.key_refused"),
            Err(Failure::NoAnswer) => failed("connection.no_answer"),
            // The connection works: this person, this entry or this moment does not.
            Ok(()) | Err(Failure::PersonDisconnected | Failure::EntryRefused | Failure::Busy) => {
                None
            }
        };
        if let Some(o) = outcome
            && let Err(e) = self.ports.report(ctx, KIND, c.version, o).await
        {
            eprintln!("calendar: the connection's state was not updated: {e:?}");
        }
        reply.map_err(|f| match f {
            Failure::PersonDisconnected => PortError::refused("calendar_sync.connect_again"),
            Failure::EntryRefused => PortError::refused("calendar_sync.refused"),
            _ => PortError::Unavailable(Reason::new("calendar_sync.unavailable")),
        })
    }
}

impl<P: Connections + Secrets + Settings> Calendar for Gate<P> {
    async fn stamp(&self, ctx: &RequestCtx) -> PortResult<String> {
        let (title, place) = self.shows(ctx).await?;
        let (c, _) = self.proven(ctx).await?;
        // The version moves with the provider, its settings and its key.
        Ok(format!("{} {} {title} {place}", c.provider, c.version))
    }

    async fn put(
        &self,
        ctx: &RequestCtx,
        person: ActorId,
        entry: &CalendarEntry,
    ) -> PortResult<()> {
        let (title, place) = self.shows(ctx).await?;
        let title = entry.title.as_ref().filter(|_| title);
        let event = Event {
            starts_at: entry.starts_at,
            ends_at: entry.ends_at,
            summary: title.map_or_else(|| entry.kind.clone(), |t| format!("{}: {t}", entry.kind)),
            place: entry.place.clone().filter(|_| place),
            link: entry.link.clone(),
            reminder: entry.reminder,
        };
        let (c, service, key) = self.connected(ctx).await?;
        let account = Account {
            settings: &c.settings,
            key: &key,
            person,
        };
        let reply = service.put(account, entry.key, &event).await;
        self.settled(ctx, &c, reply).await
    }

    async fn remove(&self, ctx: &RequestCtx, person: ActorId, entry: Uuid) -> PortResult<()> {
        let (c, service, key) = self.connected(ctx).await?;
        let account = Account {
            settings: &c.settings,
            key: &key,
            person,
        };
        let reply = service.remove(account, entry).await;
        self.settled(ctx, &c, reply).await
    }
}
