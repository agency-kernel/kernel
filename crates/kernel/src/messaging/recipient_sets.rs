//! Who a message step reaches (`notify.recipients`): the sets the pack declares, worked out from the step's record
//! when the message is queued, in the transaction of its cause.
//!
//! - Read as the kernel, inside the caller's tenant (RLS and the tenant predicate): the automation's principal need
//!   not see memberships or participants, and what it learns stays in the outbox.
//! - Each person once, whatever number of sets name them; the outbox key then keeps one row per person and channel.
//! - Bounded: a step that would reach more than `messaging.recipients_max` people is refused with
//!   `messaging.too_many_recipients` and reaches nobody. It is never cut, which would leave people out unseen.
//! - Staff are those whose membership reaches the unit: the units it manages (`scope`), or its own unit when it
//!   manages none, at or above the record's. Staff of another site or agency are never in a set.
//!
//! - Being named is not being allowed: whoever a step reaches must be able to view its record when it is sent
//!   ([`Kernel::may_view`]), or the row is refused with `messaging.recipient_not_allowed`.
//!
//! Where each person is reached (contact points, opt-out, guardian fallback) stays [`super::recipients`]'s decision,
//! at send time.
use std::collections::BTreeSet;

use kernel_api::{ActorId, ConfigKey, Reason, Record, RequestCtx, TenantId, Value};
use manifest::{Honours, Manifest, Notify, RecipientSet};
use uuid::Uuid;

use super::recipients::{GUARDIANS, Request};
use crate::access::Residual;
use crate::catalog::Table;
use crate::db::tx::TenantTx;
use crate::db::{self, Param};
use crate::query::{self, Binder, Built};
use crate::{Kernel, KernelError};

const RECIPIENTS_MAX: ConfigKey = ConfigKey("messaging.recipients_max");

/// Members holding one of the roles `$2` over the unit `$3`, at most `$4`.
/// The one query that chooses staff: k-access-end adds "the membership is live" here.
const STAFF: &str = concat!(
    "SELECT m.actor_id FROM memberships m WHERE m.tenant_id = $1 AND m.role = ANY($2) AND ",
    crate::principal::live!("m", "$4"),
    " AND EXISTS (SELECT 1 FROM org_closure c WHERE c.tenant_id = $1 AND c.descendant = $3 \
     AND CASE WHEN m.scope = '[]'::jsonb THEN c.ancestor = m.org_unit_id \
     ELSE m.scope @> jsonb_build_array(c.ancestor::text) END) \
     GROUP BY m.actor_id ORDER BY m.actor_id LIMIT $5"
);

/// Fixed statements of this module (lint test).
pub(crate) fn static_sql() -> Vec<&'static str> {
    vec![STAFF]
}

/// A declared set with its entities resolved to their tables.
#[derive(Debug, Clone, PartialEq)]
pub(crate) enum Source {
    Field(String),
    Related {
        table: String,
        by: String,
        party: String,
        where_in: Vec<(String, Vec<String>)>,
        except: Vec<String>,
        person: Option<Person>,
    },
    Staff {
        roles: Vec<String>,
        /// The setting that lists the roles instead.
        roles_key: Option<String>,
        at: String,
        except: Vec<String>,
    },
    GuardiansOf(String),
    FamilyOf {
        party: String,
        except: Vec<String>,
    },
    Through {
        on: String,
        table: String,
        field: String,
    },
}

/// Rows that say someone did what the step asks (`manifest::AlreadyDone`), their entity resolved to its table.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Done {
    table: String,
    by: String,
    party: Option<String>,
    where_in: Vec<(String, Vec<String>)>,
}

/// Whom the step leaves out. An entity the pack does not have was refused at load.
pub(crate) fn unless(m: &Manifest, n: &Notify) -> Vec<Done> {
    let done = |d: &manifest::AlreadyDone| {
        Some(Done {
            table: m.blueprint(&d.entity)?.table.clone(),
            by: d.by.clone(),
            party: d.party.clone(),
            where_in: d.where_in.clone().into_iter().collect(),
        })
    };
    n.unless.iter().filter_map(done).collect()
}

/// A person's own choice about the step's message (`manifest::Honours`), its entity resolved to its table and the
/// field's declared default.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Choice {
    table: String,
    party: String,
    field: String,
    default: bool,
}

/// The choice a step honours.
pub(crate) fn honours(m: &Manifest, n: &Notify) -> Option<Choice> {
    choice(m, n.honours.as_ref()?)
}

