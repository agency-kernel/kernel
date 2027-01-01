//! The outbox dispatcher, built on the generic lease core ([`crate::lease`]). One bounded round per tenant (no
//! statement crosses tenants):
//!
//! 1. **reconcile**: rows whose last send had an unknown result (`unknown`) are claimed (`checking`) and the
//!    adapter is asked whether it got them: yes → `sent`; no → `pending` (sent again, same key); still unknown →
//!    `unknown` later, dead after `messaging.max_attempts` questions. Questions are counted apart from sends;
//! 2. **claim**: up to `messaging.dispatch_batch` due rows (`pending` with `next_at <= now`, or `sending` whose
//!    lease expired by the database clock) move to `sending`, `FOR UPDATE SKIP LOCKED`, attempts + 1; a row
//!    claimed more than `messaging.max_attempts` times is dead-lettered instead (a poison row), unless its last send
//!    may have arrived: that is asked first;
//! 3. **prepare**: resolve the recipient from contact points (refused with a reason code when there is none),
//!    route by the tenant's environment (capture is the default, live only in production), hold back for quiet
//!    hours, pick the template variant by `applies_when`;
//! 4. **reserve**: under a per-recipient advisory lock, check the hourly limit (sent rows and rows other
//!    dispatchers are sending) and, on a paid channel, the agency's monthly limit; then touch the lease (only if still
//!    ours and not expired) and stamp the route;
//!    a row whose lease is gone is skipped, never sent. From here to its mark the row says "result unknown": found
//!    so after a crash or an error, it goes to `unknown` and the adapter is asked, never sent again blindly;
//! 5. **send** with the row's idempotency key, for half the lease at most; 6. **mark** sent, retry (backoff), unknown,
//!    dead or refused, only while the lease is ours. A receipt counts later too: it is proof.
//!
//! A failure while handling one row (a database error, a bug) releases that row for a retry and the round goes on
//! with the others.
use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;
use std::time::Duration;

use chrono::{DateTime, Datelike, TimeDelta, Utc};
use chrono_tz::Tz;
use kernel_api::messaging::{
    ChannelMode, Channels, Environment, Message, RESULT_UNKNOWN, Receipt, Route, route,
};
use kernel_api::{
    Cause, ConfigKey, PortError, PortResult, Reason, Record, RecordId, RequestCtx, TenantId, Value,
    settings,
};
use uuid::Uuid;

use super::policy::{local_times, parse_hhmm, quiet_until};
use super::recipients::{Request, Resolved};
use super::unsent::{UNSENT_DOMAINS, is_unsent};
use super::{DELIVERIES, StepDecl};
use crate::db::Param;
use crate::lease::{ClaimSpec, LeasedTable, Release, Stop, backoff, reason_json};
use crate::query::Binder;
use crate::{Kernel, KernelError};

/// The app's address that links in messages open (platform only: no agency sends people elsewhere).
pub(crate) const TEST_RECIPIENTS: ConfigKey = ConfigKey("messaging.test_recipients");
pub(crate) const INBOX_CHANNELS: ConfigKey = ConfigKey("messaging.inbox_channels");
const QUIET_START: ConfigKey = ConfigKey("messaging.quiet_hours_start");
const QUIET_END: ConfigKey = ConfigKey("messaging.quiet_hours_end");
const QUIET_CHANNELS: ConfigKey = ConfigKey("messaging.quiet_hours_channels");
const HOLD_RECHECK: ConfigKey = ConfigKey("connections.hold_recheck_seconds");
const HOLD_MAX: ConfigKey = ConfigKey("connections.hold_max_hours");
const RATE_PER_HOUR: ConfigKey = ConfigKey("messaging.rate_limit_per_hour");
/// The channel whose messages are paid one by one, and the most an agency sends on it in a calendar month.
const PAID_CHANNEL: &str = "sms";
const PAID_PER_MONTH: ConfigKey = ConfigKey("sms.monthly_max");
const MAX_ATTEMPTS: ConfigKey = ConfigKey("messaging.max_attempts");
const RETRY_BASE: ConfigKey = ConfigKey("messaging.retry_base_seconds");
const RETRY_MAX: ConfigKey = ConfigKey("messaging.retry_max_seconds");
const LEASE: ConfigKey = ConfigKey("messaging.lease_seconds");
const BATCH: ConfigKey = ConfigKey("messaging.dispatch_batch");
/// How long one agency's round goes on starting rows, so that a provider that hangs costs the others little.
const AGENCY_SECONDS: ConfigKey = ConfigKey("workers.agency_seconds");
const TIME_ZONE: ConfigKey = ConfigKey("tenant.time_zone");

/// What the reason "result unknown" keeps of the send: how many there were, and who got the last one.
const SENDS: &str = "sends";
const CARRIER: &str = "carrier";

/// The outbox as a leased queue.
pub(crate) static OUTBOX: LeasedTable =
    LeasedTable::new(DELIVERIES, "pending", "sending").sparing(RESULT_UNKNOWN);
/// Rows whose send result is unknown, checked with the adapter (same table, second queue).
pub(crate) static CHECKS: LeasedTable = LeasedTable::new(DELIVERIES, "unknown", "checking");

/// The number of sends, which a row that was let go keeps in its reason, and a dead one too, while its `attempts` count
/// the questions.
macro_rules! sends {
    () => {
        "coalesce((reason->'params'->>'sends')::int8, (reason->'params'->>'attempts')::int8, attempts)"
    };
}

/// `$2` id, `$3` owner, `$4` sent at, `$5` provider ref, `$6` the queue's leased state.
pub(crate) const MARK_SENT: &str = concat!(
    "UPDATE deliveries SET state = 'sent', sent_at = $4, provider_ref = $5, attempts = ",
    sends!(),
    ", reason = NULL,  lease_owner = NULL, lease_until = NULL \
     WHERE tenant_id = $1 AND id = $2 AND lease_owner = $3 AND state = $6 RETURNING id"
);

/// A receipt that came after the lease was gone: `$2` id, `$3` sent at, `$4` provider ref, `$5` "result unknown". It
/// settles a row whose result nobody knows, whoever holds it now, and one that ended so.
pub(crate) const MARK_LATE: &str = concat!(
    "UPDATE deliveries SET state = 'sent', sent_at = $3, provider_ref = $4, attempts = ",
    sends!(),
    ", reason = NULL, lease_owner = NULL, lease_until = NULL WHERE tenant_id = $1 AND id = $2 \
     AND (reason->>'code' = $5 OR (state = 'dead' AND reason->'params'->>'last' = $5)) RETURNING id"
);

/// `$2` id, `$3` reached, `$4` route, `$5` mode, `$6` variant, `$7` the reason "result unknown" with the
/// number of sends and the provider, which every mark replaces. Run after a successful touch, in its transaction.
pub(crate) const STAMP: &str = "UPDATE deliveries SET reached_id = $3, route = $4, mode = $5, variant = $6, reason = $7 \
     WHERE tenant_id = $1 AND id = $2 RETURNING id";

/// The held row `$2` of `$3`, if it was let go to its adapter and not marked since (its reason is `$5`), waits for the
/// question whether it arrived, at `$4`. Its reason stays, and its questions are counted from none.
pub(crate) const TO_ASK: &str = "UPDATE deliveries SET state = 'unknown', next_at = $4, attempts = 0, \
     lease_owner = NULL, lease_until = NULL WHERE tenant_id = $1 AND id = $2 AND lease_owner = $3 \
     AND state = 'sending' AND reason->>'code' = $5 RETURNING id";

/// The row `$2`, whose question `$3` holds, never arrived: due again at `$4`, with the sends it had.
pub(crate) const SEND_AGAIN: &str = concat!(
    "UPDATE deliveries SET state = 'pending', next_at = $4, attempts = ",
    sends!(),
    ", reason = NULL, lease_owner = NULL, lease_until = NULL \
     WHERE tenant_id = $1 AND id = $2 AND lease_owner = $3 AND state = 'checking' RETURNING id"
);

/// Serialises the rate check of one recipient and channel (`$2` reached, `$3` channel) until commit.
pub(crate) const RATE_LOCK: &str = "SELECT pg_advisory_xact_lock(hashtextextended($1::uuid::text || '/' || $2::uuid::text || '/' || $3::text, 0))";

