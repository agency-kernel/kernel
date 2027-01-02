//! Emptying what an agency keeps of one person (ADR 048): the one door that writes without the update path, so no
//! automation starts and no message leaves. The request, its wait and its refusals come before it, not here.
//!
//! - What goes from a pack's records is each blueprint's `erase:` block ([`Way`]); from the kernel's own tables, the
//!   list [`TABLES`]. Neither may stay silent about a table (the loader, and a test).
//! - The work is a list of parts, each walked in the order of its ids, a page per transaction ([`Kernel::erase_step`]).
//!   Everything that hangs on a record goes in the transaction that empties it. A step can run again: a second pass
//!   changes nothing, and that is how the end is known.
mod ask;
pub(crate) mod close;
mod gone;
mod own;
pub(crate) mod request;
mod round;
mod tell;

pub(crate) use ask::TOLD;
pub use ask::{EraseAct, EraseStatus};
pub use own::{OwnErase, OwnRequest};

use chrono::{DateTime, Utc};
use kernel_api::{Record, RequestCtx, TenantId, Value};
use manifest::erase::EraseBy;
use manifest::{Blueprint, FieldType};
use uuid::Uuid;

use crate::catalog::{Table, intern};
use crate::db::Param;
use crate::query::{Binder, Built};
use crate::session::Session;
use crate::{Catalog, Kernel, KernelError, db};

/// The fixed SQL of this module (guardrails lint).
pub(crate) fn static_sql() -> Vec<&'static str> {
    let own = [
        TRAIL,
        CHANGES,
        FILES,
        TENANT_FIELDS,
        REPLAYS,
        MESSAGES,
        JOBS,
        BUSY_TO,
        BUSY_MESSAGES,
        BUSY_JOBS,
    ];
    let of = TABLES.iter().filter_map(|(_, w)| match w {
        What::Goes { sql, .. } => Some(*sql),
        _ => None,
    });
    own.into_iter()
        .chain(of)
        .chain(request::SQL)
        .chain(close::SQL)
        .chain(gone::SQL)
        .chain(round::SQL)
        .chain(tell::SQL)
        .collect()
}

/// One way a record of a pack belongs to a person, and what goes with them.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Way {
    pub by: Vec<Holder>,
    /// Column and the SQL of its empty value. The stored labels of a cleared reference are among them.
    pub clear: Vec<(&'static str, String)>,
    pub delete: bool,
    /// The lifecycle field and the state it takes at once ([`close`]).
    pub to: Option<(&'static str, String)>,
    /// The record is this person's file (`EraseDecl::is_file_of`).
    pub file: bool,
}

/// See `manifest::EraseBy`, with catalog names.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Holder {
    Field(&'static str),
    Login(&'static str, &'static str),
    Through {
        of: &'static str,
        table: &'static str,
        field: &'static str,
    },
}

/// The fields of `b` that hold a person's id, but its own.
pub(crate) fn names_people(b: &Blueprint) -> Vec<&'static str> {
    let by = b.erase.iter().flat_map(|e| &e.of).flat_map(|w| &w.by);
    by.filter_map(|h| match h {
        EraseBy::Field(f) if f != "id" => Some(intern(f)),
        _ => None,
    })
    .collect()
}

/// The ways of `b` that take something. One that names a person by id only leaves nothing to do, not even in the trail:
/// what was typed about such a record tells of somebody else.
pub(crate) fn ways(b: &Blueprint, table_of: &dyn Fn(&str) -> Option<&'static str>) -> Vec<Way> {
    let whose = |w: &manifest::erase::EraseWay| b.erase.as_ref().is_some_and(|e| e.is_file_of(w));
    let declared = b.erase.iter().flat_map(|e| &e.of);
    let some = declared.filter(|w| w.delete || !w.clear.is_empty() || w.to.is_some());
    some.map(|w| Way {
        by: w.by.iter().filter_map(|h| holder(b, table_of, h)).collect(),
        clear: cleared(b, &w.clear),
        delete: w.delete,
        to: (b.lifecycle.as_ref().zip(w.to.clone())).map(|(l, to)| (intern(&l.field), to)),
        file: whose(w),
    })
    .collect()
}

