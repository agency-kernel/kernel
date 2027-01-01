//! Who a meeting is meant for (k-collective-targets): the profiles it names, compared with the person's record as it is
//! now, each time. One rule for the slots a person sees, the booking and the people to invite. A person who has a
//! place keeps it, whatever they become, and so does their family. The person is whoever's place it is (a guardian who
//! acts for their child, not the child), by the record of the role the meeting admits them by: a tutor who is also a
//! parent has two.
//!
//! A meeting may also name where people are in the agency's work (`target_stages`: with a pair, waiting for one). It is
//! read from their pairs and record at each request, never kept. A family is where one of its children is; when its
//! guardian acts for a child, where that child is.
use std::collections::BTreeSet;

use kernel_api::{
    ConfigKey, ListFilter, ListQuery, Op, PortError, PortResult, Record, RecordId, Records,
    RequestCtx, Settings, Uuid, Value, read, settings,
};

use manifest::{Blueprint, CountDecl};

use crate::booking::{AUDIENCES, Booking, MEMBERSHIPS, READ_MAX, children, taken_off};
use crate::derived::PARTICIPATIONS;
use crate::participants::removed;
use crate::{ENTITY, seats, texts};

/// `meeting field:person field` pairs: a meeting that lists values in the first is for people who have one of them in
/// the second. All pairs hold; an empty list is for anyone.
const TARGETS: ConfigKey = ConfigKey("booking.targets");
/// `role:stage:condition`, the first that holds: a field or a count of the person's record that says something (`!`:
/// that does not), or nothing. A role with none is judged by its children.
const STAGES: ConfigKey = ConfigKey("booking.stages");
/// The meeting's field of those stages.
const STAGED: &str = "target_stages";
const INVITED: ConfigKey = ConfigKey("booking.invited_max");

/// The pack's pairs and stages.
pub(crate) struct Targets {
    pairs: Vec<(String, String)>,
    /// Role, stage, condition.
    stages: Vec<(String, String, String)>,
    /// The roles others act for (`role*` of `booking.audience_roles`): the ones a child is judged in.
    acted_for: BTreeSet<String>,
}

/// Someone as a target reads them.
#[derive(Default)]
pub(crate) struct Profile {
    records: Vec<Record>,
    stages: BTreeSet<String>,
}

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

/// Can a stage read this count: the rows of one entity that name the person, by the values of their fields? One that asks
/// more of them would find too many here.
pub(crate) fn plain(c: &CountDecl) -> bool {
    let listed = c.where_in.values().flatten().all(Option::is_some);
    let spans = c.from_today.is_some() || c.in_span.is_some() || c.meets.is_some();
    let units = c.within.is_some() || c.through.is_some() || !c.at_least.is_empty();
    listed && !spans && !units && c.sum.is_none() && c.distinct.is_none()
}

impl Targets {
    /// Does `meeting` name profiles?
    pub(crate) fn asked(&self, meeting: &Record) -> bool {
        let named = |(of, _): &(String, String)| !values(meeting.get(of)).is_empty();
        self.pairs.iter().any(named) || self.staged(meeting)
    }

    /// Does `meeting` name stages?
    pub(crate) fn staged(&self, meeting: &Record) -> bool {
        !values(meeting.get(STAGED)).is_empty()
    }

    /// Is `meeting` for `person`? Someone without a record is in no profile, but may have a child at a stage.
    pub(crate) fn meant(&self, meeting: &Record, person: &Profile) -> bool {
        let fits = |p: &Record| {
            self.pairs.iter().all(|(of, has)| {
                let wanted = values(meeting.get(of));
                wanted.is_empty() || !wanted.is_disjoint(&values(p.get(has)))
            })
        };
        let at = !self.staged(meeting) || !values(meeting.get(STAGED)).is_disjoint(&person.stages);
        let named = |(of, _): &(String, String)| !values(meeting.get(of)).is_empty();
        at && (!self.pairs.iter().any(named) || person.records.iter().any(fits))
    }
}

