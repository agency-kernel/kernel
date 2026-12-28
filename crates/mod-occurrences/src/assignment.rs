//! Who works with whom in an in-person group session (k-assign-auto). A group session (a kind of `series.group_kinds`)
//! has one part per provider, its child occurrences; this module says which of its pupils goes to which part.
//!
//! - **The proposal** writes nothing. The rules of `assignment.rules` run in the agency's order, each on the pupils the
//!   one before left: the provider's own pupil (a live pair), then the provider they had at least
//!   `assignment.frequent_sessions` sessions with (most first), then the provider with the fewest pupils. No part gets
//!   more than `assignment.pupils_max`; a pupil no rule places is named as left without a provider.
//! - **What staff save** ([`save`]) is theirs, past that number too.
//! - The pupil a part was planned for stays in it: that is the part's own field, not its roster. A part planned before
//!   its pupils were known names its own provider there: nobody, here.
//! - Someone whose part was cancelled is still a pupil of the group: proposed to another part, or named as left.
//! - A part whose report is signed or accepted changes no more: it keeps its pupils and is proposed no other.
//!
//! Pairs, sessions and rosters are the caller's own reads, and only whoever may change the group session asks.
use std::collections::{BTreeMap, BTreeSet};

use kernel_api::{
    ConfigKey, Dir, ListFilter, ListQuery, Op, PortError, PortResult, Reason, Record, RecordId,
    Records, RequestCtx, Settings, Uuid, Value, VideoRooms, Write, read, settings,
};
use manifest::Manifest;

use crate::derived::PARTICIPATIONS;
use crate::participants::{IN_PERSON, removed};
use crate::popularity::Reader;
use crate::{ENTITY, Occurrences, PAIR_FIELD, flow, seats};

mod save;

const RULES: ConfigKey = ConfigKey("assignment.rules");
const FREQUENT: ConfigKey = ConfigKey("assignment.frequent_sessions");
const PER_PROVIDER: ConfigKey = ConfigKey("assignment.pupils_max");
/// The states of a session its two people did have together.
const HELD: ConfigKey = ConfigKey("assignment.held_states");
const READ_MAX: ConfigKey = ConfigKey("assignment.read_max");
const GROUPS: ConfigKey = ConfigKey("series.group_kinds");
/// How a recorded absence starts, excused or not.
const ABSENT: &str = "absent";

/// Why a pupil is proposed for a part.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Because {
    /// The part was planned for them.
    Planned,
    UsualPair,
    FrequentPair,
    EvenLoad,
    /// They are in a part that changes no more.
    Closed,
}

impl Because {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Planned => "planned_for",
            Self::UsualPair => "usual_pair",
            Self::FrequentPair => "frequent_pair",
            Self::EvenLoad => "even_load",
            Self::Closed => "closed_part",
        }
    }

    /// The rule `assignment.rules` names (its values are checked against the registry).
    fn rule(name: &str) -> Option<Self> {
        [Self::UsualPair, Self::FrequentPair, Self::EvenLoad]
            .into_iter()
            .find(|r| r.as_str() == name)
    }
}

/// One provider's part of the group session.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Part {
    pub id: Uuid,
    /// Who gives it: its substitute when it has one.
    pub provider: Uuid,
    /// The pupil it was planned for, if one was known.
    pub planned_for: Option<Uuid>,
    /// Who is in it today, the pupil it was planned for first.
    pub now: Vec<Uuid>,
    /// It changes no more: it keeps the pupils it has.
    pub closed: bool,
}

/// What the rules look at.
#[derive(Debug, Default)]
pub struct Known {
    /// (provider, pupil) of each live pair.
    pub pairs: BTreeSet<(Uuid, Uuid)>,
    /// How many sessions each (provider, pupil) had together.
    pub together: BTreeMap<(Uuid, Uuid), usize>,
}

/// The split the rules give: per part, its pupils and why; and the pupils nobody takes.
#[derive(Debug, PartialEq, Eq)]
pub struct Split {
    pub parts: Vec<Vec<(Uuid, Because)>>,
    pub left: Vec<Uuid>,
}

