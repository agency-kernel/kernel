//! People enrolled on an outside training platform (ADR 044): [`Gate`] is the only way to one. A person leaves only
//! while the agency's `training` connection is proven and enrolment is on, for the groups the agency gave each mode. A
//! removal needs the connection alone. A platform is one [`Service`]. Nothing here logs or keeps a value.
mod service;
pub mod simulator;

use std::collections::BTreeSet;

use kernel_api::connections::{Connection, ConnectionState, Connections, Outcome};
use kernel_api::secrets::{SecretValue, Secrets};
use kernel_api::training::{Trainee, Training};
use kernel_api::{ConfigKey, PortError, PortResult, Reason, RequestCtx, Settings, Uuid};

pub use service::{Account, Failure, Groups, Reply, Service};

/// The connection kind (`packs/core/connections.yaml`).
pub const KIND: &str = "training";
const ENROL: ConfigKey = ConfigKey("training.enrol");
/// `mode=group` pairs.
const GROUPS: ConfigKey = ConfigKey("training.groups");

pub struct Gate<P> {
    ports: P,
    services: Vec<Box<dyn Service>>,
}

fn not_connected() -> PortError {
    PortError::refused("training.not_connected")
}

impl<P: Connections + Secrets + Settings> Gate<P> {
    pub fn new(ports: P, services: Vec<Box<dyn Service>>) -> Self {
        Self { ports, services }
    }

    /// The groups of `modes`, and the agency's other groups. A mode without a group enrols nobody.
    async fn groups(
        &self,
        ctx: &RequestCtx,
        modes: &[String],
    ) -> PortResult<(BTreeSet<String>, BTreeSet<String>)> {
        let v = self.ports.setting(ctx, GROUPS).await?;
        let (mut joins, mut leaves) = (BTreeSet::new(), BTreeSet::new());
        for pair in v.as_array().into_iter().flatten() {
            let Some((mode, group)) = pair.as_str().and_then(|p| p.split_once('=')) else {
                continue;
            };
            let side = if modes.iter().any(|m| m == mode) {
                &mut joins
            } else {
                &mut leaves
            };
            side.insert(group.to_string());
        }
        if joins.is_empty() {
            return Err(PortError::refused("training.no_group"));
        }
        leaves.retain(|g| !joins.contains(g));
        Ok((joins, leaves))
    }

    async fn switched_on(&self, ctx: &RequestCtx) -> PortResult<()> {
        if self.ports.setting(ctx, ENROL).await?.as_bool() != Some(true) {
            return Err(PortError::refused("training.switched_off"));
        }
        Ok(())
    }

    /// The proven connection, its platform and key. The connection is read again after the key: a key replaced in between
    /// is not proven, and is not used.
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
            return Err(PortError::Internal(
                "a training service reads one key".into(),
            ));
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
        reply: Result<(), Failure>,
    ) -> PortResult<()> {
        let failed = |code| Some(Outcome::Failed(Reason::new(code)));
        let outcome = match reply {
            Ok(()) if c.state == ConnectionState::Failing => Some(Outcome::Succeeded),
            Err(Failure::KeyRefused) => failed("connection.key_refused"),
            Err(Failure::NoAnswer) => failed("connection.no_answer"),
            // The connection works: this person, or this moment, does not.
            Ok(()) | Err(Failure::PersonRefused | Failure::Busy) => None,
        };
        if let Some(o) = outcome
            && let Err(e) = self.ports.report(ctx, KIND, c.version, o).await
        {
            eprintln!("Training: the connection's state was not updated: {e:?}");
        }
        reply.map_err(|f| match f {
            Failure::PersonRefused => PortError::refused("training.refused"),
            _ => PortError::Unavailable(Reason::new("training.unavailable")),
        })
    }
}

impl<P: Connections + Secrets + Settings> Training for Gate<P> {
    async fn enrol(&self, ctx: &RequestCtx, person: &Trainee) -> PortResult<()> {
        self.switched_on(ctx).await?;
        let (joins, leaves) = self.groups(ctx, &person.modes).await?;
        let (c, service, key) = self.connected(ctx).await?;
        let account = Account {
            settings: &c.settings,
            key: &key,
        };
        let groups = Groups {
            joins: &joins,
            leaves: &leaves,
        };
        let reply = service.enrol(account, person, groups).await;
        self.settled(ctx, &c, reply).await
    }

    async fn withdraw(&self, ctx: &RequestCtx, person: Uuid) -> PortResult<()> {
        let (c, service, key) = self.connected(ctx).await?;
        let account = Account {
            settings: &c.settings,
            key: &key,
        };
        let reply = service.withdraw(account, person).await;
        self.settled(ctx, &c, reply).await
    }
}
