//! Reporting module (planning step 13): report sections per participant, score rows per beneficiary (a child table
//! of the section), validation and correction, and the daily site staff report.
//!
//! Uses only `kernel-api` ports. Which participation roles write a section and which are scored, the deadline and
//! every limit are declared config keys; the fields of a section and of a score row, their lifecycle, guards and
//! locks are the pack's blueprints, held by the kernel for every writer. The module only decides which rows exist:
//! it opens one section per party in a section role and one score row per (section, party in a scored role).
//! For a meeting it also opens the light rating rows of the participants the agency lists for its type.
//! Reminders and the daily notice are automations (`automations.yaml`), never timers of this module.
pub mod daily;
pub mod digest;
pub mod moments;
pub mod periodic;
pub mod settled;
pub mod time;

use std::collections::{BTreeMap, BTreeSet};

use kernel_api::{
    Cause, ConfigKey, Dir, ListQuery, Op, PortError, PortResult, Reason, Record, RecordId, Records,
    RequestCtx, Settings, Uuid, Value, Write, read, settings,
};
use manifest::{Blueprint, Manifest};

/// This module's id in the pack's module manifests (`packs/<pack>/modules/<id>.yaml`).
pub const MODULE: &str = "reporting";

/// A blueprint command the module reads, by the slot its module manifest binds (`bindings`): no pack name in
/// code. The section blueprint is the one its `handover` binding names; the score rows are the module's entity whose
/// `section_id` references it; every other table is found through the `ref` of a field of these two.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Slot(pub &'static str);
/// The command an author hands their section in with.
pub(crate) const HANDOVER: Slot = Slot("handover");
/// The command staff validate a section with.
pub(crate) const CLEARANCE: Slot = Slot("clearance");

/// Someone else wrote the same row first.
const DUPLICATE: &str = "record.duplicate";
/// The attendances of someone who came.
const CAME: [&str; 2] = ["present", "late"];
pub(crate) const BAD_DAY: &str = "report_digest.bad_day";
const NOT_OPEN: &str = "report_section.not_open";
const NO_PARTICIPANT: &str = "report_section.no_participant";
const TOO_MANY: &str = "report_section.too_many";

/// H11: roles, deadlines and limits are declared keys.
const SECTION_ROLES: ConfigKey = ConfigKey("report.section_roles");
const SCORED_ROLES: ConfigKey = ConfigKey("report.scored_roles");
const FORM: ConfigKey = ConfigKey("report.form");
const SHORT_FORM_KINDS: ConfigKey = ConfigKey("report.short_form_kinds");
/// The form every session has.
const FULL: &str = "full";
/// The one without scores.
const SHORT: &str = "short";
const PUPIL_READS_FROM: ConfigKey = ConfigKey("report.pupil_reads_from");
/// Who rates a meeting, by its type.
const RATED_BY: [(&str, ConfigKey); 3] = [
    ("information", ConfigKey("report.rated_by_information")),
    ("welcome", ConfigKey("report.rated_by_welcome")),
    ("collective", ConfigKey("report.rated_by_collective")),
];
const DUE_DAYS: ConfigKey = ConfigKey("report.section_due_days");
const READ_MAX: ConfigKey = ConfigKey("report.sections_read_max");
pub(crate) const DIGEST_READ_MAX: ConfigKey = ConfigKey("report.digest_read_max");
pub(crate) const TIME_ZONE: ConfigKey = ConfigKey("tenant.time_zone");