/// Messages to `$2` on `$3` sent since `$4`, plus those another dispatcher is sending (`$5` this row): count and
/// the oldest send time.
pub(crate) const RATE_COUNT: &str = "SELECT count(*), min(sent_at) FROM deliveries WHERE tenant_id = $1 \
     AND reached_id = $2 AND channel = $3 AND ((state = 'sent' AND sent_at > $4) \
     OR (state = 'sending' AND id <> $5 AND lease_until > now()))";

/// Serialises the monthly check of a tenant's channel (`$2`) until commit.
pub(crate) const MONTH_LOCK: &str =
    "SELECT pg_advisory_xact_lock(hashtextextended($1::uuid::text || '/month/' || $2::text, 0))";

/// Messages of channel `$2` that left through an adapter since `$3`, the codes sent outside the outbox among them, plus
/// those that may have (`$4` the reason "result unknown"): being sent, not known yet, or given up while not known.
pub(crate) const MONTH_COUNT: &str = "SELECT (SELECT count(*) FROM deliveries WHERE tenant_id = $1 AND channel = $2 \
     AND sent_at >= $3 AND route = 'adapter') + (SELECT count(*) FROM deliveries WHERE tenant_id = $1 \
     AND channel = $2 AND route = 'adapter' AND ((state IN ('pending', 'sending', 'unknown', 'checking') \
     AND reason->>'code' = $4) OR (state = 'dead' AND next_at >= $3 AND reason->'params'->>'last' = $4))) \
     + (SELECT count(*) FROM signup_codes WHERE tenant_id = $1 AND channel = $2 AND left_at >= $3)";

/// A code (`$2`) leaves through a paid adapter at `$3`, or did not after all (NULL).
pub(crate) const CODE_LEFT: &str =
    "UPDATE signup_codes SET left_at = $3 WHERE tenant_id = $1 AND id = $2";

/// Another row of the same message (`$2` this row: its flow, step, record, occurrence and channel) that reached the
/// person `$3`, or may have (`$4` "result unknown", also where nobody could tell in the end): its state, a sent one
/// first, then one on its way. Two children of one guardian give two rows and one message.
pub(crate) const SAME_MESSAGE: &str = "SELECT o.state FROM deliveries d, deliveries o WHERE d.tenant_id = $1 AND d.id = $2 \
     AND o.tenant_id = $1 AND o.id <> d.id AND o.reached_id = $3 AND o.flow = d.flow AND o.step = d.step \
     AND o.record_id = d.record_id AND o.occurrence_key = d.occurrence_key AND o.channel = d.channel \
     AND (o.state IN ('sent', 'sending', 'unknown', 'checking') \
     OR (o.state = 'dead' AND o.reason->'params'->>'last' = $4)) \
     ORDER BY o.state = 'sent' DESC, o.state = 'dead' LIMIT 1";

/// Fixed statements of the dispatcher (lint test).
pub(crate) fn static_sql() -> Vec<&'static str> {
    let mut v = vec![
        MARK_SENT,
        MARK_LATE,
        STAMP,
        TO_ASK,
        SEND_AGAIN,
        RATE_LOCK,
        RATE_COUNT,
        MONTH_LOCK,
        MONTH_COUNT,
        CODE_LEFT,
        SAME_MESSAGE,
        super::once::TOLD,
    ];
    v.extend(OUTBOX.static_sql());
    v.extend(CHECKS.static_sql());
    v
}

/// A row this dispatcher holds the lease of.
#[derive(Debug, Clone, PartialEq)]
pub struct Claimed {
    pub id: Uuid,
    pub attempts: i64,
    row: Record,
}

impl Claimed {
    fn from_row(row: Record) -> Result<Self, KernelError> {
        let id = match row.get("id") {
            Some(Value::Uuid(u)) => *u,
            _ => return Err(KernelError::Db("claimed row without id".into())),
        };
        let attempts = match row.get("attempts") {
            Some(Value::Int(a)) => *a,
            _ => 0,
        };
        Ok(Self { id, attempts, row })
    }
    fn text(&self, f: &str) -> String {
        match self.row.get(f) {
            Some(Value::Text(s)) => s.clone(),
            _ => String::new(),
        }
    }
    fn uuid(&self, f: &str) -> Uuid {
        match self.row.get(f) {
            Some(Value::Uuid(u)) => *u,
            _ => Uuid::nil(),
        }
    }
    fn json(&self, f: &str) -> serde_json::Value {
        match self.row.get(f) {
            Some(Value::Json(j)) => j.clone(),
            _ => serde_json::Value::Null,
        }
    }
    fn time(&self, f: &str) -> Option<DateTime<Utc>> {
        match self.row.get(f) {
            Some(Value::Time(t)) => Some(*t),
            _ => None,
        }
    }
    /// An earlier attempt let it go to the adapter and never marked it: the message may have arrived.
    fn let_go(&self) -> bool {
        self.json("reason")["code"] == RESULT_UNKNOWN
    }
    fn key(&self, tenant: TenantId) -> String {
        format!("{tenant}/{}", self.id)
    }
}

/// What happened to one claimed row.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Outcome {
    Sent,
    /// Held back (quiet hours, rate limit); the attempt does not count.
    Deferred,
    /// Failed for now; retried after the backoff.
    Retry,
    /// The send may or may not have arrived; the adapter is asked later, nothing is sent blindly.
    Unknown,
    /// Failed for good (provider refusal, attempts exhausted).
    Dead,
    /// Nobody to send to (no contact point, opted out).
    Refused,
    /// The lease is gone (expired, or another dispatcher took the row): nothing was sent or marked.
    LostLease,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct DispatchReport {
    pub sent: usize,
    pub deferred: usize,
    pub retried: usize,
    pub unknown: usize,
    pub dead: usize,
    pub refused: usize,
    pub lost: usize,
    /// Claimed rows given back unsent because the dispatcher was asked to stop (`Stop`).
    pub released: usize,
}

impl DispatchReport {
    fn add(&mut self, o: &Outcome) {
        match o {
            Outcome::Sent => self.sent += 1,
            Outcome::Deferred => self.deferred += 1,
            Outcome::Retry => self.retried += 1,
            Outcome::Unknown => self.unknown += 1,
            Outcome::Dead => self.dead += 1,
            Outcome::Refused => self.refused += 1,
            Outcome::LostLease => self.lost += 1,
        }
    }
    fn merge(&mut self, r: &DispatchReport) {
        self.sent += r.sent;
        self.deferred += r.deferred;
        self.retried += r.retried;
        self.unknown += r.unknown;
        self.dead += r.dead;
        self.refused += r.refused;
        self.lost += r.lost;
        self.released += r.released;
    }
    pub fn handled(&self) -> usize {
        self.sent
            + self.deferred
            + self.retried
            + self.unknown
            + self.dead
            + self.refused
            + self.lost
    }
}

/// Settings of one tenant for one round.
struct Round {
    env: Environment,
    now: DateTime<Utc>,
    allow: Vec<String>,
    inbox: Vec<String>,
    /// Email domains that receive nothing.
    unsent: Vec<String>,
    /// `messaging.app_url` when it can carry a link.
    app_url: Option<String>,
    /// The agency's own texts (`messaging.texts`).
    texts: super::texts::OwnTexts,
    sender_name: Option<String>,
    /// The templates the agency switched off.
    off: BTreeSet<String>,
    quiet: Option<(chrono::NaiveTime, chrono::NaiveTime, Tz)>,
    /// The agency's zone (`tenant.time_zone`): a message's instants are written in it (local_times).
    zone: Tz,
    quiet_channels: Vec<String>,
    hold_recheck: i64,
    hold_max_hours: i64,
    rate: i64,
    max_attempts: i64,
    retry_base: i64,
    retry_max: i64,
    lease_secs: i64,
    batch: i64,
    /// Past this no other row is started; the first of each queue always is, so an agency moves on in every round.
    until: std::time::Instant,
}

impl Round {
    /// The agency's time is up before its `i`-th row of a queue.
    fn over(&self, i: usize) -> bool {
        i > 0 && std::time::Instant::now() >= self.until
    }
}

/// A decision before sending.
enum Hold {
    Refuse(Reason),
    Defer(DateTime<Utc>, Reason),
    Dead(Reason),
    /// Held for the connection read at prepare: written under the connections lock, and only if the connection
    /// is still that one (rev1 #101), so a PUT's `settle_held` never misses it.
    Held(DateTime<Utc>, crate::connections::Gate),
}

