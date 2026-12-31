//! A report's sections open by themselves: the session's states that open its report ask for them (`on_enter` of the
//! session's blueprint, `opens`), in a job of their own, so nothing that refuses them undoes the state. Asked again when
//! someone answers that the session took place, it adds what is missing and nothing else.
use std::sync::Arc;

use kernel_api::{
    Clock, ListQuery, Op, PortError, PortResult, Reason, RecordId, Records, RequestCtx, Settings,
    TimerHandler, TimerJob, Value, read,
};
use manifest::Manifest;

use crate::MODULE_OFF;
use crate::{DUPLICATE, NO_PARTICIPANT, Reporting, f, ref_of, section_blueprint};

/// What opens nothing and is no fault: nobody writes a section, by the agency's own list; the module off for the agency,
/// as for a pupil's feedback. Both are answered before anything is written: a refusal that comes after a write is never
/// taken for a success, or the job would keep that write.
const NOTHING_TO_OPEN: [&str; 2] = [NO_PARTICIPANT, MODULE_OFF];
/// What makes the runner take the job up again, in a transaction of its own (`rerun_cures`, packs/core/reasons.yaml).
const AGAIN: &str = "write.contended";

/// The module's timer job, run as the tenant's timer principal. It reads settings through the job's unit of work and
/// keeps no kernel: the job has the only connection it may use.
pub struct SectionTimers {
    clock: Arc<dyn Clock>,
    manifest: &'static Manifest,
    kind: String,
}

impl SectionTimers {
    pub fn new(clock: Arc<dyn Clock>, manifest: &'static Manifest) -> PortResult<Self> {
        let sections = section_blueprint(manifest)?;
        let session = ref_of(manifest, sections, f::OCCURRENCE)?;
        Ok(Self {
            clock,
            manifest,
            kind: session.open_job(&sections.entity),
        })
    }
}

impl TimerHandler for SectionTimers {
    fn handles(&self, kind: &str) -> bool {
        kind == self.kind
    }

    async fn run<U: Records + Settings>(
        &self,
        unit: &U,
        ctx: &RequestCtx,
        job: &TimerJob,
    ) -> PortResult<()> {
        let m = self.manifest;
        Reporting::new(unit, unit, self.clock.clone(), m)?
            .open_for(ctx, job.record)
            .await
    }
}

impl<R: Records, S: Settings, C: Clock> Reporting<R, S, C> {
    /// Opens the sections of the session's report, unless it has none, it is signed, or the session was called off or put
    /// away since the job was planned.
    async fn open_for(&self, ctx: &RequestCtx, session: RecordId) -> PortResult<()> {
        let t = &self.tables;
        let occ = self.records.get(ctx, &t.occurrences, session).await?;
        if t.session_closed
            .contains(&read::text(&occ, &t.session_status)?)
        {
            return Ok(());
        }
        let q = ListQuery::default()
            .filter(f::OCCURRENCE, Op::Eq, Value::Uuid(session.0))
            .limit(1);
        let reports = self.records.list(ctx, &t.reports, q).await?;
        let Some(report) = reports.first() else {
            return Ok(());
        };
        let draft = Value::Text(t.report_initial.clone());
        if report.get(&t.report_status) != Some(&draft) {
            return Ok(());
        }
        match self.add_missing(ctx, report).await {
            Err(PortError::Refused(r)) if NOTHING_TO_OPEN.contains(&r.code.as_str()) => Ok(()),
            // Someone opened the same ones meanwhile: the job reads again what is there.
            Err(PortError::Refused(r)) if r.code == DUPLICATE => {
                Err(PortError::Refused(Reason::new(AGAIN)))
            }
            other => other,
        }
    }
}
