//! What parties already hold (a matcher's `holds:`): the matching status of each party on one side, its live
//! outcomes against its places. Reads only, every one the caller's own list: the kernel adds the tenant, the
//! caller's view residual and the compiled constraints to the SQL, so a hold the caller may not see is not counted.
//! On a ledger side what is left is never more than the ledger's `remaining`, so the status agrees with what an
//! accept allows even when the caller cannot see every pair. The slot check lists the agreed proposals of a party
//! whose slot overlaps the one asked, kept while their outcome is live. One count is not the caller's: the check
//! before an accept that a party is not already matched counts every pair of the tenant (`check_not_held`).
use kernel_api::{
    Cause, Dir, ListFilter, ListQuery, PortError, PortResult, Reason, Record, RequestCtx, Settings,
    Uuid, Value, read,
};
use manifest::{HoldsDecl, MatcherDecl, Places, SideDecl};
use serde_json::Value as J;

use crate::{CANDIDATES_MAX, ID, Matching, render_all, table};
use kernel_api::Records;

/// An accept for a party that already holds every place of a side with fixed places.
const ALREADY_HELD: &str = "matching.already_held";
/// A counterparts search `of` a party, on a matcher whose searched side has not exactly one other side to pair with.
const ONE_OTHER_SIDE: &str = "matching.of_needs_one_other_side";

/// A party's matching status on one side.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Status {
    pub party: Uuid,
    /// Live outcomes the caller sees.
    pub held: i64,
    /// What the party can hold (fixed, or its ledger field; no visible ledger row is 0).
    pub places: i64,
    /// `places - held`, never below 0, and on a ledger side never more than the ledger's `remaining`.
    pub left: i64,
    /// `unassigned` (nothing held, every place left), `assigned` (nothing left), else `partial`.
    pub status: &'static str,
    /// `none_left`, `one_left` or `more_left`.
    pub level: &'static str,
}

/// One slot already taken: the agreed proposal whose slot overlaps the one asked, and its live outcome.
#[derive(Debug, Clone, PartialEq)]
pub struct Taken {
    pub proposal: Record,
    pub outcome: Record,
}

/// A party of a side that fits a slot: its first fitting window and its status on that side.
#[derive(Debug, Clone, PartialEq)]
pub struct Fit {
    pub window: Record,
    pub status: Status,
}

/// The parties of a side that fit a slot, split: `unmatched` still have a place left, `matched` hold them all.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Counterparts {
    pub unmatched: Vec<Fit>,
    pub matched: Vec<Fit>,
    pub truncated: bool,
}

fn unknown_side(side: &str) -> PortError {
    PortError::Invalid(Reason::new("matching.unknown_side").with("side", side))
}

fn holds_of(m: &MatcherDecl) -> PortResult<&HoldsDecl> {
    m.holds
        .as_ref()
        .ok_or_else(|| PortError::refused("matching.no_holds"))
}

fn side_of<'a>(h: &'a HoldsDecl, side: &str) -> PortResult<&'a SideDecl> {
    h.sides
        .iter()
        .find(|s| s.name == side)
        .ok_or_else(|| unknown_side(side))
}

/// Status and level from what is held, what can be, and (on a ledger side) what the ledger has left: `left` is
/// `places - held` capped by `room`, `assigned` when nothing is left, `unassigned` when nothing is held and every
/// place is left, else `partial`.
pub fn grade(held: i64, places: i64, room: Option<i64>) -> (i64, &'static str, &'static str) {
    let mut left = (places - held).max(0);
    if let Some(r) = room {
        left = left.min(r.max(0));
    }
    let status = if left == 0 && (held > 0 || places > 0) {
        "assigned"
    } else if held == 0 && left == places {
        "unassigned"
    } else {
        "partial"
    };
    let level = match left {
        0 => "none_left",
        1 => "one_left",
        _ => "more_left",
    };
    (left, status, level)
}

