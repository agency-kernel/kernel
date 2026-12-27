//! Family codes (f-family-code): a 6-digit code that links a guardian to a person the agency already knows.
//!
//! - [`Kernel::issue_family_code`]: someone who may `edit` a person's record of a table guardians read
//!   (`access.guardian_view`; `identity.family_code_entity` for another table) gets a code for that person, to hand
//!   to the family. A record that names no person yet gets none (`identity.family_code_no_person`): who may be
//!   linked is the pack's rule, never the kernel's. The code is answered once: only its hash is kept, with its
//!   expiry (`identity.family_code_ttl_seconds`), and a new code for the same person closes the open one
//!   (one at a time per person: `PERSON_LOCK`, and the unique index `family_codes_open`).
//! - [`Kernel::use_family_code`]: a signed-in member acting for themself names one of their own guardian
//!   memberships, as for [`Kernel::add_child`], and the code. Every try counts, at most
//!   `identity.family_code_tries_per_hour` a caller, over all their guardian memberships (`identity.code_limit`); a
//!   code unknown, expired, used, held
//!   by two open codes or naming the caller is `identity.code_invalid`. A right one is used up and its person is
//!   listed in the membership's children, with the caller's trail.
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
/// Tries one caller has in an hour, right or wrong, over all their guardian memberships.
const TRIES: ConfigKey = ConfigKey("identity.family_code_tries_per_hour");
/// How many codes an issue draws before it gives up on finding one no open code holds.
const DRAWS: usize = 8;

/// Taken before a person's open code is closed: two issues for one person at once (from two of its records, which
/// may share it) come one after the other, so at most one code stays open (index `family_codes_open` refuses more).
pub(crate) const PERSON_LOCK: &str = "SELECT pg_advisory_xact_lock(hashtextextended($1::uuid::text || '/family_codes/' \
     || $2::uuid::text, 0))";
pub(crate) const CLOSE_OPEN: &str =
    "DELETE FROM family_codes WHERE tenant_id = $1 AND actor_id = $2 AND used_at IS NULL";
pub(crate) const OPEN_BY_HASH: &str = "SELECT id, actor_id, issued_by, entity, record_id FROM family_codes WHERE tenant_id = $1 \
     AND code_hash = $2 AND used_at IS NULL AND expires_at > $3 FOR UPDATE";
pub(crate) const INSERT_FAMILY_CODE: &str = "INSERT INTO family_codes (tenant_id, id, actor_id, code_hash, \
     issued_by, issued_at, expires_at, entity, record_id) VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9)";
/// The row is locked by `OPEN_BY_HASH` (`FOR UPDATE`): a parallel use waits, then finds it used.
pub(crate) const USE_FAMILY_CODE: &str =
    "UPDATE family_codes SET used_at = $3, used_by = $4 WHERE tenant_id = $1 AND id = $2";
/// Taken before a caller's tries are counted: their tries from several guardian memberships at once cannot pass the
/// count together.
pub(crate) const CALLER_LOCK: &str = "SELECT pg_advisory_xact_lock(hashtextextended($1::uuid::text || \
     '/family_code_tries/' || $2::uuid::text, 0))";
pub(crate) const RECENT_TRIES: &str = "SELECT count(*) FROM family_code_tries WHERE tenant_id = $1 \
     AND actor_id = $2 AND tried_at > $3";
pub(crate) const INSERT_TRY: &str = "INSERT INTO family_code_tries (tenant_id, id, actor_id, membership_id, tried_at) \
     VALUES ($1, $2, $3, $4, $5)";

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

/// The column of the person attribute guardians read `t`'s rows by, if guardians read it.
fn person_column(t: &crate::catalog::Table) -> Option<&'static str> {
    t.guardian_view
        .as_ref()
        .and_then(|(by, _)| t.access.as_ref()?.attrs.get(by))
        .map(|a| a.column)
}

impl Kernel {
    /// Whether `entity`'s record `record` still names `person` by the attribute guardians read it by.
    async fn still_names(
        &self,
        s: &Session,
        ctx: &RequestCtx,
        entity: Option<&str>,
        record: Option<Uuid>,
        person: Uuid,
    ) -> Result<bool, KernelError> {
        let (Some(t), Some(record)) = (entity.and_then(|e| self.catalog.table(e)), record) else {
            return Ok(false);
        };
        let Some(by) = person_column(t) else {
            return Ok(false);
        };
        let rows =
            s.tx.query(&query::select_by_id(
                t,
                ctx.tenant,
                record,
                &crate::access::Residual::Always,
            )?)
            .await?;
        Ok(match rows.first() {
            Some(r) => db::decode(t, r)?.get(by) == Some(&Value::Uuid(person)),
            None => false,
        })
    }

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
        let by = person_column(t).ok_or_else(|| refusal("identity.family_code_entity"))?;
        let edit = self.residual(s, ctx, t, "edit")?;
        let rows =
            s.tx.query(&query::select_by_id_for_update(t, ctx.tenant, id.0, &edit)?)
                .await?;
        let rec = db::decode(t, rows.first().ok_or(KernelError::NotFound)?)?;
        // The person is the pack's to link (its rules say who may be): a record with none yet gets no code.
        let Some(Value::Uuid(person)) = rec.get(by).cloned() else {
            return Err(refusal("identity.family_code_no_person"));
        };
        // Only for a person the issuer reaches wholly, as listing them as a child directly needs
        // (`membership.beyond_reach`): editing one of their records is not reach over all of them.
        if self.reached_wholly(s, ctx, person).await?.is_none() {
            return Err(crate::reach::beyond());
        }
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
                Param::Text(t.name.to_string()),
                Param::Uuid(id.0),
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