/// The connection read again is the one a row was prepared against: same version, same state (`on` and
/// `failing` count as one: both send).
fn same_gate(was: crate::connections::Gate, now: Option<crate::connections::Gate>) -> bool {
    now.is_some_and(|n| {
        n.version == was.version && (n.state == was.state || (n.open() && was.open()))
    })
}

struct Prepared {
    msg: Message,
    adapter: Arc<dyn Channels>,
    route: Route,
    mode: ChannelMode,
    /// The channel's connection as prepare saw it; reserve checks it again under the connections lock.
    gate: Option<crate::connections::Gate>,
    /// The table of its record, and until when it is worth sending; reserve judges it again, after its waits.
    table: String,
    due: super::address::Due,
}

enum Reserve {
    Go,
    /// Rate-limited, or the same message is on its way to the person through another row: already put back in the
    /// queue, in the reserve transaction (under the recipient's lock).
    Deferred,
    /// The person has the same message already through another row, or the agency's month is full: refused in the
    /// reserve transaction.
    Refused,
    Lost,
}

/// Dispatches the outbox. Holds one adapter per channel and the capture sink every message falls back to.
pub struct Dispatcher {
    kernel: Arc<Kernel>,
    adapters: BTreeMap<String, Arc<dyn Channels>>,
    capture: Arc<dyn Channels>,
    owner: Uuid,
    stop: Stop,
    /// The row being handled now (tenant, id), if any: left set when the round is cut off mid-row, so
    /// [`Dispatcher::release_held`] keeps it (a message may have been sent).
    in_hand: std::sync::Mutex<Option<(TenantId, Uuid)>>,
    /// Test support: rows whose handling fails (a stand-in for a bug or a database error on one row).
    #[cfg(test)]
    failing: std::collections::BTreeSet<Uuid>,
    /// Test support: every reserve waits here once it has committed (makes two dispatchers' reserves overlap).
    #[cfg(test)]
    after_reserve: Option<Arc<tokio::sync::Barrier>>,
    /// Test support: requests the stop once this many outbox rows of a batch have been delivered.
    #[cfg(test)]
    stop_after: Option<usize>,
}

fn text_list(v: &serde_json::Value) -> Vec<String> {
    v.as_array()
        .map(|a| {
            a.iter()
                .filter_map(|x| x.as_str().map(String::from))
                .collect()
        })
        .unwrap_or_default()
}

/// The first instant of `now`'s calendar month in UTC, for every agency: a month on the agency's own clock would start
/// again when the agency changes its time zone.
fn month_start(now: DateTime<Utc>) -> Option<DateTime<Utc>> {
    let day = now.date_naive().with_day(1)?;
    Some(day.and_time(chrono::NaiveTime::MIN).and_utc())
}

/// The refusal of a message past its agency's monthly limit.
fn monthly_limit(channel: &str, limit: i64) -> Reason {
    Reason::new("messaging.monthly_limit")
        .with("channel", channel)
        .with("limit", limit)
}

fn exhausted(attempts: i64, last: &str) -> Reason {
    Reason::new("messaging.attempts_exhausted")
        .with("attempts", attempts)
        .with("last", last)
}

fn code_left(tenant: TenantId, id: Uuid, at: Option<DateTime<Utc>>) -> crate::query::Built {
    let mut b = Binder::new(tenant);
    b.bind(Param::Uuid(id));
    b.bind(at.map_or(Param::Null, Param::Time));
    b.finish(CODE_LEFT.to_string())
}

impl Dispatcher {
    /// `capture` must be a capture adapter: it is where every message goes that may not reach a provider.
    pub fn new(kernel: Arc<Kernel>, capture: Arc<dyn Channels>) -> Result<Self, KernelError> {
        if capture.mode() != ChannelMode::Capture {
            return Err(KernelError::Config(
                "the capture sink must be a capture adapter".into(),
            ));
        }
        Ok(Self {
            kernel,
            adapters: BTreeMap::new(),
            capture,
            owner: Uuid::new_v4(),
            stop: Stop::default(),
            in_hand: Default::default(),
            #[cfg(test)]
            failing: Default::default(),
            #[cfg(test)]
            after_reserve: None,
            #[cfg(test)]
            stop_after: None,
        })
    }

    /// The same dispatcher, stopping when `stop` is requested: it then claims nothing more, starts no claimed row
    /// (the one being delivered finishes) and gives the claimed rows it did not start back, due as before, attempt
    /// not counted. A row cut off mid-send is not given back: it may have been sent, so it waits for its lease like
    /// a crashed dispatcher's row.
    pub fn with_stop(mut self, stop: Stop) -> Self {
        self.stop = stop;
        self
    }

    /// The adapter of one channel. Channels without one are captured.
    pub fn with_adapter(mut self, channel: &str, adapter: Arc<dyn Channels>) -> Self {
        self.adapters.insert(channel.to_string(), adapter);
        self
    }

    /// Test support: see `stop_after`.
    #[cfg(test)]
    pub(crate) fn stop_after(mut self, rows: usize) -> Self {
        self.stop_after = Some(rows);
        self
    }

    /// Before the `i`-th outbox row of a batch: the test hook (`stop_after`); nothing in a build.
    #[cfg(test)]
    fn before_row(&self, i: usize) {
        if self.stop_after == Some(i) {
            self.stop.request();
        }
    }
    #[cfg(not(test))]
    fn before_row(&self, _: usize) {}

    /// Test support: wait at `b` after each reserve (lesson msg-14 test).
    #[cfg(test)]
    pub(crate) fn after_reserve(mut self, b: Arc<tokio::sync::Barrier>) -> Self {
        self.after_reserve = Some(b);
        self
    }

    /// Test support: handling this delivery fails every time.
    #[cfg(test)]
    pub(crate) fn failing_on(mut self, delivery: Uuid) -> Self {
        self.failing.insert(delivery);
        self
    }

    fn sys(tenant: TenantId) -> RequestCtx {
        RequestCtx::system(tenant, Cause::Flow)
    }

    async fn round(&self, tenant: TenantId) -> PortResult<Round> {
        let k = &*self.kernel;
        let ctx = Self::sys(tenant);
        let env = k.environment(tenant).await?;
        let zone = settings::text(k, &ctx, TIME_ZONE).await?;
        // Validated at write time; a zone that still does not parse stops the tenant's round instead of
        // silently shifting quiet hours to UTC.
        let tz: Tz = zone.parse().map_err(|_| {
            PortError::Invalid(Reason::new("config.unknown_time_zone").with("key", TIME_ZONE.0))
        })?;
        let start = parse_hhmm(&settings::text(k, &ctx, QUIET_START).await?);
        let end = parse_hhmm(&settings::text(k, &ctx, QUIET_END).await?);
        let decl = &k
            .config
            .as_ref()
            .ok_or_else(|| KernelError::Config("no manifest: messaging is off".into()))?
            .messaging;
        let now = k.clock.now(tenant);
        Ok(Round {
            off: k.switched_off(&ctx, decl).await?,
            env,
            now,
            allow: text_list(&k.k_setting(&ctx, TEST_RECIPIENTS).await?),
            inbox: text_list(&k.k_setting(&ctx, INBOX_CHANNELS).await?),
            unsent: text_list(&k.k_setting(&ctx, UNSENT_DOMAINS).await?),
            app_url: super::links::base(&settings::text(k, &ctx, super::links::APP_URL).await?),
            texts: k.own_texts(&ctx).await?,
            sender_name: Some(settings::text(k, &ctx, super::channels::SENDER_NAME).await?)
                .filter(|n| !n.is_empty()),
            quiet: start.zip(end).map(|(s, e)| (s, e, tz)),
            zone: tz,
            quiet_channels: text_list(&k.k_setting(&ctx, QUIET_CHANNELS).await?),
            hold_recheck: settings::int(k, &ctx, HOLD_RECHECK).await?,
            hold_max_hours: settings::int(k, &ctx, HOLD_MAX).await?,
            rate: settings::int(k, &ctx, RATE_PER_HOUR).await?,
            max_attempts: settings::int(k, &ctx, MAX_ATTEMPTS).await?,
            retry_base: settings::int(k, &ctx, RETRY_BASE).await?,
            retry_max: settings::int(k, &ctx, RETRY_MAX).await?,
            lease_secs: settings::int(k, &ctx, LEASE).await?,
            batch: settings::int(k, &ctx, BATCH).await?,
            until: std::time::Instant::now()
                + std::time::Duration::from_secs(
                    settings::int(k, &ctx, AGENCY_SECONDS).await?.max(0) as u64,
                ),
        })
    }

