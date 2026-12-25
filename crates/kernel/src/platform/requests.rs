//! Operators invited and removed (ADR 029 item 1). A platform admin asks, a second one confirms: always for an invitation,
//! and for the removal of a platform admin. Any other operator's removal takes effect at once, since it only takes away.
//!
//! - **An invitation makes an operator of one address**: whoever signs in at the operators' project with that address,
//!   verified by the provider, once, before it lapses. The confirming admin sees the address and the role.
//! - **The database decides too** (the migration's trigger): the app role adds no operator without an invitation two live
//!   platform admins stand behind, and removes no platform admin when fewer than two would remain, since nobody could then
//!   confirm anything. An invitation dies with either admin who stood behind it.
//! - The first two platform admins are added by the database owner (docs/deploy.md).
use kernel_api::{ConfigKey, PortResult, Reason, Utc};
use tokio_postgres::Row;
use uuid::Uuid;

use super::audit::{Why, append_platform};
use super::tx::PlatformTx;
use super::{Operator, access};
use crate::error::refused;
use crate::{DbResult, Kernel, KernelError};

/// Emitted by `kernel::schema` after the operators; the same text as the migration.
pub(crate) const REQUESTS_SQL: &str = r#"-- Requests to add or remove a platform operator (ADR 029 item 1). A request without a target adds whoever holds an address; one
-- with a target removes that operator. The database holds what no code may loosen: nobody confirms their own request, nobody
-- becomes an operator without a request two platform admins stand behind, and two platform admins always remain.
CREATE TABLE IF NOT EXISTS operator_requests (
  id uuid PRIMARY KEY,
  operator_id uuid REFERENCES platform_operators (id),
  email text NOT NULL CHECK (btrim(email) <> ''),
  role text NOT NULL,
  reason text NOT NULL CHECK (btrim(reason) <> ''),
  requested_by uuid NOT NULL REFERENCES platform_operators (id),
  requested_email text NOT NULL,
  requested_at timestamptz NOT NULL DEFAULT now(),
  lapses_at timestamptz NOT NULL,
  approved_by uuid REFERENCES platform_operators (id),
  approved_email text,
  approved_at timestamptz,
  ended_at timestamptz,
  ended_by uuid REFERENCES platform_operators (id),
  used_at timestamptz,
  CONSTRAINT operator_requests_second CHECK (approved_by IS NULL OR approved_by <> requested_by),
  CONSTRAINT operator_requests_approved CHECK ((approved_by IS NULL) = (approved_at IS NULL)),
  CONSTRAINT operator_requests_ended CHECK ((ended_at IS NULL) = (ended_by IS NULL) AND (ended_at IS NULL OR used_at IS NULL))
);
CREATE INDEX IF NOT EXISTS operator_requests_newest ON operator_requests (requested_at DESC, id DESC);
REVOKE ALL ON operator_requests FROM kernel_app;
GRANT SELECT, INSERT ON operator_requests TO kernel_app;
GRANT UPDATE (approved_by, approved_email, approved_at, lapses_at, ended_at, ended_by, used_at)
  ON operator_requests TO kernel_app;
-- The request an operator came in by, used once. The row of a former operator stays; the same account may be added anew.
ALTER TABLE platform_operators ADD COLUMN IF NOT EXISTS request_id uuid UNIQUE REFERENCES operator_requests (id);
ALTER TABLE platform_operators DROP CONSTRAINT IF EXISTS platform_operators_issuer_subject_key;
CREATE UNIQUE INDEX IF NOT EXISTS platform_operators_one_live ON platform_operators (issuer, subject)
  WHERE removed_at IS NULL;
GRANT INSERT (id, issuer, subject, email, role, request_id) ON platform_operators TO kernel_app;
GRANT UPDATE (removed_at) ON platform_operators TO kernel_app;
-- Everyone but the table's owner adds and removes operators through a request. One at a time, so two removals cannot
-- each count the other's admin as remaining.
CREATE OR REPLACE FUNCTION platform_operators_guard() RETURNS trigger LANGUAGE plpgsql
  SET search_path = pg_catalog, public AS $$