fn holder(
    b: &Blueprint,
    table_of: &dyn Fn(&str) -> Option<&'static str>,
    by: &EraseBy,
) -> Option<Holder> {
    Some(match by {
        EraseBy::Field(f) => Holder::Field(intern(f)),
        EraseBy::Account(a) => Holder::Login(intern(&a.issuer), intern(&a.subject)),
        EraseBy::Through(t) => Holder::Through {
            of: intern(&t.through),
            table: table_of(b.field(&t.through)?.single_ref()?)?,
            field: intern(&t.field),
        },
    })
}

fn cleared(b: &Blueprint, clear: &[String]) -> Vec<(&'static str, String)> {
    let empty = |f: &manifest::Field| match f.ty {
        _ if f.nullable => "NULL".to_string(),
        FieldType::Json => {
            let json = serde_json::to_string(&f.default).unwrap_or_default();
            format!("'{}'::jsonb", json.replace('\'', "''"))
        }
        // The loader lets no other type without a null go.
        _ => "''".to_string(),
    };
    let own = clear.iter().filter_map(|f| b.field(f));
    let labels = b.read_model.labels.iter();
    let labels = labels.filter(|l| clear.contains(&l.of));
    own.map(|f| (intern(&f.name), empty(f)))
        .chain(labels.map(|l| (intern(&l.name), "NULL".to_string())))
        .collect()
}

/// What an erase does to a table of the kernel.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum What {
    /// It holds nobody, or a person by id only.
    Nobody(&'static str),
    /// Rows found by the person's ids (`$2`), at most `$3` a step.
    Goes {
        sql: &'static str,
        /// Finds one that a worker holds now: it is waited for.
        busy: Option<&'static str>,
        /// Columns of words that stay, because they hold a closed value and not what somebody typed.
        closed: &'static [&'static str],
    },
    /// Rows found by the record they are about, in the transaction that empties it ([`Kernel::attached`]).
    WithRecord { closed: &'static [&'static str] },
    /// Another step of the erase takes them, before or after the queue.
    Elsewhere(&'static str),
}

/// Why a message or a job was closed: what it was about is gone.
macro_rules! erased {
    () => {
        r#"'{"code": "record.forgotten"}'"#
    };
}
macro_rules! delete_by {
    ($t:literal, $by:literal) => {
        What::Goes {
            sql: concat!(
                "DELETE FROM ",
                $t,
                " WHERE tenant_id = $1 AND id IN (SELECT id FROM ",
                $t,
                " WHERE tenant_id = $1 AND ",
                $by,
                " = ANY($2) ORDER BY id LIMIT $3) RETURNING id"
            ),
            busy: None,
            closed: &[],
        }
    };
}

const SETTINGS: &str = "settings of the agency";
const PLATFORM: &str = "of the platform: it names operators, not an agency's people";