/// Fields of the module's contract with its blueprints (field names, not pack names).
pub(crate) mod f {
    pub const ID: &str = "id";
    pub const REPORT: &str = "report_id";
    pub const OCCURRENCE: &str = "occurrence_id";
    pub const SITE: &str = "site_id";
    pub const AUTHOR: &str = "author_id";
    pub const ROLE: &str = "role";
    pub const DUE: &str = "due_at";
    pub const RETURNED: &str = "returned_at";
    pub const VALIDATED: &str = "validated_at";
    pub const SECTION: &str = "section_id";
    pub const PARTICIPATION: &str = "participation_id";
    pub const JOINED: &str = "joined_at";
    pub const ATTENDANCE: &str = "attendance";
    /// The session's kind, copied onto each section it opens (summaries list event reports apart).
    pub const OCCURRENCE_KIND: &str = "occurrence_kind";
    pub const KIND: &str = "kind";
    /// A meeting's type: none on a lesson.
    pub const MEETING_TYPE: &str = "meeting_type";
    /// The session's state, a label the kernel keeps in step.
    pub const OCCURRENCE_STATUS: &str = "occurrence_status";
    /// The session's delivery mode, copied onto each section it opens: it chooses the form the hand-in requires.
    pub const OCCURRENCE_MODE: &str = "occurrence_mode";
    pub const MODE: &str = "delivery_mode";
    /// The form a section is written on, the agency's when it was opened.
    pub const FORM: &str = "form";
    /// From when its pupil reads it, the agency's when it was opened.
    pub const PUPIL_READS_FROM: &str = "pupil_reads_from";
    pub const BENEFICIARY: &str = "beneficiary_id";
    pub const PARTY: &str = "party_id";
    pub const STARTS: &str = "starts_at";
    /// Who runs the session: they write its report, so they rate nothing.
    pub const PROVIDER: &str = "provider_id";
    pub const SUBSTITUTE: &str = "substitute_id";
    pub const ENDS: &str = "ends_at";
    pub const ZONE: &str = "time_zone";
}

/// The tables the module reads, resolved from the pack once.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Tables {
    pub sections: String,
    pub scores: String,
    pub ratings: String,
    pub reports: String,
    pub occurrences: String,
    pub participations: String,
    /// The report's lifecycle field and initial state: sections open only while the report is in it.
    pub report_status: String,
    pub report_initial: String,
    /// A section's lifecycle field and initial state: score rows are added only while it is in it.
    pub section_draft: (String, String),
    /// The session's lifecycle field, and its states no report is written in (called off, put away).
    pub session_status: String,
    pub session_closed: Vec<String>,
    /// Which participation role the session's own fields stand for.
    pub party_fields: BTreeMap<String, Vec<String>>,
}

pub(crate) fn wiring(msg: String) -> PortError {
    PortError::Internal(format!("{MODULE}: {msg}"))
}

/// The command bound to `slot` and its blueprint.
pub(crate) fn bound(m: &Manifest, slot: Slot) -> PortResult<(&Blueprint, String)> {
    let b = m
        .module(MODULE)
        .and_then(|md| md.binding(slot.0))
        .ok_or_else(|| wiring(format!("slot {} is not bound", slot.0)))?;
    let bp = m
        .blueprint(&b.entity)
        .ok_or_else(|| wiring(format!("slot {} has no blueprint", slot.0)))?;
    Ok((bp, b.command.clone()))
}

/// The section blueprint (the one the `handover` slot names).
pub(crate) fn section_blueprint(m: &Manifest) -> PortResult<&Blueprint> {
    bound(m, HANDOVER).map(|(bp, _)| bp)
}

/// The module's entity whose `section_id` references the section: the score rows (a child table).
fn score_blueprint<'m>(m: &'m Manifest, section: &Blueprint) -> PortResult<&'m Blueprint> {
    let md = m
        .module(MODULE)
        .ok_or_else(|| wiring("the pack does not ship the module".into()))?;
    let mut hits = md
        .provides
        .entities
        .iter()
        .filter_map(|e| m.blueprint(e))
        .filter(|bp| {
            bp.field(f::SECTION)
                .and_then(|x| x.ref_to.as_deref())
                .is_some_and(|r| r == section.entity)
        });
    match (hits.next(), hits.next()) {
        (Some(bp), None) => Ok(bp),
        _ => Err(wiring(format!(
            "exactly one entity of the module must reference {} by {}",
            section.entity,
            f::SECTION
        ))),
    }
}

/// The module's entity that references a report and a participation and no section: the participants' ratings.
fn rating_blueprint<'m>(m: &'m Manifest, report: &Blueprint) -> PortResult<&'m Blueprint> {
    let refs = |bp: &Blueprint, field: &str| bp.field(field).and_then(|x| x.ref_to.clone());
    let md = m.module(MODULE);
    let mut hits = md
        .into_iter()
        .flat_map(|md| &md.provides.entities)
        .filter_map(|e| m.blueprint(e))
        .filter(|bp| {
            refs(bp, f::REPORT).as_deref() == Some(report.entity.as_str())
                && refs(bp, f::PARTICIPATION).is_some()
                && bp.field(f::SECTION).is_none()
        });
    match (hits.next(), hits.next()) {
        (Some(bp), None) => Ok(bp),
        _ => Err(wiring("exactly one entity must hold the ratings".into())),
    }
}

