//! `GET /v1/me/activity`: what the signed-in person did, newest first (k-person-history): the records the blueprints
//! declare (`feed:`), of the kinds their agency shows (`activity_feed.kinds`). Each kind is one list read as the
//! caller, so an entry is there only while they may see its record. Nothing is stored for the feed.
use std::cmp::Reverse;
use std::collections::{BTreeMap, BTreeSet};

use axum::extract::{Query, State};
use axum::http::HeaderMap;
use axum::routing::get;
use axum::{Json, Router};
use chrono::SecondsFormat;
use kernel::filter::{Filter, Term, TermOp};
use kernel::{Browse, record_json};
use kernel_api::{
    ConfigKey, DateTime, Dir, PortError, PortResult, Reason, Record, RequestCtx, Settings, Utc,
    Uuid, Value, settings,
};
use manifest::{AboutDecl, Blueprint, FeedDecl};
use serde_json::{Value as J, json};

use crate::{Problem, Shared, ctx};

const KINDS: ConfigKey = ConfigKey("activity_feed.kinds");
const ENTRIES: ConfigKey = ConfigKey("activity_feed.entries");
const ENTRIES_MAX: ConfigKey = ConfigKey("activity_feed.entries_max");

pub fn routes() -> Router<Shared> {
    Router::new().route("/v1/me/activity", get(feed))
}

fn invalid(r: Reason) -> Problem {
    Problem(PortError::Invalid(r))
}

/// How many entries are asked for: `?limit=`, from 1 to the largest allowed; else the agency's number.
fn asked(q: &BTreeMap<String, String>, usual: i64, max: i64) -> Result<u32, Problem> {
    if let Some(k) = q.keys().find(|k| *k != "limit") {
        return Err(invalid(
            Reason::new("field.unknown").with("field", k.as_str()),
        ));
    }
    let n = match q.get("limit") {
        None => usual.min(max),
        Some(v) => (v.parse().ok())
            .ok_or_else(|| invalid(Reason::new("field.wrong_type").with("field", "limit")))?,
    };
    if n < 1 {
        return Err(invalid(
            Reason::new("field.too_small")
                .with("field", "limit")
                .with("min", 1),
        ));
    }
    if n > max {
        return Err(invalid(
            Reason::new("field.too_large")
                .with("field", "limit")
                .with("max", max),
        ));
    }
    u32::try_from(n).map_err(|_| invalid(Reason::new("field.wrong_type").with("field", "limit")))
}

fn term(field: &str, op: TermOp) -> Filter {
    Filter::Term(Term {
        field: field.to_string(),
        op,
    })
}

/// The caller's newest `limit` records of one declaration, with the fields it shows.
fn newest(b: &Blueprint, d: &FeedDecl, me: Uuid, limit: u32) -> Browse {
    let mut all = vec![];
    // Newest first, an empty date would come before every other.
    if b.field(&d.at).is_some_and(|f| f.nullable) {
        all.push(term(&d.at, TermOp::IsNotEmpty));
    }
    for (field, any) in &d.when {
        let any = any.iter().map(|v| json!(v)).collect();
        all.push(term(field, TermOp::In(any)));
    }
    let mut own_by = None;
    match d.person.split_once('.') {
        None => own_by = Some(d.person.clone()),
        Some((set, field)) => {
            let mine = term(field, TermOp::Eq(json!(me)));
            all.push(term(set, TermOp::Exists(Box::new(mine))));
        }
    }
    let reads = (d.when.keys().chain([&d.at]).chain(&d.shows)).chain(d.about.iter().map(|a| &a.by));
    Browse {
        filter: Some(Filter::All(all)),
        sort: Some((d.at.clone(), Dir::Desc)),
        limit: Some(limit),
        own_by,
        only: Some(reads.cloned().collect()),
        ..Browse::default()
    }
}

/// What was read; nothing where the module is off for the agency.
fn unless_off(read: PortResult<Vec<Record>>) -> Result<Vec<Record>, Problem> {
    match read {
        Err(PortError::Refused(r)) if r.code == "route.not_found" => Ok(vec![]),
        read => Ok(read?),
    }
}

fn uuid(r: &Record, field: &str) -> Option<Uuid> {
    match r.get(field) {
        Some(Value::Uuid(id)) => Some(*id),
        _ => None,
    }
}

fn shown(r: &Record, fields: &[String]) -> J {
    let of = |f: &String| r.get(f).map(|v| (f.clone(), v.clone()));
    record_json(&fields.iter().filter_map(of).collect())
}