/// Every table of the kernel, and what an erase does to it.
pub(crate) const TABLES: &[(&str, What)] = &[
    ("access_policies", What::Nobody(SETTINGS)),
    ("account_links", delete_by!("account_links", "actor_id")),
    (
        "accounts",
        What::Elsewhere(
            "a login may serve another agency: an owner's function, still to come (ADR 048 point 3)",
        ),
    ),
    (
        "ai_calls",
        What::Nobody("the person by id, a model and its counts"),
    ),
    (
        "assisted_requests",
        // Asked by them or about them: the words of the one name the other. The database takes this word alone.
        // One table for every agency, one with a schema of its own too, whose search path has no `public`.
        What::Goes {
            sql: "UPDATE public.assisted_requests SET reason = 'forgotten' WHERE tenant_id = $1 AND id IN (SELECT id \
                  FROM public.assisted_requests WHERE tenant_id = $1 AND (helper_id = ANY($2) OR person_id = ANY($2)) \
                  AND reason <> 'forgotten' ORDER BY id LIMIT $3) RETURNING id",
            busy: None,
            closed: &["helper_role"],
        },
    ),
    (
        "audit_log",
        What::Nobody(
            "the application cannot change it; one row names people: the typed reason in `assisted.read` (ADR 048 point 4)",
        ),
    ),
    // a flow and a date: the day a schedule fired, nobody's
    (
        "automation_days",
        What::Nobody("a flow and the day it fired"),
    ),
    (
        "client_diagnostics",
        What::Nobody("scrubbed when kept, and gone after its own retention"),
    ),
    // And by the record they answered with. One that copies the person's name in another's record goes when its window
    // ends, as all do (part 2).
    ("command_replays", delete_by!("command_replays", "actor_id")),
    ("config_drafts", What::Nobody(SETTINGS)),
    ("config_group_values", What::Nobody(SETTINGS)),
    ("config_groups", What::Nobody(SETTINGS)),
    ("config_snapshots", What::Nobody(SETTINGS)),
    ("config_values", What::Nobody(SETTINGS)),
    ("config_versions", What::Nobody(SETTINGS)),
    ("contact_points", delete_by!("contact_points", "party_id")),
    (
        "crm_people",
        What::Elsewhere("kept until the CRM let them go"),
    ),
    ("crm_runs", What::Nobody("a day")),
    (
        "deliveries",
        What::Goes {
            // The state is asked of the row it changes: asked of the page, a worker that took it meanwhile is not seen.
            sql: concat!(
                "UPDATE deliveries SET params = '{}', targets = '[]', provider_ref = NULL, \
     reason = CASE WHEN state IN ('pending', 'unknown') THEN ",
                erased!(),
                " ELSE reason - 'params' END, \
     state = CASE state WHEN 'pending' THEN 'refused' WHEN 'unknown' THEN 'dead' ELSE state END \
     WHERE tenant_id = $1 AND state NOT IN ('sending', 'checking') AND id IN (SELECT id FROM deliveries \
     WHERE tenant_id = $1 AND (recipient_id = ANY($2) OR reached_id = ANY($2)) \
     AND (state IN ('pending', 'unknown') OR params <> '{}' \
     OR targets <> '[]' OR provider_ref IS NOT NULL OR reason ? 'params') ORDER BY id LIMIT $3) RETURNING id"
            ),
            busy: Some(BUSY_TO),
            closed: &[
                "flow",
                "step",
                "channel",
                "occurrence_key",
                "template",
                "state",
                "route",
                "mode",
                "variant",
            ],
        },
    ),
    (
        "family_code_tries",
        delete_by!("family_code_tries", "actor_id"),
    ),
    ("family_codes", delete_by!("family_codes", "actor_id")),
    (
        "erasures",
        What::Nobody("ids and times: the proof of the erase"),
    ),
    ("files", What::WithRecord { closed: &[] }),
    (
        "inbound_messages",
        What::Nobody("the number the sender gave a message"),
    ),
    // A bulk job names no record: its typed values go when it ends, for everyone (part 2).
    (
        "jobs",
        What::WithRecord {
            closed: &["kind", "flow", "job_key", "entity", "state"],
        },
    ),
    (
        "counts_told",
        What::Nobody("the ids of a record and of those counted for it"),
    ),
    ("operator_requests", What::Nobody(PLATFORM)),
    ("org_closure", What::Nobody("the agency's places")),
    ("org_unit_config_values", What::Nobody(SETTINGS)),
    ("platform_operators", What::Nobody(PLATFORM)),
    ("platform_values", What::Nobody(PLATFORM)),
    ("popup_marks", delete_by!("popup_marks", "actor_id")),
    (
        "popups",
        What::Elsewhere("the id leaves the people a popup names: the first transaction"),
    ),
    (
        "saved_views",
        What::Goes {
            // One shared with a role is the agency's list: it stays, its author an id.
            sql: "DELETE FROM saved_views WHERE tenant_id = $1 AND id IN (SELECT id FROM saved_views \
                  WHERE tenant_id = $1 AND owner_id = ANY($2) AND role IS NULL ORDER BY id LIMIT $3) RETURNING id",
            busy: None,
            closed: &[],
        },
    ),
    ("sign_ins", delete_by!("sign_ins", "actor_id")),
    (
        "signup_codes",
        What::Elsewhere("found by the login: the first transaction"),
    ),
    ("support_grants", What::Nobody(PLATFORM)),
    ("tenant_connections", What::Nobody(SETTINGS)),
    ("tenant_field_values", What::WithRecord { closed: &[] }),
    ("tenant_secrets", What::Nobody(SETTINGS)),
    ("tenants", What::Nobody(PLATFORM)),
    (
        "trail",
        What::WithRecord {
            closed: &["entity", "action", "cause", "from_state", "to_state"],
        },
    ),
    (
        "training_people",
        What::Elsewhere("kept until the training platform let them go"),
    ),
    ("ui_overlays", What::Nobody(SETTINGS)),
    ("user_prefs", delete_by!("user_prefs", "owner_id")),
];