DECLARE r operator_requests;
BEGIN
  IF pg_has_role(current_user, (SELECT relowner FROM pg_class WHERE oid = TG_RELID), 'MEMBER') THEN
    RETURN NEW;
  END IF;
  PERFORM pg_advisory_xact_lock(hashtextextended('platform.operators', 0));
  IF TG_OP = 'INSERT' THEN
    SELECT * INTO r FROM operator_requests WHERE id = NEW.request_id AND operator_id IS NULL
      AND email = NEW.email AND role = NEW.role;
  ELSE
    SELECT * INTO r FROM operator_requests WHERE operator_id = NEW.id AND OLD.removed_at IS NULL
      AND NEW.removed_at IS NOT NULL AND ended_at IS NULL AND used_at IS NULL AND lapses_at > now()
      ORDER BY approved_at DESC NULLS LAST LIMIT 1;
  END IF;
  IF r.id IS NULL OR r.ended_at IS NOT NULL OR r.used_at IS NOT NULL OR r.lapses_at <= now()
    OR NOT EXISTS (SELECT 1 FROM platform_operators o WHERE o.id = r.requested_by AND o.removed_at IS NULL
      AND o.role = 'platform_admin') THEN
    RAISE EXCEPTION 'no valid request for this operator' USING CONSTRAINT = 'platform_operators_request';
  END IF;
  IF (TG_OP = 'INSERT' OR NEW.role = 'platform_admin')
    AND NOT EXISTS (SELECT 1 FROM platform_operators o WHERE o.id = r.approved_by AND o.removed_at IS NULL
      AND o.role = 'platform_admin') THEN
    RAISE EXCEPTION 'no second platform admin confirmed this' USING CONSTRAINT = 'platform_operators_second';
  END IF;
  IF TG_OP = 'UPDATE' AND NEW.role = 'platform_admin' AND (SELECT count(*) FROM platform_operators o
    WHERE o.id <> NEW.id AND o.removed_at IS NULL AND o.role = 'platform_admin') < 2 THEN
    RAISE EXCEPTION 'two platform admins must remain' USING CONSTRAINT = 'platform_operators_two_admins';
  END IF;
  RETURN NEW;
END $$;
REVOKE ALL ON FUNCTION platform_operators_guard() FROM PUBLIC;
DROP TRIGGER IF EXISTS platform_operators_guard ON platform_operators;
CREATE TRIGGER platform_operators_guard BEFORE INSERT OR UPDATE ON platform_operators
  FOR EACH ROW EXECUTE FUNCTION platform_operators_guard();
"#;

/// How long a request waits for the second admin, and then an invitation for its person.
const HOURS: ConfigKey = ConfigKey("operators.request_hours");
/// Whose removal needs a second admin.
const ADMIN: &str = "platform_admin";

macro_rules! columns {
    () => {
        "id, operator_id, email, role, reason, requested_by, requested_email, requested_at, lapses_at, approved_by, \
         approved_email, approved_at, ended_at, ended_by, used_at, \
         CASE WHEN ended_at IS NOT NULL THEN 'revoked' WHEN used_at IS NOT NULL THEN 'used' \
         WHEN lapses_at <= now() THEN 'lapsed' WHEN approved_at IS NULL THEN 'waiting' ELSE 'live' END"
    };
}

/// One change of the operators at a time; the trigger takes the same lock.
const LOCK: &str =
    "SELECT pg_catalog.pg_advisory_xact_lock(pg_catalog.hashtextextended('platform.operators', 0))";