impl<R: Records, S: Settings> Booking<R, S> {
    pub(crate) async fn targets(&self, ctx: &RequestCtx) -> PortResult<Targets> {
        let pairs = texts(&self.settings, ctx, TARGETS).await?;
        let pair = |x: &String| x.split_once(':').map(|(a, b)| (a.into(), b.into()));
        let pairs = pairs.iter().map(pair).collect::<Option<_>>();
        let pairs = pairs.ok_or_else(|| {
            PortError::Internal(format!("config {}: not `field:field` pairs", TARGETS.0))
        })?;
        let stages = texts(&self.settings, ctx, STAGES).await?;
        let stage = |x: &String| {
            let mut parts = x.splitn(3, ':').map(String::from);
            Some((parts.next()?, parts.next()?, parts.next()?))
        };
        let stages = stages.iter().map(stage).collect::<Option<_>>();
        let stages = stages.ok_or_else(|| {
            PortError::Internal(format!("config {}: not `role:stage:condition`", STAGES.0))
        })?;
        let audiences = texts(&self.settings, ctx, AUDIENCES).await?;
        let starred = |x: &String| Some(x.split_once(':')?.1.strip_suffix('*')?.to_string());
        Ok(Targets {
            pairs,
            stages,
            acted_for: audiences.iter().filter_map(starred).collect(),
        })
    }

    /// `who` in `roles` as `meeting` asks of them; acting for `child`, their stage is that child's.
    pub(crate) async fn profile(
        &self,
        targets: &Targets,
        meeting: &Record,
        who: Uuid,
        roles: &BTreeSet<String>,
        child: Option<Uuid>,
    ) -> PortResult<Profile> {
        let records = self.person(&self.reader, who, roles).await?;
        let mut stages = BTreeSet::new();
        if targets.staged(meeting) {
            let own = |role: &str| targets.stages.iter().any(|(r, ..)| r == role);
            let mine = self.of(MEMBERSHIPS, "actor_id", who).await?;
            let mut judged = BTreeSet::from_iter(child);
            for m in self.live(mine).await? {
                let role = read::text(&m, "role")?;
                if !roles.contains(&role) || child.is_some() && !own(&role) {
                    continue;
                }
                match own(&role) {
                    true => stages.extend(self.stage(targets, who, &role).await?),
                    false => judged.extend(children(&m)),
                }
            }
            for c in judged {
                let theirs = self.of(MEMBERSHIPS, "actor_id", c).await?;
                for m in self.live(theirs).await? {
                    let role = read::text(&m, "role")?;
                    if targets.acted_for.contains(&role) {
                        stages.extend(self.stage(targets, c, &role).await?);
                    }
                }
            }
        }
        Ok(Profile { records, stages })
    }

    /// Where `who` is in `role`, by each of their live records of it.
    async fn stage(&self, targets: &Targets, who: Uuid, role: &str) -> PortResult<Vec<String>> {
        let mut out = vec![];
        for r in self
            .person(&self.reader, who, &BTreeSet::from([role.into()]))
            .await?
        {
            for (_, stage, when) in targets.stages.iter().filter(|(of, ..)| of == role) {
                let (name, wanted) = match when.strip_prefix('!') {
                    Some(name) => (name, false),
                    None => (when.as_str(), true),
                };
                if name.is_empty() || self.says(&r, name).await? == wanted {
                    out.push(stage.clone());
                    break;
                }
            }
        }
        Ok(out)
    }

    /// Does the field `name` of a person hold a value, or does the count `name` find a record?
    async fn says(&self, person: &Record, name: &str) -> PortResult<bool> {
        let (people, _) = self.people()?;
        let counts = &people.read_model.counts;
        let found = counts.iter().find(|c| c.name == name);
        let Some(c) = found.filter(|c| plain(c)) else {
            if found.is_some() || people.field(name).is_none() {
                let e = format!("config {}: no field or plain count {name}", STAGES.0);
                return Err(PortError::Internal(e));
            }
            return Ok(!matches!(
                person.get(name),
                None | Some(Value::Null | Value::Bool(false))
            ));
        };
        let on = read::opt_uuid(person, c.on.as_deref().unwrap_or("id"))?;
        let of = self.manifest.blueprint(&c.entity);
        let (Some(on), Some(of)) = (on, of) else {
            return Ok(false);
        };
        let mut q = ListQuery::default()
            .filter(&c.by, Op::Eq, Value::Uuid(on))
            .limit(1);
        for (field, listed) in &c.where_in {
            let listed = listed.iter().flatten().cloned().map(Value::Text).collect();
            q = q.typed(ListFilter::In(field.clone(), listed));
        }
        Ok(!self
            .records
            .list(&self.reader, &of.table, q)
            .await?
            .is_empty())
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
                    let person = self.profile(&targets, &m, who, &by, None).await?;
                    if !targets.meant(&m, &person) {
                        continue;
                    }
                    let seen = self.person(ctx, who, &by).await?;
                    let same =
                        |r: &Record| person.records.iter().any(|p| p.get("id") == r.get("id"));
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
