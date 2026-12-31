//! Messaging adapters (ADR 010, 023). Every adapter declares its mode (capture, sandbox, live) and passes the
//! conformance suite ([`conformance`]), run for each of them in this crate's tests; a fitness test fails when an
//! adapter in any crate is missing from that run.
//!
//! - [`CaptureChannels`]: nothing leaves the platform; messages are kept per tenant, one per idempotency key, for
//!   the test API. The dispatcher's default and fallback.
//! - [`NoChannels`]: messaging is off; every send is refused.
//! - [`ProviderStub`]: an in-memory stand-in for a provider in sandbox or live mode (no network). It behaves as a
//!   provider is required to: one effect per idempotency key, live refuses non-production tenants. Tests inject
//!   outages, refusals, timeouts with an unknown result and slow sends with it.
//! - [`http`]: one HTTPS request to a provider, for the adapters that speak HTTP.
//! - [`trial`]: the test of a provider that sends to people.
//! - [`push::Gate`]: the `push` channel over the tenant's connection (ADR 045); `push-simulator` is one provider.
use std::collections::BTreeMap;
use std::future::Future;
use std::pin::Pin;
use std::sync::Mutex;
use std::task::{Context, Poll};
use std::time::{Duration, Instant};

use kernel_api::messaging::{
    ChannelMode, Channels, Environment, LookupFuture, Message, RESULT_UNKNOWN, Receipt, SendFuture,
    TextFormat,
};
use kernel_api::{PortError, PortResult, Reason, RequestCtx, TenantId};

pub mod conformance;
pub mod email;
#[cfg(test)]
mod fakes;
pub mod http;
pub mod provider;
pub mod push;
pub mod simulated;
pub mod sms;
pub mod trial;
pub mod wording;

fn poisoned() -> PortError {
    PortError::Internal("adapter state poisoned".into())
}

fn key_present(m: &Message) -> PortResult<()> {
    if m.idempotency_key.is_empty() {
        return Err(PortError::invalid("messaging.idempotency_key_missing"));
    }
    Ok(())
}

/// Second wall behind the dispatcher's environment rule (GM4).
fn live_only(m: &Message) -> PortResult<()> {
    if m.environment != Environment::Production {
        return Err(PortError::refused("messaging.live_outside_production"));
    }
    Ok(())
}

#[derive(Default)]
struct Captured {
    order: Vec<(TenantId, Message)>,
    keys: std::collections::BTreeSet<String>,
}

#[derive(Default)]
pub struct CaptureChannels {
    sent: Mutex<Captured>,
}

impl CaptureChannels {
    pub fn new() -> Self {
        Self::default()
    }
    /// Messages captured for one tenant, in send order, one per idempotency key.
    pub fn captured(&self, tenant: TenantId) -> Vec<Message> {
        self.sent
            .lock()
            .map(|v| {
                v.order
                    .iter()
                    .filter(|(t, _)| *t == tenant)
                    .map(|(_, m)| m.clone())
                    .collect()
            })
            .unwrap_or_default()
    }
}

fn capture_ref(tenant: TenantId, key: &str) -> String {
    format!("capture:{tenant}/{key}")
}

impl Channels for CaptureChannels {
    fn mode(&self) -> ChannelMode {
        ChannelMode::Capture
    }
    fn format(&self) -> TextFormat {
        TextFormat::Plain
    }
    fn lookup<'a>(&'a self, ctx: &'a RequestCtx, key: &'a str) -> LookupFuture<'a> {
        Box::pin(async move {
            let s = self.sent.lock().map_err(|_| poisoned())?;
            Ok(s.keys
                .contains(&format!("{}/{key}", ctx.tenant))
                .then(|| Receipt {
                    provider_ref: capture_ref(ctx.tenant, key),
                }))
        })
    }
    fn send<'a>(&'a self, ctx: &'a RequestCtx, msg: &'a Message) -> SendFuture<'a> {
        Box::pin(async move {
            key_present(msg)?;
            let mut s = self.sent.lock().map_err(|_| poisoned())?;
            let key = format!("{}/{}", ctx.tenant, msg.idempotency_key);
            if s.keys.insert(key.clone()) {
                s.order.push((ctx.tenant, msg.clone()));
            }
            Ok(Receipt {
                provider_ref: capture_ref(ctx.tenant, &msg.idempotency_key),
            })
        })
    }
}

/// No messaging: every send is refused.
pub struct NoChannels;

impl Channels for NoChannels {
    fn mode(&self) -> ChannelMode {
        ChannelMode::Capture
    }
    fn format(&self) -> TextFormat {
        TextFormat::Plain
    }
    fn lookup<'a>(&'a self, _: &'a RequestCtx, _: &'a str) -> LookupFuture<'a> {
        Box::pin(async { Ok(None) })
    }
    fn send<'a>(&'a self, _: &'a RequestCtx, msg: &'a Message) -> SendFuture<'a> {
        Box::pin(async move {
            key_present(msg)?;
            Err(PortError::Unavailable(Reason::new("channels.not_enabled")))
        })
    }
}

