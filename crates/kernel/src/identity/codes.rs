//! Sign-up codes (f-self-signup): a code of `identity.code_digits` digits sent once to an email address or a phone
//! number, for a person signed in with the identity provider (issuer and subject: `account`) who has no membership yet, so an agency can
//! trust an address the provider has not verified. A code, its tries and its proof belong to that sign-in and address.
//!
//! - [`Kernel::issue_signup_code`]: only where the agency takes sign-ups (else `identity.not_member`, as a request);
//!   a well-formed address; at most `identity.code_sends_per_hour` codes an hour to it, whoever asks
//!   (`identity.code_limit`). Only the code's hash is kept, with its expiry (`identity.code_ttl_seconds`).
//! - [`Kernel::check_signup_code`]: the newest open code of the address. Every try counts; past
//!   `identity.code_attempts_max`, expired, used, unknown or wrong, the answer is the same `identity.code_invalid`. A
//!   right one is used up and gives a one-use proof (kept as a hash) the sign-up takes for the provider's check.
//!
//! A member proving a contact of their own record (kernel `contact_codes`) runs the same two steps, `issue_in` and
//! `check_in`, under an account made of that record.
use kernel_api::{Cause, ConfigKey, PortResult, RequestCtx, TenantId};
use sha2::{Digest, Sha256};
use uuid::Uuid;

use super::refusal;
use crate::db::Param;
use crate::query::Built;
use crate::session::{CONTENDED_RETRIES, unit};
use crate::{Kernel, KernelError};

/// Seconds a code stays valid (registry: int, ceiling; a tenant may shorten it).
const TTL: ConfigKey = ConfigKey("identity.code_ttl_seconds");
/// Wrong codes allowed per code before it is dead.
const ATTEMPTS: ConfigKey = ConfigKey("identity.code_attempts_max");
/// Codes sent to one address in an hour.
const SENDS: ConfigKey = ConfigKey("identity.code_sends_per_hour");
/// Digits of a code.
const DIGITS: ConfigKey = ConfigKey("identity.code_digits");
/// The pack's template of a code message: the variable `code` (text) only; checked at load (`check_signups`).
pub(crate) const CODE_TEMPLATE: &str = "message.identity.code";
/// The channels of the addresses a code proves (`address_of`).
pub(crate) const CODE_CHANNELS: [&str; 2] = ["email", "sms"];

/// Serialises the count and the insert of one address (`$1` tenant, `$2` channel, `$3` address) until commit, so
/// parallel requests cannot all see the same count and pass `identity.code_sends_per_hour` together.
pub(crate) const SEND_LOCK: &str = "SELECT pg_advisory_xact_lock(hashtextextended($1::uuid::text || '/signup_codes/' \
     || $2::text || '/' || $3::text, 0))";
pub(crate) const RECENT_SENDS: &str = "SELECT count(*) FROM signup_codes WHERE tenant_id = $1 AND channel = $2 \
     AND address = $3 AND sent_at > $4";
pub(crate) const INSERT_CODE: &str = "INSERT INTO signup_codes (tenant_id, id, channel, address, code_hash, \
     expires_at, sent_at, account) VALUES ($1, $2, $3, $4, $5, $6, $7, $8)";
pub(crate) const OPEN_CODES: &str = "SELECT id, code_hash FROM signup_codes WHERE tenant_id = $1 \
     AND channel = $2 AND address = $3 AND used_at IS NULL AND expires_at > $4 AND account = $5 \
     ORDER BY sent_at DESC, id";
/// Every try counts, the right one too, before the compare: the row's lock keeps parallel tries within the limit.
pub(crate) const COUNT_ATTEMPT: &str = "UPDATE signup_codes SET attempts = attempts + 1 WHERE tenant_id = $1 \
     AND id = $2 AND attempts < $3 RETURNING id";
pub(crate) const USE_CODE: &str = "UPDATE signup_codes SET used_at = $3, proof_hash = $4 WHERE tenant_id = $1 \
     AND id = $2 AND used_at IS NULL RETURNING id";

/// A code to send: the address in its kept form and the code itself (never stored, never printed: `Debug` hides it).
#[derive(Clone, PartialEq, Eq)]
pub struct IssuedCode {
    pub id: Uuid,
    pub channel: String,
    pub address: String,
    pub code: String,
}

impl std::fmt::Debug for IssuedCode {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("IssuedCode")
            .field("id", &self.id)
            .field("channel", &self.channel)
            .field("address", &self.address)
            .field("code", &"******")
            .finish()
    }
}