/// The blueprint a field of `bp` references (`ref:`).
fn ref_of<'m>(m: &'m Manifest, bp: &Blueprint, field: &str) -> PortResult<&'m Blueprint> {
    bp.field(field)
        .and_then(|x| x.ref_to.as_deref())
        .and_then(|e| m.blueprint(e))
        .ok_or_else(|| wiring(format!("{}.{field} references no blueprint", bp.entity)))
}

impl Tables {
    pub fn of(m: &Manifest) -> PortResult<Self> {
        let sections = section_blueprint(m)?;
        let scores = score_blueprint(m, sections)?;
        let report = ref_of(m, sections, f::REPORT)?;
        let lifecycle = |b: &Blueprint| {
            let lc = b.lifecycle.as_ref();
            lc.map(|l| (l.field.clone(), l.initial.clone()))
                .ok_or_else(|| wiring(format!("{} has no lifecycle", b.entity)))
        };
        let (report_status, report_initial) = lifecycle(report)?;
        let occurrence = ref_of(m, sections, f::OCCURRENCE)?;
        let participation = ref_of(m, scores, f::PARTICIPATION)?;
        Ok(Self {
            sections: sections.table.clone(),
            scores: scores.table.clone(),
            ratings: rating_blueprint(m, report)?.table.clone(),
            reports: report.table.clone(),
            occurrences: occurrence.table.clone(),
            participations: participation.table.clone(),
            report_status,
            report_initial,
            section_draft: lifecycle(sections)?,
            session_status: lifecycle(occurrence)?.0,
            session_closed: occurrence
                .conflicts
                .as_ref()
                .map_or_else(Vec::new, |c| c.ignore_states.clone()),
            party_fields: occurrence.participants.clone().into_iter().collect(),
        })
    }
}

pub struct Reporting<R, S, C> {
    records: R,
    settings: S,
    clock: C,
    tables: Tables,
}

async fn roles<S: Settings>(
    s: &S,
    ctx: &RequestCtx,
    key: ConfigKey,
) -> PortResult<BTreeSet<String>> {
    let v = s.setting(ctx, key).await?;
    v.as_array()
        .and_then(|a| a.iter().map(|x| x.as_str().map(String::from)).collect())
        .ok_or_else(|| PortError::Internal(format!("config {}: not a text list", key.0)))
}

/// What a record of a module the agency turned off answers.
pub(crate) const MODULE_OFF: &str = "route.not_found";

/// Every record of `q`, page after page until one is empty (the platform may cut a page shorter than asked).
pub(crate) async fn every<R: Records, S: Settings>(
    records: &R,
    settings: &S,
    ctx: &RequestCtx,
    table: &str,
    q: ListQuery,
) -> PortResult<Vec<Record>> {
    let page = limit(settings, ctx, periodic::BATCH_MAX).await?;
    let mut q = q.order("id", Dir::Asc).limit(page);
    let mut out = vec![];
    loop {
        let rows = records.list(ctx, table, q.clone()).await?;
        if rows.is_empty() {
            return Ok(out);
        }
        out.extend(rows);
        q.offset = Some(u32::try_from(out.len()).unwrap_or(u32::MAX));
    }
}

/// A limit as a list size: the declared bounds keep it positive and small.
pub(crate) async fn limit<S: Settings>(s: &S, ctx: &RequestCtx, key: ConfigKey) -> PortResult<u32> {
    let n = settings::int(s, ctx, key).await?;
    u32::try_from(n).map_err(|_| PortError::Internal(format!("config {}: {n} out of range", key.0)))
}

impl<R: Records, S: Settings, C: kernel_api::Clock> Reporting<R, S, C> {
    pub fn new(records: R, settings: S, clock: C, manifest: &Manifest) -> PortResult<Self> {
        Ok(Self {
            records,
            settings,
            clock,
            tables: Tables::of(manifest)?,
        })
    }

