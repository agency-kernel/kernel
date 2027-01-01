//! Saving who works with whom in a group session: any split of the group's pupils over its parts, as staff want it. One
//! unit of work moves everyone, on the version of the group session they were shown, so two people saving at once never
//! put one pupil in two parts. A pupil taken out of their part and put in no other stays on the group session itself.
//!
//! The version guards two saves of a split, not a save beside `add_participant`: that route does not change the group
//! session's version, and may put someone in two parts by itself. A later save sees both and asks for one of them.
use std::collections::{BTreeMap, BTreeSet};

use kernel_api::{
    PortError, PortResult, Reason, Record, RecordId, Records, RequestCtx, Settings, Uuid, Value,
    VideoRooms, Write, read,
};

use super::{Group, planned_for, refused};
use crate::participants::{PROVIDER_ADDS, PROVIDER_REMOVES, bound_command, removed};
use crate::{Occurrences, Run, participation, seats};

fn invalid(code: &str, party: Uuid) -> PortError {
    PortError::Invalid(
        Reason::new(code)
            .with("field", "parts")
            .with("id", party.to_string()),
    )
}

impl<R: Records, V: VideoRooms, S: Settings> Occurrences<R, V, S> {
    /// Saves `wanted` (part, its pupils) on `group`, computed from its `version`. A part not named keeps its pupils.
    pub async fn save_assignment(
        &self,
        ctx: &RequestCtx,
        group: RecordId,
        version: i64,
        wanted: BTreeMap<Uuid, BTreeSet<Uuid>>,
    ) -> PortResult<()> {
        let g = self.group(ctx, group).await?;
        if let Some(id) = wanted.keys().find(|id| !g.is_part(**id)) {
            return Err(invalid("assignment.unknown_part", *id));
        }
        let mut writes = vec![self.claim(&g, version)?];
        // Who is in each part once saved: as asked, or as now for a part not named.
        let mut then: BTreeMap<Uuid, BTreeSet<Uuid>> = BTreeMap::new();
        for part in &g.parts {
            let id = read::uuid(part, "id")?;
            let mut who = wanted.get(&id).unwrap_or(&g.rosters[&id]).clone();
            who.extend(planned_for(part)?);
            then.insert(id, who);
        }
        for (id, who) in then.iter().filter(|(id, _)| wanted.contains_key(id)) {
            for pupil in who {
                if !g.pupils.contains(pupil) {
                    return Err(invalid("assignment.not_in_group", *pupil));
                }
                if then.iter().any(|(x, w)| x != id && w.contains(pupil)) {
                    return Err(invalid("assignment.twice", *pupil));
                }
            }
        }
        let (mut on, mut freed) = (vec![], BTreeSet::new());
        for part in &g.parts {
            let id = read::uuid(part, "id")?;
            let planned = planned_for(part)?;
            let now = &g.rosters[&id];
            let off: Vec<Uuid> = now.difference(&then[&id]).copied().collect();
            // The pupil it was planned for needs no row: the part names them itself.
            let new = |p: &&Uuid| planned != Some(**p) && !now.contains(*p);
            let new: Vec<Uuid> = then[&id].iter().filter(new).copied().collect();
            self.check_change(ctx, part, &new, &off).await?;
            if !new.is_empty() {
                self.check_seats(ctx, &g.parts, part, &then).await?;
            }
            for pupil in off {
                let row = &g.rows[&(id, pupil)];
                writes.push(bound_command(row, &self.roster()?.off, Record::new())?);
                freed.insert(pupil);
            }
            on.extend(new.into_iter().map(|p| (part, p)));
        }
        // Someone taken out of their part and put in no other stays with the group.
        let mut own = g.rosters[&group.0].clone();
        own.extend(planned_for(&g.session)?);
        let kept = |p: &Uuid| !own.contains(p) && !then.values().any(|w| w.contains(p));
        let kept: Vec<Uuid> = freed.into_iter().filter(kept).collect();
        if !kept.is_empty() {
            self.check_change(ctx, &g.session, &kept, &[]).await?;
            own.extend(&kept);
            let then = BTreeMap::from([(group.0, own)]);
            self.check_seats(ctx, std::slice::from_ref(&g.session), &g.session, &then)
                .await?;
        }
        on.extend(kept.into_iter().map(|p| (&g.session, p)));
        // Saved, the group is read again for the answer: one it would make too large is refused before, not after.
        let mut added = 0;
        for (session, pupil) in &on {
            added += usize::from(!g.rows.contains_key(&(read::uuid(session, "id")?, *pupil)));
        }
        if g.rows.len() + added > g.most {
            return Err(refused("assignment.too_large"));
        }
        for (session, pupil) in on {
            writes.push(self.place(&g, session, pupil)?);
        }
        match self.run {
            Run::Commit => self.records.batch(ctx, writes).await?,
            Run::Preview => self.records.dry_run(ctx, writes).await?,
        };
        Ok(())
    }

