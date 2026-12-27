//! A pair made by hand follows the compatibility rules (ADR 022, k-match-compatibility, #172 choice b): the
//! matching module judges every create of a matcher's outcome (the engagement) and every change of one of its
//! parties, on every write path, through the kernel's write check. The rules are the ones a proposal follows, read
//! in the write's own transaction: the same principal, the same settings, the same refusal
//! (`matching.incompatible`, which names nobody). The kernel runs it after its own refusals: a party the writer
//! does not see is refused there first, so the rules never answer for one. A pair already stored is not judged
//! again until a party changes.
use std::sync::Arc;

use kernel_api::write_check::{CheckFuture, WriteCheck, WriteReads, Written};
use kernel_api::{
    Clock, ConfigKey, ListQuery, PortError, PortResult, Record, RecordId, Records, RequestCtx,
    Settings, Uuid, Value, Write, targets,
};
use manifest::{Manifest, MatcherDecl};

use crate::{MODULE, Matching, compat::INCOMPATIBLE};

/// The matching module's write check on its matchers' outcomes.
pub struct OutcomeCheck {
    clock: Arc<dyn Clock>,
    man: &'static Manifest,
}

impl OutcomeCheck {
    pub fn new(clock: Arc<dyn Clock>, man: &'static Manifest) -> Self {
        Self { clock, man }
    }
}

impl WriteCheck for OutcomeCheck {
    fn module(&self) -> &str {
        MODULE
    }

    fn check<'a>(
        &'a self,
        ctx: &'a RequestCtx,
        write: Written<'a>,
        reads: &'a dyn WriteReads,
    ) -> CheckFuture<'a, PortResult<()>> {
        Box::pin(async move {
            let on = InWrite(reads);
            let matching = Matching::new(on, on, self.clock.clone(), self.man);
            for m in self.man.matching.matchers.iter().filter(|m| {
                self.man
                    .blueprint(&m.outcome.entity)
                    .is_some_and(|b| b.table == write.entity)
            }) {
                if let Some((fixed, party)) = pair(m, &write)? {
                    let fixed: Vec<(&str, Vec<Uuid>)> =
                        fixed.iter().map(|(s, p)| (*s, vec![*p])).collect();
                    if matching
                        .compatible(ctx, m, &fixed, vec![party])
                        .await?
                        .is_empty()
                    {
                        return Err(PortError::refused(INCOMPATIBLE));
                    }
                }
            }
            Ok(())
        })
    }
}

/// Each other side's name and party, and the searched side's party.
type Pair<'m> = (Vec<(&'m str, Uuid)>, Uuid);

/// The pair an outcome write makes, when it is to be judged: on a create, or when a party changed, and only once
/// every side has its party. The searched side's party (the one a proposal names) and each other side's.
fn pair<'m>(m: &'m MatcherDecl, write: &Written<'_>) -> PortResult<Option<Pair<'m>>> {
    let (Some(_), Some(h)) = (&m.compatibility, &m.holds) else {
        return Ok(None);
    };
    let changed = |f: &str| write.before.is_none_or(|b| b.get(f) != write.after.get(f));
    if !h.sides.iter().any(|s| changed(&s.outcome)) {
        return Ok(None);
    }
    let mut fixed = vec![];
    let mut searched = None;
    for s in &h.sides {
        let Some(Value::Uuid(p)) = write.after.get(&s.outcome) else {
            return Ok(None);
        };
        if s.proposal == m.proposal.party {
            searched = Some(*p);
        } else {
            fixed.push((s.name.as_str(), *p));
        }
    }
    let party = searched.ok_or_else(|| crate::internal("no side is the searched one"))?;
    Ok(Some((fixed, party)))
}

/// The write's reads as the module's ports: lists, gets and settings in the write's transaction; nothing is
/// written through them.
#[derive(Clone, Copy)]
struct InWrite<'a>(&'a dyn WriteReads);

fn no_write<T>() -> PortResult<T> {
    Err(crate::internal("a write check does not write"))
}

impl Records for InWrite<'_> {
    async fn list(&self, ctx: &RequestCtx, entity: &str, q: ListQuery) -> PortResult<Vec<Record>> {
        self.0.list(ctx, entity, q).await
    }
    async fn get(&self, ctx: &RequestCtx, entity: &str, id: RecordId) -> PortResult<Record> {
        self.0.get(ctx, entity, id).await
    }
    async fn create(&self, _: &RequestCtx, _: &str, _: Record) -> PortResult<Record> {
        no_write()
    }
    async fn update(&self, _: &RequestCtx, _: &str, _: RecordId, _: Record) -> PortResult<Record> {
        no_write()
    }
    async fn command(
        &self,
        _: &RequestCtx,
        _: &str,
        _: RecordId,
        _: &str,
        _: Record,
        _: Record,
    ) -> PortResult<Record> {
        no_write()
    }
    async fn batch(&self, _: &RequestCtx, _: Vec<Write>) -> PortResult<Vec<Record>> {
        no_write()
    }
    async fn dry_run(&self, _: &RequestCtx, _: Vec<Write>) -> PortResult<Vec<Record>> {
        no_write()
    }
}

impl Settings for InWrite<'_> {
    /// The tenant's value: the rules' settings take no caller targets.
    async fn setting_for(
        &self,
        ctx: &RequestCtx,
        key: ConfigKey,
        _: &targets::Targets,
    ) -> PortResult<serde_json::Value> {
        self.0.setting(ctx, key.0).await
    }
    async fn setting_at(
        &self,
        ctx: &RequestCtx,
        key: ConfigKey,
        _: Uuid,
    ) -> PortResult<serde_json::Value> {
        self.0.setting(ctx, key.0).await
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rec(provider: Option<Uuid>, beneficiary: Uuid, title: &str) -> Record {
        let mut r = Record::new();
        if let Some(p) = provider {
            r.insert("provider_id".into(), Value::Uuid(p));
        }
        r.insert("beneficiary_id".into(), Value::Uuid(beneficiary));
        r.insert("title".into(), Value::Text(title.into()));
        r
    }

    /// The tutoring pairing matcher: a create is judged, a change only when a party changes, never before every
    /// side has its party; the searched side is the one a proposal names (the provider).
    #[test]
    fn an_outcome_write_is_judged_on_create_and_on_a_change_of_party() {
        let m = manifest::tutoring().matcher("pairing").expect("pairing");
        let (p, q, b) = (Uuid::new_v4(), Uuid::new_v4(), Uuid::new_v4());
        let judged = |before: Option<&Record>, after: &Record| {
            let w = Written {
                entity: "engagements",
                before,
                after,
            };
            pair(m, &w).unwrap()
        };
        let made = rec(Some(p), b, "Maths");
        assert_eq!(
            judged(None, &made),
            Some((vec![("beneficiary", b)], p)),
            "a create"
        );
        assert_eq!(
            judged(Some(&made), &rec(Some(p), b, "Physics")),
            None,
            "a change of another field"
        );
        assert_eq!(
            judged(Some(&made), &rec(Some(q), b, "Maths")),
            Some((vec![("beneficiary", b)], q)),
            "a change of provider"
        );
        assert_eq!(
            judged(None, &rec(None, b, "Maths")),
            None,
            "a side with no party"
        );
    }
}
