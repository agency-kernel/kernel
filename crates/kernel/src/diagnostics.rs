//! Client diagnostics (k-client-diagnostics): crash reports and failed calls the apps send, kept on our own server
//! to find what broke, never who it happened to.
//!
//! - A report is a closed schema (`Report::parse`): its kind (`crash` or `call`), the client (`web`, `native`), the
//!   app's version and platform, the screen's route, for a call the provider's code and the step that failed, and a
//!   message and a stack. Any other key is refused; a value of the wrong shape is refused at its field.
//! - The message and the stack are scrubbed before they are kept (`scrub`): emails, URL queries, quoted text, record
//!   ids and runs of digits that may be a phone number become `[x]`. The route is the screen's pattern: one the scrub
//!   would change is refused. No actor, no address, and only the hour it came in are kept: a report does not say
//!   who met it, and holds less of what they typed (an unquoted name in an error's words stays).
//! - Kept only where `diagnostics.enabled` is on for the platform and for the tenant, at most
//!   `diagnostics.reports_per_day` a tenant in 24 hours (past it, `kept: false`); purged after the tenant's
//!   `diagnostics.retention_days`. A tenant can only lower the platform's numbers.
//! - Read by a platform operator only under a live support grant of theirs for that tenant (ADR 029 item 3,
//!   `Kernel::support_diagnostics`): logged before it is read, read-only, never through the records API. Newest first,
//!   a week back unless `since` says (read from the start of its hour), at most the list max; past it `more` and
//!   `next`, the report to read on from (`after`), so every report can be reached, also many in one hour. The route
//!   refuses a query key it does not know (`field.unknown`) and a `limit` or `after` of the wrong type.
use std::sync::LazyLock;

use chrono::{DateTime, DurationRound, TimeDelta, Utc};
use kernel_api::{Cause, ConfigKey, PortResult, Reason, RequestCtx, TenantId};
use regex::Regex;
use serde_json::{Value as J, json};
use uuid::Uuid;

use crate::db::Param;
use crate::platform::Operator;
use crate::query::Built;
use crate::session::{CONTENDED_RETRIES, unit};
use crate::{Kernel, KernelError};

/// The fixed SQL of this module (guardrails lint).
pub(crate) fn static_sql() -> Vec<&'static str> {
    vec![INSERT, DAY_LOCK, RECENT, PURGE, LIST]
}

const ENABLED: ConfigKey = ConfigKey("diagnostics.enabled");
const RETENTION: ConfigKey = ConfigKey("diagnostics.retention_days");
const PER_DAY: ConfigKey = ConfigKey("diagnostics.reports_per_day");

/// The longest message and stack kept, in characters; longer ones are cut, not refused (a crash is worth keeping).
const MESSAGE_CHARS: ConfigKey = ConfigKey("diagnostics.message_max_chars");
const STACK_CHARS: ConfigKey = ConfigKey("diagnostics.stack_max_chars");

const INSERT: &str = "INSERT INTO client_diagnostics (tenant_id, id, kind, client, app_version, platform, route, \
     call_code, call_step, message, stack, hour) VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9, $10, $11, $12)";
/// Serialises the count and the insert of one tenant's reports until commit, so parallel reports cannot all see the
/// same count and pass `diagnostics.reports_per_day` together.
const DAY_LOCK: &str =
    "SELECT pg_advisory_xact_lock(hashtextextended($1::uuid::text || '/client_diagnostics', 0))";
const RECENT: &str = "SELECT count(*) FROM client_diagnostics WHERE tenant_id = $1 AND hour > $2";
const PURGE: &str =
    "DELETE FROM client_diagnostics WHERE tenant_id = $1 AND hour < $2 RETURNING id";