const ASK: &str = concat!(
    "INSERT INTO public.operator_requests (id, operator_id, email, role, reason, requested_by, requested_email, \
     lapses_at) VALUES ($1, $2, $3, $4, $5, $6, $7, now() + make_interval(hours => $8::bigint::integer)) RETURNING ",
    columns!()
);
const ONE: &str = concat!(
    "SELECT ",
    columns!(),
    " FROM public.operator_requests WHERE id = $1"
);
const LIST: &str = concat!(
    "SELECT ",
    columns!(),
    " FROM public.operator_requests ORDER BY requested_at DESC, id DESC LIMIT $1"
);
/// Confirms a waiting request, once, while the admin who asked still is one. The person then has the same time anew.
const CONFIRM: &str = concat!(
    "UPDATE public.operator_requests SET approved_by = $2, approved_email = $3, approved_at = now(), \
     lapses_at = now() + make_interval(hours => $4::bigint::integer) WHERE id = $1 AND approved_at IS NULL \
     AND ended_at IS NULL AND used_at IS NULL AND lapses_at > now() \
     AND EXISTS (SELECT 1 FROM public.platform_operators o WHERE o.id = requested_by AND o.removed_at IS NULL \
     AND o.role = 'platform_admin') RETURNING ",
    columns!()
);
/// Takes back a request that waits, or an invitation nobody used.
const END: &str = concat!(
    "UPDATE public.operator_requests SET ended_at = now(), ended_by = $2 WHERE id = $1 AND ended_at IS NULL \
     AND used_at IS NULL AND lapses_at > now() RETURNING ",
    columns!()
);
const USED: &str = concat!(
    "UPDATE public.operator_requests SET used_at = now() WHERE id = $1 AND used_at IS NULL RETURNING ",
    columns!()
);
/// An invitation that still opens: confirmed, unused, not over, and both admins behind it still are.
const OPEN: &str = "SELECT r.email, r.role, r.reason FROM public.operator_requests r WHERE r.id = $1 \
     AND r.operator_id IS NULL AND r.approved_at IS NOT NULL AND r.ended_at IS NULL AND r.used_at IS NULL \
     AND r.lapses_at > now() AND (SELECT count(*) FROM public.platform_operators o \
     WHERE o.id IN (r.requested_by, r.approved_by) AND o.removed_at IS NULL AND o.role = 'platform_admin') = 2";
/// How many requests wait for a second admin: the state `waiting` of `columns!`, counted.
const WAITING: &str = "SELECT count(*) FROM public.operator_requests WHERE ended_at IS NULL AND used_at IS NULL \
     AND lapses_at > now() AND approved_at IS NULL";
const LIVE_OPERATOR: &str =
    "SELECT email, role FROM public.platform_operators WHERE id = $1 AND removed_at IS NULL";
const TAKEN: &str = "SELECT 1 FROM public.platform_operators WHERE removed_at IS NULL \
     AND (lower(email) = $1 OR (issuer = $2 AND subject = $3))";
/// Two others: one to ask and one to confirm.
const OTHER_ADMINS: &str = "SELECT count(*) > 1 FROM public.platform_operators WHERE id <> $1 AND removed_at IS NULL \
     AND role = 'platform_admin'";
const ADD: &str = "INSERT INTO public.platform_operators (id, issuer, subject, email, role, request_id) \
     VALUES ($1, $2, $3, $4, $5, $6)";
const REMOVE: &str =
    "UPDATE public.platform_operators SET removed_at = now() WHERE id = $1 AND removed_at IS NULL";

pub(super) fn static_sql() -> [&'static str; 14] {
    [
        LOCK,
        WAITING,
        ASK,
        ONE,
        LIST,
        CONFIRM,
        END,
        USED,
        OPEN,
        LIVE_OPERATOR,
        TAKEN,
        OTHER_ADMINS,
        ADD,
        REMOVE,
    ]
}

