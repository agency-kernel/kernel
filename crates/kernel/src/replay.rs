//! Command replay keys (planning step 10, T6): a client sends `Idempotency-Key` with a command; the same command
//! sent again with that key within `command.replay_window_minutes` answers the first result and writes, plans and
//! sends nothing. The key is kept in the transaction of the write it belongs to, so a write and its key commit
//! together or not at all: a refused or rolled-back command leaves no key, and a retry runs again. Two requests
//! racing on one key are serialised by the unique index (the second waits for the first to commit, then reads its
//! result). Keys are per actor: one caller can never read another caller's result by reusing their key. The same
//! key with a different command, record, inputs or fields is refused with `command.replay_mismatch`. A key is
//! deleted after its window (`crate::copies`): it holds a whole record. A key names
//! the command, not the route: `/v1/commands/...` and `/v1/records/.../{command}` with the same command, record,
//! inputs and fields share it, and each route wraps the stored record in its own body. A replay is answered only to
//! a caller who still sees the record (re-read under their view, else `record.not_found`).
use kernel_api::{
    ConfigKey, Dir, ListQuery, Op, PortError, Reason, Record, RecordId, RequestCtx, Uuid, Value,
    settings,
};

use crate::access::Residual;
use crate::browse::record_json;
use crate::session::{CONTENDED_RETRIES, unit};
use crate::{Kernel, KernelError, db, query};

/// The kernel's replay ledger (`catalog::kernel_tables`).
pub(crate) const TABLE: &str = "command_replays";
/// How long a key answers with its first result (declared, bounded).
pub(crate) const WINDOW: ConfigKey = ConfigKey("command.replay_window_minutes");
/// Longest key accepted (characters; declared, bounded).
pub(crate) const KEY_MAX: ConfigKey = ConfigKey("command.replay_key_max_length");

/// What a keyed command answered.
#[derive(Debug, Clone, PartialEq)]
pub struct Once {
    /// The record as the edge returns it (`record_json`): the first result on a replay.
    pub record: serde_json::Value,
    /// The record as it is now, read under the caller's view: the row written on the first run, the row re-read
    /// on a replay.
    pub current: Record,
    /// Whether the command ran now (false: a replay, nothing written).
    pub ran: bool,
}

impl Once {
    pub fn replayed(&self) -> bool {
        !self.ran
    }
}

/// What the key stands for: the same key must always mean the same command.
fn fingerprint(entity: &str, id: RecordId, name: &str, inputs: &Record, fields: &Record) -> String {
    format!(
        "{entity}/{}/{name}/{}/{}",
        id.0,
        record_json(inputs),
        record_json(fields)
    )
}

/// An expired key was purged between two statements (`crate::copies`): the command starts again, and takes the key.
fn gone() -> KernelError {
    KernelError::Contended("replay key purged meanwhile".into())
}

pub(crate) fn check_key(key: &str, max: i64) -> Result<(), PortError> {
    let len = i64::try_from(key.chars().count()).unwrap_or(i64::MAX);
    if key.is_empty() || len > max || key.chars().any(char::is_control) {
        return Err(PortError::Invalid(
            Reason::new("command.replay_key_invalid").with("max", max),
        ));
    }
    Ok(())
}

impl Kernel {
    /// A blueprint command under a replay key (see the module doc). Everything else is `Records::command`.
    #[allow(clippy::too_many_arguments)]
    pub async fn command_once(
        &self,
        ctx: &RequestCtx,
        key: &str,
        entity: &str,
        id: RecordId,
        name: &str,
        inputs: Record,
        fields: Record,
    ) -> Result<Once, PortError> {
        check_key(key, settings::int(self, ctx, KEY_MAX).await?)?;
        let window = settings::int(self, ctx, WINDOW).await?;
        let print = fingerprint(entity, id, name, &inputs, &fields);
        let out: Result<Once, KernelError> = unit!(self, ctx, true, |s| async {
            let t = self.internal(TABLE)?;
            // Whose key it is: keys are per actor.
            let owner = Value::Uuid(ctx.actor.0);
            let now = self.clock.now(ctx.tenant);
            let row = Record::from([
                ("id".to_string(), Value::Uuid(Uuid::now_v7())),
                ("actor_id".to_string(), owner.clone()),
                ("replay_key".to_string(), Value::Text(key.to_string())),
                ("fingerprint".to_string(), Value::Text(print.clone())),
                ("created_at".to_string(), Value::Time(now)),
            ]);
            let (ins, new_id) = query::insert(t, ctx.tenant, &row)?;
            let inserted = !s
                .tx
                .query(&query::ignoring_duplicates(ins))
                .await?
                .is_empty();
            let slot = if inserted {
                new_id
            } else {
                // The key is held: by a committed write (the unique index made a racing request wait for it).
                let q = ListQuery::default()
                    .filter("actor_id", Op::Eq, owner.clone())
                    .filter("replay_key", Op::Eq, Value::Text(key.to_string()))
                    .order("id", Dir::Asc)
                    .limit(1);
                let found =
                    s.tx.query(&query::select_list(
                        t,
                        ctx.tenant,
                        &q,
                        &Residual::Always,
                        self.limits.list,
                    )?)
                    .await?;
                let first = found.first().ok_or_else(gone)?;
                let held = db::decode(t, first)?;
                let Some(Value::Uuid(held_id)) = held.get("id").cloned() else {
                    return Err(KernelError::Db("replay row without id".into()));
                };
                // Lock it: an expired key is taken over by one request only.
                let locked =
                    s.tx.query(&query::select_by_id_for_update(
                        t,
                        ctx.tenant,
                        held_id,
                        &Residual::Always,
                    )?)
                    .await?;
                let held = db::decode(t, locked.first().ok_or_else(gone)?)?;
                let fresh = matches!(held.get("created_at"),
                    Some(Value::Time(at)) if *at + chrono::TimeDelta::minutes(window) > now);
                if fresh {
                    if held.get("fingerprint") != Some(&Value::Text(print.clone())) {
                        return Err(KernelError::Invalid(Reason::new("command.replay_mismatch")));
                    }
                    return match held.get("result") {
                        Some(Value::Json(j)) => Ok(Once {
                            record: j.clone(),
                            current: Record::new(),
                            ran: false,
                        }),
                        _ => Err(KernelError::Db("replay key without result".into())),
                    };
                }
                // Expired: the key starts again for this command.
                let renew = Record::from([
                    ("fingerprint".to_string(), Value::Text(print.clone())),
                    ("created_at".to_string(), Value::Time(now)),
                    ("result".to_string(), Value::Null),
                ]);
                s.tx.query(&query::update(
                    t,
                    ctx.tenant,
                    held_id,
                    &renew,
                    &Residual::Always,
                )?)
                .await?;
                held_id
            };
            let rec = self
                .s_command(s, ctx, entity, id, name, inputs.clone(), fields.clone())
                .await?;
            let json = record_json(&rec);
            let done = Record::from([("result".to_string(), Value::Json(json.clone()))]);
            s.tx.query(&query::update(
                t,
                ctx.tenant,
                slot,
                &done,
                &Residual::Always,
            )?)
            .await?;
            Ok(Once {
                record: json,
                current: rec,
                ran: true,
            })
        }
        .await);
        let once = out.map_err(PortError::from)?;
        if once.ran {
            return Ok(once);
        }
        // A replay answers only a caller who still sees the record (C33): a record moved out of their view since is
        // `record.not_found`, never its stored first result.
        let current = kernel_api::Records::get(self, ctx, entity, id).await?;
        Ok(Once { current, ..once })
    }
}