/// The kinds of report there are.
const KINDS: [&str; 2] = ["crash", "call"];
/// How far back a support read goes when it names no time: a week.
const SINCE_DAYS: i64 = 7;
/// `$5`, when given, is the last report of the page before: the read goes on past it, in the same order (one hour
/// can hold more reports than the list max, so a time alone cannot page). A report no longer there ends the list.
const LIST: &str = "SELECT id, kind, client, app_version, platform, route, call_code, call_step, message, stack, hour \
     FROM client_diagnostics WHERE tenant_id = $1 AND ($2::text IS NULL OR kind = $2) AND hour >= $3 \
     AND ($5::uuid IS NULL OR (hour, id) < \
       (SELECT p.hour, p.id FROM client_diagnostics p WHERE p.tenant_id = $1 AND p.id = $5)) \
     ORDER BY hour DESC, id DESC LIMIT $4";
/// Which reports a support read lists: of one kind (`crash`, `call`), since a time (from the start of its hour: a
/// report keeps only its hour), after a report of the page before (`after`, the page's `next`), at most so many
/// (between 1 and the list limits' max); each absent means any kind, a week back by the kernel's clock, from the
/// newest, the list limits' default.
#[derive(Debug, Clone, Default)]
pub struct DiagnosticsFilter {
    pub kind: Option<String>,
    pub since: Option<DateTime<Utc>>,
    pub limit: Option<u32>,
    pub after: Option<Uuid>,
}

/// A support read's reports, newest first, and whether older ones are past the limit: `next`, the last report shown,
/// read on with it as `after`.
#[derive(Debug, Clone)]
pub struct DiagnosticsPage {
    pub items: Vec<J>,
    pub more: bool,
    pub next: Option<Uuid>,
}

/// A report as the kernel keeps it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Report {
    pub kind: String,
    pub client: String,
    pub app_version: String,
    pub platform: String,
    pub route: Option<String>,
    pub call_code: Option<String>,
    pub call_step: Option<String>,
    pub message: String,
    pub stack: Option<String>,
}

fn bad_field(field: &str) -> KernelError {
    KernelError::Invalid(Reason::new("diagnostics.invalid").with("field", field))
}

static TOKEN: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"^[A-Za-z0-9._ -]{1,40}$").unwrap());
static CODE: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"^[a-z0-9._-]{1,60}$").unwrap());
static ROUTE: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"^[a-z0-9._/:{}-]{1,100}$").unwrap());

impl Report {
    /// The report in `body`, or the refusal at its first field that is not one the platform keeps.
    pub fn parse(body: &J) -> Result<Self, KernelError> {
        let J::Object(m) = body else {
            return Err(bad_field("body"));
        };
        const KEYS: [&str; 9] = [
            "kind",
            "client",
            "app_version",
            "platform",
            "route",
            "call_code",
            "call_step",
            "message",
            "stack",
        ];
        if let Some(k) = m.keys().find(|k| !KEYS.contains(&k.as_str())) {
            return Err(bad_field(k));
        }
        let text = |k: &str| -> Result<Option<String>, KernelError> {
            match m.get(k) {
                None | Some(J::Null) => Ok(None),
                Some(J::String(s)) => Ok(Some(s.clone())),
                Some(_) => Err(bad_field(k)),
            }
        };
        let shaped = |k: &str, re: &Regex| -> Result<Option<String>, KernelError> {
            match text(k)? {
                Some(s) if !re.is_match(&s) => Err(bad_field(k)),
                v => Ok(v),
            }
        };
        let one_of = |k: &str, of: &[&str]| -> Result<String, KernelError> {
            text(k)?
                .filter(|v| of.contains(&v.as_str()))
                .ok_or_else(|| bad_field(k))
        };
        let kind = one_of("kind", &KINDS)?;
        let client = one_of("client", &["web", "native"])?;
        let app_version = shaped("app_version", &TOKEN)?.ok_or_else(|| bad_field("app_version"))?;
        let platform = shaped("platform", &TOKEN)?.ok_or_else(|| bad_field("platform"))?;
        // the screen's pattern (`/people/{id}`), never its values: a route that the scrub would change is refused
        let route = shaped("route", &ROUTE)?;
        if route.as_deref().is_some_and(|r| scrub(r) != r) {
            return Err(bad_field("route"));
        }
        let call_code = shaped("call_code", &CODE)?;
        let call_step = shaped("call_step", &CODE)?;
        // a call names what failed; a crash names no call
        match (kind.as_str(), &call_code) {
            ("call", None) => return Err(bad_field("call_code")),
            ("crash", Some(_)) => return Err(bad_field("call_code")),
            _ => {}
        }
        if kind == "crash" && call_step.is_some() {
            return Err(bad_field("call_step"));
        }
        let message = text("message")?
            .filter(|s| !s.trim().is_empty())
            .ok_or_else(|| bad_field("message"))?;
        Ok(Self {
            kind,
            client,
            app_version,
            platform,
            route,
            call_code,
            call_step,
            message: scrub(&message),
            stack: text("stack")?.map(|s| scrub(&s)),
        })
    }