    async fn k_claim(
        &self,
        q: &'static LeasedTable,
        tenant: TenantId,
        r: &Round,
    ) -> Result<(Vec<Claimed>, usize), KernelError> {
        let last = match q.ready == CHECKS.ready {
            true => RESULT_UNKNOWN,
            false => "messaging.dispatch_failed",
        };
        let gone = exhausted(r.max_attempts, last);
        let spec = ClaimSpec {
            owner: self.owner,
            lease_secs: r.lease_secs,
            batch: r.batch,
            now: r.now,
            max_attempts: r.max_attempts,
            exhausted: &gone,
        };
        let c = self.kernel.lease_claim(q, tenant, &spec).await?;
        let mut out = c
            .rows
            .into_iter()
            .map(Claimed::from_row)
            .collect::<Result<Vec<_>, _>>()?;
        out.sort_by_key(|c| c.id);
        Ok((out, c.dead))
    }

    /// Claims due rows of one tenant under this dispatcher's lease (rows past the attempt cap are dead-lettered,
    /// not returned).
    pub async fn claim(&self, tenant: TenantId) -> PortResult<Vec<Claimed>> {
        let r = self.round(tenant).await?;
        Ok(self.k_claim(&OUTBOX, tenant, &r).await?.0)
    }

    async fn prepare(
        &self,
        tenant: TenantId,
        c: &Claimed,
        r: &Round,
    ) -> Result<Result<Prepared, Hold>, KernelError> {
        #[cfg(test)]
        if self.failing.contains(&c.id) {
            return Err(KernelError::Db("injected failure".into()));
        }
        let k = &*self.kernel;
        let decl = &k
            .config
            .as_ref()
            .ok_or_else(|| KernelError::Config("no manifest: messaging is off".into()))?
            .messaging;
        let (flow, step) = (c.text("flow"), c.text("step"));
        let Some(StepDecl {
            purpose,
            fallback,
            table,
            viewers_only,
            internal,
            address: by_address,
            due,
            reply_to,
            link,
            names,
            payload,
            settings,
            ..
        }) = decl.steps.get(&(flow.clone(), step.clone()))
        else {
            // The pack no longer declares the step: nothing can decide what to send.
            return Ok(Err(Hold::Dead(
                Reason::new("messaging.unknown_step")
                    .with("flow", flow)
                    .with("step", step),
            )));
        };
        let template = c.text("template");
        if r.off.contains(&template) {
            return Ok(Err(Hold::Refuse(
                Reason::new("messaging.switched_off").with("template", template),
            )));
        }
        let channel = c.text("channel");
        let party = c.uuid("recipient_id");
        let tx = k.begin(tenant, false).await?;
        let request = Request {
            party,
            channel: &channel,
            purpose,
            fallback: *fallback,
            inbox: &r.inbox,
        };
        let of = (table.as_str(), c.uuid("record_id"));
        let params = c.json("params");
        let over = k.no_longer_due(&tx, tenant, of, party, due, &params);
        let resolved = match (over.await, by_address) {
            (Err(e), _) => Err(e),
            (Ok(Some(reason)), _) => Ok(Err(reason)),
            (Ok(None), Some(field)) => k.resolve_address(&tx, tenant, &request, of, field).await,
            (Ok(None), None) => k.resolve_recipient(&tx, tenant, &request).await,
        };
        let Resolved {
            reached,
            address,
            audience,
            record,
        } = match resolved? {
            Ok(x) => x,
            Err(reason) => {
                let _ = tx.commit().await;
                return Ok(Err(Hold::Refuse(reason)));
            }
        };
        if address.as_ref().is_some_and(|a| is_unsent(a, &r.unsent)) {
            let _ = tx.commit().await;
            return Ok(Err(Hold::Refuse(
                Reason::new("messaging.unsent_domain")
                    .with("party", reached.to_string())
                    .with("channel", channel),
            )));
        }
        // The reached Party's language, read in the same transaction (x-locale-per-person).
        let locale = k
            .party_locale(&tx, tenant, decl.locale.as_ref(), reached)
            .await;
        // and their own time zone (k-reader-time-zone), so the message also gives their time
        let own_zone = k.party_zone(&tx, tenant, decl.zone.as_ref(), reached).await;
        let gate = k.connection_gate(&tx, tenant, &channel).await;
        let _ = tx.commit().await;
        let locale = locale?;
        let gate = gate?;
        let own_zone = own_zone?;
        // Judged now, on the person reached: a right lost since the message was queued counts, and a guardian is held
        // to their own access.
        if *viewers_only
            && !k
                .may_view(tenant, reached, table, c.uuid("record_id"), *internal)
                .await?
        {
            return Ok(Err(Hold::Refuse(
                Reason::new("messaging.recipient_not_allowed")
                    .with("party", reached.to_string())
                    .with("channel", channel),
            )));
        }

        let reply_to = match (reply_to, &address) {
            (Some(whose), Some(_)) => {
                let contact = Request {
                    party,
                    channel: &channel,
                    purpose,
                    fallback: manifest::Fallback::None,
                    inbox: &r.inbox,
                };
                k.reply_address(tenant, (table, c.uuid("record_id")), whose, contact)
                    .await?
            }
            _ => None,
        };

        // Environment (GM4): the allow-list matches the address, or the Party for inbox channels.
        let allow_listed = r
            .allow
            .iter()
            .any(|a| Some(a) == address.as_ref() || *a == reached.to_string());
        let adapter = self.adapters.get(&channel);
        let route = route(r.env, adapter.map(|a| a.mode()), allow_listed);
        let (adapter, mode) = match (route, adapter) {
            (Route::Adapter, Some(a)) => (a.clone(), a.mode()),
            _ => (self.capture.clone(), ChannelMode::Capture),
        };

        // The channel's connection (ADR 037 decision 1). `off` sends nothing. `testing` sends to the test
        // recipients only; anyone else's message is held when the connection has proven itself (pending with
        // `connection.held`, until a successful test, `off`, a move or the hold's end), and refused otherwise,
        // never sent later.
        if let Some(g) = gate.filter(|g| !g.open()) {
            use super::held::NOT_ON;
            let not_on = |why: &str| Ok(Err(Hold::Refuse(Reason::new(NOT_ON).with("why", why))));
            if g.state == crate::connections::ConnectionState::Off {
                return not_on("off");
            }
            if !allow_listed {
                if !g.proven {
                    return not_on("untested");
                }
                let since = c.time("created_at").unwrap_or(r.now);
                if r.now - since >= TimeDelta::hours(r.hold_max_hours) {
                    return not_on("expired");
                }
                let until = r.now + TimeDelta::seconds(r.hold_recheck);
                return Ok(Err(Hold::Held(until, g)));
            }
        }

        // Quiet hours, from config, in the tenant's zone.
        if r.quiet_channels.contains(&channel)
            && let Some((s, e, tz)) = r.quiet
            && let Some(until) = quiet_until(r.now, tz, s, e)
        {
            return Ok(Err(Hold::Defer(
                until,
                Reason::new("messaging.quiet_hours").with("until", until.to_rfc3339()),
            )));
        }

        // The stored targets, with the audience this attempt reached (never the enqueuer's).
        let mut targets = super::targets_of(&c.json("targets"));
        targets.audience = [audience.as_str().to_string()].into();
        // An ambiguity is refused at load; if one still shows, the row dies with its own reason (fail closed).
        let variant = match decl.templates.get(&template).map(|t| t.variant(&targets)) {
            Some(Err(_)) => {
                return Ok(Err(Hold::Dead(
                    Reason::new("config.ambiguous_target").with("key", template),
                )));
            }
            Some(Ok(v)) => v.map(|v| v.id.clone()),
            None => None,
        };
        let Some(variant) = variant else {
            return Ok(Err(Hold::Dead(
                Reason::new("messaging.no_variant").with("template", template),
            )));
        };
        let mut params = c.json("params");
        if let (Some(l), Some(t)) = (link, decl.templates.get(&template)) {
            let Some(base) = &r.app_url else {
                return Ok(Err(Hold::Dead(
                    Reason::new("messaging.no_app_url").with("template", template),
                )));
            };
            let of = (tenant, c.uuid("record_id"));
            super::links::put(&mut params, t, l, Some(base), of, record.as_ref());
        }
        if !names.is_empty() {
            let of = (table.as_str(), c.uuid("record_id"));
            let to = (tenant, reached);
            k.put_names_for(to, of, names, locale.as_deref(), &mut params)
                .await?;
        }
        if !settings.is_empty() {
            let tx = k.begin(tenant, false).await?;
            let put = k.put_settings(&tx, tenant, settings, &mut params).await;
            if let Some(key) = Kernel::end(tx, put).await? {
                return Ok(Err(Hold::Dead(
                    Reason::new("messaging.setting_empty")
                        .with("key", key)
                        .with("template", template),
                )));
            }
        }
        // the reader's language's date pattern (rev1 kmob #114 NIT 2)
        let date = decl.dates.for_reader(locale.as_deref());
        // before the agency's own text is filled: it shows the same wall times as the pack's
        let params = local_times(params, payload, r.zone, own_zone, date);
        let text = decl
            .wording
            .own(&r.texts, (&template, &variant), &channel, locale.as_deref())
            .and_then(|t| super::texts::fill(adapter.format(), t, &params));
        Ok(Ok(Prepared {
            msg: Message {
                text,
                sender_name: r.sender_name.clone(),
                delivery: c.id,
                to: reached,
                address,
                reply_to,
                channel,
                template,
                variant,
                audience,
                locale,
                record: RecordId(c.uuid("record_id")),
                params,
                idempotency_key: c.key(tenant),
                environment: r.env,
            },
            adapter,
            route,
            mode,
            gate,
            table: table.clone(),
            due: due.clone(),
        }))
    }

