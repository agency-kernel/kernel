//! Adding a participant to one session (G57): a party with a role, written as a participation of the occurrence in
//! the caller's own unit of work. The occurrence is read under the caller's view first, so a session they may not
//! see is unknown before any other check; it must still be in its lifecycle's initial state (a session that started,
//! ended or was cancelled takes no new participant: `occurrence.not_open`); the role is an organiser's or one of the
//! blueprint's participation roles (`participants`). Whether the party is someone the caller may name is the edge's
//! check (a visible member of the agency), like an organiser's at create.
use kernel_api::{
    PortError, PortResult, Reason, Record, RecordId, Records, RequestCtx, Settings, Uuid,
    VideoRooms, Write, read,
};

use crate::{ENTITY, ORGANISER, Occurrences, participation, seats};

impl<R: Records, V: VideoRooms, S: Settings> Occurrences<R, V, S> {
    /// The roles a participant may be added with: an organiser's, and the blueprint's participation roles.
    pub fn participant_roles(&self) -> Vec<String> {
        let mut out = vec![ORGANISER.to_string()];
        out.extend(self.blueprint.participants.keys().cloned());
        out
    }

    /// Adds `party` with `role` to `occurrence` (see the module doc). Returns the participation written. Adding a
    /// party twice is the store's refusal (one participation per party and session).
    ///
    /// The caller checks that `party` is a member the writer sees, before calling: neither this module nor the store
    /// checks `party` (a Records port has no members view; the HTTP edge asks `visible_members`, as for the
    /// organisers given at create). Every other caller must check it too.
    pub async fn add_participant(
        &self,
        ctx: &RequestCtx,
        occurrence: RecordId,
        party: Uuid,
        role: &str,
    ) -> PortResult<Record> {
        let o = self.records.get(ctx, ENTITY, occurrence).await?;
        if !self.participant_roles().iter().any(|r| r == role) {
            return Err(PortError::Invalid(
                Reason::new("occurrence.participant_role").with("field", "role"),
            ));
        }
        if let Some(l) = &self.blueprint.lifecycle {
            let state = read::opt_text(&o, &l.field)?;
            if state.as_deref() != Some(l.initial.as_str()) {
                return Err(PortError::Refused(
                    Reason::new("occurrence.not_open").with("status", state.unwrap_or_default()),
                ));
            }
        }
        let site = read::uuid(&o, "site_id")?;
        let provider = read::uuid(&o, "provider_id")?;
        if seats::seated_roles(&self.blueprint).contains(role) {
            let (r, s, b) = (&self.records, &self.settings, &self.blueprint);
            seats::check_session(r, s, ctx, b, &o, Some(party)).await?;
        }
        let Write::Create { entity, fields } =
            participation(occurrence.0, site, provider, party, role)
        else {
            unreachable!("one create")
        };
        match self.run {
            crate::Run::Commit => self.records.create(ctx, &entity, fields).await,
            crate::Run::Preview => self
                .records
                .dry_run(ctx, vec![Write::Create { entity, fields }])
                .await?
                .into_iter()
                .next()
                .ok_or(PortError::NotFound),
        }
    }
}