    /// The report with its message cut to `message` characters and its stack to `stack`.
    pub fn cut_to(mut self, message: usize, stack: usize) -> Self {
        self.message = cut(&self.message, message);
        self.stack = self.stack.map(|s| cut(&s, stack));
        self
    }
}

fn cut(s: &str, max: usize) -> String {
    s.chars().take(max).collect()
}

static CONTROL: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"[\p{Cc}&&[^\n\t]]").unwrap());
static EMAIL: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r#"[^\s@<>"'(),;:]+(?:@|%40)[^\s@<>"'(),;:]+\.[A-Za-z]{2,}"#).unwrap()
});
static QUERY: LazyLock<Regex> = LazyLock::new(|| Regex::new(r#"([?#])[^\s"<>)]*"#).unwrap());
/// From the first double quote (straight, curly, low `„`, guillemet, single guillemet, the opening curly single `‘`
/// or backtick) to the last, or to the end when it is not closed: across lines, and at the cost of the words between
/// two quoted parts, never of what was quoted. `’` closes but never opens: alone, it is the French apostrophe.
static DOUBLE_QUOTED: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r#"(?s)["“”«»„‹›‘`].*["“”«»‹›’`]|["“«„‹‘`].*$"#).unwrap());
/// A single quote opens only after what is not a letter or a digit (the apostrophe of `couldn't` opens nothing), and
/// an apostrophe between letters inside it does not close it (`'O'Brien'`).
static SINGLE_QUOTED: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"(?s)(^|[^\p{L}\p{N}])'(?:[^']|'[\p{L}\p{N}])*(?:'|$)").unwrap());
static UUID: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"[0-9A-Fa-f]{8}-[0-9A-Fa-f]{4}-[0-9A-Fa-f]{4}-[0-9A-Fa-f]{4}-[0-9A-Fa-f]{12}")
        .unwrap()
});
/// Seven or more digits with separators between them, any space included (a no-break space in French numbers).
static DIGITS: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"\+?\d[\d\s()./-]{5,}\d").unwrap());

/// Text with whatever may name a person, their record or what they wrote replaced by `[x]`, in this order:
/// - control characters other than a newline and a tab are dropped;
/// - emails (an `@` or its URL form `%40`), URL queries and fragments;
/// - quoted text, double then single;
/// - record ids (uuids);
/// - runs of seven or more digits and separators (a phone number, an id typed in).
///
/// What is left says where it broke: a stack's file names and line numbers, an error's words. An unquoted name in an
/// error's words is not found: a report holds less, not nothing, of what a person typed.
pub fn scrub(s: &str) -> String {
    let s = CONTROL.replace_all(s, "");
    let s = EMAIL.replace_all(&s, "[x]");
    let s = QUERY.replace_all(&s, "${1}[x]");
    let s = DOUBLE_QUOTED.replace_all(&s, "[x]");
    let s = SINGLE_QUOTED.replace_all(&s, "${1}[x]");
    let s = UUID.replace_all(&s, "[x]");
    DIGITS.replace_all(&s, "[x]").into_owned()
}

