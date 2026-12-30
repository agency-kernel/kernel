//! Module routes per tenant (gap 4). A route a module provides (its manifest's `provides.routes`), and a generic
//! records route on an entity a module provides, answers `route.not_found` (404) when the module is off for the
//! caller's tenant: the same answer as a route that does not exist (the fallback). The kernel refuses the module's
//! records on its own as well (with the same `route.not_found`), so this layer hides the routes, it is not the only wall.
use axum::extract::{FromRequestParts, MatchedPath, RawPathParams, Request, State};
use axum::middleware::Next;
use axum::response::{IntoResponse, Response};
use std::collections::{BTreeMap, BTreeSet};

use chrono::{DateTime, Utc};
use kernel_api::{PortError, Reason, Uuid};

use crate::{Problem, Shared, ctx};

/// The path parameter that names the entity on the generic records edge (`crates/server/routes.yaml`).
const ENTITY_PARAM: &str = "entity";

fn not_found() -> Problem {
    Problem(PortError::Refused(Reason::new("route.not_found")))
}

/// Unknown routes: the same problem document a hidden module route answers.
pub(crate) async fn fallback() -> Problem {
    not_found()
}

/// Hides the routes of modules that are off for the caller's tenant. Without a valid token the handler answers
/// (401) as it would anyway; a tenant whose module set cannot be read is refused (fail closed).
pub(crate) async fn gate(State(s): State<Shared>, req: Request, next: Next) -> Response {
    let (mut parts, body) = req.into_parts();
    let matched = parts
        .extensions
        .get::<MatchedPath>()
        .map(|p| p.as_str().to_string());
    let by_route = matched
        .as_deref()
        .and_then(|p| s.manifest.module_of_route(parts.method.as_str(), p));
    let by_entity = match RawPathParams::from_request_parts(&mut parts, &()).await {
        Ok(params) => params
            .iter()
            .find(|(k, _)| *k == ENTITY_PARAM)
            .and_then(|(_, e)| s.manifest.module_of_name(e)),
        Err(_) => None,
    };
    if let Some(m) = by_route.or(by_entity)
        && let Ok(c) = ctx(
            &s,
            &parts.headers,
            parts.extensions.get::<crate::auth::SignedIn>(),
        )
        .await
    {
        match s.kernel.enabled_modules(&c).await {
            Ok(on) if on.contains(&m.id) => {}
            Ok(_) => return not_found().into_response(),
            Err(e) => return Problem(e).into_response(),
        }
    }
    next.run(Request::from_parts(parts, body)).await
}

/// `?dry_run=true` on a module write (`preview: true` in `crates/server/routes.yaml`): the module runs the same unit
/// of work with every check and rolls it back, so the answer is the write's own, refusals included (a conflict
/// lists the clashes the caller may see and counts the others), and nothing is written, planned or sent. Parsed
/// like the generic records edge's flag (`true`, `false` or absent; anything else is refused).
pub(crate) fn run_of(
    p: &std::collections::BTreeMap<String, String>,
) -> Result<mod_occurrences::Run, Problem> {
    Ok(mod_occurrences::Run::preview(crate::records::dry_run_of(
        p,
    )?))
}

/// A module answer marked as a preview (`"dry_run": true`) when it was one.
pub(crate) fn previewed(
    run: mod_occurrences::Run,
    mut body: serde_json::Value,
) -> serde_json::Value {
    if run == mod_occurrences::Run::Preview {
        body["dry_run"] = serde_json::Value::Bool(true);
    }
    body
}