/// The typed inputs of a record's entries go; those of a closed type (`$4`) stay. The old and new values its blueprint
/// keeps (`history`) all go, whatever their type.
const TRAIL: &str = "UPDATE trail SET changes = NULL, inputs = CASE WHEN jsonb_typeof(inputs) = 'object' \
     THEN (SELECT jsonb_object_agg(e.key, e.value) FROM jsonb_each(inputs) e WHERE e.key = ANY($4)) ELSE inputs END \
     WHERE tenant_id = $1 AND entity = $2 AND record_id = ANY($3) AND (changes IS NOT NULL OR \
     CASE WHEN jsonb_typeof(inputs) = 'object' THEN inputs - $4::text[] <> '{}' ELSE false END) RETURNING id";
/// Of a record that is not the person's file, only the values of the fields that go (`$4`).
const CHANGES: &str = "UPDATE trail SET changes = NULLIF(changes - $4::text[], '{}'::jsonb) \
     WHERE tenant_id = $1 AND entity = $2 AND record_id = ANY($3) AND changes ?| $4::text[] RETURNING id";
/// `$4`: the fields that go; null when the record does.
const FILES: &str = "DELETE FROM files WHERE tenant_id = $1 AND entity = $2 AND record_id = ANY($3) \
     AND ($4::text[] IS NULL OR field = ANY($4)) RETURNING id";
const TENANT_FIELDS: &str = "DELETE FROM tenant_field_values \
     WHERE tenant_id = $1 AND table_name = $2 AND record_id = ANY($3) RETURNING id";
/// Under whoever sent the command: the stored answer is the record itself.
const REPLAYS: &str = "DELETE FROM command_replays \
     WHERE tenant_id = $1 AND result->>'id' = ANY($2::uuid[]::text[]) RETURNING id";
/// Messages about the record, whoever got them: their parameters name its people. One that still waits leaves no more,
/// and one whose fate is unknown is not asked about again.
const MESSAGES: &str = concat!(
    "UPDATE deliveries SET params = '{}', targets = '[]', provider_ref = NULL, \
     reason = CASE WHEN state IN ('pending', 'unknown') THEN ",
    erased!(),
    " ELSE reason - 'params' END, \
     state = CASE state WHEN 'pending' THEN 'refused' WHEN 'unknown' THEN 'dead' ELSE state END \
     WHERE tenant_id = $1 AND record_id = ANY($2) AND state NOT IN ('sending', 'checking') AND (state IN ('pending', 'unknown') OR params <> '{}' \
     OR targets <> '[]' OR provider_ref IS NOT NULL OR reason ? 'params') RETURNING id"
);
const JOBS: &str = concat!(
    "UPDATE jobs SET spec = '{}', event = '{}', \
     reason = CASE WHEN state IN ('pending', 'held') THEN ",
    erased!(),
    " ELSE reason - 'params' END, \
     state = CASE WHEN state IN ('pending', 'held') THEN 'skipped' ELSE state END \
     WHERE tenant_id = $1 AND record_id = ANY($2) AND state <> 'running' \
     AND (state IN ('pending', 'held') OR spec <> '{}' OR event <> '{}' OR reason ? 'params') RETURNING id"
);
/// What a worker holds now: a message on its way, a job at work.
const BUSY_TO: &str = "SELECT id FROM deliveries WHERE tenant_id = $1 \
     AND (recipient_id = ANY($2) OR reached_id = ANY($2)) AND state IN ('sending', 'checking') LIMIT 1";
