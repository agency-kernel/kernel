//! People sent to an outside CRM (ADR 041): [`Gate`] is the only way to one. A person leaves only while the agency's
//! `crm` connection is proven and its sync is on, and only with the fields the agency chose, under the names it gave
//! them. A removal needs the connection alone. A CRM is one [`Service`]. Nothing here logs or keeps a value.
pub mod conformance;
mod service;
pub mod simulator;

use std::collections::{BTreeMap, BTreeSet};

use kernel_api::connections::{Connection, ConnectionState, Connections, Outcome};
use kernel_api::crm::{Crm, CrmPerson, CrmPlan};
use kernel_api::secrets::{SecretValue, Secrets};
use kernel_api::{ConfigKey, PortError, PortResult, Reason, RequestCtx, Settings, Uuid};

pub use service::{Account, Failure, Reply, Service};

/// The connection kind (`packs/core/connections.yaml`).
pub const KIND: &str = "crm";
const SYNC: ConfigKey = ConfigKey("crm.sync");
const FIELDS: ConfigKey = ConfigKey("crm.fields");
const SENSITIVE_FIELDS: ConfigKey = ConfigKey("crm.sensitive_fields");
/// `field=name` pairs.
const NAMES: ConfigKey = ConfigKey("crm.names");

pub struct Gate<P> {
    ports: P,
    services: Vec<Box<dyn Service>>,
}

fn not_connected() -> PortError {
    PortError::refused("crm.not_connected")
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

    /// The fields the agency chose, each with its name in the CRM. Two fields under one name are refused: one would
    /// overwrite the other. Case does not tell two names apart: some CRMs ignore it.
    async fn chosen(&self, ctx: &RequestCtx) -> PortResult<BTreeMap<String, String>> {
        let mut fields = self.list(ctx, FIELDS).await?;
        fields.extend(self.list(ctx, SENSITIVE_FIELDS).await?);
        let names = self.list(ctx, NAMES).await?;
        let names: BTreeMap<&str, &str> = names.iter().filter_map(|p| p.split_once('=')).collect();
        let mut used = BTreeSet::new();
        let mut chosen = BTreeMap::new();
        for field in fields {
            let name = names.get(field.as_str()).map_or(field.as_str(), |n| *n);
            if !used.insert(name.to_lowercase()) && !chosen.contains_key(&field) {
                return Err(PortError::Refused(
                    Reason::new("crm.same_name").with("name", name),
                ));
            }
            chosen.insert(field.clone(), name.to_string());
        }
        Ok(chosen)
    }

    async fn switched_on(&self, ctx: &RequestCtx) -> PortResult<()> {
        if self.ports.setting(ctx, SYNC).await?.as_bool() != Some(true) {
            return Err(PortError::refused("crm.switched_off"));
        }
        Ok(())
    }

    /// The proven connection, its CRM and key. The connection is read again after the key: a key replaced in between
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
            return Err(PortError::Internal("a CRM service reads one key".into()));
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
            eprintln!("CRM: the connection's state was not updated: {e:?}");
        }
        reply.map_err(|f| match f {
            Failure::PersonRefused => PortError::refused("crm.refused"),
            _ => PortError::Unavailable(Reason::new("crm.unavailable")),
        })
    }
}

impl<P: Connections + Secrets + Settings> Crm for Gate<P> {
    async fn plan(&self, ctx: &RequestCtx) -> PortResult<CrmPlan> {
        self.switched_on(ctx).await?;
        // No name at all is a plan too: what was sent before is emptied.
        let chosen = self.chosen(ctx).await?;
        let (c, _, _) = self.connected(ctx).await?;
        Ok(CrmPlan {
            names: chosen.values().cloned().collect(),
            // The version moves with the provider, its settings and its key.
            stamp: format!("{} {} {chosen:?}", c.provider, c.version),
        })
    }

    async fn put(&self, ctx: &RequestCtx, person: &CrmPerson) -> PortResult<BTreeSet<String>> {
        self.switched_on(ctx).await?;
        let chosen = self.chosen(ctx).await?;
        let sent: BTreeMap<String, Option<String>> = person
            .fields
            .iter()
            .filter_map(|(f, v)| Some((chosen.get(f)?.clone(), v.clone())))
            .collect();
        // Nothing chosen any more: what was sent before is still emptied below.
        if sent.is_empty() && person.noted.is_empty() {
            return Err(PortError::refused("crm.nothing_chosen"));
        }
        let names: BTreeSet<String> = sent.keys().cloned().collect();
        let mut fields: BTreeMap<String, Option<String>> = person
            .noted
            .iter()
            .map(|name| (name.clone(), None))
            .collect();
        fields.extend(sent);
        let (c, service, key) = self.connected(ctx).await?;
        // The agency's choice changed since the caller noted the names: a name nobody noted could never be removed.
        if !names.is_subset(&person.noted) {
            return Err(PortError::refused("crm.plan_changed"));
        }
        let account = Account {
            settings: &c.settings,
            key: &key,
        };
        let reply = service.put(account, person.key, &fields).await;
        self.settled(ctx, &c, reply).await?;
        Ok(names)
    }

    async fn remove(&self, ctx: &RequestCtx, person: Uuid) -> PortResult<()> {
        let (c, service, key) = self.connected(ctx).await?;
        let account = Account {
            settings: &c.settings,
            key: &key,
        };
        let reply = service.remove(account, person).await;
        self.settled(ctx, &c, reply).await
    }
}