/// A declared choice, resolved. An entity, field or default the pack does not have was refused at load.
pub(crate) fn choice(m: &Manifest, h: &Honours) -> Option<Choice> {
    let b = m.blueprint(&h.entity)?;
    let default = match b.field(&h.field)?.default.as_ref()? {
        serde_yaml_ng::Value::Bool(v) => *v,
        _ => return None,
    };
    Some(Choice {
        table: b.table.clone(),
        party: h.party.clone(),
        field: h.field.clone(),
        default,
    })
}

/// What a Party's own record must hold (`manifest::PersonIs`), its entity resolved to its table.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Person {
    table: String,
    by: String,
    where_in: Vec<(String, Vec<String>)>,
}

/// The sets of one step (`to` is one field). A set whose entity the pack does not have was refused at load.
pub(crate) fn sources(m: &Manifest, b: &manifest::Blueprint, n: &Notify) -> Vec<Source> {
    let to = n.to.iter().map(|f| Source::Field(f.clone()));
    to.chain(n.recipients.iter().filter_map(|s| source(m, b, s)))
        .collect()
}

/// One declared set.
pub(crate) fn source(m: &Manifest, b: &manifest::Blueprint, s: &RecipientSet) -> Option<Source> {
    let table = |e: &str| m.blueprint(e).map(|b| b.table.clone());
    Some(match s {
        RecipientSet::Field(f) => Source::Field(f.clone()),
        RecipientSet::GuardiansOf(f) => Source::GuardiansOf(f.clone()),
        RecipientSet::FamilyOf(f) => Source::FamilyOf {
            party: f.party.clone(),
            except: f.except.clone(),
        },
        RecipientSet::Staff(s) => Source::Staff {
            roles: s.roles.clone(),
            roles_key: s.roles_key.clone(),
            at: s.at.clone(),
            except: s.except.clone(),
        },
        RecipientSet::Related(r) => Source::Related {
            table: table(&r.entity)?,
            by: r.by.clone(),
            party: r.party.clone(),
            where_in: r.where_in.clone().into_iter().collect(),
            except: r.except.clone(),
            person: match &r.person {
                None => None,
                Some(p) => Some(Person {
                    table: table(&p.entity)?,
                    by: p.by.clone(),
                    where_in: p.where_in.clone().into_iter().collect(),
                }),
            },
        },
        RecipientSet::Through(t) => Source::Through {
            on: t.on.clone(),
            table: table(b.field(&t.on)?.single_ref()?)?,
            field: t.field.clone(),
        },
    })
}

fn uuid_in(rec: &Record, field: &str) -> Option<Uuid> {
    match rec.get(field) {
        Some(Value::Uuid(u)) => Some(*u),
        _ => None,
    }
}

impl Kernel {
    /// The people a declared step reaches for `rec`, its own record `id`: each once, in the order of the sets, without
    /// those of `left_out`, whom the cap does not count either.
    pub(crate) async fn step_recipients(
        &self,
        tx: &TenantTx,
        tenant: TenantId,
        (flow, step): (String, String),
        id: Uuid,
        rec: &Record,
        left_out: &BTreeSet<Uuid>,
    ) -> Result<Vec<Uuid>, KernelError> {
        let decl = self
            .config
            .as_ref()
            .and_then(|c| c.messaging.steps.get(&(flow, step)))
            .ok_or_else(|| KernelError::Config("the step is not declared".into()))?;
        let max = self
            .setting_in(tx, tenant, RECIPIENTS_MAX)
            .await?
            .as_u64()
            .ok_or_else(|| KernelError::Config(format!("{} is no number", RECIPIENTS_MAX.0)))?
            as usize;
        let mut out: Vec<Uuid> = vec![];
        for s in &decl.recipients {
            // One more than the cap tells that a set alone is over it; those left out are read past.
            let read = max + 1 + left_out.len();
            for p in self.set_members(tx, tenant, s, id, rec, read).await? {
                if !left_out.contains(&p) && !out.contains(&p) {
                    out.push(p);
                }
            }
            if out.len() > max {
                return Err(KernelError::Refused(
                    Reason::new("messaging.too_many_recipients").with("max", max as i64),
                ));
            }
        }
        for d in &decl.unless {
            let kept = query::Kept {
                where_in: &d.where_in,
                except: vec![],
                person: None,
            };
            let t = self.internal(&d.table)?;
            // Every one of them: a cut list would write to somebody who did it.
            let party = d.party.as_deref().unwrap_or(&d.by);
            let q = query::related_parties(t, tenant, (&d.by, id), party, kept, i64::MAX)?;
            let rows = tx.query(&q).await?;
            if d.party.is_none() && !rows.is_empty() {
                return Ok(vec![]);
            }
            for r in rows {
                let who: Uuid = r.try_get(0).map_err(|e| KernelError::Db(e.to_string()))?;
                out.retain(|p| *p != who);
            }
        }
        // Whoever turned this message off in their own settings (G35). Like `unless`, nothing records who.
        if let Some(c) = &decl.honours
            && !out.is_empty()
        {
            let off = self.turned_off(tx, tenant, c, out.clone()).await?;
            out.retain(|p| !off.contains(p));
        }
        let mut due = vec![];
        for p in out {
            if self.still_holds(tx, tenant, &decl.due.still, id, p).await? {
                due.push(p);
            }
        }
        Ok(due)
    }