const BUSY_MESSAGES: &str = "SELECT id FROM deliveries \
     WHERE tenant_id = $1 AND record_id = ANY($2) AND state IN ('sending', 'checking') LIMIT 1";
const BUSY_JOBS: &str = "SELECT id FROM jobs WHERE tenant_id = $1 AND record_id = ANY($2) AND state = 'running' LIMIT 1";

/// Whom an erase is about: every id they have here (their records and their actor), and the login of a sign-up.
#[derive(Debug, Clone, Default)]
pub(crate) struct Person {
    pub ids: Vec<Uuid>,
    pub login: Option<(String, String)>,
}

/// Where a pass stands: the part, and the last id it looked at.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub(crate) struct At {
    pub part: usize,
    pub after: Option<Uuid>,
}

/// What a step did: the rows it changed, and where the next one starts (`None`: the pass is over). `busy`: a worker holds
/// a message or a job of these rows, so the same step is asked again later; it is never passed over.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Stepped {
    pub changed: usize,
    pub next: Option<At>,
    pub busy: bool,
}

enum Part<'a> {
    Records(&'a Table, &'a Way),
    Kernel(&'static str, Option<&'static str>),
}

/// Records found through another one come first: that one may go whole.
fn parts(c: &Catalog) -> Vec<Part<'_>> {
    let through = |w: &Way| w.by.iter().any(|h| matches!(h, Holder::Through { .. }));
    let all = || {
        let ways = c.tables().flat_map(|t| t.erase.iter().map(move |w| (t, w)));
        ways.filter(|(_, w)| w.delete || !w.clear.is_empty())
    };
    let first = all().filter(|(_, w)| through(w));
    let then = all().filter(|(_, w)| !through(w));
    let own = TABLES.iter().filter_map(|(_, w)| match w {
        What::Goes { sql, busy, .. } => Some(Part::Kernel(sql, *busy)),
        _ => None,
    });
    let records = first.chain(then).map(|(t, w)| Part::Records(t, w));
    records.chain(own).collect()
}

/// The records of one way, after `after`, locked: the page a step works on.
fn page(t: &Table, w: &Way, tenant: TenantId, p: &Person, after: Option<Uuid>, n: i64) -> Built {
    let mut b = Binder::new(tenant);
    let ids = b.bind(Param::UuidArray(p.ids.clone()));
    let mut held = vec![];
    for h in &w.by {
        match h {
            Holder::Field(f) => held.push(format!("{f} = ANY({ids})")),
            Holder::Login(issuer, subject) => {
                if let Some((i, s)) = &p.login {
                    let (i, s) = (
                        b.bind(Param::Text(i.clone())),
                        b.bind(Param::Text(s.clone())),
                    );
                    held.push(format!("({issuer} = {i} AND {subject} = {s})"));
                }
            }
            Holder::Through { of, table, field } => held.push(format!(
                "{of} IN (SELECT id FROM {table} WHERE tenant_id = {} AND {field} = ANY({ids}))",
                Binder::TENANT
            )),
        }
    }
    // Held by a login alone, and there is none: nobody.
    let held = if held.is_empty() {
        "false".to_string()
    } else {
        held.join(" OR ")
    };
    let after = after.map(|a| format!(" AND id > {}", b.bind(Param::Uuid(a))));
    let n = b.bind(Param::Int8(n));
    let sql = format!(
        "SELECT id FROM {} WHERE tenant_id = {} AND ({held}){} ORDER BY id LIMIT {n} FOR UPDATE",
        t.name,
        Binder::TENANT,
        after.unwrap_or_default()
    );
    b.finish(sql)
}

