//! Inviting people to a collective meeting (k-collective-join): everyone it is meant for who has no place yet
//! ([`Booking::invited`]), each once a meeting, and once for a whole series whichever of its meetings staff invite from;
//! a series that was split is one series still. An invitation is a record its sender may create at the school of the
//! meeting; creating it sends the message (the pack's automations). Inviting again reaches only the people who were not
//! invited: someone who joined the agency since, or whom the meeting is now meant for.
use std::collections::BTreeSet;

use kernel_api::{
    ConfigKey, ListQuery, Op, PortError, PortResult, Record, RecordId, Records, RequestCtx,
    Settings, Uuid, Value, Write, read,
};

use crate::ENTITY;
use crate::booking::{Booking, READ_MAX, ROUNDS};
use crate::{series, texts};

/// The table of the invitations.
const INVITATIONS: &str = "meeting_invitations";
/// The meeting types people are invited to.
const TYPES: ConfigKey = ConfigKey("booking.invite_types");

/// The invitation of `who` to `meeting`; `first`: the series it belongs to, by its first part.
fn invitation(ctx: &RequestCtx, meeting: &Record, first: Option<Uuid>, who: Uuid) -> Write {
    let of = |f: &str| meeting.get(f).cloned().unwrap_or(Value::Null);
    Write::Create {
        entity: INVITATIONS.into(),
        fields: Record::from([
            ("occurrence_id".to_string(), of("id")),
            (
                "series_id".to_string(),
                first.map_or(Value::Null, Value::Uuid),
            ),
            ("site_id".to_string(), of("site_id")),
            ("party_id".to_string(), Value::Uuid(who)),
            ("invited_by".to_string(), Value::Uuid(ctx.actor.0)),
            ("title".to_string(), of("title")),
            ("starts_at".to_string(), of("starts_at")),
        ]),
    }
}

impl<R: Records, S: Settings> Booking<R, S> {
    /// Refuses whoever may not invite to `meeting`: a role at another school gives nothing here. Asked of the kernel with
    /// an invitation of nobody, rolled back.
    pub(crate) async fn may_invite(&self, ctx: &RequestCtx, meeting: &Record) -> PortResult<()> {
        let nobody = invitation(ctx, meeting, None, Uuid::now_v7());
        self.records.dry_run(ctx, vec![nobody]).await.map(|_| ())
    }

    /// The parts of the series of `meeting`, the first one first: each split gives the later dates a series of their own.
    pub(crate) async fn lineage(&self, meeting: &Record) -> PortResult<Vec<Uuid>> {
        let Some(mut first) = read::opt_uuid(meeting, "series_id")? else {
            return Ok(vec![]);
        };
        let mut up = BTreeSet::from([first]);
        loop {
            let s = self
                .records
                .get(&self.reader, series::ENTITY, RecordId(first))
                .await?;
            match read::opt_uuid(&s, "split_from")? {
                Some(before) if up.insert(before) => first = before,
                _ => break,
            }
        }
        let (mut all, mut at) = (vec![first], 0);
        while let Some(part) = all.get(at).copied() {
            for s in self.of(series::ENTITY, "split_from", part).await? {
                let id = read::uuid(&s, "id")?;
                if !all.contains(&id) {
                    all.push(id);
                }
            }
            at += 1;
        }
        Ok(all)
    }

    /// Who was invited to `meeting`, or to the series that starts with `first`.
    pub(crate) async fn already_invited(
        &self,
        meeting: &Record,
        first: Option<Uuid>,
    ) -> PortResult<BTreeSet<Uuid>> {
        let cap = kernel_api::settings::int(&self.settings, &self.reader, READ_MAX).await?;
        let page = u32::try_from(cap).unwrap_or(u32::MAX).max(1);
        let mut all = BTreeSet::new();
        for (field, of) in [
            ("occurrence_id", Some(read::uuid(meeting, "id")?)),
            ("series_id", first),
        ] {
            let Some(of) = of else { continue };
            let mut q = ListQuery::default()
                .filter(field, Op::Eq, Value::Uuid(of))
                .limit(page);
            loop {
                let rows = self
                    .records
                    .list(&self.reader, INVITATIONS, q.clone())
                    .await?;
                for r in &rows {
                    all.insert(read::uuid(r, "party_id")?);
                }
                if rows.len() < page as usize {
                    break;
                }
                q.offset = Some(q.offset.unwrap_or(0) + page);
            }
        }
        Ok(all)
    }

    /// Invites everyone still to be invited to `meeting` whom the caller sees: how many, and whether there are more
    /// (`booking.invited_max`: inviting again goes on with them). All of them or none; whoever is invited meanwhile by
    /// someone else is not invited twice.
    pub async fn invite(&self, ctx: &RequestCtx, meeting: RecordId) -> PortResult<(usize, bool)> {
        let m = self.records.get(ctx, ENTITY, meeting).await?;
        self.may_invite(ctx, &m).await?;
        let kind = read::opt_text(&m, "meeting_type")?.unwrap_or_default();
        if !texts(&self.settings, ctx, TYPES).await?.contains(&kind) {
            return Err(PortError::refused("booking.no_invitations"));
        }
        let mut round = 1;
        loop {
            let (people, more) = self.invited(ctx, meeting).await?;
            if people.is_empty() {
                return Ok((0, more));
            }
            let first = self.lineage(&m).await?.first().copied();
            let one = |who: &Uuid| invitation(ctx, &m, first, *who);
            let writes = people.iter().map(one).collect();
            match self.run.writes(&self.records, ctx, writes).await {
                Err(PortError::Refused(r)) if r.code == "record.duplicate" && round < ROUNDS => {
                    round += 1;
                }
                done => return done.map(|_| (people.len(), more)),
            }
        }
    }
}