    /// Those of `people` who turned `c` off.
    async fn turned_off(
        &self,
        tx: &TenantTx,
        tenant: TenantId,
        c: &Choice,
        people: Vec<Uuid>,
    ) -> Result<Vec<Uuid>, KernelError> {
        let t = self.internal(&c.table)?;
        let q = query::turned_off(t, tenant, (&c.party, &c.field), people, c.default)?;
        (tx.query(&q).await?.iter())
            .map(|r| r.try_get::<_, Uuid>(0))
            .collect::<Result<Vec<_>, _>>()
            .map_err(|e| KernelError::Db(e.to_string()))
    }

    /// Has the person `command` of `t` reaches turned such messages off (`CommandDecl::honours`)? Nobody named: no.
    pub(crate) async fn asks_not_to_be_told(
        &self,
        tx: &TenantTx,
        tenant: TenantId,
        (t, command): (&Table, &str),
        who: Option<&Value>,
    ) -> Result<bool, KernelError> {
        let Some(Value::Uuid(who)) = who else {
            return Ok(false);
        };
        let c = (t.honours.get(command))
            .ok_or_else(|| KernelError::Config(format!("{command}: no such choice")))?;
        let off = self.turned_off(tx, tenant, c, vec![*who]).await?;
        Ok(!off.is_empty())
    }

    /// May `person` view the record `id` now, under their own live access (their memberships, the agency's policies)?
    /// A person with no membership views nothing, nor does one whose access is closed (k-access-end: refused at once,
    /// never an error that sends the message back for another try). `internal`: its internal fields too.
    pub(crate) async fn may_view(
        &self,
        tenant: TenantId,
        person: Uuid,
        table: &str,
        id: Uuid,
        internal: bool,
    ) -> Result<bool, KernelError> {
        let ctx = RequestCtx::user(tenant, ActorId(person));
        let s = match self.open(&ctx, false).await {
            Err(KernelError::Forbidden) => return Ok(false),
            Err(KernelError::Refused(r)) if r.code == crate::principal::ACCESS_CLOSED => {
                return Ok(false);
            }
            s => s?,
        };
        let r = async {
            let t = self.exposed(table)?;
            let view = self.residual(&s, &ctx, t, "view")?;
            if view == Residual::Never {
                return Ok(false);
            }
            let q = query::ids_matching(t, tenant, &[id], &view)?;
            let seen = !s.tx.query(&q).await?.is_empty();
            Ok(seen && (!internal || self.internal_shown(&s, &ctx, t, id).await?))
        }
        .await;
        self.finish(s, r).await
    }

    /// The address replies to a message about the record `id` go to: its declared person's own contact point on the
    /// channel and purpose, read now and never stored. `None` when there is none, when they opted out, or when they
    /// may no longer view the record (someone who left the school gets no replies).
    pub(crate) async fn reply_address(
        &self,
        tenant: TenantId,
        (table, id): (&str, Uuid),
        whose: &Source,
        contact: Request<'_>,
    ) -> Result<Option<String>, KernelError> {
        let tx = self.begin(tenant, false).await?;
        let found = async {
            let t = self.internal(table)?;
            let q = query::select_by_id(t, tenant, id, &Residual::Always)?;
            let rows = tx.query(&q).await?;
            let Some(row) = rows.first() else {
                return Ok(None);
            };
            let rec = db::decode(t, row)?;
            let who = self.set_members(&tx, tenant, whose, id, &rec, 1).await?;
            let Some(party) = who.first().copied() else {
                return Ok(None);
            };
            let to = Request { party, ..contact };
            let r = self.resolve_recipient(&tx, tenant, &to).await?;
            Ok(r.ok().and_then(|r| r.address).map(|a| (party, a)))
        }
        .await;
        let Some((party, address)) = Self::end(tx, found).await? else {
            return Ok(None);
        };
        let live = self.may_view(tenant, party, table, id, false).await?;
        Ok(live.then_some(address))
    }