/// Runs `rules` in order (see the module doc). The same input always gives the same split: parts and pupils are taken
/// in the order given, and the part with fewer pupils wins a tie.
pub fn split(
    parts: &[Part],
    pupils: &[Uuid],
    known: &Known,
    rules: &[Because],
    (frequent, most): (usize, usize),
) -> Split {
    let mut out: Vec<Vec<(Uuid, Because)>> = parts
        .iter()
        .map(|p| {
            let stay = p
                .now
                .iter()
                .filter(|x| p.closed || p.planned_for == Some(**x));
            stay.map(|x| match p.planned_for == Some(*x) {
                true => (*x, Because::Planned),
                false => (*x, Because::Closed),
            })
            .collect()
        })
        .collect();
    let mut left = pupils.to_vec();
    left.retain(|p| out.iter().flatten().all(|(x, _)| x != p));
    // Whether part `i` may be proposed one more.
    let room = |out: &[Vec<(Uuid, Because)>], i: usize| !parts[i].closed && out[i].len() < most;
    // The part with a place left and the fewest pupils, among those `fits` accepts.
    let lightest = |out: &[Vec<(Uuid, Because)>], fits: &dyn Fn(&Part) -> bool| {
        (0..parts.len())
            .filter(|i| room(out, *i) && fits(&parts[*i]))
            .min_by_key(|i| out[*i].len())
    };
    for rule in rules {
        if *rule == Because::FrequentPair {
            let times = |i: usize, p: &Uuid| known.together.get(&(parts[i].provider, *p)).copied();
            let mut pairs: Vec<(usize, usize, Uuid)> = left
                .iter()
                .flat_map(|p| (0..parts.len()).map(move |i| (i, *p)))
                .filter_map(|(i, p)| Some((times(i, &p)?, i, p)))
                .filter(|(n, _, _)| *n >= frequent)
                .collect();
            // Most sessions first; a stable sort keeps the order given among equals.
            pairs.sort_by_key(|(n, _, _)| std::cmp::Reverse(*n));
            for (_, i, p) in pairs {
                if room(&out, i) && left.contains(&p) {
                    out[i].push((p, *rule));
                    left.retain(|x| *x != p);
                }
            }
            continue;
        }
        left.retain(|p| {
            let fits = |part: &Part| {
                *rule == Because::EvenLoad || known.pairs.contains(&(part.provider, *p))
            };
            match lightest(&out, &fits) {
                Some(i) => {
                    out[i].push((*p, *rule));
                    false
                }
                None => true,
            }
        });
    }
    Split { parts: out, left }
}

/// A group session, its live parts and the rows of its pupils.
struct Group {
    session: Record,
    parts: Vec<Record>,
    /// Each part's pupils on its roster now, and the group session's own.
    rosters: BTreeMap<Uuid, BTreeSet<Uuid>>,
    /// The participation of (session, pupil), taken off or not.
    rows: BTreeMap<(Uuid, Uuid), Record>,
    /// Everyone of the group, those of an ended part included.
    pupils: Vec<Uuid>,
    /// The most participations a read of the group takes (`assignment.read_max`).
    most: usize,
}

/// The proposal for a group session.
#[derive(Debug)]
pub struct Proposal {
    pub version: i64,
    pub parts: Vec<Part>,
    pub split: Split,
    /// Too many sessions to read them all (`assignment.read_max`): some may be missing from the counts.
    pub truncated: bool,
}

fn refused(code: &str) -> PortError {
    PortError::Refused(Reason::new(code))
}

/// The pupil session `s` was planned for; `None` for a session with none, and when it names its own provider in their
/// place.
fn planned_for(s: &Record) -> PortResult<Option<Uuid>> {
    let named = read::opt_uuid(s, "beneficiary_id")?;
    Ok(named.filter(|n| s.get("provider_id") != Some(&Value::Uuid(*n))))
}

/// Who gave session `s`, or is to: its substitute when it has one.
fn given_by(s: &Record) -> PortResult<Uuid> {
    let substitute = read::opt_uuid(s, "substitute_id")?;
    substitute.map_or_else(|| read::uuid(s, "provider_id"), Ok)
}

