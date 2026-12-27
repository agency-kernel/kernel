//! Matching module (ADR 022, docs/planning-module.md step 12): candidates for a request, scored by the pack's
//! rules, saved as proposals that a person accepts or refuses, a capacity ledger the accept pays from, and group
//! drafts that are not saved until confirmed. Nothing is ever assigned without a person's accept.
//!
//! Everything about the pack comes from its matcher declaration (`packs/<pack>/matching.yaml`, loaded and checked by
//! `manifest`): the entities, fields, constraints, weights, mappings and commands. The module names none of them.
//! It uses only the `kernel-api` ports, always with the caller's context:
//! - candidates are two typed list filters (the ledger rows with room, then their windows), run by the kernel as SQL
//!   inside the caller's view residual: a candidate the caller may not see is never read, and nothing is filtered
//!   in memory;
//! - an accept is one unit of work: the outcome record, the ledger's module-only `take` (which locks the ledger row
//!   and is held to the blueprint's rule that nothing is taken past zero) and the proposal's module-only `accept`
//!   with the version it was read at. Two concurrent accepts of the last place: one commits, the other is refused
//!   and writes nothing;
//! - compatibility rules (ADR 022 amendment 4) narrow those candidates: each side's person is read as the
//!   matcher's declared principal and every rule that is on must hold, for proposals and again at accept.
pub mod cel;
mod compat;
pub mod holds;
pub mod request;
pub mod write_check;

use std::sync::Arc;

use cel_interpreter::Value as Cel;
use kernel_api::{
    Clock, ConfigKey, Dir, ListFilter, ListQuery, PortError, PortResult, Reason, Record, RecordId,
    Records, RequestCtx, Settings, TimeDelta, Uuid, Value, Write, read,
};
use manifest::matching::{EXPIRES_AT, LEDGER, OFFER, PARTY, REASONS, REQUEST, SCORE, WINDOW};
use manifest::{Blueprint, Manifest, MatcherDecl};
use serde_json::{Map, Value as J, json};

/// This module's id in the pack's module manifests: its routes and entities are gated with it.
pub const MODULE: &str = "matching";

/// H11: limits are declared keys.
const CANDIDATES_MAX: ConfigKey = ConfigKey("matching.candidates_max");
const PROPOSALS_MAX: ConfigKey = ConfigKey("matching.proposals_max");
const TTL_HOURS: ConfigKey = ConfigKey("matching.proposal_ttl_hours");
const GROUP_SIZE_MIN: ConfigKey = ConfigKey("matching.group_size_min");
const GROUP_SIZE_MAX: ConfigKey = ConfigKey("matching.group_size_max");

/// Every record's id field (the kernel's).
const ID: &str = "id";

/// One candidate: a party with a ledger row that has room and a window that fits, its score and the rules that
/// gave it.
#[derive(Debug, Clone, PartialEq)]
pub struct Candidate {
    pub party: Uuid,
    pub window: Record,
    pub ledger: Record,
    pub score: i64,
    /// `[{rule, weight}]`, in declaration order.
    pub reasons: J,
}

/// Candidates for one request, best first. `truncated`: the candidate cap was reached, so better ones may exist
/// beyond it (a person should narrow the request).
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Ranked {
    pub candidates: Vec<Candidate>,
    pub truncated: bool,
}

pub struct Matching<R: Records, S: Settings> {
    records: R,
    settings: S,
    clock: Arc<dyn Clock>,
    man: &'static Manifest,
}

fn internal(m: &str) -> PortError {
    PortError::Internal(format!("{MODULE}: {m}"))
}

fn table<'a>(man: &'a Manifest, entity: &str) -> PortResult<&'a Blueprint> {
    man.blueprint(entity)
        .ok_or_else(|| internal(&format!("{entity} has no blueprint")))
}

fn int_setting(v: J, key: ConfigKey) -> PortResult<i64> {
    v.as_i64()
        .ok_or_else(|| internal(&format!("{} is not an int", key.0)))
}