    /// Opens the sections of a report: one per party of the occurrence in a section role, and in each one score
    /// row per party in a scored role ([`Self::parties`]). Idempotent: rows that exist are kept, only missing ones are added, so a
    /// party added to the roster later gets theirs on the next call.
    ///
    /// The caller must see the report (404 otherwise, before anything is read for them), and the report must still
    /// be in its lifecycle's initial state (409 `report_section.not_open`). The rows are then written by the flow
    /// principal (its rights are the pack's `system_flow` policies): what is written follows from the roster and
    /// config alone, the caller chooses nothing. Returns the sections the caller may see.
    pub async fn open(&self, caller: &RequestCtx, report: RecordId) -> PortResult<Vec<Record>> {
        let t = &self.tables;
        let rep = self.records.get(caller, &t.reports, report).await?;
        let status = read::text(&rep, &t.report_status)?;
        if status != t.report_initial {
            return Err(PortError::Refused(
                Reason::new(NOT_OPEN).with("status", status),
            ));
        }
        let sys = RequestCtx::system(caller.tenant, Cause::Flow);
        // A concurrent open of the same report adds the same rows: the unique indexes refuse the later one, which
        // then finds them in place.
        match self.add_missing(&sys, &rep).await {
            Err(PortError::Refused(r)) if r.code == DUPLICATE => {
                self.add_missing(&sys, &rep).await?
            }
            other => other?,
        }
        let q = ListQuery::default()
            .filter(f::REPORT, Op::Eq, Value::Uuid(report.0))
            .limit(limit(&self.settings, &sys, READ_MAX).await?);
        self.records.list(caller, &t.sections, q).await
    }

    /// The agency's form for a report opened now: the short one only for the kinds of session it takes (a session
    /// without a kind is a lesson), the full one elsewhere.
    async fn form(&self, sys: &RequestCtx, kind: Option<String>) -> PortResult<String> {
        let form = settings::text(&self.settings, sys, FORM).await?;
        let kinds = roles(&self.settings, sys, SHORT_FORM_KINDS).await?;
        let takes = kind.is_none_or(|k| kinds.contains(&k));
        Ok(if takes { form } else { FULL.into() })
    }