/// Empties the rows of a page that still hold something, and gives them back as they are then.
fn empty(t: &Table, w: &Way, tenant: TenantId, ids: &[Uuid], now: DateTime<Utc>) -> Built {
    let mut b = Binder::new(tenant);
    let ids = b.bind(Param::UuidArray(ids.to_vec()));
    let mut set: Vec<String> = w.clear.iter().map(|(c, e)| format!("{c} = {e}")).collect();
    if t.column("version").is_some() {
        set.push("version = version + 1".into());
    }
    if t.column("updated_at").is_some() {
        set.push(format!("updated_at = {}", b.bind(Param::Time(now))));
    }
    let full = w
        .clear
        .iter()
        .map(|(c, e)| format!("{c} IS DISTINCT FROM {e}"));
    let full: Vec<String> = full.collect();
    let sql = format!(
        "UPDATE {} SET {} WHERE tenant_id = {} AND id = ANY({ids}) AND ({}) RETURNING id",
        t.name,
        set.join(", "),
        Binder::TENANT,
        full.join(" OR ")
    );
    b.finish(sql)
}

fn remove(t: &Table, tenant: TenantId, ids: &[Uuid]) -> Built {
    let mut b = Binder::new(tenant);
    let ids = b.bind(Param::UuidArray(ids.to_vec()));
    let sql = format!(
        "DELETE FROM {} WHERE tenant_id = {} AND id = ANY({ids}) RETURNING id",
        t.name,
        Binder::TENANT
    );
    b.finish(sql)
}

/// The inputs an entry of `t` keeps: of a closed type in every command that takes one of that name.
fn closed_inputs(t: &Table) -> Vec<String> {
    let inputs = || t.commands.values().flat_map(|c| &c.inputs);
    let typed = |i: &manifest::InputDecl| match i.ty {
        FieldType::Text => i.options.is_empty() && i.choices.is_none(),
        FieldType::Json => true,
        _ => false,
    };
    let said: Vec<&str> = inputs()
        .filter(|i| typed(i))
        .map(|i| i.name.as_str())
        .collect();
    let kept = inputs().map(|i| i.name.clone());
    kept.filter(|n| !said.contains(&n.as_str())).collect()
}

/// Runs `sql`: how many rows it gave back.
async fn rows(s: &Session, sql: &str, params: Vec<Param>) -> Result<usize, KernelError> {
    let sql = sql.to_string();
    Ok(s.tx.query(&Built { sql, params }).await?.len())
}

async fn held(s: &Session, sql: &str, t: TenantId, ids: &[Uuid]) -> Result<bool, KernelError> {
    let params = vec![Param::Uuid(t.0), Param::UuidArray(ids.to_vec())];
    Ok(rows(s, sql, params).await? > 0)
}

impl Kernel {
    /// One page of one part, in the caller's transaction. `ctx` is the kernel's own (the tenant and the clock).
    pub(crate) async fn erase_step(
        &self,
        s: &Session,
        ctx: &RequestCtx,
        person: &Person,
        at: At,
    ) -> Result<Stepped, KernelError> {
        let parts = parts(&self.catalog);
        let Some(part) = parts.get(at.part) else {
            return Ok(Stepped {
                changed: 0,
                next: None,
                busy: false,
            });
        };
        let next_part = (at.part + 1 < parts.len()).then_some(At {
            part: at.part + 1,
            after: None,
        });
        let n = i64::from(self.limits.list.max);
        let (changed, last) = match part {
            Part::Kernel(sql, busy) => {
                let me = Param::Uuid(ctx.tenant.0);
                let ids = Param::UuidArray(person.ids.clone());
                let page = vec![me, ids, Param::Int8(n)];
                let gone = rows(s, sql, page).await?;
                let busy = match busy {
                    Some(b) => held(s, b, ctx.tenant, &person.ids).await?,
                    None => false,
                };
                // A full page: the rest is found again from the start, for these rows are no longer.
                let again = (gone as i64 == n || busy).then_some(at);
                let next = again.or(next_part);
                return Ok(Stepped {
                    changed: gone,
                    next,
                    busy,
                });
            }
            Part::Records(t, w) => {
                let rows =
                    s.tx.query(&page(t, w, ctx.tenant, person, at.after, n))
                        .await?;
                let ids: Vec<Uuid> = rows.iter().map(|r| r.get(0)).collect();
                let full = ids.len() as i64 == n;
                let last = ids.last().copied().filter(|_| full);
                let mut changed = 0;
                if !ids.is_empty() {
                    changed = self.attached(s, ctx.tenant, t, w, &ids).await?;
                    if held(s, BUSY_MESSAGES, ctx.tenant, &ids).await?
                        || held(s, BUSY_JOBS, ctx.tenant, &ids).await?
                    {
                        // The records wait whole: a deleted one could not be found again.
                        return Ok(Stepped {
                            changed,
                            next: Some(at),
                            busy: true,
                        });
                    }
                    changed += self.erase_records(s, ctx, t, w, &ids).await?;
                }
                (changed, last)
            }
        };
        let next = last.map(|id| At {
            part: at.part,
            after: Some(id),
        });
        Ok(Stepped {
            changed,
            next: next.or(next_part),
            busy: false,
        })
    }