    /// Right before the send: the hourly limit under a per-recipient lock (sent rows and rows being sent count),
    /// then the guarded lease touch and the route stamp, in one transaction. A rate-limited row is deferred in
    /// the same transaction, before the lock is released: deferred in a second one, it would still count as
    /// "being sent" for the other dispatchers, and two of them could defer each other's rows forever (msg-14).
    async fn reserve(
        &self,
        tenant: TenantId,
        c: &Claimed,
        p: &Prepared,
        r: &Round,
    ) -> Result<Reserve, KernelError> {
        let k = &*self.kernel;
        let tx = k.begin(tenant, true).await?;
        let res = async {
            // The connection again, under the lock its PUT takes (#91): a row prepared before the admin set
            // `off`, moved the provider or changed the version goes back to the queue and meets the gate again.
            if let Some(g) = p.gate {
                crate::connections::lock(&tx, tenant).await?;
                let now = k.connection_gate(&tx, tenant, &p.msg.channel).await?;
                if !same_gate(g, now) {
                    let reason = Reason::new("connection.changed");
                    let rel = Release {
                        state: OUTBOX.ready,
                        next_at: r.now,
                        reason: Some(&reason),
                        give_back: true,
                    };
                    let ours =
                        Kernel::lease_release_in(&tx, &OUTBOX, tenant, c.id, self.owner, rel)
                            .await?;
                    return Ok(if ours {
                        Reserve::Deferred
                    } else {
                        Reserve::Lost
                    });
                }
            }
            let mut b = Binder::new(tenant);
            b.bind(Param::Uuid(p.msg.to));
            b.bind(Param::Text(p.msg.channel.clone()));
            tx.query(&b.finish(RATE_LOCK.to_string())).await?;
            let mut b = Binder::new(tenant);
            b.bind(Param::Uuid(c.id));
            b.bind(Param::Uuid(p.msg.to));
            b.bind(Param::Text(RESULT_UNKNOWN.into()));
            if let Some(row) = tx.query(&b.finish(SAME_MESSAGE.to_string())).await?.first() {
                let state: String = row.try_get(0).map_err(|e| KernelError::Db(e.to_string()))?;
                // Never told is as good as sent: a second message is the worse of the two.
                let sent = state == "sent" || state == "dead";
                let reason = Reason::new("messaging.already_reached")
                    .with("party", p.msg.to.to_string())
                    .with("channel", p.msg.channel.as_str());
                // One still on its way may fail: wait for it, then send or refuse.
                let rel = Release {
                    state: if sent { "refused" } else { OUTBOX.ready },
                    next_at: r.now + TimeDelta::seconds(r.retry_base.max(1)),
                    reason: Some(&reason),
                    give_back: !sent,
                };
                let ours =
                    Kernel::lease_release_in(&tx, &OUTBOX, tenant, c.id, self.owner, rel).await?;
                return Ok(match (ours, sent) {
                    (false, _) => Reserve::Lost,
                    (true, true) => Reserve::Refused,
                    (true, false) => Reserve::Deferred,
                });
            }
            if r.rate > 0 {
                let mut b = Binder::new(tenant);
                b.bind(Param::Uuid(p.msg.to));
                b.bind(Param::Text(p.msg.channel.clone()));
                b.bind(Param::Time(r.now - TimeDelta::hours(1)));
                b.bind(Param::Uuid(c.id));
                let rows = tx.query(&b.finish(RATE_COUNT.to_string())).await?;
                let row = rows
                    .first()
                    .ok_or_else(|| KernelError::Db("count returned no row".into()))?;
                let n: i64 = row.try_get(0).map_err(|e| KernelError::Db(e.to_string()))?;
                let oldest: Option<DateTime<Utc>> =
                    row.try_get(1).map_err(|e| KernelError::Db(e.to_string()))?;
                if n >= r.rate {
                    let until = oldest
                        .map(|t| t + TimeDelta::hours(1))
                        .filter(|u| *u > r.now)
                        .unwrap_or(r.now + TimeDelta::seconds(r.retry_base.max(1)));
                    let reason =
                        Reason::new("messaging.rate_limited").with("until", until.to_rfc3339());
                    let rel = Release {
                        state: OUTBOX.ready,
                        next_at: until,
                        reason: Some(&reason),
                        give_back: true,
                    };
                    let ours =
                        Kernel::lease_release_in(&tx, &OUTBOX, tenant, c.id, self.owner, rel)
                            .await?;
                    return Ok(if ours {
                        Reserve::Deferred
                    } else {
                        Reserve::Lost
                    });
                }
            }
            let leaves = p.route == Route::Adapter && p.mode != ChannelMode::Capture;
            if leaves && let Some(limit) = self.month_full(&tx, tenant, &p.msg.channel).await? {
                let reason = monthly_limit(&p.msg.channel, limit);
                let rel = Release {
                    state: "refused",
                    next_at: r.now,
                    reason: Some(&reason),
                    give_back: false,
                };
                let ours =
                    Kernel::lease_release_in(&tx, &OUTBOX, tenant, c.id, self.owner, rel).await?;
                return Ok(if ours {
                    Reserve::Refused
                } else {
                    Reserve::Lost
                });
            }
            // Its record may have changed while this waited for the locks above.
            let of = (p.table.as_str(), c.uuid("record_id"));
            let params = c.json("params");
            let over = k.no_longer_due(&tx, tenant, of, c.uuid("recipient_id"), &p.due, &params);
            if let Some(reason) = over.await? {
                let rel = Release {
                    state: "refused",
                    next_at: r.now,
                    reason: Some(&reason),
                    give_back: false,
                };
                let ours =
                    Kernel::lease_release_in(&tx, &OUTBOX, tenant, c.id, self.owner, rel).await?;
                return Ok(if ours {
                    Reserve::Refused
                } else {
                    Reserve::Lost
                });
            }
            if !Kernel::lease_touch_in(&tx, &OUTBOX, tenant, c.id, self.owner, r.lease_secs).await?
            {
                return Ok(Reserve::Lost);
            }
            let mut b = Binder::new(tenant);
            b.bind(Param::Uuid(c.id));
            b.bind(Param::Uuid(p.msg.to));
            b.bind(Param::Text(
                if leaves { "adapter" } else { "capture" }.into(),
            ));
            b.bind(Param::Text(p.mode.as_str().into()));
            b.bind(Param::Text(p.msg.variant.clone()));
            let mut unknown = Reason::new(RESULT_UNKNOWN).with(SENDS, c.attempts);
            if let Some(id) = p.gate.and_then(|g| g.provider) {
                unknown = unknown.with(CARRIER, id);
            }
            b.bind(Param::Json(reason_json(&unknown)));
            tx.query(&b.finish(STAMP.to_string())).await?;
            Ok(Reserve::Go)
        }
        .await;
        Kernel::end(tx, res).await
    }

