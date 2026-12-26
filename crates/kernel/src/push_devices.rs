//! A person's own push devices (ADR 045): `GET`, `PUT` and `DELETE /v1/me/devices`. A device is a contact point of
//! channel `push`, registered by the person signed in on it, for themself only.
//!
//! - **Whose:** the session's actor, never a field of the request. Only a person signed in for themself: a caller
//!   acting for someone and a system cause are refused. A support session never gets here: it reads only through
//!   `support_list` and `support_get`. Cedar `view` or `edit` on the caller's own `Devices` decides the rest.
//! - **One token, one person:** registering a token or a device id that another row of the tenant holds deletes that
//!   row in the same transaction (a shared phone gets the last signed-in person's messages, never the one before's).
//!   Registrations of one token wait for each other (`TOKEN_LOCK`), so two at once leave one row.
//! - **The most recently seen device is the one used:** it is the person's only `preferred` push point, and the
//!   dispatcher takes the preferred point first. At most `messaging.push_max_devices` per person: one more removes
//!   the device seen least recently.
//! - **No token leaves:** the list answers the device id, its platform and when it was last seen.
use kernel_api::{Cause, PortResult, Reason, RequestCtx};
use serde_json::{Value as J, json};
use uuid::Uuid;

use crate::db::Param;
use crate::query::Binder;
use crate::{Kernel, KernelError, Session};

/// The channel of a device's contact point.
pub(crate) const PUSH: &str = "push";
/// The platforms a device registers from.
const PLATFORMS: [&str; 3] = ["ios", "android", "web"];

/// Registrations of one token (`$2`) in a tenant (`$1`) wait for each other until commit.
pub(crate) const TOKEN_LOCK: &str = "SELECT pg_advisory_xact_lock(hashtextextended($1::uuid::text || '/kernel/push_token/' || $2, 0))";
/// Another row holding the token `$2` or the device id `$3` goes: the token moves to the caller (`$4`). One's own
/// row of that id stays, to be updated.
pub(crate) const MOVE_DEVICE: &str = "DELETE FROM contact_points WHERE tenant_id = $1 AND channel = 'push' \
     AND ((value = $2 AND id <> $3) OR (id = $3 AND party_id <> $4))";
/// The caller's (`$4`) device `$3` with token `$2`, platform `$5`, purposes `$6`, seen now: verified by the session.
/// An id held on another channel (an email or a phone point) is never rewritten: no row comes back.
pub(crate) const PUT_DEVICE: &str = "INSERT INTO contact_points \
     (tenant_id, id, party_id, channel, value, verified, purposes, platform, seen_at) \
     VALUES ($1, $3, $4, 'push', $2, true, $6, $5, now()) \
     ON CONFLICT (tenant_id, id) DO UPDATE SET value = EXCLUDED.value, purposes = EXCLUDED.purposes, \
     platform = EXCLUDED.platform, seen_at = EXCLUDED.seen_at \
     WHERE contact_points.party_id = EXCLUDED.party_id AND contact_points.channel = 'push' RETURNING id";
/// The person's (`$2`) devices beyond the `$3` seen last go.
pub(crate) const TRIM_DEVICES: &str = "DELETE FROM contact_points WHERE tenant_id = $1 AND id IN (\
     SELECT id FROM contact_points WHERE tenant_id = $1 AND channel = 'push' AND party_id = $2 \
     ORDER BY seen_at DESC NULLS LAST, id OFFSET $3)";
/// The person's (`$2`) device seen last is their only preferred push point.
pub(crate) const PREFER_LATEST: &str = "UPDATE contact_points c SET preferred = (c.id IS NOT DISTINCT FROM (\
     SELECT l.id FROM contact_points l WHERE l.tenant_id = $1 AND l.channel = 'push' AND l.party_id = $2 \
     ORDER BY l.seen_at DESC NULLS LAST, l.id LIMIT 1)) \
     WHERE c.tenant_id = $1 AND c.channel = 'push' AND c.party_id = $2";