/// A request to add or remove an operator.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OperatorRequest {
    pub id: Uuid,
    /// Whom it removes; `None`: it invites `email`.
    pub operator: Option<Uuid>,
    pub email: String,
    pub role: String,
    pub reason: String,
    pub requested_by: Uuid,
    pub requested_email: String,
    pub requested_at: chrono::DateTime<Utc>,
    /// Void from then on: unconfirmed, or confirmed and not used.
    pub lapses_at: chrono::DateTime<Utc>,
    pub approved_by: Option<Uuid>,
    pub approved_email: Option<String>,
    pub approved_at: Option<chrono::DateTime<Utc>>,
    pub ended_at: Option<chrono::DateTime<Utc>>,
    pub ended_by: Option<Uuid>,
    pub used_at: Option<chrono::DateTime<Utc>>,
    /// `waiting`, `live` (an invitation its person has not used yet), `used`, `lapsed` or `revoked`.
    pub state: String,
}

fn request(r: &Row) -> Result<OperatorRequest, KernelError> {
    Ok(OperatorRequest {
        id: r.try_get(0).db()?,
        operator: r.try_get(1).db()?,
        email: r.try_get(2).db()?,
        role: r.try_get(3).db()?,
        reason: r.try_get(4).db()?,
        requested_by: r.try_get(5).db()?,
        requested_email: r.try_get(6).db()?,
        requested_at: r.try_get(7).db()?,
        lapses_at: r.try_get(8).db()?,
        approved_by: r.try_get(9).db()?,
        approved_email: r.try_get(10).db()?,
        approved_at: r.try_get(11).db()?,
        ended_at: r.try_get(12).db()?,
        ended_by: r.try_get(13).db()?,
        used_at: r.try_get(14).db()?,
        state: r.try_get(15).db()?,
    })
}

fn no(code: &'static str) -> KernelError {
    KernelError::Refused(refused(code))
}

fn first(rows: &[Row], code: &'static str) -> Result<OperatorRequest, KernelError> {
    request(rows.first().ok_or_else(|| no(code))?)
}

/// What the log keeps of a request: whom it is about, and where it stands.
fn shown(q: &OperatorRequest) -> Option<serde_json::Value> {
    Some(
        serde_json::json!({ "email": q.email, "role": q.role, "removes": q.operator, "state": q.state }),
    )
}

fn object(id: Uuid) -> String {
    format!("operator_request/{id}")
}

/// Addresses are compared without case, as the tenants' invitations are.
fn address(email: &str) -> String {
    email.trim().to_lowercase()
}

impl Kernel {
    async fn request_hours(&self) -> Result<i64, KernelError> {
        self.refresh_platform_values(std::time::Duration::ZERO)
            .await?;
        self.platform_setting(HOURS)
            .ok()
            .and_then(|v| v.as_i64())
            .ok_or_else(|| KernelError::Config(format!("{} has no platform value", HOURS.0)))
    }

    /// Asks to add `email` as an operator with `role`. It waits for a second platform admin.
    pub async fn invite_operator(
        &self,
        by: &Operator,
        email: &str,
        role: &str,
        reason: &str,
    ) -> PortResult<OperatorRequest> {
        by.require(access::REQUEST, access::OPERATORS)?;
        let why = Why::typed(reason)?;
        let email = address(email);
        let field = |code: &str, f: &str| KernelError::Invalid(Reason::new(code).with("field", f));
        if email.is_empty() {
            return Err(field("field.missing", "email").into());
        }
        if !access::is_role(role) {
            return Err(field("field.not_an_option", "role").into());
        }
        let hours = self.request_hours().await?;
        let tx = PlatformTx::write(self.router.shared()).await?;
        tx.query(LOCK, &[]).await?;
        if !tx.query(TAKEN, &[&email, &"", &""]).await?.is_empty() {
            return Err(no("platform.operator_exists").into());
        }
        let target: Option<Uuid> = None;
        let q = ask(&tx, by, target, &email, role, &why, reason, hours).await?;
        tx.commit().await?;
        Ok(q)
    }