impl<R: Records, V: VideoRooms, S: Settings> Occurrences<R, V, S> {
    /// The proposed split of `group`'s pupils over its parts, for whoever may change it. Writes nothing.
    pub async fn propose_assignment(
        &self,
        ctx: &RequestCtx,
        manifest: &Manifest,
        group: RecordId,
    ) -> PortResult<Proposal> {
        let g = self.group(ctx, group).await?;
        // Asked as the write that saves would be: refused for whoever may not change the group session.
        let may = self.claim(&g, read::int(&g.session, manifest::VERSION)?)?;
        self.records.dry_run(ctx, vec![may]).await?;
        let site = read::uuid(&g.session, "site_id")?;
        let mut parts = vec![];
        for p in &g.parts {
            let id = read::uuid(p, "id")?;
            let planned_for = planned_for(p)?;
            let others = g.rosters[&id].iter().filter(|x| planned_for != Some(**x));
            parts.push(Part {
                id,
                provider: given_by(p)?,
                planned_for,
                now: planned_for.iter().chain(others).copied().collect(),
                closed: match self.check_open(ctx, p).await {
                    Err(PortError::Refused(_)) => true,
                    open => open.map(|()| false)?,
                },
            });
        }
        let rules = self.settings.setting_at(ctx, RULES, site).await?;
        let rules: Vec<Because> = rules
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(|r| Because::rule(r.as_str()?))
            .collect();
        let number = async |key| -> PortResult<usize> {
            let n = settings::int_at(&self.settings, ctx, key, site).await?;
            Ok(usize::try_from(n).unwrap_or(0))
        };
        let limits = (number(FREQUENT).await?, number(PER_PROVIDER).await?);
        let mut reader = Reader::new(&self.records, &self.settings, ctx, READ_MAX).await?;
        let known = Known {
            pairs: self.live_pairs(&mut reader, manifest, &g, &parts).await?,
            together: self.together(&mut reader, ctx, &g, &parts).await?,
        };
        Ok(Proposal {
            version: read::int(&g.session, manifest::VERSION)?,
            split: split(&parts, &g.pupils, &known, &rules, limits),
            truncated: reader.truncated,
            parts,
        })
    }

    /// The write that takes the group session's version: refused for whoever may not change it, and for whoever read
    /// it before someone else saved.
    fn claim(&self, g: &Group, version: i64) -> PortResult<Write> {
        Ok(Write::Update {
            entity: ENTITY.into(),
            id: RecordId(read::uuid(&g.session, "id")?),
            fields: Record::from([
                (
                    "title".to_string(),
                    Value::Text(read::text(&g.session, "title")?),
                ),
                (manifest::VERSION.to_string(), Value::Int(version)),
            ]),
        })
    }

    async fn group(&self, ctx: &RequestCtx, id: RecordId) -> PortResult<Group> {
        let session = self.records.get(ctx, ENTITY, id).await?;
        if !self
            .group_kinds(ctx)
            .await?
            .contains(&read::text(&session, "kind")?)
        {
            return Err(refused("assignment.not_a_group"));
        }
        if read::text(&session, "delivery_mode")? != IN_PERSON {
            return Err(refused("assignment.in_person_only"));
        }
        self.check_open(ctx, &session).await?;
        let mut reader = Reader::new(&self.records, &self.settings, ctx, READ_MAX).await?;
        let ended = self.blueprint.conflicts.as_ref();
        let ended = ended.map_or(&[][..], |c| c.ignore_states.as_slice());
        let live = |p: &Record| read::text(p, "status").is_ok_and(|s| !ended.contains(&s));
        let all = reader.of(ENTITY, "parent_id", &[id.0]).await?;
        // Someone who does not see every part cannot say who is where: a pupil of a hidden part would look free.
        let system = flow(ctx);
        let mut every = Reader::new(&self.records, &self.settings, &system, READ_MAX).await?;
        for p in every.of(ENTITY, "parent_id", &[id.0]).await? {
            if !all.iter().any(|x| x.get("id") == p.get("id")) && !reader.truncated {
                return Err(PortError::Forbidden);
            }
        }
        let mut ids = vec![id.0];
        for p in &all {
            ids.push(read::uuid(p, "id")?);
        }
        let mut rosters: BTreeMap<Uuid, BTreeSet<Uuid>> =
            ids.iter().map(|i| (*i, BTreeSet::new())).collect();
        let (mut rows, mut pupils) = (BTreeMap::new(), BTreeSet::new());
        let seated = seats::seated_roles(&self.blueprint);
        for row in reader.of(PARTICIPATIONS, "occurrence_id", &ids).await? {
            let at = (
                read::uuid(&row, "occurrence_id")?,
                read::uuid(&row, "party_id")?,
            );
            if !removed(&row)? && seated.contains(&read::text(&row, "role")?) {
                rosters.entry(at.0).or_default().insert(at.1);
                pupils.insert(at.1);
            }
            rows.insert(at, row);
        }
        // A split of some of the group would lose the others; a hidden part past the read would pass for none.
        if reader.truncated || every.truncated {
            return Err(refused("assignment.too_large"));
        }
        for s in all.iter().chain([&session]) {
            pupils.extend(planned_for(s)?);
        }
        let mut parts = all;
        parts.retain(live);
        Ok(Group {
            session,
            parts,
            rosters,
            rows,
            pupils: pupils.into_iter().collect(),
            most: reader.max,
        })
    }