    /// The agency's monthly limit when `channel` is paid and the month is full, held until the transaction ends. The
    /// limit and the clock are read under the lock: a batch may start before the limit is lowered or the month ends.
    async fn month_full(
        &self,
        tx: &crate::db::tx::TenantTx,
        tenant: TenantId,
        channel: &str,
    ) -> Result<Option<i64>, KernelError> {
        if channel != PAID_CHANNEL {
            return Ok(None);
        }
        let k = &*self.kernel;
        let mut b = Binder::new(tenant);
        b.bind(Param::Text(channel.into()));
        tx.query(&b.finish(MONTH_LOCK.to_string())).await?;
        let limit = k
            .setting_in(tx, tenant, PAID_PER_MONTH)
            .await?
            .as_i64()
            .ok_or_else(|| KernelError::Config(format!("{} is not a number", PAID_PER_MONTH.0)))?;
        let month = month_start(k.clock.now(tenant))
            .ok_or_else(|| KernelError::Db("a month without a first day".into()))?;
        let mut b = Binder::new(tenant);
        b.bind(Param::Text(channel.into()));
        b.bind(Param::Time(month));
        b.bind(Param::Text(RESULT_UNKNOWN.into()));
        let rows = tx.query(&b.finish(MONTH_COUNT.to_string())).await?;
        let row = rows
            .first()
            .ok_or_else(|| KernelError::Db("count returned no row".into()))?;
        let n: i64 = row.try_get(0).map_err(|e| KernelError::Db(e.to_string()))?;
        Ok((n >= limit).then_some(limit))
    }

    /// Counts the code `id` as sent on `channel`, or refuses it when the agency's month is full.
    async fn code_leaves(
        &self,
        tenant: TenantId,
        id: Uuid,
        channel: &str,
    ) -> Result<(), KernelError> {
        let k = &*self.kernel;
        let tx = k.begin(tenant, true).await?;
        let res = async {
            if let Some(limit) = self.month_full(&tx, tenant, channel).await? {
                return Err(KernelError::Refused(monthly_limit(channel, limit)));
            }
            tx.query(&code_left(tenant, id, Some(k.clock.now(tenant))))
                .await?;
            Ok(())
        }
        .await;
        Kernel::end(tx, res).await
    }

    async fn mark_sent(
        &self,
        q: &'static LeasedTable,
        tenant: TenantId,
        c: &Claimed,
        receipt: &Receipt,
    ) -> Result<Outcome, KernelError> {
        // Now, not the start of the round: the month and the hour it counts in are those it left in.
        let now = self.kernel.clock.now(tenant);
        let mut b = Binder::new(tenant);
        b.bind(Param::Uuid(c.id));
        b.bind(Param::Uuid(self.owner));
        b.bind(Param::Time(now));
        b.bind(Param::Text(receipt.provider_ref.clone()));
        b.bind(Param::Text(q.leased.into()));
        let ours = self
            .kernel
            .lease_write(tenant, b.finish(MARK_SENT.to_string()))
            .await?;
        if ours {
            return Ok(Outcome::Sent);
        }
        // The lease is gone, the receipt is not.
        let mut b = Binder::new(tenant);
        b.bind(Param::Uuid(c.id));
        b.bind(Param::Time(now));
        b.bind(Param::Text(receipt.provider_ref.clone()));
        b.bind(Param::Text(RESULT_UNKNOWN.into()));
        let late = b.finish(MARK_LATE.to_string());
        Ok(match self.kernel.lease_write(tenant, late).await? {
            true => Outcome::Sent,
            false => Outcome::LostLease,
        })
    }

    async fn mark(
        &self,
        q: &'static LeasedTable,
        tenant: TenantId,
        c: &Claimed,
        r: Release<'_>,
        outcome: Outcome,
    ) -> Result<Outcome, KernelError> {
        let ours = self
            .kernel
            .lease_release(q, tenant, c.id, self.owner, r)
            .await?;
        Ok(if ours { outcome } else { Outcome::LostLease })
    }

    /// Back to the queue after the backoff, or dead once the attempts are used up.
    async fn retry_or_dead(
        &self,
        tenant: TenantId,
        c: &Claimed,
        r: &Round,
        last: Reason,
    ) -> Result<Outcome, KernelError> {
        if c.attempts >= r.max_attempts {
            let dead = exhausted(c.attempts, &last.code);
            let rel = Release {
                state: "dead",
                next_at: r.now,
                reason: Some(&dead),
                give_back: false,
            };
            return self.mark(&OUTBOX, tenant, c, rel, Outcome::Dead).await;
        }
        let rel = Release {
            state: OUTBOX.ready,
            next_at: r.now + backoff(r.retry_base, r.retry_max, c.attempts),
            reason: Some(&last),
            give_back: false,
        };
        self.mark(&OUTBOX, tenant, c, rel, Outcome::Retry).await
    }

    async fn hold(
        &self,
        tenant: TenantId,
        c: &Claimed,
        h: Hold,
        now: DateTime<Utc>,
    ) -> Result<Outcome, KernelError> {
        if let Hold::Held(until, g) = h {
            return self.hold_for_connection(tenant, c, until, g, now).await;
        }
        let (state, next_at, reason, give_back, outcome) = match &h {
            Hold::Refuse(r) => ("refused", now, r, false, Outcome::Refused),
            Hold::Dead(r) => ("dead", now, r, false, Outcome::Dead),
            Hold::Defer(until, r) => ("pending", *until, r, true, Outcome::Deferred),
            Hold::Held(..) => unreachable!("written by hold_for_connection"),
        };
        let rel = Release {
            state,
            next_at,
            reason: Some(reason),
            give_back,
        };
        self.mark(&OUTBOX, tenant, c, rel, outcome).await
    }

    /// Writes a hold for the connection under the lock its PUT takes. A connection that changed since prepare
    /// (a PUT set `off` or moved the provider, and its `settle_held` already ran) puts the row back to meet the
    /// gate again, instead of leaving a held row that PUT never settled.
    async fn hold_for_connection(
        &self,
        tenant: TenantId,
        c: &Claimed,
        until: DateTime<Utc>,
        g: crate::connections::Gate,
        now: DateTime<Utc>,
    ) -> Result<Outcome, KernelError> {
        let k = &*self.kernel;
        let tx = k.begin(tenant, true).await?;
        let res = async {
            crate::connections::lock(&tx, tenant).await?;
            let channel = c.text("channel");
            let still = same_gate(g, k.connection_gate(&tx, tenant, &channel).await?);
            let (next_at, reason) = if still {
                (until, Reason::new(super::held::HELD))
            } else {
                (now, Reason::new("connection.changed"))
            };
            let rel = Release {
                state: OUTBOX.ready,
                next_at,
                reason: Some(&reason),
                give_back: true,
            };
            let ours =
                Kernel::lease_release_in(&tx, &OUTBOX, tenant, c.id, self.owner, rel).await?;
            Ok(if ours {
                Outcome::Deferred
            } else {
                Outcome::LostLease
            })
        }
        .await;
        Kernel::end(tx, res).await
    }

    /// Prepare and reserve; `Err(outcome)` when the row is settled without a send.
    async fn ready(
        &self,
        tenant: TenantId,
        c: &Claimed,
        r: &Round,
    ) -> Result<Result<Prepared, Outcome>, KernelError> {
        let p = match self.prepare(tenant, c, r).await? {
            Ok(p) => p,
            Err(h) => return Ok(Err(self.hold(tenant, c, h, r.now).await?)),
        };
        let res = self.reserve(tenant, c, &p, r).await?;
        #[cfg(test)]
        if let Some(b) = &self.after_reserve {
            b.wait().await;
        }
        Ok(match res {
            Reserve::Go => Ok(p),
            Reserve::Lost => Err(Outcome::LostLease),
            Reserve::Deferred => Err(Outcome::Deferred),
            Reserve::Refused => Err(Outcome::Refused),
        })
    }