fn uuid_of(v: &J) -> Option<Uuid> {
    v.as_str().and_then(|s| Uuid::parse_str(s).ok())
}

impl<R: Records, S: Settings> Matching<R, S> {
    pub fn new(records: R, settings: S, clock: Arc<dyn Clock>, man: &'static Manifest) -> Self {
        Self {
            records,
            settings,
            clock,
            man,
        }
    }

    /// The declared matcher `id` (404 `matching.unknown_matcher` for any other).
    pub fn matcher(&self, id: &str) -> PortResult<&'static MatcherDecl> {
        self.man.matcher(id).ok_or_else(|| {
            PortError::Refused(Reason::new("matching.unknown_matcher").with("matcher", id))
        })
    }

    async fn limit(&self, ctx: &RequestCtx, key: ConfigKey) -> PortResult<i64> {
        int_setting(self.settings.setting(ctx, key).await?, key)
    }

    /// Candidates for `req` that can take `need` places, best first; `only` narrows to one party (a confirm
    /// checks its choice again). Both reads are the caller's own lists: the kernel adds the tenant, the caller's
    /// view residual and the compiled constraints to the SQL.
    pub async fn candidates(
        &self,
        ctx: &RequestCtx,
        m: &MatcherDecl,
        req: &Map<String, J>,
        need: i64,
        only: Option<Uuid>,
    ) -> PortResult<Ranked> {
        let cap = self.limit(ctx, CANDIDATES_MAX).await?;
        let cap_u = u32::try_from(cap).map_err(|_| internal("candidate cap out of range"))?;
        let lt = table(self.man, &m.capacity.entity)?;
        let wt = table(self.man, &m.windows.entity)?;
        // 1. Ledger rows with room for `need`, most room first.
        let mut terms = render_all(m, &m.capacity.constraints, lt, req)?;
        terms.push(ListFilter::Range(
            m.capacity.remaining.clone(),
            Some(Value::Int(need)),
            None,
        ));
        if let Some(p) = only {
            terms.push(ListFilter::Eq(m.capacity.party.clone(), Value::Uuid(p)));
        }
        let ledgers = self
            .records
            .list(
                ctx,
                &lt.table,
                ListQuery::default()
                    .typed(ListFilter::All(terms))
                    .order(&m.capacity.remaining, Dir::Desc)
                    .limit(cap_u),
            )
            .await?;
        let truncated = ledgers.len() >= cap_u as usize;
        let mut parties: Vec<Uuid> = vec![];
        for l in &ledgers {
            let p = read::uuid(l, &m.capacity.party)?;
            if !parties.contains(&p) {
                parties.push(p);
            }
        }
        // Only the parties that fit the request's other sides (the compatibility rules, read as the principal).
        let parties = self
            .compatible(ctx, m, &Self::fixed_of(m, req, &[])?, parties)
            .await?;
        if parties.is_empty() {
            return Ok(Ranked {
                candidates: vec![],
                truncated,
            });
        }
        // 2. Their windows that fit the request (the `in` term is SQL too). The first fitting window of a party
        // stands for it.
        let mut terms = render_all(m, &m.windows.constraints, wt, req)?;
        terms.push(ListFilter::In(
            m.windows.party.clone(),
            parties.iter().map(|p| Value::Uuid(*p)).collect(),
        ));
        let windows = self
            .records
            .list(
                ctx,
                &wt.table,
                ListQuery::default()
                    .typed(ListFilter::All(terms))
                    .order(ID, Dir::Asc)
                    .limit(cap_u),
            )
            .await?;
        // A party with more fitting windows than the cap leaves could be missed: say so like a capped ledger list.
        let truncated = truncated || windows.len() >= cap_u as usize;
        let request = cel::of_json(&J::Object(req.clone()));
        // Each rule's weight from its declared key (registry default, pack and tenant values), read once.
        let mut weights = vec![];
        for r in &m.scoring {
            let key = self
                .man
                .key(&r.weight_key)
                .map(|k| ConfigKey(k.key.as_str()))
                .ok_or_else(|| internal(&format!("{} is not declared", r.weight_key)))?;
            weights.push(self.limit(ctx, key).await?);
        }
        let mut out: Vec<Candidate> = vec![];
        for w in windows {
            let party = read::uuid(&w, &m.windows.party)?;
            if out.iter().any(|c| c.party == party) {
                continue;
            }
            let Some(ledger) = ledgers
                .iter()
                .find(|l| read::uuid(l, &m.capacity.party).ok() == Some(party))
                .cloned()
            else {
                continue;
            };
            let vars = [
                (REQUEST, request.clone()),
                (WINDOW, cel::of_record(&w)),
                (LEDGER, cel::of_record(&ledger)),
            ];
            let (mut score, mut reasons) = (0, vec![]);
            for (r, w) in m.scoring.iter().zip(&weights) {
                if cel::holds(&r.when, &vars)? {
                    score += w;
                    reasons.push(json!({ "rule": r.name, "weight": w }));
                }
            }
            out.push(Candidate {
                party,
                window: w,
                ledger,
                score,
                reasons: J::Array(reasons),
            });
        }
        // Best score first; ties by most room left, then by party id (stable across runs).
        out.sort_by(|a, b| {
            b.score
                .cmp(&a.score)
                .then_with(|| remaining(m, b).cmp(&remaining(m, a)))
                .then_with(|| a.party.cmp(&b.party))
        });
        Ok(Ranked {
            candidates: out,
            truncated,
        })
    }

    /// The proposal's fields for one candidate (the pack's mapping), with a fresh id.
    fn proposal_fields(
        &self,
        m: &MatcherDecl,
        req: &Map<String, J>,
        c: &Candidate,
        expires: kernel_api::DateTime<kernel_api::Utc>,
    ) -> PortResult<Record> {
        let pt = table(self.man, &m.proposal.entity)?;
        let vars = [
            (REQUEST, cel::of_json(&J::Object(req.clone()))),
            (WINDOW, cel::of_record(&c.window)),
            (LEDGER, cel::of_record(&c.ledger)),
            (PARTY, Cel::String(Arc::new(c.party.to_string()))),
            (SCORE, Cel::Int(c.score)),
            (REASONS, cel::of_json(&c.reasons)),
            (EXPIRES_AT, cel::timestamp(expires)),
        ];
        let mut rec = map_fields(pt, &m.proposal.fields, &vars)?;
        rec.insert(ID.into(), Value::Uuid(Uuid::now_v7()));
        Ok(rec)
    }

    async fn expiry(&self, ctx: &RequestCtx) -> PortResult<kernel_api::DateTime<kernel_api::Utc>> {
        let hours = self.limit(ctx, TTL_HOURS).await?;
        Ok(self.clock.now(ctx.tenant) + TimeDelta::hours(hours))
    }

    /// The candidates for a request, best first, as [`Matching::propose`] would rank them (the same body, with
    /// `only` for one party), writing nothing: a person looks before proposing.
    pub async fn rank(
        &self,
        ctx: &RequestCtx,
        matcher: &str,
        body: &J,
        only: Option<Uuid>,
    ) -> PortResult<Ranked> {
        let m = self.matcher(matcher)?;
        let req = request::check(&m.request, body)?;
        self.candidates(ctx, m, &req, 1, only).await
    }

    /// Runs the matcher and saves the best candidates as proposals (at most `matching.proposals_max`), each with
    /// its score and reasons. Saving is the caller's own create: the kernel checks their create access and every
    /// reference. Nothing is assigned: a person accepts one later. With `only` (a party the caller names, the
    /// proposal's `party` field in a route form) the proposal is for that party alone: a party that is no
    /// candidate under the caller's view (hidden, missing, full or not available) is refused, one answer for all.
    pub async fn propose(
        &self,
        ctx: &RequestCtx,
        matcher: &str,
        body: &J,
        only: Option<Uuid>,
    ) -> PortResult<(Vec<Record>, bool)> {
        let m = self.matcher(matcher)?;
        let req = request::check(&m.request, body)?;
        let ranked = self.candidates(ctx, m, &req, 1, only).await?;
        if only.is_some() && ranked.candidates.is_empty() {
            return Err(PortError::refused("matching.not_a_candidate"));
        }
        let max = usize::try_from(self.limit(ctx, PROPOSALS_MAX).await?)
            .map_err(|_| internal("match cap out of range"))?;
        let expires = self.expiry(ctx).await?;
        let pt = table(self.man, &m.proposal.entity)?;
        let writes = ranked
            .candidates
            .iter()
            .take(max)
            .map(|c| {
                Ok(Write::Create {
                    entity: pt.table.clone(),
                    fields: self.proposal_fields(m, &req, c, expires)?,
                })
            })
            .collect::<PortResult<Vec<_>>>()?;
        if writes.is_empty() {
            return Ok((vec![], ranked.truncated));
        }
        Ok((self.records.batch(ctx, writes).await?, ranked.truncated))
    }

    /// The ledger row of `party`, read through the caller's view with the ledger's constraints. Hidden, archived
    /// or missing are one answer: the party is not a candidate.
    async fn ledger_of(
        &self,
        ctx: &RequestCtx,
        m: &MatcherDecl,
        party: Uuid,
    ) -> PortResult<Record> {
        let lt = table(self.man, &m.capacity.entity)?;
        let mut terms = render_all(m, &m.capacity.constraints, lt, &Map::new())?;
        terms.push(ListFilter::Eq(m.capacity.party.clone(), Value::Uuid(party)));
        self.records
            .list(
                ctx,
                &lt.table,
                ListQuery::default().typed(ListFilter::All(terms)).limit(1),
            )
            .await?
            .into_iter()
            .next()
            .ok_or_else(|| PortError::refused("matching.not_a_candidate"))
    }

    /// The writes that accept stored proposals: per proposal its outcome record and its accept (with the version
    /// it was read at and the outcome's id), plus one take of the ledger for all of them. The take comes before
    /// the accepts so every unit of work locks the ledger row first (one lock order, no deadlock between accepts).
    fn accept_writes(
        &self,
        m: &MatcherDecl,
        ledger: &Record,
        offers: &[Record],
        created: &[Record],
    ) -> PortResult<Vec<Write>> {
        let (pt, ot, lt) = (
            table(self.man, &m.proposal.entity)?,
            table(self.man, &m.outcome.entity)?,
            table(self.man, &m.capacity.entity)?,
        );
        let mut writes: Vec<Write> = created
            .iter()
            .map(|f| Write::Create {
                entity: pt.table.clone(),
                fields: f.clone(),
            })
            .collect();
        let mut accepts = vec![];
        for p in offers {
            let pid = read::uuid(p, ID)?;
            let mut out = map_fields(ot, &m.outcome.fields, &[(OFFER, cel::of_record(p))])?;
            let oid = Uuid::now_v7();
            out.insert(ID.into(), Value::Uuid(oid));
            writes.push(Write::Create {
                entity: ot.table.clone(),
                fields: out,
            });
            accepts.push(Write::Command {
                entity: pt.table.clone(),
                id: RecordId(pid),
                command: m.proposal.accept.clone(),
                inputs: Record::new(),
                fields: Record::from([
                    (m.proposal.link.clone(), Value::Uuid(oid)),
                    (
                        manifest::VERSION.into(),
                        p.get(manifest::VERSION).cloned().unwrap_or(Value::Int(1)),
                    ),
                ]),
            });
        }
        let mut inputs =
            Record::from([(m.capacity.count.clone(), Value::Int(offers.len() as i64))]);
        if let (Some(r), [one]) = (&m.capacity.reference, offers) {
            inputs.insert(r.clone(), Value::Uuid(read::uuid(one, ID)?));
        }
        writes.push(Write::Command {
            entity: lt.table.clone(),
            id: RecordId(read::uuid(ledger, ID)?),
            command: m.capacity.take.clone(),
            inputs,
            fields: Record::new(),
        });
        writes.extend(accepts);
        Ok(writes)
    }

    /// A person accepts one proposal: in one unit of work its outcome is created, one place is taken from the
    /// proposed party's ledger and the proposal is accepted (refused when it changed since it was read, expired,
    /// already decided, or when the ledger has no place left). The outcome's create is judged by the module's
    /// write check, so a pair that breaks a compatibility rule is refused there. Returns the outcome record.
    pub async fn accept(
        &self,
        ctx: &RequestCtx,
        matcher: &str,
        id: RecordId,
    ) -> PortResult<Record> {
        let m = self.matcher(matcher)?;
        let pt = table(self.man, &m.proposal.entity)?;
        let p = self.records.get(ctx, &pt.table, id).await?;
        let party = read::uuid(&p, &m.proposal.party)?;
        let ledger = self.ledger_of(ctx, m, party).await?;
        self.check_not_held(ctx, m, std::slice::from_ref(&p))
            .await?;
        let writes = self.accept_writes(m, &ledger, std::slice::from_ref(&p), &[])?;
        let done = self.records.batch(ctx, writes).await?;
        done.into_iter()
            .next()
            .ok_or_else(|| internal("accept wrote nothing"))
    }

    /// The request with the group's first member in the member field (so it checks like a plain request), the
    /// members, and the gate.
    async fn group_request(
        &self,
        ctx: &RequestCtx,
        m: &'static MatcherDecl,
        body: &J,
    ) -> PortResult<(Map<String, J>, Vec<Uuid>)> {
        let g = m
            .group
            .as_ref()
            .ok_or_else(|| PortError::refused("matching.group_not_allowed"))?;
        let mut o = body.as_object().cloned().unwrap_or_default();
        let members_j = o.remove(GROUP_MEMBERS).unwrap_or(J::Null);
        let members: Vec<Uuid> = members_j
            .as_array()
            .ok_or_else(|| request_invalid(GROUP_MEMBERS, "list"))?
            .iter()
            .map(|v| uuid_of(v).ok_or_else(|| request_invalid(GROUP_MEMBERS, "uuid")))
            .collect::<PortResult<_>>()?;
        let (min, max) = (
            self.limit(ctx, GROUP_SIZE_MIN).await?,
            self.limit(ctx, GROUP_SIZE_MAX).await?,
        );
        let mut distinct = members.clone();
        distinct.sort();
        distinct.dedup();
        let n = members.len() as i64;
        if n < min || n > max || distinct.len() != members.len() {
            return Err(PortError::Invalid(
                Reason::new("matching.group_size")
                    .with("min", min)
                    .with("max", max),
            ));
        }
        if o.contains_key(&g.member) {
            return Err(request_invalid(&g.member, "unknown"));
        }
        o.insert(g.member.clone(), json!(members[0].to_string()));
        let req = request::check(&m.request, &J::Object(o))?;
        if let Some(a) = &g.allowed {
            let gt = table(self.man, &a.entity)?;
            let id = req
                .get(&a.id)
                .and_then(uuid_of)
                .ok_or_else(|| request_invalid(&a.id, "uuid"))?;
            let rec = self.records.get(ctx, &gt.table, RecordId(id)).await?;
            if !cel::holds(&a.require, &[(GATE_RECORD, cel::of_record(&rec))])? {
                return Err(PortError::refused(&a.refused));
            }
        }
        Ok((req, members))
    }

    /// A group draft: the candidates that can take the whole group on the request's slot, best first. Nothing is
    /// written; a person confirms one with [`Matching::confirm_group`].
    pub async fn group_draft(
        &self,
        ctx: &RequestCtx,
        matcher: &str,
        body: &J,
    ) -> PortResult<Ranked> {
        let m = self.matcher(matcher)?;
        let (req, members) = self.group_request(ctx, m, body).await?;
        let ranked = self
            .candidates(ctx, m, &req, members.len() as i64, None)
            .await?;
        self.fit_group(ctx, m, &req, &members, ranked).await
    }

    /// Confirms a group draft for the chosen party (`party` in the body): the party is checked again as a
    /// candidate for the whole group under the caller's view, then in one unit of work one accepted proposal and
    /// one outcome per member are written and the group's size is taken from the ledger. Returns the outcomes.
    pub async fn confirm_group(
        &self,
        ctx: &RequestCtx,
        matcher: &str,
        body: &J,
    ) -> PortResult<Vec<Record>> {
        let m = self.matcher(matcher)?;
        let mut body = body.clone();
        let party = body
            .as_object_mut()
            .and_then(|o| o.remove(GROUP_PARTY))
            .as_ref()
            .and_then(uuid_of)
            .ok_or_else(|| request_invalid(GROUP_PARTY, "uuid"))?;
        let (req, members) = self.group_request(ctx, m, &body).await?;
        let n = members.len() as i64;
        let ranked = self.candidates(ctx, m, &req, n, Some(party)).await?;
        let ranked = self.fit_group(ctx, m, &req, &members, ranked).await?;
        let c = ranked
            .candidates
            .into_iter()
            .next()
            .ok_or_else(|| PortError::refused("matching.not_a_candidate"))?;
        let member_field = &m
            .group
            .as_ref()
            .ok_or_else(|| internal("group without a declaration"))?
            .member;
        let expires = self.expiry(ctx).await?;
        let mut created = vec![];
        for b in &members {
            let mut r = req.clone();
            r.insert(member_field.clone(), json!(b.to_string()));
            created.push(self.proposal_fields(m, &r, &c, expires)?);
        }
        // The outcomes read the proposals as written (one is version 1 right after its create).
        let offers: Vec<Record> = created
            .iter()
            .map(|f| {
                let mut f = f.clone();
                f.insert(manifest::VERSION.into(), Value::Int(1));
                f
            })
            .collect();
        self.check_not_held(ctx, m, &offers).await?;
        let writes = self.accept_writes(m, &c.ledger, &offers, &created)?;
        let ot = table(self.man, &m.outcome.entity)?;
        let done = self.records.batch(ctx, writes.clone()).await?;
        Ok(writes
            .iter()
            .zip(done)
            .filter(|(w, _)| matches!(w, Write::Create { entity, .. } if *entity == ot.table))
            .map(|(_, r)| r)
            .collect())
    }
}

