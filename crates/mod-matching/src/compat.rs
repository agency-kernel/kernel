//! Compatibility rules (ADR 022 amendment 4): who may be paired with whom, whoever asks. Each side's person record
//! is read as the matcher's declared principal (it may read fields the caller cannot, such as gender), by party
//! id in one typed list, and each rule that is on is CEL over the sides. Only the parties that fit come back: no
//! field, no rule name, no count of the ones left out. The parties tested are always a set the caller already
//! reached (its ledgers, or one proposal), so the rules narrow what the caller sees and never widen it.
use std::collections::{HashMap, HashSet};
use std::sync::Arc;

use cel_interpreter::Value as Cel;
use kernel_api::{
    ConfigKey, ListFilter, ListQuery, PortError, PortResult, Records, RequestCtx, Settings, Uuid,
    Value, read,
};
use manifest::{CompatDecl, CompatRule, MatcherDecl};

use crate::{ID, Matching, cel, internal, table};

/// The refusal of an accept whose pair breaks a rule: one answer for every rule.
pub(crate) const INCOMPATIBLE: &str = "matching.incompatible";
/// The kernel clamps every list to this; a read sized at or above it could be cut short without telling.
const LIST_MAX: ConfigKey = ConfigKey("kernel.list_limit_max");
/// The most values one filter takes; a read of more ids goes in parts of this many.
const FILTER_MAX: ConfigKey = ConfigKey("records.filter_max_values");