/// The person's (`$2`) device `$3` goes.
pub(crate) const DELETE_DEVICE: &str = "DELETE FROM contact_points WHERE tenant_id = $1 AND channel = 'push' AND party_id = $2 AND id = $3";
/// Every device of the person `$2` goes (their last membership ended).
pub(crate) const DELETE_DEVICES: &str =
    "DELETE FROM contact_points WHERE tenant_id = $1 AND channel = 'push' AND party_id = $2";
/// The person's (`$2`) device of token `$3` goes: the provider no longer knows it (ADR 045 decision 4).
pub(crate) const GONE_DEVICE: &str = "DELETE FROM contact_points WHERE tenant_id = $1 AND channel = 'push' AND party_id = $2 AND value = $3";
/// The refusal of a push provider for a token the phone gave up.
pub(crate) const DEVICE_GONE: &str = "push.device_gone";
/// The person's (`$2`) devices, seen last first: never the token.
pub(crate) const LIST_DEVICES: &str = "SELECT id, platform, seen_at FROM contact_points \
     WHERE tenant_id = $1 AND channel = 'push' AND party_id = $2 ORDER BY seen_at DESC NULLS LAST, id";

pub(crate) fn static_sql() -> Vec<&'static str> {
    vec![
        TOKEN_LOCK,
        MOVE_DEVICE,
        GONE_DEVICE,
        PUT_DEVICE,
        TRIM_DEVICES,
        PREFER_LATEST,
        DELETE_DEVICE,
        DELETE_DEVICES,
        LIST_DEVICES,
    ]
}

fn bad(field: &str, format: &str) -> KernelError {
    KernelError::Invalid(
        Reason::new("field.bad_format")
            .with("field", field)
            .with("format", format),
    )
}

/// A token as a device sends it: printable ASCII without spaces, at most `max` bytes
/// (`messaging.push_token_max_bytes`).
fn token_ok(t: &str, max: usize) -> bool {
    !t.is_empty() && t.len() <= max && t.bytes().all(|b| b.is_ascii_graphic())
}

impl Kernel {
    /// Cedar `action` on the caller's own `Devices`, for a person signed in for themself only; else `Forbidden`.
    async fn devices_session(
        &self,
        ctx: &RequestCtx,
        action: &str,
    ) -> Result<(Session, Vec<String>), KernelError> {
        if ctx.cause != Cause::User || ctx.subject != ctx.actor {
            return Err(KernelError::Forbidden);
        }
        let now = self.clock.now(ctx.tenant).timestamp();
        let s = self.open(ctx, action == "edit").await?;
        if !s
            .engine
            .devices_allowed(ctx.tenant, ctx.actor, &s.principal, action, now)
        {
            let _ = s.tx.rollback().await;
            return Err(KernelError::Forbidden);
        }
        // Push is off when the pack declares no push channel: every route says so, after who may ask.
        let Some(purposes) = self.config.as_ref().and_then(|c| c.messaging.push.clone()) else {
            let _ = s.tx.rollback().await;
            return Err(KernelError::Refused(Reason::new("push.not_enabled")));
        };
        Ok((s, purposes))
    }

    /// The caller's own devices, seen last first: `{ device, platform, seen_at }`, never a token.
    pub async fn devices(&self, ctx: &RequestCtx) -> PortResult<J> {
        let (s, _) = self.devices_session(ctx, "view").await?;
        let r = async {
            let mut b = Binder::new(ctx.tenant);
            b.bind(Param::Uuid(ctx.actor.0));
            let rows = s.tx.query(&b.finish(LIST_DEVICES.to_string())).await?;
            let list: Vec<J> = rows
                .iter()
                .map(|r| {
                    let id: Uuid = r.get(0);
                    let platform: Option<String> = r.get(1);
                    let seen: Option<chrono::DateTime<chrono::Utc>> = r.get(2);
                    json!({ "device": id, "platform": platform, "seen_at": seen })
                })
                .collect();
            Ok(J::Array(list))
        }
        .await;
        Ok(self.finish(s, r).await?)
    }

