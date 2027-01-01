//! Who a meeting is meant for (k-collective-targets): the profiles it names, compared with the person's record as it is
//! now, each time. One rule for the slots a person sees, the booking and the people to invite. A person who has a
//! place keeps it, whatever they become, and so does their family. The person is whoever's place it is (a guardian who
//! acts for their child, not the child), by the record of the role the meeting admits them by: a tutor who is also a
//! parent has two.
use std::collections::BTreeSet;

use kernel_api::{
    ConfigKey, ListQuery, Op, PortError, PortResult, Record, RecordId, Records, RequestCtx,
    Settings, Uuid, Value, read, settings,
};

use manifest::Blueprint;

use crate::booking::{AUDIENCES, Booking, MEMBERSHIPS, READ_MAX, children, taken_off};
use crate::derived::PARTICIPATIONS;
use crate::participants::removed;
use crate::{ENTITY, seats, texts};

/// `meeting field:person field` pairs: a meeting that lists values in the first is for people who have one of them in
/// the second. All pairs hold; an empty list is for anyone.
const TARGETS: ConfigKey = ConfigKey("booking.targets");
const INVITED: ConfigKey = ConfigKey("booking.invited_max");

/// The pack's pairs.
pub(crate) struct Targets(Vec<(String, String)>);

/// The values of a field that holds one or a list, ids written one way: a list keeps them as they were sent.
fn values(v: Option<&Value>) -> BTreeSet<String> {
    match v {
        Some(Value::Uuid(u)) => BTreeSet::from([u.to_string()]),
        Some(Value::Text(t)) => BTreeSet::from([t.clone()]),
        Some(Value::Json(serde_json::Value::Array(l))) => l
            .iter()
            .filter_map(|x| x.as_str())
            .map(|x| Uuid::parse_str(x).map_or_else(|_| x.into(), |u| u.to_string()))
            .collect(),
        _ => BTreeSet::new(),
    }
}

impl Targets {
    /// Does `meeting` name profiles?
    pub(crate) fn asked(&self, meeting: &Record) -> bool {
        self.0
            .iter()
            .any(|(of, _)| !values(meeting.get(of)).is_empty())
    }

    /// Is `meeting` for the person of `records`? Someone without a record is in no profile.
    pub(crate) fn meant(&self, meeting: &Record, records: &[Record]) -> bool {
        let fits = |p: &Record| {
            self.0.iter().all(|(of, has)| {
                let wanted = values(meeting.get(of));
                wanted.is_empty() || !wanted.is_disjoint(&values(p.get(has)))
            })
        };
        !self.asked(meeting) || records.iter().any(fits)
    }
}

impl<R: Records, S: Settings> Booking<R, S> {
    pub(crate) async fn targets(&self, ctx: &RequestCtx) -> PortResult<Targets> {
        let pairs = texts(&self.settings, ctx, TARGETS).await?;
        let pair = |x: &String| x.split_once(':').map(|(a, b)| (a.into(), b.into()));
        let pairs = pairs.iter().map(pair).collect::<Option<_>>();
        pairs.map(Targets).ok_or_else(|| {
            PortError::Internal(format!("config {}: not `field:field` pairs", TARGETS.0))
        })
    }

    /// The people and their user field: the subject of the pack's journeys.
    fn people(&self) -> PortResult<(&'static Blueprint, String)> {
        let journeys = &self.manifest.onboarding.journeys;
        let mut found: BTreeSet<_> = journeys.iter().map(|j| (&j.subject, &j.actor)).collect();
        let one = found.pop_first().filter(|_| found.is_empty());
        one.and_then(|(b, actor)| Some((self.manifest.blueprint(b)?, actor.clone())))
            .ok_or_else(|| PortError::Internal("journeys of no person, or of several".into()))
    }

    /// The records of `who` that speak for them in `roles`, as `ctx` sees them: those of a kind that carries one of the
    /// roles, any when they have none of that kind; never a closed one (`access.person_status`).
    pub(crate) async fn person(
        &self,
        ctx: &RequestCtx,
        who: Uuid,
        roles: &BTreeSet<String>,
    ) -> PortResult<Vec<Record>> {
        let (people, actor) = self.people()?;
        let cap = settings::int(&self.settings, &self.reader, READ_MAX).await?;
        let q = ListQuery::default()
            .filter(&actor, Op::Eq, Value::Uuid(who))
            .limit(u32::try_from(cap).unwrap_or(u32::MAX));
        let mut rows = self.records.list(ctx, &people.table, q).await?;
        let status = people
            .access
            .as_ref()
            .and_then(|a| a.person_status.as_ref());
        if let Some(ps) = status {
            let speaks = |r: &Record| {
                let kind = read::opt_text(r, &ps.kind).ok().flatten();
                let of = kind.and_then(|k| ps.roles.get(&k));
                of.is_some_and(|of| of.iter().any(|x| roles.contains(x)))
            };
            if rows.iter().any(speaks) {
                rows.retain(speaks);
            }
            rows.retain(|r| {
                let status = read::opt_text(r, &ps.field).ok().flatten();
                status.is_none_or(|s| !ps.closed.contains(&s))
            });
        }
        Ok(rows)
    }