    async fn add_missing(&self, sys: &RequestCtx, rep: &Record) -> PortResult<()> {
        let t = &self.tables;
        let report = read::uuid(rep, f::ID)?;
        let occurrence = read::uuid(rep, f::OCCURRENCE)?;
        let site = read::uuid(rep, f::SITE)?;
        // Who the report is about: families read a validated section of their child's session by it.
        let beneficiary = read::uuid(rep, f::BENEFICIARY)?;
        let max = limit(&self.settings, sys, READ_MAX).await?;
        let list = |field: &str, id: Uuid| {
            ListQuery::default()
                .filter(field, Op::Eq, Value::Uuid(id))
                .limit(max + 1)
        };
        let parts = self
            .records
            .list(sys, &t.participations, list(f::OCCURRENCE, occurrence))
            .await?;
        if parts.len() > max as usize {
            return Err(PortError::Refused(Reason::new(TOO_MANY).with("max", max)));
        }
        let section_roles = roles(&self.settings, sys, SECTION_ROLES).await?;
        let scored_roles = roles(&self.settings, sys, SCORED_ROLES).await?;
        let occ = self
            .records
            .get(sys, &t.occurrences, RecordId(occurrence))
            .await?;
        // Until a lesson is over, its pupil may still come, and be scored by the place they took in it. A meeting scores
        // only who has one.
        let now = self.clock.now(sys.tenant);
        let over = read::time(&occ, f::ENDS)? <= now;
        let expected = over && read::opt_text(&occ, f::MEETING_TYPE)?.is_none();
        // A meeting's type names who rates it; whoever runs it writes the report instead.
        let meeting = read::opt_text(&occ, f::MEETING_TYPE)?;
        let rated_by = match RATED_BY.iter().find(|(v, _)| meeting.as_deref() == Some(v)) {
            Some((_, key)) => roles(&self.settings, sys, *key).await?,
            None => BTreeSet::new(),
        };
        // Whoever has a rating row keeps to it, and whoever writes a section to that: a changed setting asks nobody both.
        let rated: BTreeSet<Uuid> = match meeting {
            None => BTreeSet::new(),
            Some(_) => self
                .records
                .list(sys, &t.ratings, list(f::REPORT, report))
                .await?
                .iter()
                .map(|r| read::uuid(r, f::PARTICIPATION))
                .collect::<PortResult<_>>()?,
        };
        let provider = read::uuid(&occ, f::PROVIDER)?;
        let runs = [Some(provider), read::opt_uuid(&occ, f::SUBSTITUTE)?];
        let mut raters: Vec<(Uuid, Uuid, String)> = vec![];
        let mut writers: BTreeMap<Uuid, String> = BTreeMap::new();
        let mut scored: Vec<(Option<Uuid>, Uuid)> = vec![];
        for p in self.parties(&occ, &parts)? {
            // Only someone who has a place in the meeting rates it.
            if let Some(id) = p.participation
                && (rated_by.contains(&p.role) || rated.contains(&id))
                && !runs.contains(&Some(p.person))
            {
                raters.push((id, p.person, p.role));
                continue;
            }
            if section_roles.contains(&p.role) {
                writers.entry(p.person).or_insert(p.role.clone());
            }
            if scored_roles.contains(&p.role) && (p.participation.is_some() || expected) {
                scored.push((p.participation, p.person));
            }
        }
        if writers.is_empty() {
            return Err(PortError::Refused(Reason::new(NO_PARTICIPANT)));
        }
        let zone = match read::opt_text(&occ, f::ZONE)? {
            Some(z) => z,
            None => settings::text(&self.settings, sys, TIME_ZONE).await?,
        };
        let days = settings::int(&self.settings, sys, DUE_DAYS).await?;
        let zone = time::zone(&zone)?;
        let due = match time::days_after(read::time(&occ, f::ENDS)?, zone, days) {
            // Opened late (someone said long after that the session took place), it is not late from its first minute.
            past if past <= now => time::days_after(now, zone, days),
            due => due,
        };

        let existing = self
            .records
            .list(sys, &t.sections, list(f::REPORT, report))
            .await?;
        // One form for the whole report, and one moment its pupil reads it from: what it was opened with, whoever
        // joins later.
        let (form, reads_from) = match existing.first() {
            Some(s) => (
                read::opt_text(s, f::FORM)?.map_or(Value::Null, Value::Text),
                read::opt_text(s, f::PUPIL_READS_FROM)?.map_or(Value::Null, Value::Text),
            ),
            None => (
                Value::Text(self.form(sys, read::opt_text(&occ, f::KIND)?).await?),
                Value::Text(settings::text(&self.settings, sys, PUPIL_READS_FROM).await?),
            ),
        };
        // The short form has no scores: no row waits for one.
        if matches!(&form, Value::Text(x) if x == SHORT) {
            scored.clear();
        }
        let mut sections: BTreeMap<Uuid, Uuid> = BTreeMap::new(); // author -> section
        // Handed in, a section is as its author left it: nothing is added to it.
        let mut closed: BTreeSet<Uuid> = BTreeSet::new();
        for s in &existing {
            let author = read::uuid(s, f::AUTHOR)?;
            sections.insert(author, read::uuid(s, f::ID)?);
            if read::text(s, &t.section_draft.0)? != t.section_draft.1 {
                closed.insert(author);
            }
        }
        let mut writes = vec![];
        for (author, role) in &writers {
            if sections.contains_key(author) {
                continue;
            }
            let id = Uuid::new_v4();
            sections.insert(*author, id);
            writes.push(Write::Create {
                entity: t.sections.clone(),
                fields: Record::from([
                    (f::ID.into(), Value::Uuid(id)),
                    (f::REPORT.into(), Value::Uuid(report)),
                    (f::OCCURRENCE.into(), Value::Uuid(occurrence)),
                    (f::SITE.into(), Value::Uuid(site)),
                    (f::AUTHOR.into(), Value::Uuid(*author)),
                    (f::BENEFICIARY.into(), Value::Uuid(beneficiary)),
                    (f::ROLE.into(), Value::Text(role.clone())),
                    (f::DUE.into(), Value::Time(due)),
                    (
                        f::OCCURRENCE_KIND.into(),
                        read::opt_text(&occ, f::KIND)?.map_or(Value::Null, Value::Text),
                    ),
                    (
                        f::OCCURRENCE_MODE.into(),
                        read::opt_text(&occ, f::MODE)?.map_or(Value::Null, Value::Text),
                    ),
                    (f::FORM.into(), form.clone()),
                    (f::PUPIL_READS_FROM.into(), reads_from.clone()),
                ]),
            });
        }
        for (author, section) in &sections {
            if !writers.contains_key(author) || closed.contains(author) {
                // A section whose author left the roster keeps its rows; nothing is added to it.
                continue;
            }
            let have: BTreeSet<Uuid> = self
                .records
                .list(sys, &t.scores, list(f::SECTION, *section))
                .await?
                .iter()
                .map(|r| read::uuid(r, f::BENEFICIARY))
                .collect::<PortResult<_>>()?;
            for (participation, party) in &scored {
                if have.contains(party) {
                    continue;
                }
                writes.push(Write::Create {
                    entity: t.scores.clone(),
                    fields: Record::from([
                        (f::SECTION.into(), Value::Uuid(*section)),
                        (f::OCCURRENCE.into(), Value::Uuid(occurrence)),
                        (f::REPORT.into(), Value::Uuid(report)),
                        (
                            f::PARTICIPATION.into(),
                            participation.map_or(Value::Null, Value::Uuid),
                        ),
                        (f::SITE.into(), Value::Uuid(site)),
                        (f::AUTHOR.into(), Value::Uuid(*author)),
                        (f::BENEFICIARY.into(), Value::Uuid(*party)),
                    ]),
                });
            }
        }
        for (participation, party, role) in raters {
            if rated.contains(&participation) || sections.contains_key(&party) {
                continue;
            }
            writes.push(Write::Create {
                entity: t.ratings.clone(),
                fields: Record::from([
                    (f::REPORT.into(), Value::Uuid(report)),
                    (f::OCCURRENCE.into(), Value::Uuid(occurrence)),
                    (f::PARTICIPATION.into(), Value::Uuid(participation)),
                    (f::SITE.into(), Value::Uuid(site)),
                    (f::PROVIDER.into(), Value::Uuid(provider)),
                    (f::PARTY.into(), Value::Uuid(party)),
                    (f::ROLE.into(), Value::Text(role)),
                ]),
            });
        }
        if !writes.is_empty() {
            self.records.batch(sys, writes).await?;
        }
        Ok(())
    }