    /// Uses `code` for the caller's guardian membership `membership`; returns the person it now lists.
    pub async fn use_family_code(
        &self,
        ctx: &RequestCtx,
        membership: Uuid,
        code: &str,
    ) -> Result<ActorId, KernelError> {
        // Only for oneself: a guardian acting for someone, or a delegate, links no child in their name.
        if ctx.actor != ctx.subject {
            return Err(refusal("identity.not_guardian"));
        }
        // A refused try commits its count (the unit answers `Ok(Err)`).
        let r = unit!(self, ctx, true, |s| self
            .s_use_family_code(s, ctx, membership, code)
            .await);
        r.and_then(|used| used)
    }

    async fn s_use_family_code(
        &self,
        s: &Session,
        ctx: &RequestCtx,
        membership: Uuid,
        code: &str,
    ) -> Result<Result<ActorId, KernelError>, KernelError> {
        key()?;
        let invalid = || Ok(Err(refusal("identity.code_invalid")));
        let (t, g, _) = self.lock_guardian(s, ctx, membership).await?;
        let now = self.clock.now(ctx.tenant);
        let max = int(&self.setting_in(&s.tx, ctx.tenant, TRIES).await?, TRIES)?;
        let tenant = Param::Uuid(ctx.tenant.0);
        // The tries are the caller's, from whichever of their guardian memberships: one count, under their lock.
        let caller = Param::Uuid(ctx.actor.0);
        s.tx.query(&Built {
            sql: CALLER_LOCK.to_string(),
            params: vec![tenant.clone(), caller.clone()],
        })
        .await?;
        let tried: i64 =
            s.tx.query(&Built {
                sql: RECENT_TRIES.to_string(),
                params: vec![
                    tenant.clone(),
                    caller.clone(),
                    Param::Time(now - chrono::Duration::hours(1)),
                ],
            })
            .await?
            .first()
            .map_or(0, |r| r.get(0));
        if tried >= max {
            return Ok(Err(refusal("identity.code_limit")));
        }
        s.tx.query(&Built {
            sql: INSERT_TRY.to_string(),
            params: vec![
                tenant.clone(),
                Param::Uuid(Uuid::new_v4()),
                caller,
                Param::Uuid(membership),
                Param::Time(now),
            ],
        })
        .await?;
        let rows =
            s.tx.query(&Built {
                sql: OPEN_BY_HASH.to_string(),
                params: vec![
                    tenant.clone(),
                    Param::Text(hash_of(code)?),
                    Param::Time(now),
                ],
            })
            .await?;
        let [row] = rows.as_slice() else {
            return invalid();
        };
        let (id, child, issuer): (Uuid, Uuid, Uuid) = (row.get(0), row.get(1), row.get(2));
        // Not for oneself, and not from oneself: staff who also hold a guardian membership do not grant themselves a
        // child, which a direct listing refuses (`membership.self_grant`).
        if child == ctx.actor.0 || issuer == ctx.actor.0 {
            return invalid();
        }
        // The link it was issued for still holds: its record still names the person, and the person is still a
        // member somewhere. A corrected or ended link voids the code.
        let (entity, record): (Option<String>, Option<Uuid>) = (row.get(3), row.get(4));
        if !self
            .still_names(s, ctx, entity.as_deref(), record, child)
            .await?
            || self
                .memberships_of(&s.tx, ctx.tenant, child)
                .await?
                .is_empty()
        {
            return invalid();
        }
        // And the issuer still reaches the person wholly, as at issue: reach that changed since (the person now also
        // at another site, the issuer's role ended) voids the code.
        let by_issuer = RequestCtx::user(ctx.tenant, ActorId(issuer));
        if self.reached_wholly(s, &by_issuer, child).await?.is_none() {
            return invalid();
        }
        s.tx.query(&Built {
            sql: USE_FAMILY_CODE.to_string(),
            params: vec![
                tenant,
                Param::Uuid(id),
                Param::Time(now),
                Param::Uuid(membership),
            ],
        })
        .await?;
        self.list_child(s, ctx, t, g, membership, child).await?;
        Ok(Ok(ActorId(child)))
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
