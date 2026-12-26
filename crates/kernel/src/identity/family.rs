//! Family codes (f-family-code): a 6-digit code that will link a guardian to a person the agency already knows.
//!
//! - [`Kernel::issue_family_code`]: someone who may `edit` a person's record of a table guardians read
//!   (`access.guardian_view`; `identity.family_code_entity` for another table) gets a code for that person, to hand
//!   to the family. A record that names no person yet gets none (`identity.family_code_no_person`): who may be
//!   linked is the pack's rule, never the kernel's. The code is answered once: only its hash is kept, with its
//!   expiry (`identity.family_code_ttl_seconds`), and a new code for the same person closes the open one
//!   (one at a time per person: `PERSON_LOCK`, and the unique index `family_codes_open`).
//!
//! Codes are kept only as an HMAC under the deployment's key (`AP_FAMILY_CODE_KEY`, [`Kernel::with_family_code_key`]):
//! six digits under a plain hash reverse in moments from a dump or a backup, keyed they need a key the database never
//! holds. Without the key family codes are off (`identity.family_codes_off`).
use std::sync::OnceLock;

use hmac::{Hmac, Mac};
use kernel_api::{ActorId, ConfigKey, RecordId, RequestCtx, Value};
use sha2::Sha256;
use uuid::Uuid;

use super::codes::{int, new_code};
use super::refusal;
use crate::db::Param;
use crate::query::Built;
use crate::session::{CONTENDED_RETRIES, Session, unit};
use crate::{Kernel, KernelError, db, query};

/// Seconds a family code stays usable (registry: int, ceiling).
const TTL: ConfigKey = ConfigKey("identity.family_code_ttl_seconds");
/// How many codes an issue draws before it gives up on finding one no open code holds.
const DRAWS: usize = 8;

/// Taken before a person's open code is closed: two issues for one person at once (from two of its records, which
/// may share it) come one after the other, so at most one code stays open (index `family_codes_open` refuses more).
pub(crate) const PERSON_LOCK: &str = "SELECT pg_advisory_xact_lock(hashtextextended($1::uuid::text || '/family_codes/' \
     || $2::uuid::text, 0))";
pub(crate) const CLOSE_OPEN: &str =
    "DELETE FROM family_codes WHERE tenant_id = $1 AND actor_id = $2 AND used_at IS NULL";
pub(crate) const OPEN_BY_HASH: &str = "SELECT id, actor_id FROM family_codes WHERE tenant_id = $1 \
     AND code_hash = $2 AND used_at IS NULL AND expires_at > $3 FOR UPDATE";
pub(crate) const INSERT_FAMILY_CODE: &str = "INSERT INTO family_codes (tenant_id, id, actor_id, code_hash, \
     issued_by, issued_at, expires_at) VALUES ($1, $2, $3, $4, $5, $6, $7)";
/// A family code to hand over: the person it links and the code itself (never stored, never printed).
#[derive(Clone, PartialEq, Eq)]
pub struct IssuedFamilyCode {
    pub person: ActorId,
    pub code: String,
    pub expires_at: chrono::DateTime<chrono::Utc>,
}

impl std::fmt::Debug for IssuedFamilyCode {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("IssuedFamilyCode")
            .field("person", &self.person)
            .field("code", &"******")
            .field("expires_at", &self.expires_at)
            .finish()
    }
}

/// The deployment's key family codes are kept under (`AP_FAMILY_CODE_KEY`), set once for the process.
static KEY: OnceLock<[u8; 32]> = OnceLock::new();

/// The key, or `identity.family_codes_off` when the deployment sets none.
fn key() -> Result<&'static [u8; 32], KernelError> {
    KEY.get()
        .ok_or_else(|| refusal("identity.family_codes_off"))
}

/// The kept form of a code: an HMAC under the deployment's key, the same for every row of a tenant (codes are found
/// by it).
fn hash_of(code: &str) -> Result<String, KernelError> {
    let mut mac = <Hmac<Sha256> as Mac>::new_from_slice(key()?)
        .map_err(|_| KernelError::Config("AP_FAMILY_CODE_KEY: unusable".into()))?;
    mac.update(b"family_code\0");
    mac.update(code.trim().as_bytes());
    Ok(mac
        .finalize()
        .into_bytes()
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect())
}

