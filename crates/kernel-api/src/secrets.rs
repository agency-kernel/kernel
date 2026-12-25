//! Tenant secrets as adapters see them (ADR 034 decision 5): the value of a tenant's provider secret, opened by the
//! kernel in the tenant's own session at the moment an adapter sends with it. This file is the only place of the
//! contract that names a `SecretValue` (fitness `secrets.rs`): no record, event, outbox payload or response holds one.
use std::collections::BTreeMap;
use std::future::Future;

use crate::{PortResult, RequestCtx};

/// A secret's value in clear, only between the store and the adapter that sends with it. No `Clone`, `Serialize` or
/// `Display`, and a redacted `Debug`: it cannot reach a record, a response, an event or a log line by accident. Its
/// bytes are wiped when it drops.
pub struct SecretValue(String);

impl SecretValue {
    pub fn new(value: impl Into<String>) -> Self {
        Self(value.into())
    }

    /// The value, for the one call that sends with it.
    pub fn expose(&self) -> &str {
        &self.0
    }
}

impl Drop for SecretValue {
    /// Overwrites the bytes before they are freed. Std only (this crate's dependencies stay few, see
    /// `kernel_api_has_no_database_types`); `black_box` keeps the write from being optimized away.
    fn drop(&mut self) {
        let mut bytes = std::mem::take(&mut self.0).into_bytes();
        bytes.fill(0);
        std::hint::black_box(&bytes);
    }
}

impl std::fmt::Debug for SecretValue {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("SecretValue(<redacted>)")
    }
}

/// The secrets of one provider, opened by the kernel for one test of its connection (ADR 037 decision 3). As a
/// [`SecretValue`]: no `Clone`, a redacted `Debug`.
#[derive(Debug, Default)]
pub struct OpenedSecrets(BTreeMap<String, SecretValue>);

impl OpenedSecrets {
    pub fn new(values: impl IntoIterator<Item = (String, SecretValue)>) -> Self {
        Self(values.into_iter().collect())
    }

    pub fn get(&self, name: &str) -> Option<&SecretValue> {
        self.0.get(name)
    }
}

/// The tenant's secrets, read by an adapter at send time.
pub trait Secrets: Send + Sync {
    /// The value of the tenant's declared secret key `name` (the tenant is `ctx`'s). `None`: it is not set, or the
    /// deployment stores no secrets ("not connected"). An error: the name is not a tenant secret key, or the stored
    /// value does not open (another key, a moved or changed row): the provider reads as failing.
    fn secret_for(
        &self,
        ctx: &RequestCtx,
        name: &str,
    ) -> impl Future<Output = PortResult<Option<SecretValue>>> + Send;
}

impl<T: Secrets> Secrets for std::sync::Arc<T> {
    fn secret_for(
        &self,
        ctx: &RequestCtx,
        name: &str,
    ) -> impl Future<Output = PortResult<Option<SecretValue>>> + Send {
        (**self).secret_for(ctx, name)
    }
}