#[derive(Default)]
struct Provider {
    /// Every call that reached the provider, in order (idempotency keys).
    calls: Vec<String>,
    /// One per key: what the provider actually delivered.
    effects: BTreeMap<String, Message>,
    fail_next: usize,
    refuse_all: bool,
    /// The next sends time out after the request: `true` if the provider got it anyway.
    time_out: Vec<bool>,
    delay: Duration,
    /// It has no status API: a lookup never knows.
    no_status: bool,
}

/// Sleeps without a runtime dependency (a helper thread wakes the task).
struct Delay {
    until: Instant,
    started: bool,
}

impl Future for Delay {
    type Output = ();
    fn poll(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<()> {
        let now = Instant::now();
        if now >= self.until {
            return Poll::Ready(());
        }
        if !self.started {
            self.started = true;
            let (w, d) = (cx.waker().clone(), self.until - now);
            std::thread::spawn(move || {
                std::thread::sleep(d);
                w.wake();
            });
        }
        Poll::Pending
    }
}

/// In-memory provider in sandbox or live mode. No network.
pub struct ProviderStub {
    mode: ChannelMode,
    state: Mutex<Provider>,
}

impl ProviderStub {
    /// `mode` is `Sandbox` or `Live` (a capture adapter is [`CaptureChannels`]).
    pub fn new(mode: ChannelMode) -> Self {
        Self {
            mode,
            state: Mutex::new(Provider::default()),
        }
    }
    /// The next `n` sends fail with `Unavailable` (an outage) after reaching the provider.
    pub fn fail_next(&self, n: usize) {
        if let Ok(mut s) = self.state.lock() {
            s.fail_next = n;
        }
    }
    /// The next sends time out after the request was written, one per entry: `true` if the provider got and
    /// delivered the message anyway, `false` if it never arrived. The send returns [`RESULT_UNKNOWN`].
    pub fn time_out_next(&self, arrived: &[bool]) {
        if let Ok(mut s) = self.state.lock() {
            s.time_out = arrived.to_vec();
        }
    }
    /// Every send takes this long (a slow provider), before it reaches the provider.
    pub fn delay(&self, d: Duration) {
        if let Ok(mut s) = self.state.lock() {
            s.delay = d;
        }
    }
    /// It cannot say whether a message arrived: a lookup answers [`RESULT_UNKNOWN`].
    pub fn without_status(&self) {
        if let Ok(mut s) = self.state.lock() {
            s.no_status = true;
        }
    }
    /// Every send is refused for good (for example a number the provider blocks).
    pub fn refuse_all(&self) {
        if let Ok(mut s) = self.state.lock() {
            s.refuse_all = true;
        }
    }
    /// Idempotency keys of every call that reached the provider, in order.
    pub fn calls(&self) -> Vec<String> {
        self.state
            .lock()
            .map(|s| s.calls.clone())
            .unwrap_or_default()
    }
    /// Messages delivered, one per idempotency key.
    pub fn delivered(&self) -> Vec<Message> {
        self.state
            .lock()
            .map(|s| s.effects.values().cloned().collect())
            .unwrap_or_default()
    }
}

impl ProviderStub {
    fn receipt(&self, key: &str) -> Receipt {
        Receipt {
            provider_ref: format!("{}:{key}", self.mode.as_str()),
        }
    }
}

impl Channels for ProviderStub {
    fn mode(&self) -> ChannelMode {
        self.mode
    }
    fn format(&self) -> TextFormat {
        TextFormat::Plain
    }
    fn lookup<'a>(&'a self, _: &'a RequestCtx, key: &'a str) -> LookupFuture<'a> {
        Box::pin(async move {
            let s = self.state.lock().map_err(|_| poisoned())?;
            if s.no_status {
                return Err(PortError::Unavailable(Reason::new(RESULT_UNKNOWN)));
            }
            Ok(s.effects.contains_key(key).then(|| self.receipt(key)))
        })
    }
    fn send<'a>(&'a self, _: &'a RequestCtx, msg: &'a Message) -> SendFuture<'a> {
        Box::pin(async move {
            key_present(msg)?;
            let delay = self.state.lock().map_err(|_| poisoned())?.delay;
            if !delay.is_zero() {
                Delay {
                    until: Instant::now() + delay,
                    started: false,
                }
                .await;
            }
            if self.mode == ChannelMode::Live {
                live_only(msg)?;
            }
            let mut s = self.state.lock().map_err(|_| poisoned())?;
            s.calls.push(msg.idempotency_key.clone());
            if s.refuse_all {
                return Err(PortError::refused("messaging.provider_refused"));
            }
            if s.fail_next > 0 {
                s.fail_next -= 1;
                return Err(PortError::Unavailable(Reason::new(
                    "messaging.provider_unavailable",
                )));
            }
            if !s.time_out.is_empty() {
                if s.time_out.remove(0) {
                    s.effects
                        .entry(msg.idempotency_key.clone())
                        .or_insert_with(|| msg.clone());
                }
                return Err(PortError::Unavailable(Reason::new(RESULT_UNKNOWN)));
            }
            s.effects
                .entry(msg.idempotency_key.clone())
                .or_insert_with(|| msg.clone());
            Ok(self.receipt(&msg.idempotency_key))
        })
    }
}

#[cfg(test)]
mod tests;