impl Kernel {
    /// The deployment's key for family codes (`AP_FAMILY_CODE_KEY`): base64 of 32 bytes. One key per process: a
    /// second, other key is refused, as codes kept under the first would no longer be found.
    pub fn with_family_code_key(self, base64_key: &str) -> Result<Self, KernelError> {
        use base64::Engine as _;
        let bad = |why: &str| KernelError::Config(format!("AP_FAMILY_CODE_KEY: {why}"));
        let raw = base64::engine::general_purpose::STANDARD
            .decode(base64_key.trim())
            .map_err(|_| bad("not base64"))?;
        let key: [u8; 32] = raw.try_into().map_err(|_| bad("not 32 bytes"))?;
        if *KEY.get_or_init(|| key) != key {
            return Err(bad("another key is already set"));
        }
        Ok(self)
    }

    /// Issues a family code for the person of `entity`'s record `id`. See the module documentation.
    pub async fn issue_family_code(
        &self,
        ctx: &RequestCtx,
        entity: &str,
        id: RecordId,
    ) -> Result<IssuedFamilyCode, KernelError> {
        unit!(self, ctx, true, |s| self
            .s_issue_family_code(s, ctx, entity, id)
            .await)
    }

    async fn s_issue_family_code(
        &self,
        s: &Session,
        ctx: &RequestCtx,
        entity: &str,
        id: RecordId,
    ) -> Result<IssuedFamilyCode, KernelError> {
        key()?;
        let t = self.exposed(entity)?;
        self.module_gate(&s.tx, ctx.tenant, t).await?;
        // The column of the person attribute guardians read the row by.
        let by = t
            .guardian_view
            .as_ref()
            .and_then(|(by, _)| t.access.as_ref()?.attrs.get(by))
            .map(|a| a.column)
            .ok_or_else(|| refusal("identity.family_code_entity"))?;
        let edit = self.residual(s, ctx, t, "edit")?;
        let rows =
            s.tx.query(&query::select_by_id_for_update(t, ctx.tenant, id.0, &edit)?)
                .await?;
        let rec = db::decode(t, rows.first().ok_or(KernelError::NotFound)?)?;
        // The person is the pack's to link (its rules say who may be): a record with none yet gets no code.
        let Some(Value::Uuid(person)) = rec.get(by).cloned() else {
            return Err(refusal("identity.family_code_no_person"));
        };
        let now = self.clock.now(ctx.tenant);
        let ttl = int(&self.setting_in(&s.tx, ctx.tenant, TTL).await?, TTL)?;
        let key = |sql: &str, params: Vec<Param>| Built {
            sql: sql.to_string(),
            params,
        };
        let tenant = Param::Uuid(ctx.tenant.0);
        s.tx.query(&key(PERSON_LOCK, vec![tenant.clone(), Param::Uuid(person)]))
            .await?;
        s.tx.query(&key(CLOSE_OPEN, vec![tenant.clone(), Param::Uuid(person)]))
            .await?;
        // A code no open code of the agency holds: one code finds one person.
        let mut drawn = None;
        for _ in 0..DRAWS {
            let code = new_code(6);
            let held =
                s.tx.query(&key(
                    OPEN_BY_HASH,
                    vec![
                        tenant.clone(),
                        Param::Text(hash_of(&code)?),
                        Param::Time(now),
                    ],
                ))
                .await?;
            if held.is_empty() {
                drawn = Some(code);
                break;
            }
        }
        let code = drawn.ok_or_else(|| refusal("identity.code_limit"))?;
        let expires_at = now + chrono::Duration::seconds(ttl);
        s.tx.query(&key(
            INSERT_FAMILY_CODE,
            vec![
                tenant,
                Param::Uuid(Uuid::new_v4()),
                Param::Uuid(person),
                Param::Text(hash_of(&code)?),
                Param::Uuid(ctx.actor.0),
                Param::Time(now),
                Param::Time(expires_at),
            ],
        ))
        .await?;
        self.trail(&s.tx, ctx, t, id.0, "family_code", None, None, None)
            .await?;
        Ok(IssuedFamilyCode {
            person: ActorId(person),
            code,
            expires_at,
        })
    }
}

#[cfg(test)]
mod tests {
    /// No kernel lib test sets the key, so this process has none: a code is neither kept nor found.
    #[test]
    fn without_a_key_family_codes_are_off() {
        let kept = super::hash_of("123456");
        assert!(
            matches!(&kept, Err(e) if format!("{e:?}").contains("identity.family_codes_off")),
            "without a key family codes are off: {kept:?}"
        );
    }
}