/// The address in the form codes are kept under, or `identity.code_address_invalid`: an email address lowercased
/// (the declared `email` format), a phone number as `+` and 8 to 15 digits (spaces, dots and dashes dropped).
pub(crate) fn address_of(channel: &str, address: &str) -> Result<String, KernelError> {
    let bad = || refusal("identity.code_address_invalid");
    match channel {
        "email" => {
            let a = address.trim().to_lowercase();
            if a.len() <= 254 && crate::query::format_ok("email", &a) {
                Ok(a)
            } else {
                Err(bad())
            }
        }
        "sms" => {
            let a: String = address
                .trim()
                .chars()
                .filter(|c| !matches!(c, ' ' | '.' | '-'))
                .collect();
            let digits = a.strip_prefix('+').unwrap_or_default();
            let ok = (8..=15).contains(&digits.len())
                && digits.chars().all(|c| c.is_ascii_digit())
                && !digits.starts_with('0');
            if ok { Ok(a) } else { Err(bad()) }
        }
        _ => Err(bad()),
    }
}

/// A hex SHA-256 of the parts (a code is hashed with its own row id, so two equal codes never share a hash).
pub(crate) fn digest(parts: &[&str]) -> String {
    let mut h = Sha256::new();
    for p in parts {
        h.update(p.as_bytes());
        h.update([0]);
    }
    h.finalize().iter().map(|b| format!("{b:02x}")).collect()
}

/// `digits` random digits (`identity.code_digits`) from the operating system's generator behind every v4 id (its version
/// and variant bytes skipped; the modulo bias is far below 0.01%).
pub(super) fn new_code(digits: usize) -> String {
    let b = Uuid::new_v4().into_bytes();
    let n = u64::from_le_bytes([b[0], b[1], b[2], b[3], b[4], b[5], b[7], b[9]]);
    format!("{:0digits$}", n % 10u64.pow(digits as u32))
}

pub(super) fn int(v: &serde_json::Value, key: ConfigKey) -> Result<i64, KernelError> {
    v.as_i64()
        .ok_or_else(|| KernelError::Config(format!("{} is not a number", key.0)))
}

impl Kernel {
    /// Makes a code for `address` on `channel` in `tenant` for the signed-in `account` and returns it to send once
    /// (the dispatcher's channel adapters; never through the outbox, which keeps its parameters).
    pub async fn issue_signup_code(
        &self,
        tenant: TenantId,
        (issuer, subject): (&str, &str),
        channel: &str,
        address: &str,
    ) -> Result<IssuedCode, KernelError> {
        let address = address_of(channel, address)?;
        let account = digest(&[issuer, subject]);
        let sys = RequestCtx::system(tenant, Cause::Webhook);
        let r = async {
            unit!(self, &sys, true, |s| {
                async {
                    self.takes_signups(&s.tx, tenant).await?;
                    self.issue_in(s, tenant, &account, channel, address.clone())
                        .await
                }
                .await
            })
        }
        .await;
        match r {
            Err(KernelError::UnknownTenant) => Err(refusal("identity.not_member")),
            r => r,
        }
    }

    /// Checks `code` against the newest open code of `address` on `channel`; returns a one-use proof of the address.
    pub async fn check_signup_code(
        &self,
        tenant: TenantId,
        (issuer, subject): (&str, &str),
        channel: &str,
        address: &str,
        code: &str,
    ) -> Result<String, KernelError> {
        let address = address_of(channel, address)?;
        let account = digest(&[issuer, subject]);
        let sys = RequestCtx::system(tenant, Cause::Webhook);
        // A refused try commits its count (the unit answers `Ok(Err)`), then answers `invalid`.
        let r = async {
            unit!(self, &sys, true, |s| {
                async {
                    self.takes_signups(&s.tx, tenant).await?;
                    self.check_in(s, tenant, &account, channel, address.clone(), code)
                        .await
                }
                .await
            })
        }
        .await;
        match r {
            Err(KernelError::UnknownTenant) => Err(refusal("identity.not_member")),
            r => r.and_then(|checked| checked),
        }
    }

    /// `identity.code_sends_per_hour` of the tenant.
    pub(crate) async fn code_sends(
        &self,
        s: &crate::Session,
        tenant: TenantId,
    ) -> Result<i64, KernelError> {
        int(&self.setting_in(&s.tx, tenant, SENDS).await?, SENDS)
    }

