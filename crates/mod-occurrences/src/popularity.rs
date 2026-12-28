//! Popularity of a programme's weekly slots (k-programmes): for each weekly window the programme runs in, how many of
//! its tutors and how many of its pupils declared themselves free at exactly that day, start and end, given as a rate
//! from 1 (least) to 4 (most) among the programme's own windows, tutors and pupils apart. The number itself is not
//! given.
//!
//! Worked out on read, as the caller: the programme, its windows, its sessions, who takes part in them, those
//! people's directory records and their availability are each the caller's own reads. A person the caller cannot see
//! is never counted, so two staff members of different reach may read different rates, and nothing is stored that
//! could tell one of them what the other sees.
use std::collections::{BTreeMap, BTreeSet};

use chrono::{DateTime, NaiveDate, Utc};
use kernel_api::{
    ConfigKey, Dir, ListFilter, ListQuery, Op, PortError, PortResult, Reason, Record, RecordId,
    Records, RequestCtx, Settings, Uuid, Value, read, settings,
};
use manifest::{Blueprint, Manifest};

use crate::derived::PARTICIPATIONS;
use crate::{ENTITY, MODULE, recurrence};

const TIME_ZONE: ConfigKey = ConfigKey("tenant.time_zone");
/// The roles that read the rates, among those who see the programme. Empty: nobody does (the feature is off).
const ROLES: ConfigKey = ConfigKey("programme.popularity_roles");
/// The delivery modes of the people counted. Empty: everyone, whatever their modes.
const MODES: ConfigKey = ConfigKey("programme.popularity_modes");
/// Rows each list reads at most; past it the answer says it is truncated.
const READ_MAX: ConfigKey = ConfigKey("programme.popularity_read_max");
/// The kernel's caps on one page and on the values of one `in` term: longer reads go by pages and by chunks.
const PAGE: ConfigKey = ConfigKey("kernel.list_limit_max");
const VALUES: ConfigKey = ConfigKey("records.filter_max_values");

const NOT_LISTED: &str = "programme.popularity_not_allowed";

/// The rates go from 1 to this many groups.
const GROUPS: usize = 4;

/// Fields of the contract with the blueprints this read goes through (field names, not pack names).
mod f {
    pub const ID: &str = "id";
    pub const OCCURRENCE: &str = "occurrence_id";
    pub const PARTY: &str = "party_id";
    pub const ROLE: &str = "role";
    pub const ZONE: &str = "time_zone";
    pub const PROGRAMME: &str = "programme_id";
    pub const STARTS: &str = "starts_at";
    pub const MODES: &str = "modes";
    pub const KIND: &str = "kind";
    pub const AVAILABLE: &str = "available";
    pub const WEEKDAY: &str = "weekday";
    pub const START: &str = "start_minute";
    pub const END: &str = "end_minute";
    pub const UNTIL: &str = "valid_until";
}

fn wiring(msg: String) -> PortError {
    PortError::Internal(format!("{MODULE}: {msg}"))
}

fn ref_of<'m>(m: &'m Manifest, bp: &Blueprint, field: &str) -> PortResult<&'m Blueprint> {
    bp.field(field)
        .and_then(|x| x.ref_to.as_deref())
        .and_then(|e| m.blueprint(e))
        .ok_or_else(|| wiring(format!("{}.{field} references no blueprint", bp.entity)))
}

/// A declared list of texts (roles, modes).
async fn listed<S: Settings>(
    s: &S,
    c: &RequestCtx,
    key: ConfigKey,
) -> PortResult<BTreeSet<String>> {
    let v = s.setting(c, key).await?;
    v.as_array()
        .and_then(|a| a.iter().map(|x| x.as_str().map(String::from)).collect())
        .ok_or_else(|| wiring(format!("config {}: not a text list", key.0)))
}

/// A limit as a list size.
async fn limit<S: Settings>(s: &S, c: &RequestCtx, key: ConfigKey) -> PortResult<u32> {
    let n = settings::int(s, c, key).await?;
    u32::try_from(n).map_err(|_| wiring(format!("config {}: {n} out of range", key.0)))
}

/// One weekly slot: its day, its first and last minute after local midnight, and its zone.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub struct WeeklySlot {
    pub weekday: String,
    pub start_minute: i64,
    pub end_minute: i64,
    pub time_zone: String,
}