fn on(v: &J) -> bool {
    v.as_bool().unwrap_or(false)
}

impl Kernel {
    /// The platform's value of a declared count key.
    fn chars(&self, key: ConfigKey) -> Result<usize, KernelError> {
        self.ceiling_of(key.0)?
            .as_u64()
            .map(|n| n as usize)
            .ok_or_else(|| KernelError::Config(format!("{} is not a number", key.0)))
    }
}

impl Kernel {
    /// Keeps a report the app of a member of `ctx`'s tenant sent (Cedar `create` on `Diagnostics`, else
    /// `Forbidden`), scrubbed (module docs); `false` when diagnostics are off for the platform or the tenant, and
    /// nothing is kept. The member is not kept: only the tenant and the hour.
    async fn k_record_diagnostic(&self, ctx: &RequestCtx, body: &J) -> Result<bool, KernelError> {
        let r = Report::parse(body)?.cut_to(self.chars(MESSAGE_CHARS)?, self.chars(STACK_CHARS)?);
        let tenant = ctx.tenant;
        if !on(&self.ceiling_of(ENABLED.0)?) {
            return Ok(false);
        }
        unit!(self, ctx, true, |s| {
            let r = r.clone();
            async move {
                let now = self.clock.now(tenant).timestamp();
                if !s
                    .engine
                    .diagnostics_allowed(tenant, ctx.actor, &s.principal, now)
                {
                    return Err(KernelError::Forbidden);
                }
                if !on(&self.setting_in(&s.tx, tenant, ENABLED).await?) {
                    return Ok(false);
                }
                let per_day = self.setting_in(&s.tx, tenant, PER_DAY).await?;
                let per_day = per_day
                    .as_i64()
                    .ok_or_else(|| KernelError::Config(format!("{} is not a number", PER_DAY.0)))?;
                let t = Param::Uuid(tenant.0);
                s.tx.query(&Built {
                    sql: DAY_LOCK.to_string(),
                    params: vec![t.clone()],
                })
                .await?;
                let since = self.clock.now(tenant) - TimeDelta::hours(24);
                let recent: i64 =
                    s.tx.query(&Built {
                        sql: RECENT.to_string(),
                        params: vec![t, Param::Time(since)],
                    })
                    .await?
                    .first()
                    .map_or(0, |r| r.get(0));
                if recent >= per_day {
                    return Ok(false);
                }
                let hour = self
                    .clock
                    .now(tenant)
                    .duration_trunc(TimeDelta::hours(1))
                    .map_err(|e| KernelError::Config(e.to_string()))?;
                let opt = |v: Option<String>| v.map_or(Param::Null, Param::Text);
                s.tx.query(&Built {
                    sql: INSERT.to_string(),
                    params: vec![
                        Param::Uuid(tenant.0),
                        Param::Uuid(Uuid::new_v4()),
                        Param::Text(r.kind),
                        Param::Text(r.client),
                        Param::Text(r.app_version),
                        Param::Text(r.platform),
                        opt(r.route),
                        opt(r.call_code),
                        opt(r.call_step),
                        Param::Text(r.message),
                        opt(r.stack),
                        Param::Time(hour),
                    ],
                })
                .await?;
                Ok(true)
            }
            .await
        })
    }

    /// Deletes `tenant`'s reports older than its `diagnostics.retention_days`; returns how many went.
    async fn k_purge_diagnostics(&self, tenant: TenantId) -> Result<u64, KernelError> {
        let sys = RequestCtx::system(tenant, Cause::Timer);
        unit!(self, &sys, true, |s| {
            async move {
                let days = self.setting_in(&s.tx, tenant, RETENTION).await?;
                let days = days.as_i64().ok_or_else(|| {
                    KernelError::Config(format!("{} is not a number", RETENTION.0))
                })?;
                let before = self.clock.now(tenant) - TimeDelta::days(days);
                let gone =
                    s.tx.query(&Built {
                        sql: PURGE.to_string(),
                        params: vec![Param::Uuid(tenant.0), Param::Time(before)],
                    })
                    .await?
                    .len();
                Ok(gone as u64)
            }
            .await
        })
    }

