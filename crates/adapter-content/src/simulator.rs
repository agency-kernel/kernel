//! A learning platform that calls nothing: for demonstrations and tests. Its links lead to the test API of this same
//! server (`/test/content/{tenant}`, never in a production build), signed with the agency's key: the page and the time
//! it closes cannot be changed.
use std::fmt::Write;

use kernel_api::connections::{Connection, ConnectionTester, Outcome, ProviderDecl, Tested, Trial};
use kernel_api::secrets::{OpenedSecrets, SecretValue};
use kernel_api::{ConfigKey, DateTime, Reason, Utc};
use ring::hmac;

use crate::service::{Account, Reply, Service};

pub const ID: &str = "content-simulator";
pub const KEY: ConfigKey = ConfigKey("content.simulator_key");
/// The account the platform does not accept, to show what a refused key looks like.
pub const REFUSED_KEY: &str = "refused";

pub const DECLARATION: ProviderDecl = ProviderDecl {
    kind: crate::KIND,
    id: ID,
    settings: &[],
    secrets: &[KEY.0],
    hosts: &[],
    templates: None,
};

pub struct Simulator;

/// Why a link does not open.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Closed {
    /// Not a link this platform made with this key.
    NotOurs,
    Expired,
}

fn signing(key: &SecretValue) -> hmac::Key {
    hmac::Key::new(hmac::HMAC_SHA256, key.expose().as_bytes())
}

fn signed_text(page: &str, until: i64) -> String {
    format!("{until}.{page}")
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().fold(String::new(), |mut s, b| {
        let _ = write!(s, "{b:02x}");
        s
    })
}

fn unhex(s: &str) -> Option<Vec<u8>> {
    if !s.is_ascii() || !s.len().is_multiple_of(2) {
        return None;
    }
    (0..s.len())
        .step_by(2)
        .map(|i| u8::from_str_radix(&s[i..i + 2], 16).ok())
        .collect()
}

/// `text` as one value of an address.
fn encoded(text: &str) -> String {
    text.bytes().fold(String::new(), |mut s, b| {
        if b.is_ascii_alphanumeric() || b"-._~/".contains(&b) {
            s.push(char::from(b));
        } else {
            let _ = write!(s, "%{b:02X}");
        }
        s
    })
}

/// What the platform checks when a link is opened at `now`.
pub fn open(
    key: &SecretValue,
    page: &str,
    until: i64,
    signature: &str,
    now: DateTime<Utc>,
) -> Result<(), Closed> {
    let tag = unhex(signature).ok_or(Closed::NotOurs)?;
    hmac::verify(&signing(key), signed_text(page, until).as_bytes(), &tag)
        .map_err(|_| Closed::NotOurs)?;
    if now.timestamp() >= until {
        return Err(Closed::Expired);
    }
    Ok(())
}

impl Service for Simulator {
    fn declaration(&self) -> ProviderDecl {
        DECLARATION
    }

    fn link<'a>(&'a self, account: Account<'a>, page: &'a str, until: DateTime<Utc>) -> Reply<'a> {
        let until = until.timestamp();
        let tag = hmac::sign(&signing(account.key), signed_text(page, until).as_bytes());
        let url = format!(
            "/test/content/{}?page={}&until={until}&signature={}",
            account.tenant.0,
            encoded(page),
            hex(tag.as_ref())
        );
        Box::pin(async { Ok(url) })
    }
}

impl ConnectionTester for Simulator {
    fn provider(&self) -> &'static str {
        ID
    }

    fn test<'a>(
        &'a self,
        _: &'a Connection,
        secrets: &'a OpenedSecrets,
        _: Option<&'a Trial>,
    ) -> Tested<'a> {
        let known = secrets
            .get(KEY.0)
            .is_some_and(|k| k.expose() != REFUSED_KEY);
        let outcome = if known {
            Outcome::Succeeded
        } else {
            Outcome::Failed(Reason::new("connection.key_refused"))
        };
        Box::pin(async { outcome })
    }
}