/// A slot's rate, 1 to 4, for each side of a session (a participation role of the blueprint's `participants`). None:
/// nobody of that side whom the caller sees is free in any window of the programme, so there is nothing to rank.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Rated {
    pub slot: WeeklySlot,
    pub rates: BTreeMap<String, Option<usize>>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Popularity {
    pub slots: Vec<Rated>,
    /// A list read reached `programme.popularity_read_max`: people may be missing from the counts.
    pub truncated: bool,
}

/// The tables this read goes through, found through the fields that tie them together.
struct Sources {
    programmes: String,
    windows: String,
    window_state: (String, String),
    /// Each side of a session (its participation role), and the session's own fields that name a person of it.
    sides: BTreeMap<String, Vec<String>>,
    persons: String,
    /// The person record's field that holds the party.
    party: String,
}

impl Sources {
    fn of(m: &Manifest) -> PortResult<Self> {
        let of_table = |t: &str| {
            m.blueprint_for_table(t)
                .ok_or_else(|| wiring(format!("no blueprint for {t}")))
        };
        let occurrence = of_table(ENTITY)?;
        let programme = ref_of(m, occurrence, f::PROGRAMME)?;
        // The weekly windows: the one entity that names a programme and a weekday.
        let mut hits = m.blueprints.iter().filter(|b| {
            b.field(f::WEEKDAY).is_some()
                && b.field(f::PROGRAMME)
                    .and_then(|x| x.ref_to.as_deref())
                    .is_some_and(|r| r == programme.entity)
        });
        let window = match (hits.next(), hits.next()) {
            (Some(b), None) => b,
            _ => {
                return Err(wiring(format!(
                    "exactly one entity must hold the weekly windows of {}",
                    programme.entity
                )));
            }
        };
        let lc = window
            .lifecycle
            .as_ref()
            .ok_or_else(|| wiring(format!("{} has no lifecycle", window.entity)))?;
        // Who a party is: the record the session's participants are named from.
        let person = of_table(PARTICIPATIONS)?
            .read_model
            .lookups
            .iter()
            .find(|l| l.on.as_deref() == Some(f::PARTY))
            .ok_or_else(|| wiring("no participant is named from a person record".into()))?;
        let persons = m
            .blueprint(&person.entity)
            .ok_or_else(|| wiring(format!("no blueprint {}", person.entity)))?;
        Ok(Self {
            programmes: programme.table.clone(),
            windows: window.table.clone(),
            window_state: (lc.field.clone(), lc.initial.clone()),
            sides: occurrence.participants.clone(),
            persons: persons.table.clone(),
            party: person.by.clone(),
        })
    }
}

/// The rate of each count among them all: the counts are ranked and cut in four groups. Equal counts share one rate,
/// the highest of the places they take (an assumption: how equal counts are split today is not known). No rate when
/// every count is zero.
pub fn rates(counts: &[usize]) -> Vec<Option<usize>> {
    let n = counts.len();
    if counts.iter().all(|c| *c == 0) {
        return vec![None; n];
    }
    counts
        .iter()
        .map(|c| {
            let up_to = counts.iter().filter(|x| *x <= c).count();
            Some((GROUPS * up_to).div_ceil(n))
        })
        .collect()
}

/// Reads whole lists as the caller, page by page, up to the declared cap.
pub(crate) struct Reader<'a, R> {
    records: &'a R,
    caller: &'a RequestCtx,
    page: u32,
    values: usize,
    pub(crate) max: usize,
    pub(crate) truncated: bool,
}

impl<'a, R: Records> Reader<'a, R> {
    /// A reader for `caller`, each of whose lists is cut at the key `max`.
    pub(crate) async fn new<S: Settings>(
        records: &'a R,
        settings: &S,
        caller: &'a RequestCtx,
        max: ConfigKey,
    ) -> PortResult<Self> {
        Ok(Self {
            records,
            caller,
            page: limit(settings, caller, PAGE).await?,
            values: limit(settings, caller, VALUES).await? as usize,
            max: limit(settings, caller, max).await? as usize,
            truncated: false,
        })
    }

