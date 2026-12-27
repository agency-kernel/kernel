//! A tenant's connection, key and settings for the tests of the gates.
use std::sync::{Arc, Mutex};

use kernel_api::connections::{Connection, ConnectionState, Connections, Outcome, SettingValue};
use kernel_api::secrets::{SecretValue, Secrets};
use kernel_api::{ConfigKey, PortError, PortResult, RequestCtx, Settings, Uuid, targets};

pub type Read = Option<(ConnectionState, i64)>;

/// A tenant whose connection reads as `first`, then as `then`.
#[derive(Clone)]
pub struct Ports {
    provider: &'static str,
    /// Its text settings.
    pub settings: Vec<(&'static str, String)>,
    first: Read,
    then: Read,
    reads: Arc<Mutex<usize>>,
    pub reports: Arc<Mutex<Vec<Outcome>>>,
}

pub fn ports(provider: &'static str, first: Read, then: Read) -> Ports {
    Ports {
        provider,
        settings: vec![],
        first,
        then,
        reads: Arc::default(),
        reports: Arc::default(),
    }
}

impl Connections for Ports {
    async fn connection(&self, _: &RequestCtx, kind: &str) -> PortResult<Option<Connection>> {
        let mut n = self.reads.lock().unwrap();
        *n += 1;
        let read = if *n % 2 == 1 { self.first } else { self.then };
        Ok(read.map(|(state, version)| Connection {
            kind: kind.into(),
            provider: self.provider.into(),
            state,
            version,
            settings: (self.settings.iter())
                .map(|(k, v)| (k.to_string(), SettingValue::Text(v.clone())))
                .collect(),
        }))
    }
    async fn connections(&self, _: &RequestCtx) -> PortResult<Vec<Connection>> {
        Ok(vec![])
    }
    async fn report(&self, _: &RequestCtx, _: &str, _: i64, o: Outcome) -> PortResult<()> {
        self.reports.lock().unwrap().push(o);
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
    ) -> PortResult<kernel_api::Json> {
        Ok(match key.0 {
            "sms.country_code" => "33".into(),
            "sms.allowed_prefixes" => vec!["+336", "+1555"].into(),
            "email.provider_templates" => vec!["message.other=11", "message.sample=22"].into(),
            _ => 40.into(),
        })
    }
    async fn setting_at(
        &self,
        ctx: &RequestCtx,
        key: ConfigKey,
        _: Uuid,
    ) -> PortResult<kernel_api::Json> {
        self.setting(ctx, key).await
    }
}

pub const ON: Read = Some((ConnectionState::On, 1));

/// Whether it is tried again, and the reason.
pub fn code<T: std::fmt::Debug>(r: PortResult<T>) -> (bool, String) {
    let e = r.expect_err("an error");
    (matches!(e, PortError::Unavailable(_)), e.reason().code)
}