/// The row flag a screen drives the series edit with: `can["occurrences.edit"]` lists the scopes ("this",
/// "following", "all") the caller may use from that row (`mod_occurrences::series::edit_scopes`), from the kernel's
/// own row flags on the occurrence and its series. The series is read as the caller sees it: one they may not see
/// gives the same answer as one that does not exist (no scope: the edit reads it for every scope), so a flag never
/// tells a hidden record apart. A page costs one flag read for all its occurrences, one per distinct series, one
/// for all their series' flags, one retro floor per (site, period, zone) and one create check, whatever the row
/// order: every per-row answer is computed from that row's own inputs.
pub(crate) struct EditFlags<'a> {
    s: &'a Shared,
    c: &'a kernel_api::RequestCtx,
    planner: crate::AppPlanner,
    /// May the caller create a series at all (a "this and following" edit splits into a new one).
    split: Option<bool>,
    /// Per series: its edit flag and the retro floor (absent: the caller does not see it).
    series: BTreeMap<Uuid, Option<SeriesFlag>>,
    floors: BTreeMap<(Uuid, Uuid, String), Option<DateTime<Utc>>>,
}

/// A series as one caller sees it for the edit flag: may they edit it, and the retro floor of its occurrences.
type SeriesFlag = (bool, Option<DateTime<Utc>>);

/// Series a page's flags read at once: all of them, in one read (the kernel pages long id lists itself). It exists
/// only as the hook of mutation `flags-series-one-read`, which sets it to 1 (one read per series) to prove the
/// transaction-count test fails; nothing else should change it.
const SERIES_PER_READ: usize = usize::MAX;

/// What a series' retro floor depends on besides the clock: its site (the retro days), its period and its zone.
fn floor_key(se: &mod_occurrences::series::Series) -> (Uuid, Uuid, String) {
    (se.site_id, se.period_id, se.time_zone.clone())
}

/// The key of the series edit's flag on an occurrence row: the contract's name of the route, `<entity>.edit`.
pub(crate) fn edit_flag() -> String {
    format!("{}.edit", mod_occurrences::ENTITY)
}

impl<'a> EditFlags<'a> {
    pub(crate) fn new(s: &'a Shared, c: &'a kernel_api::RequestCtx) -> Result<Self, Problem> {
        Ok(Self {
            s,
            c,
            planner: s.planner()?,
            split: None,
            series: Default::default(),
            floors: Default::default(),
        })
    }

    /// `{"occurrences.edit": [scopes]}` for each visible occurrence and its stored row, in order.
    pub(crate) async fn rows(
        &mut self,
        rows: &[(mod_occurrences::Occurrence, kernel_api::Record)],
    ) -> Result<Vec<serde_json::Value>, Problem> {
        use mod_occurrences::series::{EditRights, edit_scopes};
        let in_series: Vec<&(mod_occurrences::Occurrence, kernel_api::Record)> =
            rows.iter().filter(|(o, _)| o.series_id.is_some()).collect();
        let recs: Vec<kernel_api::Record> = in_series.iter().map(|(_, r)| r.clone()).collect();
        let permits = self
            .s
            .kernel
            .records_permits(self.c, mod_occurrences::ENTITY, &recs)
            .await?;
        // ... or by an act the agency lists their role for (`access.doers`): each writes this field beside its own.
        let listed = (self.s.kernel)
            .records_may_change(self.c, mod_occurrences::ENTITY, &recs, "overridden")
            .await?;
        let occ_edit: BTreeMap<Uuid, bool> = in_series
            .iter()
            .zip(permits.iter().zip(listed))
            .map(|((o, _), (p, l))| (o.id.0, l || p.get("edit").copied().unwrap_or(false)))
            .collect();
        let ids: BTreeSet<Uuid> = in_series.iter().filter_map(|(o, _)| o.series_id).collect();
        self.load_series(&ids).await?;
        let now = self.planner.now(self.c);
        let mut out = Vec::with_capacity(rows.len());
        for (o, _) in rows {
            let scopes = match o
                .series_id
                .and_then(|sid| self.series.get(&sid).copied().flatten())
            {
                None => vec![],
                Some((series, floor)) => {
                    let split = series && self.may_split().await?;
                    let rights = EditRights {
                        occurrence: occ_edit.get(&o.id.0).copied().unwrap_or(false),
                        series,
                        split,
                    };
                    edit_scopes(o, rights, now, floor)
                }
            };
            let mut can = serde_json::Map::new();
            can.insert(
                edit_flag(),
                scopes.iter().map(|x| x.as_str()).collect::<Vec<_>>().into(),
            );
            out.push(serde_json::Value::Object(can));
        }
        Ok(out)
    }

