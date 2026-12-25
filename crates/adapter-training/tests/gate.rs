//! The gate between two reads of the connection: an admin who replaces the key, or stops the connection, while a
//! person is on the way. The rest of the gate is tested on the real kernel (`crates/server/tests/training.rs`).
use std::sync::atomic::{AtomicUsize, Ordering};

use adapter_training::Gate;
use adapter_training::simulator::{ID, Simulator};
use kernel_api::connections::{Connection, ConnectionState, Connections, Outcome};
use kernel_api::secrets::{SecretValue, Secrets};
use kernel_api::training::{Trainee, Training};
use kernel_api::{
    ActorId, ConfigKey, PortError, PortResult, RequestCtx, Settings, TenantId, Uuid, targets,
};

/// A tenant whose connection reads as `first`, then as `then`.
struct Ports {
    first: (ConnectionState, i64),
    then: (ConnectionState, i64),
    reads: AtomicUsize,
}

impl Connections for Ports {
    async fn connection(&self, _: &RequestCtx, kind: &str) -> PortResult<Option<Connection>> {
        let n = self.reads.fetch_add(1, Ordering::SeqCst);
        let (state, version) = if n == 0 { self.first } else { self.then };
        Ok(Some(Connection {
            kind: kind.into(),
            provider: ID.into(),
            state,
            version,
            settings: Default::default(),
        }))
    }
    async fn connections(&self, _: &RequestCtx) -> PortResult<Vec<Connection>> {
        Ok(vec![])
    }
    async fn report(&self, _: &RequestCtx, _: &str, _: i64, _: Outcome) -> PortResult<()> {
        Ok(())
    }
}

impl Secrets for Ports {
    async fn secret_for(&self, _: &RequestCtx, _: &str) -> PortResult<Option<SecretValue>> {
        Ok(Some(SecretValue::new("key")))
    }
}

impl Settings for Ports {
    async fn setting_for(
        &self,
        _: &RequestCtx,
        key: ConfigKey,
        _: &targets::Targets,
    ) -> PortResult<serde_json::Value> {
        Ok(match key.0 {
            "training.enrol" => true.into(),
            "training.groups" => serde_json::json!(["remote=online"]),
            _ => serde_json::json!([]),
        })
    }
    async fn setting_at(
        &self,
        ctx: &RequestCtx,
        key: ConfigKey,
        _: Uuid,
    ) -> PortResult<serde_json::Value> {
        self.setting(ctx, key).await
    }
}

/// Did the person leave?
async fn sent(first: (ConnectionState, i64), then: (ConnectionState, i64)) -> bool {
    let ports = Ports {
        first,
        then,
        reads: AtomicUsize::new(0),
    };
    let platform = Simulator::default();
    let gate = Gate::new(ports, vec![Box::new(platform.clone())]);
    let ctx = RequestCtx::user(TenantId(Uuid::nil()), ActorId(Uuid::nil()));
    let person = Trainee {
        key: Uuid::nil(),
        first_name: "Ana".into(),
        last_name: "Martin".into(),
        email: "ana@example.test".into(),
        modes: vec!["remote".into()],
    };
    assert!(!format!("{person:?}").contains("Ana"), "A NAME WAS PRINTED");
    let r = gate.enrol(&ctx, &person).await;
    let sent = !platform.people("key").is_empty();
    assert_eq!(sent, r.is_ok());
    assert!(sent || r == Err(PortError::refused("training.not_connected")));
    sent
}

#[tokio::test]
async fn a_key_replaced_during_a_call_is_not_used() {
    use ConnectionState::{Failing, Off, On, Testing};
    assert!(sent((On, 1), (On, 1)).await);
    assert!(
        sent((On, 1), (Failing, 1)).await,
        "someone else's failed call stops nobody"
    );
    assert!(
        !sent((On, 1), (Testing, 2)).await,
        "A PERSON WAS ENROLLED WITH A KEY NOBODY TESTED"
    );
    assert!(!sent((On, 1), (Off, 1)).await);
}