    pub(crate) async fn all(&mut self, table: &str, q: ListQuery) -> PortResult<Vec<Record>> {
        let mut out: Vec<Record> = vec![];
        loop {
            let mut next = q.clone().limit(self.page);
            next.offset = Some(u32::try_from(out.len()).unwrap_or(u32::MAX));
            let rows = self.records.list(self.caller, table, next).await?;
            let last = rows.len() < self.page as usize;
            out.extend(rows);
            if out.len() > self.max {
                out.truncate(self.max);
                self.truncated = true;
                return Ok(out);
            }
            if last {
                return Ok(out);
            }
        }
    }

    /// The rows whose `field` is one of `ids`.
    pub(crate) async fn of(
        &mut self,
        table: &str,
        field: &str,
        ids: &[Uuid],
    ) -> PortResult<Vec<Record>> {
        let mut out = vec![];
        for some in ids.chunks(self.values) {
            let q = ListQuery::default()
                .typed(ListFilter::In(
                    field.into(),
                    some.iter().map(|i| Value::Uuid(*i)).collect(),
                ))
                .order(f::ID, Dir::Asc);
            out.extend(self.all(table, q).await?);
        }
        Ok(out)
    }
}

/// The rates of `programme`'s weekly slots for `caller`, who holds `held` roles, on the day of `now`. A programme the
/// caller does not see is an unknown one (404), before anything is said of the roles.
pub async fn popularity<P: Records + Settings>(
    port: &P,
    m: &Manifest,
    now: DateTime<Utc>,
    caller: &RequestCtx,
    held: &BTreeSet<String>,
    programme: RecordId,
) -> PortResult<Popularity> {
    let src = Sources::of(m)?;
    port.get(caller, &src.programmes, programme).await?;
    if listed(port, caller, ROLES).await?.is_disjoint(held) {
        return Err(PortError::Refused(Reason::new(NOT_LISTED)));
    }
    let zone = settings::text(port, caller, TIME_ZONE).await?;
    let today = recurrence::local(now, recurrence::zone(&zone)?).date();
    let mut reader = Reader::new(port, port, caller, READ_MAX).await?;
    let slot = |r: &Record| -> PortResult<WeeklySlot> {
        Ok(WeeklySlot {
            weekday: read::text(r, f::WEEKDAY)?,
            start_minute: read::int(r, f::START)?,
            end_minute: read::int(r, f::END)?,
            time_zone: read::opt_text(r, f::ZONE)?.unwrap_or_else(|| zone.clone()),
        })
    };

    // The programme's own windows, each slot once.
    let q = weekly(&src, today)
        .filter(f::PROGRAMME, Op::Eq, Value::Uuid(programme.0))
        .typed(ListFilter::IsEmpty(f::PARTY.into()));
    let slots: BTreeSet<WeeklySlot> = reader
        .all(&src.windows, q)
        .await?
        .iter()
        .map(slot)
        .collect::<PortResult<_>>()?;

    // Who declared themselves free at exactly each of them.
    let mut free: BTreeMap<WeeklySlot, BTreeSet<Uuid>> = BTreeMap::new();
    for s in slots {
        let q = weekly(&src, today)
            .filter(f::WEEKDAY, Op::Eq, Value::Text(s.weekday.clone()))
            .filter(f::START, Op::Eq, Value::Int(s.start_minute))
            .filter(f::END, Op::Eq, Value::Int(s.end_minute))
            .typed(ListFilter::IsNotEmpty(f::PARTY.into()));
        let mut people = BTreeSet::new();
        for r in &reader.all(&src.windows, q).await? {
            if slot(r)? == s {
                people.insert(read::uuid(r, f::PARTY)?);
            }
        }
        free.insert(s, people);
    }
    let wanted: BTreeSet<Uuid> = free.values().flatten().copied().collect();
    let modes = listed(port, caller, MODES).await?;
    let sides = taking_part(&mut reader, &src, programme, &wanted, &modes).await?;
    let mut out: Vec<Rated> = free
        .keys()
        .map(|slot| Rated {
            slot: slot.clone(),
            rates: BTreeMap::new(),
        })
        .collect();
    for (side, people) in sides {
        let counts: Vec<usize> = free
            .values()
            .map(|p| p.intersection(&people).count())
            .collect();
        for (slot, rate) in out.iter_mut().zip(rates(&counts)) {
            slot.rates.insert(side.clone(), rate);
        }
    }
    Ok(Popularity {
        slots: out,
        truncated: reader.truncated,
    })
}

