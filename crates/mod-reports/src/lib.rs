//! Reporting module (planning step 13): report sections per participant, score rows per beneficiary (a child table
//! of the section), validation and correction, and the daily site staff report.
//!
//! Uses only `kernel-api` ports. Which participation roles write a section and which are scored, the deadline and
//! every limit are declared config keys; the fields of a section and of a score row, their lifecycle, guards and
//! locks are the pack's blueprints, held by the kernel for every writer. The module only decides which rows exist:
//! it opens one section per party in a section role and one score row per (section, party in a scored role).
//! Reminders and the daily notice are automations (`automations.yaml`), never timers of this module.
pub mod daily;
pub mod digest;
pub mod moments;
pub mod periodic;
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

pub(crate) const BAD_DAY: &str = "report_digest.bad_day";
const NOT_OPEN: &str = "report_section.not_open";
const NO_PARTICIPANT: &str = "report_section.no_participant";
const TOO_MANY: &str = "report_section.too_many";

/// H11: roles, deadlines and limits are declared keys.
const SECTION_ROLES: ConfigKey = ConfigKey("report.section_roles");
const SCORED_ROLES: ConfigKey = ConfigKey("report.scored_roles");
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
    /// The session's kind, copied onto each section it opens (summaries list event reports apart).
    pub const OCCURRENCE_KIND: &str = "occurrence_kind";
    pub const KIND: &str = "kind";
    /// The session's state, a label the kernel keeps in step.
    pub const OCCURRENCE_STATUS: &str = "occurrence_status";
    /// The session's delivery mode, copied onto each section it opens: it chooses the form the hand-in requires.
    pub const OCCURRENCE_MODE: &str = "occurrence_mode";
    pub const MODE: &str = "delivery_mode";
    pub const BENEFICIARY: &str = "beneficiary_id";
    pub const PARTY: &str = "party_id";
    pub const STARTS: &str = "starts_at";
    pub const ENDS: &str = "ends_at";
    pub const ZONE: &str = "time_zone";
}

/// The tables the module reads, resolved from the pack once.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Tables {
    pub sections: String,
    pub scores: String,
    pub reports: String,
    pub occurrences: String,
    pub participations: String,
    /// The report's lifecycle field and initial state: sections open only while the report is in it.
    pub report_status: String,
    pub report_initial: String,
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
        let lc = report
            .lifecycle
            .as_ref()
            .ok_or_else(|| wiring(format!("{} has no lifecycle", report.entity)))?;
        Ok(Self {
            sections: sections.table.clone(),
            scores: scores.table.clone(),
            reports: report.table.clone(),
            occurrences: ref_of(m, sections, f::OCCURRENCE)?.table.clone(),
            participations: ref_of(m, scores, f::PARTICIPATION)?.table.clone(),
            report_status: lc.field.clone(),
            report_initial: lc.initial.clone(),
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
    /// row per party in a scored role. Idempotent: rows that exist are kept, only missing ones are added, so a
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
            Err(PortError::Refused(r)) if r.code == "record.duplicate" => {
                self.add_missing(&sys, &rep).await?
            }
            other => other?,
        }
        let q = ListQuery::default()
            .filter(f::REPORT, Op::Eq, Value::Uuid(report.0))
            .limit(limit(&self.settings, &sys, READ_MAX).await?);
        self.records.list(caller, &t.sections, q).await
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
        let mut writers: BTreeMap<Uuid, String> = BTreeMap::new();
        let mut scored: Vec<(Uuid, Uuid)> = vec![];
        for p in &parts {
            let role = read::text(p, f::ROLE)?;
            let party = read::uuid(p, f::PARTY)?;
            if section_roles.contains(&role) {
                writers.entry(party).or_insert(role.clone());
            }
            if scored_roles.contains(&role) {
                scored.push((read::uuid(p, f::ID)?, party));
            }
        }
        if writers.is_empty() {
            return Err(PortError::Refused(Reason::new(NO_PARTICIPANT)));
        }
        let occ = self
            .records
            .get(sys, &t.occurrences, RecordId(occurrence))
            .await?;
        let zone = match read::opt_text(&occ, f::ZONE)? {
            Some(z) => z,
            None => settings::text(&self.settings, sys, TIME_ZONE).await?,
        };
        let days = settings::int(&self.settings, sys, DUE_DAYS).await?;
        let due = time::days_after(read::time(&occ, f::ENDS)?, time::zone(&zone)?, days);

        let existing = self
            .records
            .list(sys, &t.sections, list(f::REPORT, report))
            .await?;
        let mut sections: BTreeMap<Uuid, Uuid> = BTreeMap::new(); // author -> section
        for s in &existing {
            sections.insert(read::uuid(s, f::AUTHOR)?, read::uuid(s, f::ID)?);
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
                ]),
            });
        }
        for (author, section) in &sections {
            if !writers.contains_key(author) {
                // A section whose author left the roster keeps its rows; nothing is added to it.
                continue;
            }
            let have: BTreeSet<Uuid> = self
                .records
                .list(sys, &t.scores, list(f::SECTION, *section))
                .await?
                .iter()
                .map(|r| read::uuid(r, f::PARTICIPATION))
                .collect::<PortResult<_>>()?;
            for (participation, party) in &scored {
                if have.contains(participation) {
                    continue;
                }
                writes.push(Write::Create {
                    entity: t.scores.clone(),
                    fields: Record::from([
                        (f::SECTION.into(), Value::Uuid(*section)),
                        (f::OCCURRENCE.into(), Value::Uuid(occurrence)),
                        (f::REPORT.into(), Value::Uuid(report)),
                        (f::PARTICIPATION.into(), Value::Uuid(*participation)),
                        (f::SITE.into(), Value::Uuid(site)),
                        (f::AUTHOR.into(), Value::Uuid(*author)),
                        (f::BENEFICIARY.into(), Value::Uuid(*party)),
                    ]),
                });
            }
        }
        if !writes.is_empty() {
            self.records.batch(sys, writes).await?;
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests;