    /// Removes an operator: at once, or, for a platform admin, when a second one confirms.
    pub async fn remove_operator(
        &self,
        by: &Operator,
        operator: Uuid,
        reason: &str,
    ) -> PortResult<OperatorRequest> {
        by.require(access::REQUEST, access::OPERATORS)?;
        let why = Why::typed(reason)?;
        let hours = self.request_hours().await?;
        let tx = PlatformTx::write(self.router.shared()).await?;
        tx.query(LOCK, &[]).await?;
        let rows = tx.query(LIVE_OPERATOR, &[&operator]).await?;
        let r = rows
            .first()
            .ok_or_else(|| no("platform.unknown_operator"))?;
        let (email, role): (String, String) = (r.try_get(0).db()?, r.try_get(1).db()?);
        if role == ADMIN {
            admins_remain(&tx, operator).await?;
        }
        let mut q = ask(&tx, by, Some(operator), &email, &role, &why, reason, hours).await?;
        if role != ADMIN {
            q = take_away(&tx, by, &q, operator, &why).await?;
        }
        tx.commit().await?;
        Ok(q)
    }

    /// Confirms another admin's request, never one's own. A removal then takes effect; an invitation can be used.
    pub async fn countersign_operator(
        &self,
        by: &Operator,
        id: Uuid,
        reason: &str,
    ) -> PortResult<OperatorRequest> {
        by.require(access::COUNTERSIGN, access::OPERATORS)?;
        let why = Why::typed(reason)?;
        let hours = self.request_hours().await?;
        let tx = PlatformTx::write(self.router.shared()).await?;
        tx.query(LOCK, &[]).await?;
        let asked = first(&tx.query(ONE, &[&id]).await?, "platform.no_request")?;
        if asked.requested_by == by.id() {
            return Err(no("platform.own_request").into());
        }
        let rows = tx
            .query(CONFIRM, &[&id, &by.id(), &by.email(), &hours])
            .await?;
        let mut q = first(&rows, "platform.grant_not_waiting")?;
        let (from, to) = (shown(&asked), shown(&q));
        append_platform(
            &tx,
            by,
            "operators.countersign",
            &object(id),
            from,
            to,
            &why,
        )
        .await?;
        if let Some(operator) = q.operator {
            if tx.query(LIVE_OPERATOR, &[&operator]).await?.is_empty() {
                return Err(no("platform.unknown_operator").into());
            }
            admins_remain(&tx, operator).await?;
            q = take_away(&tx, by, &q, operator, &why).await?;
        }
        tx.commit().await?;
        Ok(q)
    }

    /// Takes back a request, or an invitation not used yet: one's own or a colleague's, since it only takes away.
    /// Not another admin's request to remove oneself.
    pub async fn end_operator_request(
        &self,
        by: &Operator,
        id: Uuid,
        reason: &str,
    ) -> PortResult<OperatorRequest> {
        by.require(access::END, access::OPERATORS)?;
        let why = Why::typed(reason)?;
        let tx = PlatformTx::write(self.router.shared()).await?;
        tx.query(LOCK, &[]).await?;
        let asked = first(&tx.query(ONE, &[&id]).await?, "platform.no_request")?;
        // Whoever is to be removed has no say in it, unless they asked for it themselves.
        if asked.operator == Some(by.id()) && asked.requested_by != by.id() {
            return Err(no("platform.not_allowed").into());
        }
        let q = first(
            &tx.query(END, &[&id, &by.id()]).await?,
            "platform.no_request",
        )?;
        append_platform(&tx, by, "operators.end", &object(id), None, shown(&q), &why).await?;
        tx.commit().await?;
        Ok(q)
    }

    /// The newest requests, open or not.
    pub async fn operator_requests(&self, by: &Operator) -> PortResult<Vec<OperatorRequest>> {
        by.require(access::VIEW, access::OPERATORS)?;
        let max = i64::from(self.limits.list.max).max(1);
        let tx = PlatformTx::read(self.router.shared()).await?;
        let rows = tx.query(LIST, &[&max]).await?;
        tx.commit().await?;
        Ok(rows.iter().map(request).collect::<Result<_, _>>()?)
    }