    /// The people `meeting` is meant for who were not invited to it and have no place on it, nor their family, and
    /// whether there are more than `booking.invited_max`; a meeting of a series counts with its other dates. Those the
    /// caller sees only, and told to whoever may invite them.
    pub async fn invited(
        &self,
        ctx: &RequestCtx,
        meeting: RecordId,
    ) -> PortResult<(Vec<Uuid>, bool)> {
        let m = self.records.get(ctx, ENTITY, meeting).await?;
        self.may_invite(ctx, &m).await?;
        self.check_bookable(ctx, &m).await?;
        let audience = read::opt_text(&m, "audience")?;
        let audiences = texts(&self.settings, ctx, AUDIENCES).await?;
        // Someone who does not book on their own (`role*`) is invited through whoever acts for them.
        let roles: BTreeSet<&str> = audiences
            .iter()
            .filter_map(|x| x.split_once(':'))
            .filter(|(who, role)| {
                audience.as_deref().is_none_or(|a| a == *who) && !role.ends_with('*')
            })
            .map(|(_, role)| role)
            .collect();
        let seated = seats::seated_roles(&self.blueprint);
        // Someone staff took off it is not invited back, nor is its provider: booking does not offer it to them. Nor is
        // whoever was invited already.
        let mut has = BTreeSet::new();
        let mut off = BTreeSet::from_iter(read::opt_uuid(&m, "provider_id")?);
        let parts = self.lineage(&m).await?;
        off.extend(self.already_invited(&m, parts.first().copied()).await?);
        let mut on = self.of(PARTICIPATIONS, "occurrence_id", meeting.0).await?;
        for part in &parts {
            for d in self.of(ENTITY, "series_id", *part).await? {
                let date = read::uuid(&d, "id")?;
                if date != meeting.0 && self.check_live(&d).is_ok() {
                    off.extend(read::opt_uuid(&d, "provider_id")?);
                    on.extend(self.of(PARTICIPATIONS, "occurrence_id", date).await?);
                }
            }
        }
        for p in on {
            if taken_off(&p)? {
                off.insert(read::uuid(&p, "party_id")?);
            }
            if removed(&p)? {
                continue;
            }
            if seated.contains(&read::text(&p, "role")?) {
                has.insert(read::uuid(&p, "party_id")?);
                has.extend(read::opt_uuid(&p, "place_of")?);
            } else {
                // An organiser is on it already.
                off.insert(read::uuid(&p, "party_id")?);
            }
        }
        // The children of those who have a place: whoever shares one shares it.
        let mut theirs = has.clone();
        for who in &has {
            let rows = self.of(MEMBERSHIPS, "actor_id", *who).await?;
            for x in self.live(rows).await? {
                theirs.extend(children(&x));
            }
        }
        let site = read::uuid(&m, "site_id")?;
        let mut lines = Default::default();
        let targets = self.targets(ctx).await?;
        let max = settings::int(&self.settings, ctx, INVITED).await?;
        let max = usize::try_from(max).unwrap_or(usize::MAX);
        let page = settings::int(&self.settings, &self.reader, READ_MAX).await?;
        let page = u32::try_from(page).unwrap_or(u32::MAX).max(1);
        let (mut seen, mut out) = (BTreeSet::new(), vec![]);
        for role in &roles {
            let mut q = ListQuery::default()
                .filter("role", Op::Eq, Value::Text(role.to_string()))
                .limit(page);
            loop {
                let rows = self
                    .records
                    .list(&self.reader, MEMBERSHIPS, q.clone())
                    .await?;
                let last = rows.len() < page as usize;
                let mut here = vec![];
                for x in rows {
                    let unit = read::uuid(&x, "org_unit_id")?;
                    if self.near(&mut lines, unit, site).await? {
                        here.push(x);
                    }
                }
                for x in self.live(here).await? {
                    let who = read::uuid(&x, "actor_id")?;
                    let family = off.contains(&who)
                        || has.contains(&who)
                        || children(&x).any(|c| theirs.contains(&c));
                    if family || !seen.insert(who) {
                        continue;
                    }
                    // Someone the meeting admits by two roles shares by either, and is judged by both, as in booking it.
                    let mut by = BTreeSet::from([role.to_string()]);
                    if roles.len() > 1 {
                        let mine = self.of(MEMBERSHIPS, "actor_id", who).await?;
                        let mine = self.live(mine).await?;
                        let shares = mine.iter().any(|x| {
                            let role = read::text(x, "role").unwrap_or_default();
                            roles.contains(role.as_str())
                                && children(x).any(|c| theirs.contains(&c))
                        });
                        if shares {
                            continue;
                        }
                        for x in &mine {
                            by.extend(
                                Some(read::text(x, "role")?).filter(|r| roles.contains(r.as_str())),
                            );
                        }
                    }
                    // Judged as in booking, then named only to a caller who sees one of those records.
                    let person = self.person(&self.reader, who, &by).await?;
                    if !targets.meant(&m, &person) {
                        continue;
                    }
                    let seen = self.person(ctx, who, &by).await?;
                    let same = |r: &Record| person.iter().any(|p| p.get("id") == r.get("id"));
                    if seen.iter().any(same) {
                        if out.len() == max {
                            return Ok((out, true));
                        }
                        out.push(who);
                    }
                }
                if last {
                    break;
                }
                q.offset = Some(q.offset.unwrap_or(0) + page);
            }
        }
        Ok((out, false))
    }
}
