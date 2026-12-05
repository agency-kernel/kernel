//! Periodic reports opened for a site's people in one go (G54): one report per person the report's blueprint holds
//! eligible at the site, for one period, skipping people who already have theirs.
//!
//! The entity comes from the caller's route declaration, never from code. Its contract is these field names: the
//! person (`person_id`), the site (`site_id`, a `ref` to the org units), the period's first and last day
//! (`period_starts_on`, `period_ends_on`), and exactly one relation from the person to the rows that make them
//! eligible at the site (`on: person_id`, `also: { <field>: site_id }`, its `where` literals). That relation is the
//! one the blueprint's own record rule checks at create, so the module asks for no one the rule would refuse.
//!
//! Everything is read and written as the caller: the site must be one they may see (else the answer of an unknown
//! site), the eligible people and the existing reports are those they may see, and each create is theirs, checked
//! by the kernel (create access, the eligibility rule, the period rule) in one unit of work. A person counts as having
//! theirs when the caller sees any row for the site and period start, a deleted one included (staff deleted it on
//! purpose). There is no unique index: a deleted row must not block a report opened again by hand, and the manifest
//! has no partial index, so two batches run at the same moment for one site can both add a person's report.
use std::collections::BTreeSet;

use chrono::NaiveDate;
use kernel_api::{
    ConfigKey, ListQuery, Op, PortError, PortResult, Reason, Record, RecordId, Records, RequestCtx,
    Settings, Uuid, Value, Write, read,
};
use manifest::{Blueprint, Manifest, RelationDecl};

use crate::{limit, wiring};

/// The most people (and existing reports) one batch reads; past it the batch is refused, never cut short.
pub const BATCH_MAX: ConfigKey = ConfigKey("report.period_batch_max");
pub const TOO_MANY: &str = "report_period.too_many";

/// The entity's field contract.
pub mod f {
    pub const ID: &str = "id";
    pub const PERSON: &str = "person_id";
    pub const SITE: &str = "site_id";
    pub const STARTS: &str = "period_starts_on";
    pub const ENDS: &str = "period_ends_on";
}

/// The entity's tables and its eligibility relation, resolved from the pack.
#[derive(Debug, Clone)]
pub struct Periodic {
    pub table: String,
    pub sites: String,
    pub eligible: String,
    pub relation: RelationDecl,
    /// The relation's target field that holds the site.
    pub site_field: String,
}

impl Periodic {
    pub fn of(m: &Manifest, entity: &str) -> PortResult<Self> {
        let bp = m
            .blueprint(entity)
            .ok_or_else(|| wiring(format!("site batch: no blueprint {entity}")))?;
        for x in [f::PERSON, f::SITE, f::STARTS, f::ENDS] {
            bp.field(x)
                .ok_or_else(|| wiring(format!("site batch: {entity} has no field {x}")))?;
        }
        let sites = ref_table(m, bp, f::SITE)?;
        let mut hits = bp.relations.values().filter_map(|r| {
            let site_field = r
                .also
                .iter()
                .find(|(_, mine)| mine.as_str() == f::SITE)
                .map(|(theirs, _)| theirs.clone())?;
            (r.on == f::PERSON && r.many).then(|| (r.clone(), site_field))
        });
        let (relation, site_field) = match (hits.next(), hits.next()) {
            (Some(h), None) => h,
            _ => {
                return Err(wiring(format!(
                    "site batch: {entity} needs exactly one relation on {} with also: {{ <field>: {} }}",
                    f::PERSON,
                    f::SITE
                )));
            }
        };
        let eligible = m
            .blueprint(&relation.entity)
            .ok_or_else(|| wiring(format!("site batch: no blueprint {}", relation.entity)))?
            .table
            .clone();
        Ok(Self {
            table: bp.table.clone(),
            sites,
            eligible,
            relation,
            site_field,
        })
    }
}

fn ref_table(m: &Manifest, bp: &Blueprint, field: &str) -> PortResult<String> {
    bp.field(field)
        .and_then(|x| x.ref_to.as_deref())
        .and_then(|e| m.blueprint(e))
        .map(|b| b.table.clone())
        .ok_or_else(|| wiring(format!("{}.{field} references no blueprint", bp.entity)))
}

/// What a batch did: the reports it created (as the caller reads them) and how many eligible people already had one.
#[derive(Debug, Clone)]
pub struct Opened {
    pub created: Vec<Record>,
    pub skipped: usize,
}

/// One batch's request.
#[derive(Debug, Clone, Copy)]
pub struct Batch {
    pub site: Uuid,
    pub starts_on: NaiveDate,
    pub ends_on: NaiveDate,
}

impl Periodic {
    /// Opens the missing reports of `b` (see the module doc). With `preview`, the same unit of work runs with every
    /// check and is rolled back: the answer is the write's own, and nothing is written.
    pub async fn open<R: Records, S: Settings>(
        &self,
        records: &R,
        settings: &S,
        caller: &RequestCtx,
        b: Batch,
        preview: bool,
    ) -> PortResult<Opened> {
        // A site the caller may not see is an unknown site (404), before anything else is read for them.
        records.get(caller, &self.sites, RecordId(b.site)).await?;
        let max = limit(settings, caller, BATCH_MAX).await?;
        let too_many = || PortError::Refused(Reason::new(TOO_MANY).with("max", max));
        // The people eligible at the site, as the caller sees the rows that make them eligible.
        let mut q = ListQuery::default()
            .filter(&self.site_field, Op::Eq, Value::Uuid(b.site))
            .limit(max + 1);
        for (field, literal) in &self.relation.where_eq {
            q = q.filter(field, Op::Eq, Value::Text(literal.clone()));
        }
        let rows = records.list(caller, &self.eligible, q).await?;
        if rows.len() > max as usize {
            return Err(too_many());
        }
        let people: BTreeSet<Uuid> = rows
            .iter()
            .map(|r| read::uuid(r, &self.relation.to))
            .collect::<PortResult<_>>()?;
        // The reports of this site and period start the caller sees: whoever may open one at the site sees them all.
        let q = ListQuery::default()
            .filter(f::SITE, Op::Eq, Value::Uuid(b.site))
            .filter(f::STARTS, Op::Eq, Value::Date(b.starts_on))
            .limit(max + 1);
        let existing = records.list(caller, &self.table, q).await?;
        if existing.len() > max as usize {
            return Err(too_many());
        }
        let have: BTreeSet<Uuid> = existing
            .iter()
            .map(|r| read::uuid(r, f::PERSON))
            .collect::<PortResult<_>>()?;
        let writes: Vec<Write> = people
            .iter()
            .filter(|p| !have.contains(p))
            .map(|p| Write::Create {
                entity: self.table.clone(),
                fields: Record::from([
                    (f::PERSON.into(), Value::Uuid(*p)),
                    (f::SITE.into(), Value::Uuid(b.site)),
                    (f::STARTS.into(), Value::Date(b.starts_on)),
                    (f::ENDS.into(), Value::Date(b.ends_on)),
                ]),
            })
            .collect();
        let skipped = people.len() - writes.len();
        let created = match (writes.is_empty(), preview) {
            (true, _) => vec![],
            (false, false) => records.batch(caller, writes).await?,
            (false, true) => records.dry_run(caller, writes).await?,
        };
        Ok(Opened { created, skipped })
    }
}