    /// The kinds of a group session (`series.group_kinds`).
    async fn group_kinds(&self, ctx: &RequestCtx) -> PortResult<BTreeSet<String>> {
        let kinds = self.settings.setting(ctx, GROUPS).await?;
        let kinds = kinds.as_array().into_iter().flatten();
        Ok(kinds.filter_map(|k| k.as_str().map(String::from)).collect())
    }

    /// The live pairs between the providers of the parts and the pupils.
    async fn live_pairs(
        &self,
        reader: &mut Reader<'_, R>,
        manifest: &Manifest,
        g: &Group,
        parts: &[Part],
    ) -> PortResult<BTreeSet<(Uuid, Uuid)>> {
        let b = self
            .blueprint
            .field(PAIR_FIELD)
            .and_then(|f| manifest.blueprint(f.ref_to.as_deref()?))
            .ok_or_else(|| PortError::Internal(format!("{PAIR_FIELD} names no entity")))?;
        let live = b.access.as_ref().and_then(|a| a.pairs.as_ref());
        let live = live.map_or(&[][..], |p| p.states.as_slice());
        let mut out = BTreeSet::new();
        for r in reader.of(&b.table, "beneficiary_id", &g.pupils).await? {
            let provider = read::uuid(&r, "provider_id")?;
            if live.contains(&read::text(&r, "status")?)
                && parts.iter().any(|p| p.provider == provider)
            {
                out.insert((provider, read::uuid(&r, "beneficiary_id")?));
            }
        }
        Ok(out)
    }

