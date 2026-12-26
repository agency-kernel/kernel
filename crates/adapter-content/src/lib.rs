//! Learning content of an outside platform (ADR 043): [`Gate`] is the only way to one. A link is made only for a role
//! the agency chose, for the page it gave the person's class, over its proven `content` connection, and it closes after
//! the time it set. A platform is one [`Service`]. Nothing here logs a link or tells the platform who asks.
mod service;
pub mod simulator;

use kernel_api::connections::{Connection, ConnectionState, Connections, Outcome};
use kernel_api::content::{ContentLink, LearningContent, Reader};
use kernel_api::secrets::{SecretValue, Secrets};
use kernel_api::{
    ConfigKey, DateTime, PortError, PortResult, Reason, RequestCtx, Settings, TimeDelta, Utc,
};

pub use service::{Account, Failure, Reply, Service};

/// The connection kind (`packs/core/connections.yaml`).
pub const KIND: &str = "content";
const ROLES: ConfigKey = ConfigKey("content.roles");
/// `class=page` pairs.
const PAGES: ConfigKey = ConfigKey("content.pages");
const LINK_SECONDS: ConfigKey = ConfigKey("content.link_seconds");

pub struct Gate<P> {
    ports: P,
    services: Vec<Box<dyn Service>>,
}

fn not_connected() -> PortError {
    PortError::refused("content.not_connected")
}

impl<P: Connections + Secrets + Settings> Gate<P> {
    pub fn new(ports: P, services: Vec<Box<dyn Service>>) -> Self {
        Self { ports, services }
    }

    async fn list(&self, ctx: &RequestCtx, key: ConfigKey) -> PortResult<Vec<String>> {
        let v = self.ports.setting(ctx, key).await?;
        let list = v.as_array().into_iter().flatten();
        Ok(list.filter_map(|x| x.as_str().map(String::from)).collect())
    }

    /// The page the agency gave the reader's class, for a role it chose.
    async fn page(&self, ctx: &RequestCtx, reader: Reader<'_>) -> PortResult<String> {
        // Before anything else: whoever has no right learns nothing of the class or the connection.
        let allowed = self.list(ctx, ROLES).await?;
        if !reader.roles.iter().any(|r| allowed.contains(r)) {
            return Err(PortError::refused("content.not_allowed"));
        }
        let class = reader
            .class
            .ok_or_else(|| PortError::refused("content.no_class"))?;
        let pages = self.list(ctx, PAGES).await?;
        let mut pages = pages.iter().filter_map(|p| p.split_once('='));
        let page = pages.find(|(c, _)| *c == class).map(|(_, p)| p.to_string());
        page.ok_or_else(|| PortError::Refused(Reason::new("content.no_page").with("class", class)))
    }

    /// The proven connection, its platform and key. The connection is read again after the key: a key replaced in
    /// between is not proven, and is not used.
    async fn connected(
        &self,
        ctx: &RequestCtx,
    ) -> PortResult<(Connection, &dyn Service, SecretValue)> {
        let c = self.ports.connection(ctx, KIND).await?;
        let c = c.ok_or_else(not_connected)?;
        if !matches!(c.state, ConnectionState::On | ConnectionState::Failing) {
            return Err(not_connected());
        }
        let service = self
            .services
            .iter()
            .find(|s| s.declaration().id == c.provider)
            .ok_or_else(not_connected)?;
        let [name] = service.declaration().secrets else {
            return Err(PortError::Internal("a platform reads one key".into()));
        };
        let key = self.ports.secret_for(ctx, name).await?;
        let key = key.ok_or_else(not_connected)?;
        let again = self.ports.connection(ctx, KIND).await?;
        if again.is_none_or(|a| a.version != c.version || a.state == ConnectionState::Off) {
            return Err(not_connected());
        }
        Ok((c, service.as_ref(), key))
    }

    /// The answer for the caller, and what it says of the connection.
    async fn settled(
        &self,
        ctx: &RequestCtx,
        c: &Connection,
        reply: Result<String, Failure>,
    ) -> PortResult<String> {
        let failed = |code| Some(Outcome::Failed(Reason::new(code)));
        let outcome = match reply {
            Ok(_) if c.state == ConnectionState::Failing => Some(Outcome::Succeeded),
            Err(Failure::KeyRefused) => failed("connection.key_refused"),
            Err(Failure::NoAnswer) => failed("connection.no_answer"),
            // The connection works: this page, or this moment, does not.
            Ok(_) | Err(Failure::PageRefused | Failure::Busy) => None,
        };
        if let Some(o) = outcome
            && let Err(e) = self.ports.report(ctx, KIND, c.version, o).await
        {
            eprintln!("learning content: the connection's state was not updated: {e:?}");
        }
        reply.map_err(|f| match f {
            Failure::PageRefused => PortError::refused("content.page_refused"),
            _ => PortError::Unavailable(Reason::new("content.unavailable")),
        })
    }
}

impl<P: Connections + Secrets + Settings> LearningContent for Gate<P> {
    async fn link(
        &self,
        ctx: &RequestCtx,
        reader: Reader<'_>,
        now: DateTime<Utc>,
    ) -> PortResult<ContentLink> {
        let page = self.page(ctx, reader).await?;
        let seconds = self.ports.setting(ctx, LINK_SECONDS).await?.as_i64();
        let expires_at = seconds
            .and_then(TimeDelta::try_seconds)
            .and_then(|d| now.checked_add_signed(d))
            .ok_or_else(|| PortError::Internal(format!("config {}", LINK_SECONDS.0)))?;
        let (c, service, key) = self.connected(ctx).await?;
        let account = Account {
            tenant: ctx.tenant,
            settings: &c.settings,
            key: &key,
        };
        let reply = service.link(account, &page, expires_at).await;
        let url = self.settled(ctx, &c, reply).await?;
        Ok(ContentLink { url, expires_at })
    }

    async fn offered(&self, ctx: &RequestCtx, reader: Reader<'_>) -> PortResult<()> {
        self.page(ctx, reader).await?;
        self.connected(ctx).await?;
        Ok(())
    }
}