    async fn deliver_in(
        &self,
        tenant: TenantId,
        c: &Claimed,
        r: &Round,
    ) -> Result<Outcome, KernelError> {
        if c.let_go() {
            let asked = self.ask_later(tenant, c, r).await?;
            return Ok(asked.unwrap_or(Outcome::LostLease));
        }
        let p = match self.ready(tenant, c, r).await? {
            Ok(p) => p,
            Err(o) => return Ok(o),
        };
        let ctx = Self::sys(tenant);
        // Never past the lease: another dispatcher would ask about a message still on its way.
        let limit = Duration::from_secs(r.lease_secs.max(1) as u64) / 2;
        let answer = tokio::time::timeout(limit, p.adapter.send(&ctx, &p.msg)).await;
        match answer.unwrap_or_else(|_| Err(PortError::Unavailable(Reason::new(RESULT_UNKNOWN)))) {
            Ok(receipt) => self.mark_sent(&OUTBOX, tenant, c, &receipt).await,
            // The request may have arrived: ask the adapter later instead of sending again.
            Err(PortError::Unavailable(e)) if e.code == RESULT_UNKNOWN => {
                let asked = self.ask_later(tenant, c, r).await?;
                Ok(asked.unwrap_or(Outcome::LostLease))
            }
            Err(e @ (PortError::Unavailable(_) | PortError::Internal(_))) => {
                self.retry_or_dead(tenant, c, r, e.reason()).await
            }
            // ADR 045 decision 4: the provider no longer knows the device. It goes, and the row settles here,
            // refused: not tried on the person's next device, and not a fault of the connection.
            Err(PortError::Refused(reason))
                if p.msg.channel == crate::push_devices::PUSH
                    && reason.code == crate::push_devices::DEVICE_GONE =>
            {
                if let Some(token) = p.msg.address.as_deref() {
                    self.kernel.device_gone(tenant, p.msg.to, token).await?;
                }
                let rel = Release {
                    state: "refused",
                    next_at: r.now,
                    reason: Some(&reason),
                    give_back: false,
                };
                self.mark(&OUTBOX, tenant, c, rel, Outcome::Refused).await
            }
            Err(e) => {
                let reason = e.reason();
                let rel = Release {
                    state: "dead",
                    next_at: r.now,
                    reason: Some(&reason),
                    give_back: false,
                };
                self.mark(&OUTBOX, tenant, c, rel, Outcome::Dead).await
            }
        }
    }

    /// The message may have arrived: the adapter is asked later (`check_in`), whatever number of sends it had. `None`
    /// when the row was not let go, or is not ours.
    async fn ask_later(
        &self,
        tenant: TenantId,
        c: &Claimed,
        r: &Round,
    ) -> Result<Option<Outcome>, KernelError> {
        let mut b = Binder::new(tenant);
        b.bind(Param::Uuid(c.id));
        b.bind(Param::Uuid(self.owner));
        b.bind(Param::Time(r.now + backoff(r.retry_base, r.retry_max, 1)));
        b.bind(Param::Text(RESULT_UNKNOWN.into()));
        let q = b.finish(TO_ASK.to_string());
        let asked = self.kernel.lease_write(tenant, q).await?;
        Ok(asked.then_some(Outcome::Unknown))
    }

    /// Nobody could tell this time: asked again after the backoff, or dead once the questions are used up. The row
    /// keeps that it may have arrived.
    async fn not_told(
        &self,
        tenant: TenantId,
        c: &Claimed,
        r: &Round,
    ) -> Result<Outcome, KernelError> {
        let reason = c.json("reason");
        let sends = reason["params"][SENDS].as_i64().unwrap_or(c.attempts);
        let over = c.attempts >= r.max_attempts;
        let mut kept = Reason::new(RESULT_UNKNOWN);
        kept.params = reason["params"]
            .as_object()
            .into_iter()
            .flatten()
            .map(|(k, v)| (k.clone(), v.clone()))
            .collect();
        let dead = exhausted(sends, RESULT_UNKNOWN);
        let rel = Release {
            state: if over { "dead" } else { CHECKS.ready },
            next_at: match over {
                true => r.now,
                false => r.now + backoff(r.retry_base, r.retry_max, c.attempts),
            },
            reason: Some(if over { &dead } else { &kept }),
            give_back: false,
        };
        let outcome = if over {
            Outcome::Dead
        } else {
            Outcome::Unknown
        };
        self.mark(&CHECKS, tenant, c, rel, outcome).await
    }

    /// Whether the provider that got the row is not the one the channel has now: another one truthfully answers that
    /// it never saw it.
    async fn provider_moved(&self, tenant: TenantId, c: &Claimed) -> Result<bool, KernelError> {
        let reason = c.json("reason");
        let Some(was) = reason["params"][CARRIER].as_str() else {
            return Ok(false);
        };
        let k = &*self.kernel;
        let tx = k.begin(tenant, false).await?;
        let gate = k.connection_gate(&tx, tenant, &c.text("channel")).await;
        let _ = tx.commit().await;
        Ok(gate?.and_then(|g| g.provider) != Some(was))
    }

    /// Asks the adapter that sent a row with an unknown result whether it got it.
    async fn check_in(
        &self,
        tenant: TenantId,
        c: &Claimed,
        r: &Round,
    ) -> Result<Outcome, KernelError> {
        #[cfg(test)]
        if self.failing.contains(&c.id) {
            return Err(KernelError::Db("injected failure".into()));
        }
        let adapter = match c.text("route").as_str() {
            "adapter" if self.provider_moved(tenant, c).await? => {
                return self.not_told(tenant, c, r).await;
            }
            "adapter" => self
                .adapters
                .get(&c.text("channel"))
                .cloned()
                .unwrap_or_else(|| self.capture.clone()),
            _ => self.capture.clone(),
        };
        if !self
            .kernel
            .lease_touch(&CHECKS, tenant, c.id, self.owner, r.lease_secs)
            .await?
        {
            return Ok(Outcome::LostLease);
        }
        match adapter.lookup(&Self::sys(tenant), &c.key(tenant)).await {
            Ok(Some(receipt)) => self.mark_sent(&CHECKS, tenant, c, &receipt).await,
            Ok(None) => {
                // It never arrived: send it again, with the same key.
                let mut b = Binder::new(tenant);
                b.bind(Param::Uuid(c.id));
                b.bind(Param::Uuid(self.owner));
                b.bind(Param::Time(r.now));
                let q = b.finish(SEND_AGAIN.to_string());
                Ok(match self.kernel.lease_write(tenant, q).await? {
                    true => Outcome::Retry,
                    false => Outcome::LostLease,
                })
            }
            Err(_) => self.not_told(tenant, c, r).await,
        }
    }

    /// A row whose handling failed (not an adapter answer): released for a retry, or dead after the cap. One that
    /// was let go to its adapter first (the error came while it was marked) is asked for instead.
    async fn failed(
        &self,
        q: &'static LeasedTable,
        tenant: TenantId,
        c: &Claimed,
        r: &Round,
    ) -> Result<Outcome, KernelError> {
        if q.leased == CHECKS.leased {
            return self.not_told(tenant, c, r).await;
        }
        if let Some(asked) = self.ask_later(tenant, c, r).await? {
            return Ok(asked);
        }
        let last = Reason::new("messaging.dispatch_failed");
        self.retry_or_dead(tenant, c, r, last).await
    }

    /// The kernel this dispatcher sends for.
    pub(crate) fn kernel(&self) -> &Kernel {
        &self.kernel
    }

