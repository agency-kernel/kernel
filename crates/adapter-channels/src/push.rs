//! `push-simulator` (ADR 045 decision 3): a push provider that calls nothing, for tests and demonstrations. It keeps
//! what it was sent, one message per idempotency key, and answers like a push provider: a token the phone gave up
//! (the app was removed) is refused with [`DEVICE_GONE`], which the dispatcher settles by deleting that device.
use std::collections::{BTreeMap, BTreeSet};
use std::sync::Mutex;

use kernel_api::connections::ProviderDecl;
use kernel_api::messaging::{
    ChannelMode, Channels, LookupFuture, Message, Receipt, SendFuture, TextFormat,
};
use kernel_api::{PortError, RequestCtx};

use crate::{key_present, poisoned};

pub const KIND: &str = "push";
pub const ID: &str = "push-simulator";
/// The provider no longer knows the token: that device is gone.
pub const DEVICE_GONE: &str = "push.device_gone";

pub const DECLARATION: ProviderDecl = ProviderDecl {
    kind: KIND,
    id: ID,
    settings: &[],
    secrets: &[],
    hosts: &[],
};

#[derive(Default)]
struct State {
    sent: BTreeMap<String, Message>,
    gone: BTreeSet<String>,
}

/// No `Debug`: it holds tokens.
#[derive(Default)]
pub struct PushSimulator(Mutex<State>);

impl PushSimulator {
    pub fn new() -> Self {
        Self::default()
    }
    /// The phone gave up `token` (the app was removed): every later send to it is refused with [`DEVICE_GONE`].
    pub fn forget(&self, token: &str) {
        if let Ok(mut s) = self.0.lock() {
            s.gone.insert(token.to_string());
        }
    }
    /// What was pushed, one message per idempotency key, in key order.
    pub fn sent(&self) -> Vec<Message> {
        self.0
            .lock()
            .map(|s| s.sent.values().cloned().collect())
            .unwrap_or_default()
    }
    fn receipt(key: &str) -> Receipt {
        Receipt {
            provider_ref: format!("{ID}:{key}"),
        }
    }
}

impl Channels for PushSimulator {
    fn mode(&self) -> ChannelMode {
        ChannelMode::Sandbox
    }
    fn format(&self) -> TextFormat {
        TextFormat::Plain
    }
    fn lookup<'a>(&'a self, _: &'a RequestCtx, key: &'a str) -> LookupFuture<'a> {
        Box::pin(async move {
            let s = self.0.lock().map_err(|_| poisoned())?;
            Ok(s.sent.contains_key(key).then(|| Self::receipt(key)))
        })
    }
    fn send<'a>(&'a self, _: &'a RequestCtx, msg: &'a Message) -> SendFuture<'a> {
        Box::pin(async move {
            key_present(msg)?;
            let Some(token) = msg.address.as_deref() else {
                return Err(PortError::invalid("messaging.address_missing"));
            };
            let mut s = self.0.lock().map_err(|_| poisoned())?;
            if s.gone.contains(token) {
                return Err(PortError::refused(DEVICE_GONE));
            }
            s.sent
                .entry(msg.idempotency_key.clone())
                .or_insert_with(|| msg.clone());
            Ok(Self::receipt(&msg.idempotency_key))
        })
    }
}
