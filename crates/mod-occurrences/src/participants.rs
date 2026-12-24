//! Who is on one session: adding a person with a role (G57, k-session-roster-edit), a participation of the occurrence
//! written in the caller's own unit of work. The occurrence is read under the caller's view first, so a session they may
//! not see is unknown before any other check. Its roster grows while it is planned, under way or over, never once it is
//! cancelled or archived (`occurrence.not_open`) nor once its report is validated (`occurrence.report_validated`).
//!
//! Who may change a roster is Cedar's, with one limit of this module: the provider of a session adds people only in
//! person, only learners, and only where their site's setting lets them (off by default).
use kernel_api::{
    Cause, ConfigKey, ListQuery, Op, PortError, PortResult, Reason, Record, RecordId, Records,
    RequestCtx, Settings, Uuid, Value, VideoRooms, Write, read, settings,
};

use crate::derived::PARTICIPATIONS;
use crate::{ENTITY, ORGANISER, Occurrence, Occurrences, of_series, participation, seats};

const PROVIDER_ADDS: ConfigKey = ConfigKey("occurrence.provider_adds_people");
const SECTIONS: &str = "report_sections";
const REPORTS: &str = "reports";

impl<R: Records, V: VideoRooms, S: Settings> Occurrences<R, V, S> {
    /// The roles a participant may be added with: an organiser's, and the blueprint's participation roles.
    pub fn participant_roles(&self) -> Vec<String> {
        let mut out = vec![ORGANISER.to_string()];
        out.extend(self.blueprint.participants.keys().cloned());
        out
    }

    /// Adds `party` with `role` to `occurrence` and, when `following`, to the later sessions of its series that are
    /// still planned, in one unit of work (see the module doc). A later session they are already on is left as it is.
    /// Returns the participations written, that of `occurrence` first; adding a party already on it is refused.
    ///
    /// The caller checks that `party` is a person the writer sees, before calling: neither this module nor the store
    /// checks `party` (a Records port has no members view; the HTTP edge asks `visible_members`, as for the
    /// organisers given at create). Every other caller must check it too.
    pub async fn add_participant(
        &self,
        ctx: &RequestCtx,
        occurrence: RecordId,
        party: Uuid,
        role: &str,
        following: bool,
    ) -> PortResult<Vec<Record>> {
        let o = self.records.get(ctx, ENTITY, occurrence).await?;
        if !self.participant_roles().iter().any(|r| r == role) {
            return Err(PortError::Invalid(
                Reason::new("occurrence.participant_role").with("field", "role"),
            ));
        }
        self.check_right(ctx, &o, role, PROVIDER_ADDS).await?;
        self.check_open(ctx, &o).await?;
        let mut writes = vec![self.seat(ctx, &o, party, role).await?.ok_or_else(|| {
            PortError::Refused(Reason::new("record.duplicate").with("field", "party_id"))
        })?];
        for later in self.following(ctx, &o, following).await? {
            let o = self.records.get(ctx, ENTITY, later.id).await?;
            writes.extend(self.seat(ctx, &o, party, role).await?);
        }
        self.write(ctx, writes).await
    }

    /// The limit on the session's own provider: in person, the learners only, and where `right` is on at its site.
    /// The provider is the signed-in person (`ctx.actor`), as the access rules see them, whoever they act for.
    async fn check_right(
        &self,
        ctx: &RequestCtx,
        o: &Record,
        role: &str,
        right: ConfigKey,
    ) -> PortResult<()> {
        if read::uuid(o, "provider_id")? != ctx.actor.0 {
            return Ok(());
        }
        let allowed = read::text(o, "delivery_mode")? == "in_person"
            && seats::seated_roles(&self.blueprint).contains(role)
            && settings::bool_at(&self.settings, ctx, right, read::uuid(o, "site_id")?).await?;
        if allowed {
            Ok(())
        } else {
            Err(PortError::Forbidden)
        }
    }

    /// The session's roster may still change: it is live, and its report is neither signed nor validated in part.
    /// The report is read as the flow principal: a writer who cannot see it is held to it all the same.
    async fn check_open(&self, ctx: &RequestCtx, o: &Record) -> PortResult<()> {
        if let (Some(l), Some(c)) = (&self.blueprint.lifecycle, &self.blueprint.conflicts) {
            let state = read::text(o, &l.field)?;
            if c.ignore_states.contains(&state) {
                return Err(PortError::Refused(
                    Reason::new("occurrence.not_open").with("status", state),
                ));
            }
        }
        let flow = RequestCtx::system(ctx.tenant, Cause::Flow);
        for (table, done) in [(REPORTS, "signed"), (SECTIONS, "validated")] {
            let q = ListQuery::default()
                .filter("occurrence_id", Op::Eq, Value::Uuid(read::uuid(o, "id")?))
                .filter("status", Op::Eq, Value::Text(done.into()))
                .limit(1);
            if !self.records.list(&flow, table, q).await?.is_empty() {
                return Err(PortError::refused("occurrence.report_validated"));
            }
        }
        Ok(())
    }

    /// The planned sessions of the same series after `o`, none unless `following`.
    async fn following(
        &self,
        ctx: &RequestCtx,
        o: &Record,
        following: bool,
    ) -> PortResult<Vec<Occurrence>> {
        let (true, Some(series), Some(l)) = (
            following,
            read::opt_uuid(o, "series_id")?,
            &self.blueprint.lifecycle,
        ) else {
            return Ok(vec![]);
        };
        let after = read::time(o, "starts_at")?;
        let mut all = of_series(&self.records, &self.settings, ctx, series).await?;
        all.retain(|x| x.starts_at > after && x.status == l.initial);
        Ok(all)
    }

    /// The participation of `party` in `occurrence`, if they are on it.
    async fn row(
        &self,
        ctx: &RequestCtx,
        occurrence: Uuid,
        party: Uuid,
    ) -> PortResult<Option<Record>> {
        let q = ListQuery::default()
            .filter("occurrence_id", Op::Eq, Value::Uuid(occurrence))
            .filter("party_id", Op::Eq, Value::Uuid(party))
            .limit(1);
        Ok(self
            .records
            .list(ctx, PARTICIPATIONS, q)
            .await?
            .into_iter()
            .next())
    }

    /// The write that puts `party` on session `o`; `None` when they are on it. Refused when its room has too few seats
    /// and its site refuses that.
    async fn seat(
        &self,
        ctx: &RequestCtx,
        o: &Record,
        party: Uuid,
        role: &str,
    ) -> PortResult<Option<Write>> {
        let id = read::uuid(o, "id")?;
        if self.row(ctx, id, party).await?.is_some() {
            return Ok(None);
        }
        let site = read::uuid(o, "site_id")?;
        if seats::seated_roles(&self.blueprint).contains(role) {
            let (r, s, b) = (&self.records, &self.settings, &self.blueprint);
            seats::check_session(r, s, ctx, b, o, Some(party)).await?;
        }
        let provider = read::uuid(o, "provider_id")?;
        Ok(Some(participation(id, site, provider, party, role)))
    }

    async fn write(&self, ctx: &RequestCtx, writes: Vec<Write>) -> PortResult<Vec<Record>> {
        match self.run {
            crate::Run::Commit => self.records.batch(ctx, writes).await,
            crate::Run::Preview => self.records.dry_run(ctx, writes).await,
        }
    }
}