    /// Sends one message now, outside the outbox, to `address` on `channel` with the pack's `template` (its
    /// unconditional variant) and `params`: on the channel's adapter under the same environment rule as an outbox
    /// row (GM4: capture unless the tenant may reach the adapter, the address allow-listed outside production), or
    /// to capture. For what must never be stored: a sign-up code (kernel `identity::codes`, whose row is `id`): nothing is
    /// kept but that it left, so a failed send is answered and the person asks again. The message has no Party (`to` is nil); `id`
    /// is its record and its idempotency key.
    pub(crate) async fn send_now(
        &self,
        tenant: TenantId,
        id: Uuid,
        channel: String,
        address: String,
        template: &str,
        params: serde_json::Value,
    ) -> PortResult<()> {
        let decl = self.kernel.config.as_ref().map(|c| &c.messaging);
        let variant = decl
            .and_then(|m| m.templates.get(template))
            .and_then(|t| {
                t.variant(&kernel_api::targets::Targets::default())
                    .ok()
                    .flatten()
            })
            .map(|v| v.id.clone())
            .ok_or_else(|| {
                PortError::from(KernelError::Config(format!("no template {template}")))
            })?;
        let r = self.round(tenant).await?;
        let allow_listed = r.allow.contains(&address);
        self.connection_lets(tenant, &channel, allow_listed).await?;
        let adapter = self.adapters.get(&channel);
        let sender = match (
            route(r.env, adapter.map(|a| a.mode()), allow_listed),
            adapter,
        ) {
            (Route::Adapter, Some(a)) => a.clone(),
            _ => self.capture.clone(),
        };
        // The agency's own words. The person has no record yet, so no language: English, as for the pack's text.
        let text = decl
            .and_then(|m| {
                m.wording
                    .own(&r.texts, (template, &variant), &channel, None)
            })
            .and_then(|t| super::texts::fill(sender.format(), t, &params));
        let msg = Message {
            text,
            sender_name: r.sender_name.clone(),
            delivery: id,
            to: Uuid::nil(),
            address: Some(address),
            // A code is answered by nobody: it goes from the channel's own sender.
            reply_to: None,
            channel,
            template: template.to_string(),
            variant,
            audience: kernel_api::messaging::Audience::Recipient,
            locale: None,
            record: RecordId(id),
            params,
            idempotency_key: format!("now:{}:{id}", tenant.0),
            environment: r.env,
        };
        let leaves = sender.mode() != ChannelMode::Capture;
        if leaves {
            self.code_leaves(tenant, id, &msg.channel).await?;
        }
        let sent = sender
            .send(&RequestCtx::system(tenant, Cause::Webhook), &msg)
            .await;
        // Certainly not sent, so not paid.
        if leaves
            && sent
                .as_ref()
                .is_err_and(|e| e.reason().code != RESULT_UNKNOWN)
        {
            let tx = self.kernel.begin(tenant, true).await?;
            let res = tx.query(&code_left(tenant, id, None)).await.map(|_| ());
            Kernel::end(tx, res).await?;
        }
        sent.map(|_| ())
    }

    /// The rule of the channel's connection (ADR 037 decision 1) for a message that cannot wait: `off` sends nothing,
    /// `testing` only to a test recipient, and nothing is held for later.
    async fn connection_lets(
        &self,
        tenant: TenantId,
        channel: &str,
        allow_listed: bool,
    ) -> Result<(), KernelError> {
        use crate::connections::ConnectionState;
        let k = &*self.kernel;
        let tx = k.begin(tenant, false).await?;
        let gate = k.connection_gate(&tx, tenant, channel).await;
        let _ = tx.commit().await;
        let why = match gate? {
            Some(g) if g.state == ConnectionState::Off => "off",
            Some(g) if !g.open() && !allow_listed => "untested",
            _ => return Ok(()),
        };
        let reason = Reason::new(super::held::NOT_ON).with("why", why);
        Err(KernelError::Refused(reason))
    }

    /// Delivers one claimed row (prepare, reserve, send, mark).
    pub async fn deliver(&self, tenant: TenantId, c: &Claimed) -> PortResult<Outcome> {
        let r = self.round(tenant).await?;
        Ok(self.deliver_in(tenant, c, &r).await?)
    }

    async fn round_in(&self, tenant: TenantId, r: &Round) -> Result<DispatchReport, KernelError> {
        let mut rep = DispatchReport::default();
        let (checks, dead) = self.k_claim(&CHECKS, tenant, r).await?;
        rep.dead += dead;
        for (i, c) in checks.iter().enumerate() {
            if self.stop.requested() || r.over(i) {
                rep.released += self
                    .kernel
                    .lease_release_owned(&CHECKS, tenant, self.owner, None)
                    .await?;
                break;
            }
            self.hold_in_hand(tenant, c.id);
            let o = match self.check_in(tenant, c, r).await {
                Ok(o) => o,
                Err(_) => self.failed(&CHECKS, tenant, c, r).await?,
            };
            self.clear_in_hand();
            rep.add(&o);
        }
        if self.stop.requested() {
            return Ok(rep);
        }
        let (claimed, dead) = self.k_claim(&OUTBOX, tenant, r).await?;
        rep.dead += dead;
        for (i, c) in claimed.iter().enumerate() {
            self.before_row(i);
            if self.stop.requested() || r.over(i) {
                rep.released += self
                    .kernel
                    .lease_release_owned(&OUTBOX, tenant, self.owner, None)
                    .await?;
                break;
            }
            self.hold_in_hand(tenant, c.id);
            let o = match self.deliver_in(tenant, c, r).await {
                Ok(o) => o,
                Err(_) => self.failed(&OUTBOX, tenant, c, r).await?,
            };
            self.clear_in_hand();
            rep.add(&o);
        }
        Ok(rep)
    }

    fn hold_in_hand(&self, tenant: TenantId, id: Uuid) {
        *self.in_hand.lock().unwrap_or_else(|p| p.into_inner()) = Some((tenant, id));
    }

    fn clear_in_hand(&self) {
        *self.in_hand.lock().unwrap_or_else(|p| p.into_inner()) = None;
    }

    /// After a stopped round (ADR 027 drain): gives back every outbox and check row this dispatcher still holds,
    /// per tenant, pending or unknown as before with the attempt not counted. The row in hand when a round was
    /// cut off is kept: its message may have been sent, so it waits for its lease like a crashed worker's.
    pub async fn release_held(&self) -> Vec<(TenantId, PortResult<usize>)> {
        let tenants = match self.kernel.tenant_ids().await {
            Ok(t) => t,
            Err(e) => return vec![(TenantId(Uuid::nil()), Err(e.into()))],
        };
        let in_hand = *self.in_hand.lock().unwrap_or_else(|p| p.into_inner());
        let mut out = vec![];
        for t in tenants {
            let except = in_hand.filter(|(ht, _)| *ht == t).map(|(_, id)| id);
            let mut n = 0;
            let mut r = Ok(());
            for q in [&OUTBOX, &CHECKS] {
                match self
                    .kernel
                    .lease_release_owned(q, t, self.owner, except)
                    .await
                {
                    Ok(k) => n += k,
                    Err(e) => r = Err(e),
                }
            }
            out.push((t, r.map(|()| n).map_err(Into::into)));
        }
        out
    }

    /// Test support: marks a claimed row as the one in hand, as a round cut off mid-row leaves it.
    #[cfg(test)]
    pub(crate) fn cut_off_holding(&self, tenant: TenantId, id: Uuid) {
        self.hold_in_hand(tenant, id);
    }

    /// One bounded round for one tenant: reconcile unknown results, claim one batch, handle each row (a failing
    /// row is released and the others go on).
    pub async fn dispatch_once(&self, tenant: TenantId) -> PortResult<DispatchReport> {
        if self.stop.requested() {
            return Ok(DispatchReport::default());
        }
        let r = self.round(tenant).await?;
        Ok(self.round_in(tenant, &r).await?)
    }

    /// Rounds until a tenant has nothing due.
    pub async fn drain(&self, tenant: TenantId) -> PortResult<DispatchReport> {
        let mut total = DispatchReport::default();
        loop {
            let r = self.dispatch_once(tenant).await?;
            total.merge(&r);
            // Deferred, retried and unknown rows are due later: do not spin on them.
            if r.handled() == 0 || r.sent + r.dead + r.refused == 0 {
                return Ok(total);
            }
        }
    }

    /// One bounded round for every tenant, so a busy tenant cannot starve the others; call it again for more.
    /// A failing tenant does not stop the others.
    pub async fn dispatch_all(&self) -> Vec<(TenantId, PortResult<DispatchReport>)> {
        let tenants = match self.kernel.tenant_ids().await {
            Ok(t) => t,
            Err(e) => return vec![(TenantId(Uuid::nil()), Err(e.into()))],
        };
        let mut out = vec![];
        for t in tenants {
            if self.stop.requested() {
                break;
            }
            out.push((t, self.dispatch_once(t).await));
        }
        out
    }

    /// Test support: does everything [`Dispatcher::deliver`] does up to and including the send, then stops as if
    /// the process died before marking the row.
    #[cfg(any(test, feature = "testkit"))]
    pub async fn send_then_crash(&self, tenant: TenantId, c: &Claimed) -> PortResult<()> {
        let r = self.round(tenant).await?;
        if let Ok(p) = self.ready(tenant, c, &r).await? {
            let _ = p.adapter.send(&Self::sys(tenant), &p.msg).await;
        }
        Ok(())
    }
}