    /// Makes a code for `address` (already in its kept form) and `account` in the open unit of work: the hourly count of
    /// the address, then the row. Whoever calls it has checked that this account may ask.
    pub(crate) async fn issue_in(
        &self,
        s: &crate::Session,
        tenant: TenantId,
        account: &str,
        channel: &str,
        address: String,
    ) -> Result<IssuedCode, KernelError> {
        let now = self.clock.now(tenant);
        let sends = self.code_sends(s, tenant).await?;
        let ttl = int(&self.setting_in(&s.tx, tenant, TTL).await?, TTL)?;
        let key = vec![
            Param::Uuid(tenant.0),
            Param::Text(channel.to_string()),
            Param::Text(address.clone()),
        ];
        s.tx.query(&Built {
            sql: SEND_LOCK.to_string(),
            params: key,
        })
        .await?;
        let recent: i64 =
            s.tx.query(&Built {
                sql: RECENT_SENDS.to_string(),
                params: vec![
                    Param::Uuid(tenant.0),
                    Param::Text(channel.to_string()),
                    Param::Text(address.clone()),
                    Param::Time(now - chrono::Duration::hours(1)),
                ],
            })
            .await?
            .first()
            .map_or(0, |r| r.get(0));
        if recent >= sends {
            return Err(refusal("identity.code_limit"));
        }
        let id = Uuid::new_v4();
        let digits = int(&self.setting_in(&s.tx, tenant, DIGITS).await?, DIGITS)?;
        let code = new_code(usize::try_from(digits).unwrap_or(6));
        s.tx.query(&Built {
            sql: INSERT_CODE.to_string(),
            params: vec![
                Param::Uuid(tenant.0),
                Param::Uuid(id),
                Param::Text(channel.to_string()),
                Param::Text(address.clone()),
                Param::Text(digest(&[&id.to_string(), &code])),
                Param::Time(now + chrono::Duration::seconds(ttl)),
                Param::Time(now),
                Param::Text(account.to_string()),
            ],
        })
        .await?;
        Ok(IssuedCode {
            id,
            channel: channel.to_string(),
            address,
            code,
        })
    }

    /// Checks `code` in the open unit of work and uses it up. The inner refusal is an answer to give after a commit: a
    /// refused try has counted.
    pub(crate) async fn check_in(
        &self,
        s: &crate::Session,
        tenant: TenantId,
        account: &str,
        channel: &str,
        address: String,
        code: &str,
    ) -> Result<Result<String, KernelError>, KernelError> {
        let invalid = || refusal("identity.code_invalid");
        let now = self.clock.now(tenant);
        let max = int(&self.setting_in(&s.tx, tenant, ATTEMPTS).await?, ATTEMPTS)?;
        let rows =
            s.tx.query(&Built {
                sql: OPEN_CODES.to_string(),
                params: vec![
                    Param::Uuid(tenant.0),
                    Param::Text(channel.to_string()),
                    Param::Text(address.clone()),
                    Param::Time(now),
                    Param::Text(account.to_string()),
                ],
            })
            .await?;
        let Some(row) = rows.first() else {
            return Ok(Err(invalid()));
        };
        let (id, hash): (Uuid, String) = (row.get(0), row.get(1));
        let counted =
            s.tx.query(&Built {
                sql: COUNT_ATTEMPT.to_string(),
                params: vec![Param::Uuid(tenant.0), Param::Uuid(id), Param::Int8(max)],
            })
            .await?;
        if counted.is_empty() {
            return Ok(Err(invalid()));
        }
        if digest(&[&id.to_string(), code.trim()]) != hash {
            return Ok(Err(invalid()));
        }
        let proof = format!("{}{}", Uuid::new_v4().simple(), Uuid::new_v4().simple());
        let used =
            s.tx.query(&Built {
                sql: USE_CODE.to_string(),
                params: vec![
                    Param::Uuid(tenant.0),
                    Param::Uuid(id),
                    Param::Time(now),
                    Param::Text(digest(&[&proof])),
                ],
            })
            .await?;
        if used.is_empty() {
            return Ok(Err(invalid()));
        }
        Ok(Ok(proof))
    }
}

impl crate::Dispatcher {
    /// Sends a sign-up code now for the signed-in `account` (issuer, subject): the kernel makes it (or refuses),
    /// and it goes out once with the pack's template `CODE_TEMPLATE`, the code as `code`, never through the
    /// outbox (`Dispatcher::send_now`).
    pub async fn send_signup_code(
        &self,
        tenant: TenantId,
        account: (&str, &str),
        channel: &str,
        address: &str,
    ) -> PortResult<()> {
        let issued = self
            .kernel()
            .issue_signup_code(tenant, account, channel, address)
            .await?;
        self.send_code(tenant, issued).await
    }

    /// Sends a made code once, with the pack's template.
    pub(crate) async fn send_code(&self, tenant: TenantId, issued: IssuedCode) -> PortResult<()> {
        let params = serde_json::json!({ "code": issued.code });
        self.send_now(
            tenant,
            issued.id,
            issued.channel,
            issued.address,
            CODE_TEMPLATE,
            params,
        )
        .await
    }
}