    /// How many sessions each provider and pupil had together: those planned for the pupil, and those they were on the
    /// roster of without being marked absent. A session is its substitute's when it has one, and a group session is
    /// nobody's: its parts say who worked with whom.
    async fn together(
        &self,
        reader: &mut Reader<'_, R>,
        ctx: &RequestCtx,
        g: &Group,
        parts: &[Part],
    ) -> PortResult<BTreeMap<(Uuid, Uuid), usize>> {
        let held = self.settings.setting(ctx, HELD).await?;
        let held: Vec<Value> = held
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(|s| Some(Value::Text(s.as_str()?.to_string())))
            .collect();
        let providers: BTreeSet<Uuid> = parts.iter().map(|p| p.provider).collect();
        let mut had: BTreeSet<(Uuid, Uuid, Uuid)> = BTreeSet::new();
        let groups = self.group_kinds(ctx).await?;
        let mut on: BTreeMap<Uuid, Uuid> = BTreeMap::new();
        for provider in &providers {
            for side in ["provider_id", "substitute_id"] {
                let q = ListQuery::default()
                    .filter(side, Op::Eq, Value::Uuid(*provider))
                    .typed(ListFilter::In("status".into(), held.clone()))
                    .order("starts_at", Dir::Desc);
                for s in &reader.all(ENTITY, q).await? {
                    if given_by(s)? != *provider || groups.contains(&read::text(s, "kind")?) {
                        continue;
                    }
                    let id = read::uuid(s, "id")?;
                    // A meeting has none: only who was on its roster counts.
                    had.extend(planned_for(s)?.map(|pupil| (*provider, pupil, id)));
                    on.insert(id, *provider);
                }
            }
        }
        let ids: Vec<Uuid> = on.keys().copied().collect();
        let seated = seats::seated_roles(&self.blueprint);
        for r in reader.of(PARTICIPATIONS, "occurrence_id", &ids).await? {
            if !seated.contains(&read::text(&r, "role")?) {
                continue;
            }
            let session = read::uuid(&r, "occurrence_id")?;
            let at = (on[&session], read::uuid(&r, "party_id")?, session);
            let absent = read::opt_text(&r, "attendance")?.is_some_and(|a| a.starts_with(ABSENT));
            if absent || removed(&r)? {
                had.remove(&at);
            } else {
                had.insert(at);
            }
        }
        let mut out = BTreeMap::new();
        for (provider, pupil, _) in had {
            if g.pupils.contains(&pupil) {
                *out.entry((provider, pupil)).or_default() += 1;
            }
        }
        Ok(out)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn id(n: u128) -> Uuid {
        Uuid::from_u128(n)
    }

    /// A part's pupils beyond the one it was planned for, and why.
    type Placed = Vec<(u128, &'static str)>;

    /// Two providers (1, 2), their parts planned for pupils 11 and 12.
    fn parts() -> Vec<Part> {
        [(101, 1, 11), (102, 2, 12)]
            .map(|(p, t, b)| Part {
                id: id(p),
                provider: id(t),
                planned_for: Some(id(b)),
                now: vec![id(b)],
                closed: false,
            })
            .to_vec()
    }

    const ALL: [Because; 3] = [Because::UsualPair, Because::FrequentPair, Because::EvenLoad];

    fn run(
        pupils: &[u128],
        known: &Known,
        rules: &[Because],
        limits: (usize, usize),
    ) -> (Vec<Placed>, Vec<u128>) {
        let pupils: Vec<Uuid> = pupils.iter().map(|p| id(*p)).collect();
        let s = split(&parts(), &pupils, known, rules, limits);
        let part = |p: Vec<(Uuid, Because)>| {
            p.into_iter()
                .skip(1)
                .map(|(p, b)| (p.as_u128(), b.as_str()))
                .collect()
        };
        (
            s.parts.into_iter().map(part).collect(),
            s.left.into_iter().map(|p| p.as_u128()).collect(),
        )
    }

    #[test]
    fn a_usual_pair_comes_first_then_a_frequent_one_then_the_lightest_part() {
        let known = Known {
            pairs: [(id(2), id(13))].into(),
            // 13 had more sessions with provider 1, but is provider 2's own pupil; 14 had too few with 2 to count.
            together: [
                ((id(1), id(13)), 9),
                ((id(1), id(15)), 3),
                ((id(2), id(14)), 2),
            ]
            .into(),
        };
        let (parts, left) = run(&[11, 12, 13, 14, 15, 16], &known, &ALL, (3, 9));
        let sizes: Vec<usize> = parts.iter().map(Vec::len).collect();
        assert_eq!(sizes, [2, 2], "ASSIGN FEWEST PUPILS");
        assert_eq!(
            parts[0],
            [(15, "frequent_pair"), (14, "even_load")],
            "ASSIGN ORDER"
        );
        assert_eq!(
            parts[1],
            [(13, "usual_pair"), (16, "even_load")],
            "ASSIGN ORDER"
        );
        assert!(left.is_empty());
        // The agency's order is the order they run in.
        let other = [Because::FrequentPair, Because::UsualPair];
        let (parts, left) = run(&[13, 14], &known, &other, (3, 9));
        assert_eq!(parts[0], [(13, "frequent_pair")], "ASSIGN AGENCY ORDER");
        assert_eq!(
            (parts[1].len(), left),
            (0, vec![14]),
            "a rule left out places nobody"
        );
    }

    #[test]
    fn the_most_sessions_win_a_place_and_nobody_goes_past_the_limit() {
        let pairs = Known {
            pairs: [(id(1), id(13)), (id(1), id(14))].into(),
            ..Known::default()
        };
        let (parts, left) = run(&[13, 14], &pairs, &[Because::UsualPair], (3, 2));
        assert_eq!((parts[0].len(), left), (1, vec![14]), "ASSIGN LIMIT PAIR");
        let known = Known {
            pairs: BTreeSet::new(),
            together: [((id(1), id(13)), 3), ((id(1), id(14)), 8)].into(),
        };
        let (parts, left) = run(&[13, 14, 15, 16], &known, &ALL, (3, 2));
        assert_eq!(parts[0].len(), 1, "ASSIGN LIMIT FREQUENT");
        assert_eq!(parts[0], [(14, "frequent_pair")], "ASSIGN MOST SESSIONS");
        assert_eq!(left, [15, 16], "ASSIGN LIMIT NOBODY LEFT");
        assert_eq!(parts[1], [(13, "even_load")]);
    }

    #[test]
    fn a_closed_part_keeps_its_pupils_and_gets_no_other() {
        let mut parts = parts();
        parts[0].closed = true;
        parts[0].now.push(id(13));
        let known = Known {
            pairs: [(id(1), id(14))].into(),
            together: [((id(1), id(15)), 9)].into(),
        };
        let pupils = [11, 12, 13, 14, 15].map(id);
        let s = split(&parts, &pupils, &known, &ALL, (3, 9));
        let kept = [(id(11), Because::Planned), (id(13), Because::Closed)];
        assert_eq!(s.parts[0], kept, "ASSIGN CLOSED PART");
        assert_eq!((s.parts[1].len(), s.left.len()), (3, 0));
    }

    #[test]
    fn without_a_part_everyone_is_left() {
        let s = split(&[], &[id(13)], &Known::default(), &ALL, (3, 9));
        assert_eq!((s.parts.len(), s.left), (0, vec![id(13)]));
    }
}