    /// Whether the caller may put `new` on session `o` and take `off` from it: it is still open, and someone who
    /// delivers it themselves is held to what their agency lets its provider do. `new` are people of its mode, where asked.
    async fn check_change(
        &self,
        ctx: &RequestCtx,
        o: &Record,
        new: &[Uuid],
        off: &[Uuid],
    ) -> PortResult<()> {
        let roles = seats::seated_roles(&self.blueprint);
        let role = roles.first().map_or("", String::as_str);
        for (people, right) in [(new, PROVIDER_ADDS), (off, PROVIDER_REMOVES)] {
            if !people.is_empty() {
                self.check_right(ctx, o, role, right).await?;
                self.check_open(ctx, o).await?;
            }
        }
        let (kind, mode) = (read::text(o, "kind")?, read::text(o, "delivery_mode")?);
        let new: Vec<_> = new.iter().map(|p| ("party_id", *p)).collect();
        self.in_mode(ctx, (&kind, &mode), &new).await
    }

    /// The write that puts `pupil` on `session`: a new participation, or the one taken off put back.
    fn place(&self, g: &Group, session: &Record, pupil: Uuid) -> PortResult<Write> {
        let id = read::uuid(session, "id")?;
        let roles = seats::seated_roles(&self.blueprint);
        let role = roles
            .first()
            .ok_or_else(|| PortError::Internal("no role takes a seat".into()))?;
        Ok(match g.rows.get(&(id, pupil)) {
            // They are on it in another role, an observer's for one.
            Some(row) if !removed(row)? => {
                let taken = Reason::new("record.duplicate").with("field", "party_id");
                return Err(PortError::Refused(taken.with("id", pupil.to_string())));
            }
            Some(row) => {
                let fields = Record::from([("role".to_string(), Value::Text(role.clone()))]);
                bound_command(row, &self.roster()?.back, fields)?
            }
            None => participation(
                id,
                read::uuid(session, "site_id")?,
                read::uuid(session, "provider_id")?,
                pupil,
                role,
            ),
        })
    }

    /// Refuses the room of `session` when it is too small for the people it and the others of `sessions` in it would
    /// hold (`occurrence.room_seats_policy`).
    async fn check_seats(
        &self,
        ctx: &RequestCtx,
        sessions: &[Record],
        session: &Record,
        then: &BTreeMap<Uuid, BTreeSet<Uuid>>,
    ) -> PortResult<()> {
        let room = read::opt_uuid(session, "classroom_id")?;
        let mut people = 0;
        for s in sessions {
            if read::opt_uuid(s, "classroom_id")? != room {
                continue;
            }
            let mut who = then[&read::uuid(s, "id")?].clone();
            // A meeting may be for nobody in particular.
            who.extend(read::opt_uuid(s, "beneficiary_id")?);
            // the places a session keeps for people not named yet
            let named = i64::try_from(who.len()).unwrap_or(i64::MAX);
            people += named.max(seats::places(s).unwrap_or(0));
        }
        let at = (read::uuid(session, "site_id")?, room);
        seats::check(&self.records, &self.settings, ctx, at, people).await
    }
}

impl Group {
    fn is_part(&self, id: Uuid) -> bool {
        self.parts
            .iter()
            .any(|p| p.get("id") == Some(&Value::Uuid(id)))
    }
}