    async fn erase_records(
        &self,
        s: &Session,
        ctx: &RequestCtx,
        t: &Table,
        w: &Way,
        ids: &[Uuid],
    ) -> Result<usize, KernelError> {
        if w.delete {
            return Ok(s.tx.query(&remove(t, ctx.tenant, ids)).await?.len());
        }
        let now = self.clock.now(ctx.tenant);
        let rows = s.tx.query(&empty(t, w, ctx.tenant, ids, now)).await?;
        let emptied: Vec<Uuid> = rows.iter().map(|r| r.get(0)).collect();
        let changed = emptied.len();
        if t.label_dependents.is_empty() || emptied.is_empty() {
            return Ok(changed);
        }
        let gone: Record = (w.clear.iter().map(|(c, _)| (c.to_string(), Value::Null))).collect();
        let all = crate::access::Residual::Always;
        for row in
            s.tx.query(&crate::query::select_by_ids_masked(
                t,
                ctx.tenant,
                &emptied,
                &all,
                &[],
            )?)
            .await?
        {
            let rec = db::decode(t, &row)?;
            if let Some(Value::Uuid(id)) = rec.get(t.id_column) {
                self.cascade_labels(s, ctx, t, *id, &rec, &gone).await?;
            }
        }
        Ok(changed)
    }

    /// What hangs on the records `ids` of `t` and is found by nothing else.
    async fn attached(
        &self,
        s: &Session,
        tenant: TenantId,
        t: &Table,
        w: &Way,
        ids: &[Uuid],
    ) -> Result<usize, KernelError> {
        let me = || Param::Uuid(tenant.0);
        let of = || Param::UuidArray(ids.to_vec());
        let name = || Param::Text(t.name.to_string());
        let fields = match w.delete {
            true => Param::Null,
            false => Param::TextArray(w.clear.iter().map(|(c, _)| c.to_string()).collect()),
        };
        let mut n = 0;
        // Its extra fields and typed words are of the file, not of everyone it names.
        if w.file {
            let closed = Param::TextArray(closed_inputs(t));
            n += rows(s, TENANT_FIELDS, vec![me(), name(), of()]).await?;
            n += rows(s, TRAIL, vec![me(), name(), of(), closed]).await?;
        } else {
            n += rows(s, CHANGES, vec![me(), name(), of(), fields.clone()]).await?;
        }
        n += rows(s, FILES, vec![me(), name(), of(), fields]).await?;
        for sql in [REPLAYS, MESSAGES, JOBS] {
            n += rows(s, sql, vec![me(), of()]).await?;
        }
        Ok(n)
    }
}

/// Every statement built from a pack's declaration, for the lint.
#[cfg(test)]
pub(crate) fn page_sql(c: &Catalog, p: &Person) -> Vec<String> {
    let (t0, id) = (TenantId(Uuid::nil()), [Uuid::nil()]);
    let mut out = vec![];
    for part in parts(c) {
        if let Part::Records(t, w) = part {
            out.push(page(t, w, t0, p, None, 1).sql);
            out.push(match w.delete {
                true => remove(t, t0, &id).sql,
                false => empty(t, w, t0, &id, DateTime::<Utc>::MIN_UTC).sql,
            });
        }
    }
    out
}

/// The pack's tables in the order a pass walks them.
#[cfg(test)]
pub(crate) fn part_tables(c: &Catalog) -> Vec<&'static str> {
    let names = parts(c).into_iter().map(|p| match p {
        Part::Records(t, _) => Some(t.name),
        Part::Kernel(..) => None,
    });
    names.flatten().collect()
}
