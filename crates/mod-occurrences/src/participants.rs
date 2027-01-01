//! Who is on one session: adding a person with a role (G57) and taking one off (k-session-roster-edit), each a
//! participation of the occurrence written in the caller's own unit of work. The occurrence is read under the caller's
//! view first, so a session they may not see is unknown before any other check. Its roster changes while it is planned,
//! under way or over, never once it is cancelled or archived (`occurrence.not_open`) nor once its report is validated
//! (`occurrence.report_validated`).
//!
//! Someone taken off keeps their row, in state `removed`, and is put back on it when added again. Who may change a
//! roster is Cedar's, with one limit of this module: the provider of a session changes it only in person, only the
//! learners, and only as far as their site's two settings let them (both off by default).
use kernel_api::{
    Cause, ConfigKey, ListQuery, Op, PortError, PortResult, Reason, Record, RecordId, Records,
    RequestCtx, Settings, Uuid, Value, VideoRooms, Write, read, settings,
};

use manifest::Manifest;

use crate::derived::PARTICIPATIONS;
use crate::{
    Bound, ENTITY, ORGANISER, Occurrence, Occurrences, ROSTER_BACK, ROSTER_OFF, bound, of_series,
    participation, seats,
};

pub(crate) const IN_PERSON: &str = "in_person";
pub(crate) const PROVIDER_ADDS: ConfigKey = ConfigKey("occurrence.provider_adds_people");
pub(crate) const PROVIDER_REMOVES: ConfigKey = ConfigKey("occurrence.provider_removes_people");
/// The states of a participation: on the roster, or taken off it.
pub(crate) const ACTIVE: &str = "active";
const REMOVED: &str = "removed";

/// The commands that move a participation from one state to the other, as the module's manifest binds them.
pub struct Roster {
    pub(crate) off: Bound,
    pub(crate) back: Bound,
}

impl Roster {
    pub(crate) fn of(m: &Manifest) -> PortResult<Self> {
        Ok(Self {
            off: bound(m, ROSTER_OFF)?,
            back: bound(m, ROSTER_BACK)?,
        })
    }
}

const SECTIONS: &str = "report_sections";
const REPORTS: &str = "reports";