impl<R: Records, S: Settings> Matching<R, S> {
    /// The live outcomes the caller sees whose `field` names one of `parties` (at most the candidate cap; the bool
    /// says the cap was reached, so a count may be short).
    async fn live(
        &self,
        ctx: &RequestCtx,
        m: &MatcherDecl,
        h: &HoldsDecl,
        mut terms: Vec<ListFilter>,
        cap: u32,
    ) -> PortResult<(Vec<Record>, bool)> {
        let ot = table(self.man, &m.outcome.entity)?;
        terms.extend(render_all(m, &h.live, ot, &Default::default())?);
        let rows = self
            .records
            .list(
                ctx,
                &ot.table,
                ListQuery::default()
                    .typed(ListFilter::All(terms))
                    .order(ID, Dir::Asc)
                    .limit(cap),
            )
            .await?;
        let full = rows.len() >= cap as usize;
        Ok((rows, full))
    }

    async fn cap(&self, ctx: &RequestCtx) -> PortResult<u32> {
        let cap = self.limit(ctx, CANDIDATES_MAX).await?;
        u32::try_from(cap).map_err(|_| crate::internal("candidate cap out of range"))
    }

    /// The matching status of `parties` on `side` (at most the candidate cap of them, refused beyond it), in the
    /// order given. `truncated`: a list reached the cap, so a count may be short.
    pub async fn status(
        &self,
        ctx: &RequestCtx,
        matcher: &str,
        side: &str,
        parties: &[Uuid],
    ) -> PortResult<(Vec<Status>, bool)> {
        let m = self.matcher(matcher)?;
        let h = holds_of(m)?;
        let s = side_of(h, side)?;
        let cap = self.cap(ctx).await?;
        if parties.is_empty() || parties.len() > cap as usize {
            return Err(PortError::Invalid(
                Reason::new("matching.parties_count")
                    .with("min", 1)
                    .with("max", i64::from(cap)),
            ));
        }
        let ids: Vec<Value> = parties.iter().map(|p| Value::Uuid(*p)).collect();
        let (rows, mut truncated) = self
            .live(
                ctx,
                m,
                h,
                vec![ListFilter::In(s.outcome.clone(), ids.clone())],
                cap,
            )
            .await?;
        let ledgers = match &s.places {
            Places::Fixed(_) => vec![],
            Places::Ledger(_) => {
                let lt = table(self.man, &m.capacity.entity)?;
                let mut terms = render_all(m, &m.capacity.constraints, lt, &Default::default())?;
                terms.push(ListFilter::In(m.capacity.party.clone(), ids));
                let l = self
                    .records
                    .list(
                        ctx,
                        &lt.table,
                        ListQuery::default()
                            .typed(ListFilter::All(terms))
                            .order(ID, Dir::Asc)
                            .limit(cap),
                    )
                    .await?;
                truncated = truncated || l.len() >= cap as usize;
                l
            }
        };
        let mut out = vec![];
        for p in parties {
            let held = rows
                .iter()
                .filter(|r| read::uuid(r, &s.outcome).ok() == Some(*p))
                .count() as i64;
            let ledger = ledgers
                .iter()
                .find(|l| read::uuid(l, &m.capacity.party).ok() == Some(*p));
            let (places, room) = match &s.places {
                Places::Fixed(n) => (*n, None),
                Places::Ledger(f) => match ledger {
                    Some(l) => (read::int(l, f)?, Some(read::int(l, &m.capacity.remaining)?)),
                    None => (0, Some(0)),
                },
            };
            let (left, status, level) = grade(held, places, room);
            out.push(Status {
                party: *p,
                held,
                places,
                left,
                status,
                level,
            });
        }
        Ok((out, truncated))
    }