/// One entry of the feed.
struct Entry<'m> {
    at: DateTime<Utc>,
    id: Uuid,
    of: &'m Blueprint,
    says: &'m FeedDecl,
    row: Record,
}

async fn feed(
    State(s): State<Shared>,
    h: HeaderMap,
    signed: Option<axum::Extension<crate::auth::SignedIn>>,
    Query(q): Query<BTreeMap<String, String>>,
) -> Result<Json<J>, Problem> {
    let c = ctx(&s, &h, signed.as_deref()).await?;
    // Their own, for themself: acting for someone opens nobody's feed.
    if c.subject != c.actor {
        return Err(Problem(PortError::Forbidden));
    }
    let k = s.kernel.as_ref();
    let limit = asked(
        &q,
        settings::int(k, &c, ENTRIES).await?,
        settings::int(k, &c, ENTRIES_MAX).await?,
    )?;
    let kinds = k.setting(&c, KINDS).await?;
    let on = |kind: &str| (kinds.as_array()).is_some_and(|a| a.iter().any(|x| x == kind));
    // Newest first, then by kind and id, as each list breaks its own ties: a shorter feed is the start of a longer one.
    let mut found: BTreeMap<(Reverse<DateTime<Utc>>, &str, Uuid), Entry> = BTreeMap::new();
    for b in &s.manifest.blueprints {
        for d in b.feed.iter().filter(|d| on(&d.kind)) {
            let page = k.browse(&c, &b.table, newest(b, d, c.actor.0, limit)).await;
            for row in unless_off(page.map(|p| p.rows))? {
                let (Some(id), Some(Value::Time(at))) = (uuid(&row, "id"), row.get(&d.at).cloned())
                else {
                    let what = format!("activity feed: {} without id or {}", b.entity, d.at);
                    return Err(Problem(PortError::Internal(what)));
                };
                let entry = Entry {
                    at,
                    id,
                    of: b,
                    says: d,
                    row,
                };
                found.insert((Reverse(at), &d.kind, id), entry);
            }
        }
    }
    let found: Vec<Entry> = found.into_values().take(limit as usize).collect();
    let about = abouts(&s, &c, &found).await?;
    let item = |e: &Entry| {
        let at = e.at.to_rfc3339_opts(SecondsFormat::Secs, true);
        let mut j = json!({
            "kind": e.says.kind, "entity": e.of.entity, "id": e.id, "at": at, "fields": shown(&e.row, &e.says.shows),
        });
        if let Some(a) = &e.says.about {
            let of = uuid(&e.row, &a.by).and_then(|id| about.get(&(e.says.kind.as_str(), id)));
            j["about"] = of.cloned().unwrap_or_default();
        }
        j
    };
    let items: Vec<J> = found.iter().map(item).collect();
    Ok(Json(json!({ "items": items })))
}

/// The records the entries are about, by kind and id: one read per kind, of those the caller sees.
async fn abouts<'m>(
    s: &'m Shared,
    c: &RequestCtx,
    entries: &[Entry<'m>],
) -> Result<BTreeMap<(&'m str, Uuid), J>, Problem> {
    let mut asked: BTreeMap<&str, (&Blueprint, &AboutDecl, BTreeSet<Uuid>)> = BTreeMap::new();
    for e in entries {
        let Some(a) = &e.says.about else { continue };
        let to = (e.of.field(&a.by).and_then(|f| f.single_ref()))
            .and_then(|entity| s.manifest.blueprint(entity));
        let (Some(to), Some(id)) = (to, uuid(&e.row, &a.by)) else {
            continue;
        };
        let ids = asked
            .entry(&e.says.kind)
            .or_insert((to, a, BTreeSet::new()));
        ids.2.insert(id);
    }
    let mut out = BTreeMap::new();
    for (kind, (to, a, ids)) in asked {
        let ids: Vec<Uuid> = ids.into_iter().collect();
        for r in unless_off(s.kernel.records_by_ids(c, &to.table, &ids).await)? {
            if let Some(id) = uuid(&r, "id") {
                let j = json!({ "entity": to.entity, "id": id, "fields": shown(&r, &a.shows) });
                out.insert((kind, id), j);
            }
        }
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The platform's largest number holds for the agency's own too.
    #[test]
    fn an_agencys_number_stays_under_the_platforms() {
        let n = asked(&BTreeMap::new(), 50, 20);
        assert_eq!(n.ok(), Some(20), "OVER THE LARGEST");
    }
}