    /// Who the session is of: everyone on it by a participation, then, for a role nobody is known to have come in, the
    /// person the session's own field names (a lesson held outside the video room, a pupil who never joined it). Nobody
    /// taken off a session comes back this way: those its own fields name are never taken off it
    /// (`occurrence.participant_fixed`).
    fn parties(&self, occ: &Record, parts: &[Record]) -> PortResult<Vec<Party>> {
        let (mut out, mut came) = (vec![], BTreeSet::new());
        for p in parts {
            let role = read::text(p, f::ROLE)?;
            let attendance = read::opt_text(p, f::ATTENDANCE)?;
            if read::opt_time(p, f::JOINED)?.is_some()
                || attendance.is_some_and(|a| CAME.contains(&a.as_str()))
            {
                came.insert(role.clone());
            }
            out.push(Party {
                role,
                person: read::uuid(p, f::PARTY)?,
                participation: Some(read::uuid(p, f::ID)?),
            });
        }
        for (role, fields) in &self.tables.party_fields {
            // The last field set names who has the role: a stand-in, once there is one.
            let mut own = None;
            for field in fields {
                own = read::opt_uuid(occ, field)?.or(own);
            }
            if let Some(person) = own
                && !came.contains(role)
                && !out.iter().any(|p| p.person == person)
            {
                out.push(Party {
                    role: role.clone(),
                    person,
                    participation: None,
                });
            }
        }
        Ok(out)
    }
}

/// Someone a session is of, in a participation role.
struct Party {
    role: String,
    person: Uuid,
    participation: Option<Uuid>,
}

#[cfg(test)]
mod tests;