    /// The slots `party` already holds on `side` that overlap the slot in `body` (the matcher's `holds.slot`
    /// request): its proposals the slot constraints select, kept when their linked outcome is live.
    pub async fn slot_check(
        &self,
        ctx: &RequestCtx,
        matcher: &str,
        side: &str,
        party: Uuid,
        body: &J,
    ) -> PortResult<(Vec<Taken>, bool)> {
        let m = self.matcher(matcher)?;
        let h = holds_of(m)?;
        let s = side_of(h, side)?;
        let slot = h
            .slot
            .as_ref()
            .ok_or_else(|| PortError::refused("matching.no_holds"))?;
        let req = crate::request::check(&m.slot_request(), body)?;
        let cap = self.cap(ctx).await?;
        let pt = table(self.man, &m.proposal.entity)?;
        let mut terms = render_all(m, &slot.constraints, pt, &req)?;
        terms.push(ListFilter::Eq(s.proposal.clone(), Value::Uuid(party)));
        let proposals = self
            .records
            .list(
                ctx,
                &pt.table,
                ListQuery::default()
                    .typed(ListFilter::All(terms))
                    .order(ID, Dir::Asc)
                    .limit(cap),
            )
            .await?;
        let mut truncated = proposals.len() >= cap as usize;
        let links: Vec<Value> = proposals
            .iter()
            .filter_map(|p| read::uuid(p, &m.proposal.link).ok())
            .map(Value::Uuid)
            .collect();
        if links.is_empty() {
            return Ok((vec![], truncated));
        }
        let (outcomes, full) = self
            .live(ctx, m, h, vec![ListFilter::In(ID.into(), links)], cap)
            .await?;
        truncated = truncated || full;
        let mut out = vec![];
        for p in proposals {
            let Ok(link) = read::uuid(&p, &m.proposal.link) else {
                continue;
            };
            if let Some(o) = outcomes
                .iter()
                .find(|o| read::uuid(o, ID).ok() == Some(link))
            {
                out.push(Taken {
                    outcome: o.clone(),
                    proposal: p,
                });
            }
        }
        Ok((out, truncated))
    }

    /// The parties of `side` that fit the slot in `body` (the side's `find.request`): their windows that fit, kept
    /// when the party is in the side's pool, each with its status on that side, split into unmatched (a place left)
    /// and matched. Every list is the caller's own; at most the candidate cap of windows, reported as `truncated`.
    /// With `of`, a party of the other side (the provider whose slot it is), only the parties that pair with it
    /// under the compatibility rules are kept: the same rules, read as the same principal, as a proposal's.
    pub async fn counterparts(
        &self,
        ctx: &RequestCtx,
        matcher: &str,
        side: &str,
        body: &J,
        of: Option<Uuid>,
    ) -> PortResult<Counterparts> {
        let m = self.matcher(matcher)?;
        let h = holds_of(m)?;
        let s = side_of(h, side)?;
        let f = s
            .find
            .as_ref()
            .ok_or_else(|| PortError::refused("matching.no_holds"))?;
        let req = crate::request::check(&m.request_subset(&f.request), body)?;
        let cap = self.cap(ctx).await?;
        let wt = table(self.man, &f.windows.entity)?;
        let windows = self
            .records
            .list(
                ctx,
                &wt.table,
                ListQuery::default()
                    .typed(ListFilter::All(render_all(
                        m,
                        &f.windows.constraints,
                        wt,
                        &req,
                    )?))
                    .order(ID, Dir::Asc)
                    .limit(cap),
            )
            .await?;
        let mut out = Counterparts {
            truncated: windows.len() >= cap as usize,
            ..Default::default()
        };
        let mut parties: Vec<Uuid> = vec![];
        for w in &windows {
            let p = read::uuid(w, &f.windows.party)?;
            if !parties.contains(&p) {
                parties.push(p);
            }
        }
        if parties.is_empty() {
            return Ok(out);
        }
        let pt = table(self.man, &f.pool.entity)?;
        let mut terms = render_all(m, &f.pool.constraints, pt, &Default::default())?;
        terms.push(ListFilter::In(
            f.pool.party.clone(),
            parties.iter().map(|p| Value::Uuid(*p)).collect(),
        ));
        let pool = self
            .records
            .list(
                ctx,
                &pt.table,
                ListQuery::default()
                    .typed(ListFilter::All(terms))
                    .order(ID, Dir::Asc)
                    .limit(cap),
            )
            .await?;
        // A party may have several pool rows (a person's records are not unique per actor): a full page may have
        // left some parties out, so it says so.
        out.truncated |= pool.len() >= cap as usize;
        parties.retain(|p| {
            pool.iter()
                .any(|r| read::uuid(r, &f.pool.party).ok() == Some(*p))
        });
        if let Some(of) = of {
            let mut others = h.sides.iter().filter(|o| o.name != s.name);
            let (Some(other), None) = (others.next(), others.next()) else {
                return Err(PortError::refused(ONE_OTHER_SIDE));
            };
            parties = self
                .compatible_on(ctx, m, &s.name, &[(other.name.as_str(), vec![of])], parties)
                .await?;
        }
        if parties.is_empty() {
            return Ok(out);
        }
        let (statuses, truncated) = self.status(ctx, matcher, side, &parties).await?;
        out.truncated = out.truncated || truncated;
        for st in statuses {
            let Some(window) = windows
                .iter()
                .find(|w| read::uuid(w, &f.windows.party).ok() == Some(st.party))
                .cloned()
            else {
                continue;
            };
            let fit = Fit { window, status: st };
            if fit.status.left > 0 {
                out.unmatched.push(fit);
            } else {
                out.matched.push(fit);
            }
        }
        Ok(out)
    }