    /// `tenant`'s newest reports under the caller's live support grant `grant` (ADR 029 item 3; the owner's decision O,
    /// 26 Dec: no standing operator read). `route` is what the audit row names. Since `since` (a week back by the
    /// kernel's clock when absent), of `kind` when given, at most `limit` (the list limits' default, never above their
    /// max), past the report `after` (the page before's `next`). The grant is checked, the read logged and the session
    /// made read-only by `support_session`.
    async fn k_support_diagnostics(
        &self,
        by: &Operator,
        tenant: TenantId,
        grant: Uuid,
        route: &str,
        f: DiagnosticsFilter,
    ) -> Result<DiagnosticsPage, KernelError> {
        let kind = f.kind;
        if kind.as_deref().is_some_and(|k| !KINDS.contains(&k)) {
            return Err(bad_field("kind"));
        }
        // Reports keep only their hour: a time inside one reads that hour whole.
        let since =
            (f.since).unwrap_or_else(|| self.clock.now(tenant) - TimeDelta::days(SINCE_DAYS));
        let since = since.duration_trunc(TimeDelta::hours(1)).unwrap_or(since);
        let l = self.limits.list;
        let n = f.limit.unwrap_or(l.default).clamp(1, l.max);
        let (s, _) = self.support_session(by, tenant, grant, route).await?;
        let list = Built {
            sql: LIST.to_string(),
            params: vec![
                Param::Uuid(tenant.0),
                kind.map_or(Param::Null, Param::Text),
                Param::Time(since),
                // one past the page: whether there are more
                Param::Int8(i64::from(n) + 1),
                f.after.map_or(Param::Null, Param::Uuid),
            ],
        };
        let r = s.tx.query(&list).await.map(|rows| {
            let more = rows.len() > n as usize;
            let items = (rows.iter().take(n as usize))
                .map(|r| {
                    json!({
                        "id": r.get::<_, Uuid>(0),
                        "kind": r.get::<_, String>(1),
                        "client": r.get::<_, String>(2),
                        "app_version": r.get::<_, String>(3),
                        "platform": r.get::<_, String>(4),
                        "route": r.get::<_, Option<String>>(5),
                        "call_code": r.get::<_, Option<String>>(6),
                        "call_step": r.get::<_, Option<String>>(7),
                        "message": r.get::<_, String>(8),
                        "stack": r.get::<_, Option<String>>(9),
                        "hour": r.get::<_, DateTime<Utc>>(10),
                    })
                })
                .collect();
            let next = more.then(|| rows[n as usize - 1].get::<_, Uuid>(0));
            DiagnosticsPage { items, more, next }
        });
        self.finish(s, r).await
    }

    /// See [`Kernel::k_record_diagnostic`]: kept scrubbed, `false` when diagnostics are off.
    pub async fn record_diagnostic(&self, ctx: &RequestCtx, body: &J) -> PortResult<bool> {
        Ok(self.k_record_diagnostic(ctx, body).await?)
    }

    /// See [`Kernel::k_purge_diagnostics`]: how many reports went.
    pub async fn purge_diagnostics(&self, tenant: TenantId) -> PortResult<u64> {
        Ok(self.k_purge_diagnostics(tenant).await?)
    }

    /// See [`Kernel::k_support_diagnostics`]: under the caller's own live support grant only.
    pub async fn support_diagnostics(
        &self,
        by: &Operator,
        tenant: TenantId,
        grant: Uuid,
        route: &str,
        f: DiagnosticsFilter,
    ) -> PortResult<DiagnosticsPage> {
        Ok(self
            .k_support_diagnostics(by, tenant, grant, route, f)
            .await?)
    }
}