/// Whether the person of this participation was taken off the session.
pub(crate) fn removed(p: &Record) -> PortResult<bool> {
    Ok(read::text(p, "status")? == REMOVED)
}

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
        // The later sessions of its series are of the same kind and mode.
        let (kind, mode) = (read::text(&o, "kind")?, read::text(&o, "delivery_mode")?);
        let who = [("party_id", party)];
        self.in_mode(ctx, (&kind, &mode), &who).await?;
        let mut writes = vec![self.seat(ctx, &o, party, role).await?.ok_or_else(|| {
            PortError::Refused(Reason::new("record.duplicate").with("field", "party_id"))
        })?];
        for later in self.following(ctx, &o, following).await? {
            let o = self.records.get(ctx, ENTITY, later.id).await?;
            // The sessions of a series share their provider, site and mode today; the limit holds where one does not.
            self.check_right(ctx, &o, role, PROVIDER_ADDS).await?;
            writes.extend(self.seat(ctx, &o, party, role).await?);
        }
        self.write(ctx, writes).await
    }

    /// A person the session's own provider meets there and brings in (k-tutor-creates-pupil): their record of `entity`
    /// at the session's site (`Write::Person`: the kernel mints them and makes them a member there) and their place on
    /// it with `role`, a seated one, in one unit of work. Only the provider, only in person, only while the roster is
    /// open. Unlike `add_participant` the site's `occurrence.provider_adds_people` is not asked: who may bring someone in
    /// is the record's access rules' (a tutor given the right on their own record), not every provider of the site.
    /// Returns the person's record, then their participation.
    pub async fn add_new_person(
        &self,
        ctx: &RequestCtx,
        occurrence: RecordId,
        role: &str,
        entity: &str,
        fields: Record,
    ) -> PortResult<Vec<Record>> {
        let o = self.records.get(ctx, ENTITY, occurrence).await?;
        let own = read::uuid(&o, "provider_id")? == ctx.actor.0;
        let in_person = read::text(&o, "delivery_mode")? == IN_PERSON;
        if !own || !in_person || !seats::seated_roles(&self.blueprint).contains(role) {
            return Err(PortError::Forbidden);
        }
        let (kind, mode) = (read::text(&o, "kind")?, read::text(&o, "delivery_mode")?);
        crate::open::new_in_mode(&self.settings, ctx, (&kind, &mode), &fields).await?;
        self.check_open(ctx, &o).await?;
        // The batch's name for the person: the kernel puts the id it mints in its place in the participation.
        let name = Uuid::now_v7();
        let person = Write::Person {
            entity: entity.to_string(),
            fields,
            actor: name,
            unit: read::uuid(&o, "site_id")?,
        };
        let seat = self.seat(ctx, &o, name, role).await?;
        let seat = seat.ok_or_else(|| PortError::Internal("a new person already seated".into()))?;
        self.write(ctx, vec![person, seat]).await
    }

    /// Takes `party` off `occurrence`, and off no other session. The people the session is planned for (its provider,
    /// its substitute, its beneficiary) stay on it. The sections of its report handed in are reopened by the pack's own cascade.
    pub async fn remove_participant(
        &self,
        ctx: &RequestCtx,
        occurrence: RecordId,
        party: Uuid,
    ) -> PortResult<Record> {
        let o = self.records.get(ctx, ENTITY, occurrence).await?;
        let row = self
            .row(ctx, occurrence.0, party)
            .await?
            .filter(|p| !removed(p).unwrap_or(true))
            .ok_or(PortError::NotFound)?;
        self.check_right(ctx, &o, &read::text(&row, "role")?, PROVIDER_REMOVES)
            .await?;
        let named = self.blueprint.participants.values().flatten();
        if named
            .into_iter()
            .any(|f| o.get(f) == Some(&Value::Uuid(party)))
        {
            return Err(PortError::refused("occurrence.participant_fixed"));
        }
        self.check_open(ctx, &o).await?;
        let w = bound_command(&row, &self.roster()?.off, Record::new())?;
        let done = self.write(ctx, vec![w]).await?;
        done.into_iter().next().ok_or(PortError::NotFound)
    }

    pub(crate) fn roster(&self) -> PortResult<&Roster> {
        let none = || PortError::Internal("this host changes no roster".into());
        self.roster.as_ref().ok_or_else(none)
    }

    /// The limit on the session's own provider: in person, the learners only, and where `right` is on at its site.
    /// The provider is the signed-in person (`ctx.actor`), as the access rules see them, whoever they act for.
    pub(crate) async fn check_right(
        &self,
        ctx: &RequestCtx,
        o: &Record,
        role: &str,
        right: ConfigKey,
    ) -> PortResult<()> {
        if read::uuid(o, "provider_id")? != ctx.actor.0 {
            return Ok(());
        }
        let allowed = read::text(o, "delivery_mode")? == IN_PERSON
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
    pub(crate) async fn check_open(&self, ctx: &RequestCtx, o: &Record) -> PortResult<()> {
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

    /// The participation of `party` in `occurrence`, whatever its state.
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

    /// The write that puts `party` on session `o`: a new participation, or the removed one put back; `None` when they
    /// are on it. Refused when its room has too few seats and its site refuses that.
    async fn seat(
        &self,
        ctx: &RequestCtx,
        o: &Record,
        party: Uuid,
        role: &str,
    ) -> PortResult<Option<Write>> {
        let id = read::uuid(o, "id")?;
        let row = self.row(ctx, id, party).await?;
        if let Some(p) = &row
            && !removed(p)?
        {
            return Ok(None);
        }
        let site = read::uuid(o, "site_id")?;
        if seats::seated_roles(&self.blueprint).contains(role) {
            let (r, s, b) = (&self.records, &self.settings, &self.blueprint);
            seats::check_session(r, s, ctx, b, o, Some(party)).await?;
        }
        Ok(Some(match row {
            Some(p) => {
                let role = Record::from([("role".to_string(), Value::Text(role.into()))]);
                bound_command(&p, &self.roster()?.back, role)?
            }
            None => participation(id, site, read::uuid(o, "provider_id")?, party, role),
        }))
    }

    async fn write(&self, ctx: &RequestCtx, writes: Vec<Write>) -> PortResult<Vec<Record>> {
        match self.run {
            crate::Run::Commit => self.records.batch(ctx, writes).await,
            crate::Run::Preview => self.records.dry_run(ctx, writes).await,
        }
    }
}

/// A command of the pack bound to this module, on record `p`, computed from the version read.
pub(crate) fn bound_command(
    p: &Record,
    command: &crate::Bound,
    mut fields: Record,
) -> PortResult<Write> {
    if !fields.is_empty() {
        let version = read::int(p, manifest::VERSION)?;
        fields.insert(manifest::VERSION.to_string(), Value::Int(version));
    }
    Ok(Write::Command {
        entity: command.table.clone(),
        id: RecordId(read::uuid(p, "id")?),
        command: command.command.clone(),
        inputs: Record::new(),
        fields,
    })
}