    /// How many requests wait for a second admin.
    pub(super) async fn operator_requests_waiting(&self) -> Result<i64, KernelError> {
        let tx = PlatformTx::read(self.router.shared()).await?;
        let rows = tx.query(WAITING, &[]).await?;
        tx.commit().await?;
        rows.first().map_or(Ok(0), |r| r.try_get(0)).db()
    }

    /// The invited person's first sign-in: a verified subject of the operator project whose provider-verified address is
    /// the invited one becomes an operator, once. Every way of not being the one invited, now, gets the same answer.
    pub async fn join_operators(
        &self,
        id: Uuid,
        issuer: &str,
        subject: &str,
        verified_email: Option<&str>,
    ) -> PortResult<Operator> {
        let tx = PlatformTx::write(self.router.shared()).await?;
        tx.query(LOCK, &[]).await?;
        let rows = tx.query(OPEN, &[&id]).await?;
        let r = rows.first().ok_or_else(|| no("platform.no_invitation"))?;
        let (email, role, reason): (String, String, String) =
            (r.try_get(0).db()?, r.try_get(1).db()?, r.try_get(2).db()?);
        if verified_email.map(address).as_deref() != Some(email.as_str()) {
            return Err(no("platform.no_invitation").into());
        }
        if !tx
            .query(TAKEN, &[&email, &issuer, &subject])
            .await?
            .is_empty()
        {
            return Err(no("platform.operator_exists").into());
        }
        let o = Operator {
            id: Uuid::now_v7(),
            email,
            role,
        };
        tx.query(ADD, &[&o.id, &issuer, &subject, &o.email, &o.role, &id])
            .await?;
        let q = first(&tx.query(USED, &[&id]).await?, "platform.no_invitation")?;
        // The words of the admin who asked: the person joining gives none.
        let why = Why::typed(&reason)?;
        append_platform(
            &tx,
            &o,
            "operators.join",
            &object(id),
            None,
            shown(&q),
            &why,
        )
        .await?;
        tx.commit().await?;
        Ok(o)
    }
}

/// Files the request with its audit row.
#[allow(clippy::too_many_arguments)]
async fn ask(
    tx: &PlatformTx,
    by: &Operator,
    operator: Option<Uuid>,
    email: &str,
    role: &str,
    why: &Why,
    reason: &str,
    hours: i64,
) -> Result<OperatorRequest, KernelError> {
    let id = Uuid::now_v7();
    let reason = reason.trim();
    let rows = tx
        .query(
            ASK,
            &[
                &id,
                &operator,
                &email,
                &role,
                &reason,
                &by.id(),
                &by.email(),
                &hours,
            ],
        )
        .await?;
    let q = first(&rows, "platform.no_request")?;
    append_platform(
        tx,
        by,
        "operators.request",
        &object(id),
        None,
        shown(&q),
        why,
    )
    .await?;
    Ok(q)
}

/// Refuses to leave fewer than two platform admins besides `operator`.
async fn admins_remain(tx: &PlatformTx, operator: Uuid) -> Result<(), KernelError> {
    let rows = tx.query(OTHER_ADMINS, &[&operator]).await?;
    let enough: bool = rows.first().map_or(Ok(false), |r| r.try_get(0)).db()?;
    if !enough {
        return Err(no("platform.last_admins"));
    }
    Ok(())
}

/// The removal itself, with its audit row: they are refused from their next request on.
async fn take_away(
    tx: &PlatformTx,
    by: &Operator,
    q: &OperatorRequest,
    operator: Uuid,
    why: &Why,
) -> Result<OperatorRequest, KernelError> {
    tx.query(REMOVE, &[&operator]).await?;
    let used = first(&tx.query(USED, &[&q.id]).await?, "platform.no_request")?;
    let object = format!("operator/{operator}");
    append_platform(
        tx,
        by,
        "operators.remove",
        &object,
        shown(q),
        shown(&used),
        why,
    )
    .await?;
    Ok(used)
}