    /// Reads the series of `ids` not read yet, as the caller sees them, in one read (`Kernel::records_by_ids`): a
    /// series the caller may not see is absent, exactly like one that does not exist. Their edit flags in one read,
    /// their periods in one read, the retro days once per site, and the floor once per (site, period, zone).
    async fn load_series(&mut self, ids: &BTreeSet<Uuid>) -> Result<(), Problem> {
        use mod_occurrences::{periods, series};
        let fresh: Vec<Uuid> = ids
            .iter()
            .filter(|id| !self.series.contains_key(*id))
            .copied()
            .collect();
        let mut seen = vec![];
        for ids in fresh.chunks(SERIES_PER_READ) {
            seen.extend(
                self.s
                    .kernel
                    .records_by_ids(self.c, series::ENTITY, ids)
                    .await?,
            );
        }
        let parsed = seen
            .iter()
            .map(series::Series::from_record)
            .collect::<Result<Vec<_>, _>>()?;
        for id in &fresh {
            if !parsed.iter().any(|se| se.id.0 == *id) {
                self.series.insert(*id, None);
            }
        }
        let permits = self
            .s
            .kernel
            .records_permits(self.c, series::ENTITY, &seen)
            .await?;
        // Periods of the series whose floor is not known yet, as the caller sees them (one not seen: no floor, the
        // edit is refused the same way).
        let need: Vec<&series::Series> = parsed
            .iter()
            .filter(|se| !self.floors.contains_key(&floor_key(se)))
            .collect();
        let period_ids: Vec<Uuid> = need
            .iter()
            .map(|se| se.period_id)
            .collect::<BTreeSet<_>>()
            .into_iter()
            .collect();
        let found: BTreeMap<Uuid, periods::Period> = self
            .s
            .kernel
            .records_by_ids(self.c, periods::ENTITY, &period_ids)
            .await?
            .iter()
            .map(|r| periods::Period::from_record(r).map(|p| (p.id.0, p)))
            .collect::<Result<_, _>>()?;
        let mut days: BTreeMap<Uuid, i64> = BTreeMap::new();
        let now = self.planner.now(self.c);
        for se in need {
            let key = floor_key(se);
            if self.floors.contains_key(&key) {
                continue;
            }
            let floor = match found.get(&se.period_id) {
                None => None,
                Some(p) => {
                    let d = match days.get(&se.site_id) {
                        Some(d) => *d,
                        None => {
                            let d = self.planner.retro_days(self.c, se.site_id).await?;
                            days.insert(se.site_id, d);
                            d
                        }
                    };
                    Some(series::retro_floor_at(d, p, &se.time_zone, now)?)
                }
            };
            self.floors.insert(key, floor);
        }
        let listed = (self.s.kernel)
            .records_may_change(self.c, series::ENTITY, &seen, "horizon_end")
            .await?;
        for (se, (can, listed)) in parsed.iter().zip(permits.iter().zip(listed)) {
            let edit = listed || can.get("edit").copied().unwrap_or(false);
            self.series
                .insert(se.id.0, Some((edit, self.floors[&floor_key(se)])));
        }
        Ok(())
    }

    /// May the caller create a series at all (a probe of the create rule, no row read), asked once per request.
    async fn may_split(&mut self) -> Result<bool, Problem> {
        if let Some(b) = self.split {
            return Ok(b);
        }
        let can = self
            .s
            .kernel
            .may_create(self.c, mod_occurrences::series::ENTITY)
            .await?;
        self.split = Some(can);
        Ok(can)
    }
}