/// Of `wanted`, the people of each side who take part in a session of the programme, in a listed delivery mode. The
/// latest sessions first, so a cut read keeps the people of today.
async fn taking_part<R: Records>(
    reader: &mut Reader<'_, R>,
    src: &Sources,
    programme: RecordId,
    wanted: &BTreeSet<Uuid>,
    modes: &BTreeSet<String>,
) -> PortResult<BTreeMap<String, BTreeSet<Uuid>>> {
    let mut sides: BTreeMap<String, BTreeSet<Uuid>> = src
        .sides
        .keys()
        .map(|role| (role.clone(), BTreeSet::new()))
        .collect();
    if wanted.is_empty() {
        return Ok(sides);
    }
    let q = ListQuery::default()
        .filter(f::PROGRAMME, Op::Eq, Value::Uuid(programme.0))
        .order(f::STARTS, Dir::Desc);
    let mut ids = vec![];
    for s in &reader.all(ENTITY, q).await? {
        ids.push(read::uuid(s, f::ID)?);
        for (role, fields) in &src.sides {
            for field in fields {
                let people = sides.entry(role.clone()).or_default();
                people.extend(read::opt_uuid(s, field)?);
            }
        }
    }
    for p in &reader.of(PARTICIPATIONS, f::OCCURRENCE, &ids).await? {
        if let Some(people) = sides.get_mut(&read::text(p, f::ROLE)?) {
            people.insert(read::uuid(p, f::PARTY)?);
        }
    }
    let there: Vec<Uuid> = wanted
        .iter()
        .filter(|p| sides.values().any(|s| s.contains(p)))
        .copied()
        .collect();
    let mut kept = BTreeSet::new();
    for r in &reader.of(&src.persons, &src.party, &there).await? {
        let theirs = match r.get(f::MODES) {
            Some(Value::Json(j)) => j.as_array().cloned().unwrap_or_default(),
            _ => vec![],
        };
        let one = |m: &serde_json::Value| m.as_str().is_some_and(|m| modes.contains(m));
        if modes.is_empty() || theirs.iter().any(one) {
            kept.insert(read::uuid(r, &src.party)?);
        }
    }
    for people in sides.values_mut() {
        people.retain(|p| kept.contains(p));
    }
    Ok(sides)
}

/// The weekly windows in use that have not ended by `today`, exceptions apart.
fn weekly(src: &Sources, today: NaiveDate) -> ListQuery {
    let (state, live) = &src.window_state;
    ListQuery::default()
        .filter(state, Op::Eq, Value::Text(live.clone()))
        .filter(f::KIND, Op::Eq, Value::Text(f::AVAILABLE.into()))
        .typed(ListFilter::All(vec![
            ListFilter::IsNotEmpty(f::WEEKDAY.into()),
            ListFilter::Any(vec![
                ListFilter::IsEmpty(f::UNTIL.into()),
                ListFilter::Range(f::UNTIL.into(), Some(Value::Date(today)), None),
            ]),
        ]))
        .order(f::ID, Dir::Asc)
}

#[cfg(test)]
mod tests {
    use super::rates;

    #[test]
    fn counts_are_cut_in_four_groups_and_equal_ones_share_the_highest() {
        let r = |c: &[usize]| -> Vec<usize> { rates(c).into_iter().map(|x| x.unwrap()).collect() };
        assert_eq!(r(&[0, 5, 2, 9]), [1, 3, 2, 4], "one window a group");
        assert_eq!(r(&[1, 2, 3, 4, 5, 6, 7, 8]), [1, 1, 2, 2, 3, 3, 4, 4]);
        assert_eq!(r(&[3, 1]), [4, 2], "two windows");
        assert_eq!(r(&[7]), [4], "one window");
        assert_eq!(r(&[2, 2, 2]), [4, 4, 4], "all equal");
        assert_eq!(r(&[1, 1, 1, 5]), [3, 3, 3, 4], "equal ones share a rate");
        assert_eq!(rates(&[0, 0]), [None, None], "nobody to rank");
        assert_eq!(rates(&[]), Vec::<Option<usize>>::new());
    }
}
