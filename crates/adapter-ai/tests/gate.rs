//! The gate between two reads of the connection: an admin who replaces the key, or stops the connection, while a
//! question is on its way. The rest of the gate is tested on the real kernel (`crates/server/tests/ai.rs`).
use std::sync::atomic::{AtomicUsize, Ordering};

use adapter_ai::Gate;
use adapter_ai::simulator::{ID, Simulator};
use kernel_api::assistant::{AiCall, AiMessage, AiRequest, AiUsage, AiUse, Assistant, Speaker};
use kernel_api::connections::{Connection, ConnectionState, Connections, Outcome};
use kernel_api::secrets::{SecretValue, Secrets};
use kernel_api::{
    ActorId, ConfigKey, PortError, PortResult, RequestCtx, Settings, TenantId, Uuid, targets,
};

/// A tenant whose connection reads as `first`, then as `then`.
struct Ports {
    first: (ConnectionState, i64),
    then: (ConnectionState, i64),
    reads: AtomicUsize,
    taken: AtomicUsize,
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
        _: ConfigKey,
        _: &targets::Targets,
    ) -> PortResult<serde_json::Value> {
        Ok(1000.into())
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

impl AiUsage for Ports {
    async fn take(&self, _: &RequestCtx, _: &AiCall) -> PortResult<Uuid> {
        self.taken.fetch_add(1, Ordering::SeqCst);
        Ok(Uuid::nil())
    }
    async fn settle(&self, _: &RequestCtx, _: Uuid, _: AiUse) -> PortResult<()> {
        Ok(())
    }
}

/// Was the question sent?
async fn sent(first: (ConnectionState, i64), then: (ConnectionState, i64)) -> bool {
    let ports = std::sync::Arc::new(Ports {
        first,
        then,
        reads: AtomicUsize::new(0),
        taken: AtomicUsize::new(0),
    });
    let gate = Gate::new(ports.clone(), vec![Box::new(Simulator)]);
    let ctx = RequestCtx::user(TenantId(Uuid::nil()), ActorId(Uuid::nil()));
    let request = AiRequest {
        feature: "help_chat".into(),
        instructions: String::new(),
        messages: vec![AiMessage {
            speaker: Speaker::Person,
            text: "How?".into(),
        }],
    };
    let r = gate.ask(&ctx, &request).await;
    let sent = ports.taken.load(Ordering::SeqCst) == 1;
    assert_eq!(sent, r.is_ok());
    assert!(sent || r == Err(PortError::refused("ai.not_connected")));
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
        "A KEY NOBODY TESTED WAS USED"
    );
    assert!(!sent((On, 1), (Off, 1)).await);
}