    /// Refuses `matching.already_held` when a party an offer names on a side with fixed places already holds
    /// them all (a beneficiary with a live pair). Counted over every live outcome of the tenant, whoever the caller
    /// is: the flow principal reads them (`system-flow-read-engagement`), so a pair the caller cannot see still
    /// refuses. The refusal names only the side: the caller proposed for that party, and learns nothing of the pair
    /// (no id, provider or site). A matcher without `holds:` checks nothing.
    pub(crate) async fn check_not_held(
        &self,
        ctx: &RequestCtx,
        m: &MatcherDecl,
        offers: &[Record],
    ) -> PortResult<()> {
        let Some(h) = &m.holds else { return Ok(()) };
        let flow = RequestCtx::system(ctx.tenant, Cause::Flow);
        for s in h
            .sides
            .iter()
            .filter(|s| matches!(s.places, Places::Fixed(_)))
        {
            let mut parties: Vec<Uuid> = vec![];
            for o in offers {
                let p = read::uuid(o, &s.proposal)?;
                if !parties.contains(&p) {
                    parties.push(p);
                }
            }
            if parties.is_empty() {
                continue;
            }
            let (st, _) = self.status(&flow, &m.id, &s.name, &parties).await?;
            if st.iter().any(|x| x.left == 0) {
                return Err(PortError::Refused(
                    Reason::new(ALREADY_HELD).with("side", s.name.as_str()),
                ));
            }
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::grade;

    #[test]
    fn grades_follow_places() {
        assert_eq!(grade(0, 3, None), (3, "unassigned", "more_left"));
        assert_eq!(grade(1, 3, None), (2, "partial", "more_left"));
        assert_eq!(grade(2, 3, None), (1, "partial", "one_left"));
        assert_eq!(grade(3, 3, None), (0, "assigned", "none_left"));
        // More held than places (places lowered since): assigned, nothing left.
        assert_eq!(grade(4, 3, None), (0, "assigned", "none_left"));
        // A one-place side (a beneficiary): one live outcome is assigned.
        assert_eq!(grade(1, 1, None), (0, "assigned", "none_left"));
        // A ledger side caps what is left by the ledger, pairs the caller cannot see included (rev5 MUST 1).
        assert_eq!(grade(0, 2, Some(1)), (1, "partial", "one_left"));
        assert_eq!(grade(0, 2, Some(0)), (0, "assigned", "none_left"));
        assert_eq!(grade(0, 2, Some(2)), (2, "unassigned", "more_left"));
        // No visible ledger: nothing to take.
        assert_eq!(grade(0, 0, Some(0)), (0, "unassigned", "none_left"));
    }
}