    /// The roles the agency's setting `key` lists.
    async fn listed_roles(
        &self,
        tx: &TenantTx,
        tenant: TenantId,
        key: &str,
    ) -> Result<Vec<String>, KernelError> {
        let v = self.setting_in_str(tx, tenant, key).await?;
        let list = v
            .as_array()
            .map(|a| a.iter().map(|x| x.as_str().map(String::from)));
        list.and_then(Iterator::collect)
            .ok_or_else(|| KernelError::Config(format!("{key} is no list")))
    }

    async fn set_members(
        &self,
        tx: &TenantTx,
        tenant: TenantId,
        s: &Source,
        id: Uuid,
        rec: &Record,
        limit: usize,
    ) -> Result<Vec<Uuid>, KernelError> {
        let limit = limit as i64;
        let fixed = |sql: &str, params: Vec<Param>, limit: i64| {
            let mut b = Binder::new(tenant);
            for p in params {
                b.bind(p);
            }
            b.bind(Param::Int8(limit));
            b.finish(sql.to_string())
        };
        let q: Built = match s {
            Source::Field(f) => return Ok(uuid_in(rec, f).into_iter().collect()),
            Source::Through { on, table, field } => {
                let Some(other) = uuid_in(rec, on) else {
                    return Ok(vec![]);
                };
                let t = self.internal(table)?;
                let q = query::select_by_id(t, tenant, other, &Residual::Always)?;
                let rows = tx.query(&q).await?;
                let r = rows.first().map(|r| db::decode(t, r)).transpose()?;
                return Ok(r.and_then(|r| uuid_in(&r, field)).into_iter().collect());
            }
            Source::Related {
                table,
                by,
                party,
                where_in,
                except,
                person,
            } => {
                let person = match person {
                    None => None,
                    Some(p) => Some((
                        self.internal(&p.table)?,
                        p.by.as_str(),
                        p.where_in.as_slice(),
                    )),
                };
                query::related_parties(
                    self.internal(table)?,
                    tenant,
                    (by, id),
                    party,
                    query::Kept {
                        where_in,
                        except: except.iter().filter_map(|f| uuid_in(rec, f)).collect(),
                        person,
                    },
                    limit,
                )?
            }
            // A pack without memberships has no staff and no guardians.
            _ if self.catalog.table(crate::MEMBERSHIPS).is_none() => return Ok(vec![]),
            Source::Staff {
                roles,
                roles_key,
                at,
                except,
            } => match uuid_in(rec, at) {
                // A staff member whose membership has ended is not reached either (k-access-end).
                Some(unit) => {
                    let roles = match roles_key {
                        Some(k) => self.listed_roles(tx, tenant, k).await?,
                        None => roles.clone(),
                    };
                    // Read past those left out below: a set over the cap stays over it.
                    fixed(
                        STAFF,
                        vec![
                            Param::TextArray(roles),
                            Param::Uuid(unit),
                            Param::Time(self.clock.now(tenant)),
                        ],
                        limit.saturating_add(except.len() as i64),
                    )
                }
                None => return Ok(vec![]),
            },
            Source::GuardiansOf(f) | Source::FamilyOf { party: f, .. } => match uuid_in(rec, f) {
                Some(p) => {
                    let mut b = Binder::new(tenant);
                    b.bind(Param::Json(serde_json::json!([p.to_string()])));
                    b.bind(Param::Int8(limit));
                    // A guardian whose membership has ended is not reached (k-access-end).
                    b.bind(Param::Time(self.clock.now(tenant)));
                    b.finish(GUARDIANS.to_string())
                }
                None => return Ok(vec![]),
            },
        };
        let mut found = tx
            .query(&q)
            .await?
            .iter()
            .map(|r| {
                r.try_get::<_, Uuid>(0)
                    .map_err(|e| KernelError::Db(e.to_string()))
            })
            .collect::<Result<Vec<_>, _>>()?;
        if let Source::Staff { except, .. } = s {
            let left_out: Vec<_> = except.iter().filter_map(|f| uuid_in(rec, f)).collect();
            found.retain(|p| !left_out.contains(p));
        }
        if let Source::FamilyOf { party, except } = s {
            // Whether they have a guardian is asked first: one left out is still theirs.
            if found.is_empty() {
                found.extend(uuid_in(rec, party));
            }
            found.retain(|p| !except.iter().any(|f| uuid_in(rec, f) == Some(*p)));
        }
        Ok(found)
    }
}