/// Body fields of group routes besides the request: the members, and on confirm the chosen party.
pub const GROUP_MEMBERS: &str = "members";
pub const GROUP_PARTY: &str = "party";
/// The variable a group gate's condition reads.
const GATE_RECORD: &str = "record";

fn request_invalid(field: &str, detail: &str) -> PortError {
    PortError::Invalid(
        Reason::new("matching.request_invalid")
            .with("field", field)
            .with("detail", detail),
    )
}

fn remaining(m: &MatcherDecl, c: &Candidate) -> i64 {
    read::int(&c.ledger, &m.capacity.remaining).unwrap_or_default()
}

fn render_all(
    m: &MatcherDecl,
    cs: &[manifest::ConstraintDecl],
    b: &Blueprint,
    req: &Map<String, J>,
) -> PortResult<Vec<ListFilter>> {
    cs.iter()
        .map(|c| {
            manifest::matching::compile(&c.when, b, &m.request)
                .and_then(|cond| cond.render(req))
                .map_err(|e| internal(&format!("constraint {}: {e}", c.name)))
        })
        .collect()
}

/// Evaluates a mapping into the fields of `b`.
fn map_fields(
    b: &Blueprint,
    fields: &std::collections::BTreeMap<String, String>,
    vars: &[(&str, Cel)],
) -> PortResult<Record> {
    let mut out = Record::new();
    for (f, src) in fields {
        let decl = b
            .field(f)
            .ok_or_else(|| internal(&format!("{}.{f} is not a field", b.entity)))?;
        out.insert(
            f.clone(),
            cel::field_value(f, decl.ty, &cel::eval(src, vars)?)?,
        );
    }
    Ok(out)
}