    /// Registers (or refreshes) the caller's device `device` with `token` from `platform`, and answers their list.
    pub async fn put_device(
        &self,
        ctx: &RequestCtx,
        device: Uuid,
        token: &str,
        platform: &str,
    ) -> PortResult<J> {
        let (s, purposes) = self.devices_session(ctx, "edit").await?;
        let r = async {
            if !token_ok(token, self.limits.push_token) {
                return Err(bad("token", "push_token"));
            }
            if !PLATFORMS.contains(&platform) {
                return Err(bad("platform", "push_platform"));
            }
            let run = |sql: &str, extra: Vec<Param>| {
                let mut b = Binder::new(ctx.tenant);
                for p in extra {
                    b.bind(p);
                }
                b.finish(sql.to_string())
            };
            let me = Param::Uuid(ctx.actor.0);
            let tok = || Param::Text(token.to_string());
            s.tx.query(&run(TOKEN_LOCK, vec![tok()])).await?;
            s.tx.query(&run(
                MOVE_DEVICE,
                vec![tok(), Param::Uuid(device), me.clone()],
            ))
            .await?;
            let put = run(
                PUT_DEVICE,
                vec![
                    tok(),
                    Param::Uuid(device),
                    me.clone(),
                    Param::Text(platform.to_string()),
                    Param::Json(json!(purposes)),
                ],
            );
            if s.tx.query(&put).await?.is_empty() {
                // The id is a contact point on another channel: refused alike for one's own and anyone's.
                return Err(KernelError::Refused(Reason::new("push.device_taken")));
            }
            let max = Param::Int8(self.limits.push_devices);
            s.tx.query(&run(TRIM_DEVICES, vec![me.clone(), max]))
                .await?;
            s.tx.query(&run(PREFER_LATEST, vec![me])).await?;
            Ok(())
        }
        .await;
        self.finish(s, r).await?;
        self.devices(ctx).await
    }

    /// Removes the caller's device `device` (none: nothing changes), and answers their list.
    pub async fn delete_device(&self, ctx: &RequestCtx, device: Uuid) -> PortResult<J> {
        let (s, _) = self.devices_session(ctx, "edit").await?;
        let r = async {
            for (sql, extra) in [
                (DELETE_DEVICE, Some(Param::Uuid(device))),
                (PREFER_LATEST, None),
            ] {
                let mut b = Binder::new(ctx.tenant);
                b.bind(Param::Uuid(ctx.actor.0));
                if let Some(p) = extra {
                    b.bind(p);
                }
                s.tx.query(&b.finish(sql.to_string())).await?;
            }
            Ok(())
        }
        .await;
        self.finish(s, r).await?;
        self.devices(ctx).await
    }
}

impl Kernel {
    /// The provider refused `token` of `party` as gone: that device goes, and the device seen last of the rest is the
    /// preferred one. A system write of the dispatcher, after the send.
    pub(crate) async fn device_gone(
        &self,
        tenant: kernel_api::TenantId,
        party: Uuid,
        token: &str,
    ) -> Result<(), KernelError> {
        let tx = self.begin(tenant, true).await?;
        for (sql, token) in [(GONE_DEVICE, Some(token)), (PREFER_LATEST, None)] {
            let mut b = Binder::new(tenant);
            b.bind(Param::Uuid(party));
            if let Some(t) = token {
                b.bind(Param::Text(t.to_string()));
            }
            tx.query(&b.finish(sql.to_string())).await?;
        }
        tx.commit().await
    }
}

/// Every push device of `party` goes, in the caller's transaction (their last membership of the tenant ended).
pub(crate) async fn delete_all(
    tx: &crate::db::tx::TenantTx,
    tenant: kernel_api::TenantId,
    party: Uuid,
) -> Result<(), KernelError> {
    let mut b = Binder::new(tenant);
    b.bind(Param::Uuid(party));
    tx.query(&b.finish(DELETE_DEVICES.to_string())).await?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::token_ok;

    #[test]
    fn a_token_is_printable_and_bounded() {
        let max = 4096;
        assert!(token_ok("fcm:APA91b-x_y.z", max));
        assert!(!token_ok("", max));
        assert!(!token_ok("has space", max));
        assert!(!token_ok("line\nbreak", max));
        assert!(!token_ok(&"a".repeat(max + 1), max));
        assert!(token_ok(&"a".repeat(max), max));
    }
}