impl<R: Records, S: Settings> Matching<R, S> {
    /// The rules that are on for the caller's tenant (each one's declared bool key).
    async fn rules_on<'a>(
        &self,
        ctx: &RequestCtx,
        k: &'a CompatDecl,
    ) -> PortResult<Vec<&'a CompatRule>> {
        let mut on = vec![];
        for r in &k.rules {
            let key = self
                .man
                .key(&r.setting)
                .map(|d| ConfigKey(d.key.as_str()))
                .ok_or_else(|| internal(&format!("{} is not declared", r.setting)))?;
            if self.settings.setting(ctx, key).await?.as_bool() == Some(true) {
                on.push(r);
            }
        }
        Ok(on)
    }

    /// Rows for the person records of `n` parties: room for two a party, one more to tell a full page, and below
    /// the kernel's list cap (`kernel.list_limit_max`), which would otherwise cut the read short without telling.
    async fn person_rows(&self, ctx: &RequestCtx, n: usize) -> PortResult<u32> {
        let want = u32::try_from(n * 2 + 1).map_err(|_| internal("too many parties"))?;
        let cap = self
            .settings
            .setting(ctx, LIST_MAX)
            .await?
            .as_i64()
            .unwrap_or(0);
        if i64::from(want) >= cap {
            return Err(internal(&format!(
                "the persons of {n} parties do not fit below {}",
                LIST_MAX.0
            )));
        }
        Ok(want)
    }

    /// Of `parties`, the ones with a person record the caller itself sees (its own list, its own view). A party
    /// the caller does not see is judged as one with no record: the rules never tell what the caller cannot read
    /// of a person it does not see (review of k-match-compatibility 1b).
    async fn seen(
        &self,
        ctx: &RequestCtx,
        k: &CompatDecl,
        parties: &[Uuid],
    ) -> PortResult<HashSet<Uuid>> {
        let pt = table(self.man, &k.person.entity)?;
        let limit = self.person_rows(ctx, parties.len()).await?;
        let rows = self
            .records
            .list(
                ctx,
                &pt.table,
                ListQuery::default()
                    .typed(ListFilter::In(
                        k.person.party.clone(),
                        parties.iter().map(|p| Value::Uuid(*p)).collect(),
                    ))
                    .order(ID, kernel_api::Dir::Asc)
                    .limit(limit),
            )
            .await?;
        if rows.len() >= limit as usize {
            return Err(internal(
                "too many person records for the parties of one request",
            ));
        }
        rows.iter()
            .map(|r| read::uuid(r, &k.person.party))
            .collect()
    }

    /// The person records of `parties`, read as the principal, as CEL maps by party. A party with no person record
    /// reads as one record with every field null (a rule then sees no gender, no level). A party may have several
    /// (one actor, two persons): each is kept, and a pair fits only when every one of them fits.
    async fn persons(
        &self,
        ctx: &RequestCtx,
        k: &CompatDecl,
        parties: &[Uuid],
    ) -> PortResult<HashMap<Uuid, Vec<Cel>>> {
        let as_principal = self
            .man
            .principal_ctx(ctx.tenant, &k.principal)
            .ok_or_else(|| internal(&format!("{} is not a declared principal", k.principal)))?;
        let pt = table(self.man, &k.person.entity)?;
        let limit = self.person_rows(ctx, parties.len()).await?;
        let rows = self
            .records
            .list(
                &as_principal,
                &pt.table,
                ListQuery::default()
                    .typed(ListFilter::In(
                        k.person.party.clone(),
                        parties.iter().map(|p| Value::Uuid(*p)).collect(),
                    ))
                    .order(ID, kernel_api::Dir::Asc)
                    .limit(limit),
            )
            .await?;
        if rows.len() >= limit as usize {
            return Err(internal(
                "too many person records for the parties of one request",
            ));
        }
        let items = self.items(&as_principal, k, &rows).await?;
        let mut out: HashMap<Uuid, Vec<Cel>> = HashMap::new();
        for r in &rows {
            let mut m: HashMap<String, Cel> = r
                .iter()
                .map(|(f, v)| (f.clone(), cel::of_value(v)))
                .collect();
            for (name, i) in &k.person.items {
                let named =
                    ids_of(r.get(&i.field)).filter_map(|id| items.get(&(name, id)).cloned());
                m.insert(name.clone(), Cel::List(Arc::new(named.collect())));
            }
            out.entry(read::uuid(r, &k.person.party)?)
                .or_default()
                .push(m.into());
        }
        for p in parties {
            out.entry(*p).or_insert_with(|| vec![no_record(pt, k)]);
        }
        Ok(out)
    }

    /// The records the persons `rows` name in their item fields (`person.items`), read as the principal, by item
    /// name and id. The ids go in parts of `records.filter_max_values`, each read with a limit of its own length:
    /// each id is a key, so a part returns at most one row for it and is never cut.
    async fn items<'k>(
        &self,
        as_principal: &RequestCtx,
        k: &'k CompatDecl,
        rows: &[kernel_api::Record],
    ) -> PortResult<HashMap<(&'k String, Uuid), Cel>> {
        let mut out = HashMap::new();
        let part = self
            .settings
            .setting(as_principal, FILTER_MAX)
            .await?
            .as_i64()
            .and_then(|n| usize::try_from(n).ok())
            .filter(|n| *n > 0)
            .ok_or_else(|| internal(&format!("{} is not a positive number", FILTER_MAX.0)))?;
        for (name, i) in &k.person.items {
            let ids: HashSet<Uuid> = rows.iter().flat_map(|r| ids_of(r.get(&i.field))).collect();
            if ids.is_empty() {
                continue;
            }
            let t = table(self.man, &i.entity)?;
            let ids: Vec<Uuid> = ids.into_iter().collect();
            for part in ids.chunks(part) {
                let limit = u32::try_from(part.len()).map_err(|_| internal("too many items"))?;
                let got = self
                    .records
                    .list(
                        as_principal,
                        &t.table,
                        ListQuery::default()
                            .typed(ListFilter::In(
                                ID.into(),
                                part.iter().map(|p| Value::Uuid(*p)).collect(),
                            ))
                            .order(ID, kernel_api::Dir::Asc)
                            .limit(limit),
                    )
                    .await?;
                for r in &got {
                    out.insert((name, read::uuid(r, ID)?), cel::of_record(r));
                }
            }
        }
        Ok(out)
    }

    /// The declared keys the rules read as `params` (`compatibility.params`), the tenant's values.
    async fn params(&self, ctx: &RequestCtx, k: &CompatDecl) -> PortResult<Cel> {
        let mut m: HashMap<String, Cel> = HashMap::new();
        for (name, key) in &k.params {
            let d = self
                .man
                .key(key)
                .ok_or_else(|| internal(&format!("{key} is not declared")))?;
            let v = self
                .settings
                .setting(ctx, ConfigKey(d.key.as_str()))
                .await?;
            m.insert(name.clone(), cel::of_json(&v));
        }
        Ok(m.into())
    }

    /// Of `candidates` (parties of the side a proposal names, the one the matcher searches), the ones that fit the
    /// fixed parties `fixed`: see [`Self::compatible_on`].
    pub(crate) async fn compatible(
        &self,
        ctx: &RequestCtx,
        m: &MatcherDecl,
        fixed: &[(&str, Vec<Uuid>)],
        candidates: Vec<Uuid>,
    ) -> PortResult<Vec<Uuid>> {
        let Some(h) = &m.holds else {
            return Ok(candidates);
        };
        let searched = h
            .sides
            .iter()
            .find(|s| s.proposal == m.proposal.party)
            .ok_or_else(|| internal("no side is the searched one"))?;
        self.compatible_on(ctx, m, &searched.name, fixed, candidates)
            .await
    }

    /// Of `candidates` (parties of the side named `searched`), the ones that fit the fixed parties `fixed` (each
    /// other side's name and parties: one, or every member of a group), in their order. A candidate fits only when
    /// it fits every fixed party. A fixed party the caller does not see reads as one with no person record. A
    /// matcher without rules, or with every rule off, keeps them all. Either side may be the searched one: the
    /// rules name both, so pupils for a provider and providers for a pupil are judged by the same rules.
    pub(crate) async fn compatible_on(
        &self,
        ctx: &RequestCtx,
        m: &MatcherDecl,
        searched: &str,
        fixed: &[(&str, Vec<Uuid>)],
        candidates: Vec<Uuid>,
    ) -> PortResult<Vec<Uuid>> {
        let Some(k) = &m.compatibility else {
            return Ok(candidates);
        };
        let rules = self.rules_on(ctx, k).await?;
        if rules.is_empty() || candidates.is_empty() {
            return Ok(candidates);
        }
        let fixed_parties: Vec<Uuid> = fixed
            .iter()
            .flat_map(|(_, ps)| ps.iter().copied())
            .collect();
        let mut all: Vec<Uuid> = candidates.clone();
        all.extend(&fixed_parties);
        let mut persons = self.persons(ctx, k, &all).await?;
        let seen = self.seen(ctx, k, &fixed_parties).await?;
        let pt = table(self.man, &k.person.entity)?;
        let unknown = no_record(pt, k);
        let params = self.params(ctx, k).await?;
        for p in fixed_parties.iter().filter(|p| !seen.contains(p)) {
            persons.insert(*p, vec![unknown.clone()]);
        }
        // Every combination of the sides' records: one side's records times the next one's.
        let mut fixed_sets: Vec<Vec<(&str, Cel)>> = vec![vec![]];
        for (side, ps) in fixed {
            let recs: Vec<&Cel> = ps.iter().flat_map(|p| persons[p].iter()).collect();
            fixed_sets = fixed_sets
                .iter()
                .flat_map(|set| {
                    recs.iter().map(move |rec| {
                        let mut set = set.clone();
                        set.push((*side, (*rec).clone()));
                        set
                    })
                })
                .collect();
        }
        let mut kept = vec![];
        'candidate: for c in candidates {
            for rec in &persons[&c] {
                for set in &fixed_sets {
                    let mut vars = vec![(searched, rec.clone()), ("params", params.clone())];
                    vars.extend(set.iter().cloned());
                    for r in &rules {
                        if !cel::holds(&r.when, &vars)? {
                            continue 'candidate;
                        }
                    }
                }
            }
            kept.push(c);
        }
        Ok(kept)
    }

    /// The fixed parties of a request: each side's request field (`compatibility.request`). For a group, the
    /// side whose field is the group's member field holds every member, not only the one put in the request.
    pub(crate) fn fixed_of<'a>(
        m: &'a MatcherDecl,
        req: &serde_json::Map<String, serde_json::Value>,
        members: &[Uuid],
    ) -> PortResult<Vec<(&'a str, Vec<Uuid>)>> {
        let Some(k) = &m.compatibility else {
            return Ok(vec![]);
        };
        let member = m.group.as_ref().map(|g| g.member.as_str());
        k.request
            .iter()
            .map(|(side, f)| {
                if !members.is_empty() && member == Some(f.as_str()) {
                    return Ok((side.as_str(), members.to_vec()));
                }
                req.get(f)
                    .and_then(crate::uuid_of)
                    .map(|p| (side.as_str(), vec![p]))
                    .ok_or_else(|| PortError::Internal(format!("request.{f} is not a uuid")))
            })
            .collect()
    }

    /// Of a group's candidates, the ones that fit every member, not only the one the request carries (the draft
    /// and the confirm, whatever the order of the members).
    pub(crate) async fn fit_group(
        &self,
        ctx: &RequestCtx,
        m: &MatcherDecl,
        req: &serde_json::Map<String, serde_json::Value>,
        members: &[Uuid],
        mut ranked: crate::Ranked,
    ) -> PortResult<crate::Ranked> {
        let parties = ranked.candidates.iter().map(|c| c.party).collect();
        let kept = self
            .compatible(ctx, m, &Self::fixed_of(m, req, members)?, parties)
            .await?;
        ranked.candidates.retain(|c| kept.contains(&c.party));
        Ok(ranked)
    }

    /// Refuses `matching.incompatible` when the pair a proposal names breaks a rule that is on.
    pub(crate) async fn check_compatible(
        &self,
        ctx: &RequestCtx,
        m: &MatcherDecl,
        proposal: &kernel_api::Record,
    ) -> PortResult<()> {
        let (Some(_), Some(h)) = (&m.compatibility, &m.holds) else {
            return Ok(());
        };
        let party = read::uuid(proposal, &m.proposal.party)?;
        let mut fixed = vec![];
        for s in h.sides.iter().filter(|s| s.proposal != m.proposal.party) {
            fixed.push((s.name.as_str(), vec![read::uuid(proposal, &s.proposal)?]));
        }
        if self
            .compatible(ctx, m, &fixed, vec![party])
            .await?
            .is_empty()
        {
            return Err(PortError::refused(INCOMPATIBLE));
        }
        Ok(())
    }
}

/// A person with no record: every field null and no items.
fn no_record(pt: &manifest::Blueprint, k: &CompatDecl) -> Cel {
    let mut m: HashMap<String, Cel> = pt
        .fields
        .iter()
        .map(|f| (f.name.clone(), Cel::Null))
        .collect();
    for name in k.person.items.keys() {
        m.insert(name.clone(), Cel::List(Arc::new(vec![])));
    }
    m.into()
}

/// The ids of a list field (JSON strings); anything else names none.
fn ids_of(v: Option<&Value>) -> impl Iterator<Item = Uuid> + '_ {
    let xs = match v {
        Some(Value::Json(serde_json::Value::Array(xs))) => xs.as_slice(),
        _ => &[],
    };
    xs.iter().filter_map(crate::uuid_of)
}
