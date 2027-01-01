//! `/v1`: occurrences, series, periods, reports. Lists return only what the caller may see (Cedar residual in
//! SQL); details of invisible records are 404, like missing ones.
use std::collections::BTreeMap;
use std::sync::Arc;

use axum::extract::{Path, Query, State};
use axum::http::{HeaderMap, StatusCode};
use axum::response::IntoResponse;
use axum::routing::{get, post};
use axum::{Json, Router};
use chrono::{DateTime, NaiveDate, NaiveTime, Utc};
use kernel::Kernel;
use kernel_api::{
    Clock, ConfigKey, ListQuery, Op, PortError, Reason, Record, RecordId, Records, RequestCtx,
    Uuid, Value, Write, read, settings,
};
use mod_occurrences::periods::{NewPeriod, Period};
use mod_occurrences::recurrence;
use mod_occurrences::reports::Report;
use mod_occurrences::series::{
    ClosedDays, EditScope, ExtraRule, NewSeries, Outline, RosterEntry, Series, SeriesChange,
    SeriesOptions,
};
use mod_occurrences::{NewDetails, NewOccurrence, Occurrence, Occurrences, Run};
use serde::Deserialize;
use serde_json::{Value as J, json};

use crate::{Problem, Shared, ctx};

const PAGE_SIZE_MAX: ConfigKey = ConfigKey("api.page_size_max");

type Res = Result<Json<J>, Problem>;

pub fn routes() -> Router<Shared> {
    Router::new()
        .route(
            "/v1/occurrences",
            get(list_occurrences).post(create_occurrence),
        )
        .route("/v1/occurrences/{id}", get(occurrence))
        .route("/v1/occurrences/{id}/edit", post(edit_occurrence))
        .route("/v1/occurrences/{id}/participants", post(add_participant))
        .route("/v1/occurrences/{id}/pupils", post(add_new_person))
        .route("/v1/occurrences/{id}/guests", post(add_guest))
        .route(
            "/v1/occurrences/{id}/participants/remove",
            post(remove_participant),
        )
        .route("/v1/occurrences/{id}/join", get(join_occurrence))
        .route("/v1/occurrences/{id}/report", get(occurrence_report))
        .route("/v1/series", get(list_series).post(create_series))
        .route("/v1/series/{id}", get(series))
        .route("/v1/series/{id}/extend", post(extend_series))
        .route("/v1/periods", get(list_periods).post(create_period))
        .route("/v1/reports/{id}/sign", post(sign_report))
        .route("/v1/commands/{entity}/{id}/{command}", post(run_command))
}

pub(crate) fn bad(code: &str, field: &str) -> Problem {
    Problem(PortError::Invalid(Reason::new(code).with("field", field)))
}

pub(crate) fn id(s: &str) -> Result<RecordId, Problem> {
    Uuid::parse_str(s)
        .map(RecordId)
        .map_err(|_| bad("field.wrong_type", "id"))
}

pub(crate) fn rfc(t: DateTime<Utc>) -> String {
    t.to_rfc3339_opts(chrono::SecondsFormat::Secs, true)
}

/// Wall time in the record's own zone, labelled with it: clients show it as is ("17:00 Europe/Paris") or
/// convert `starts_at` to the viewer's zone, never re-interpret it in the device zone.
fn local(t: DateTime<Utc>, zone: Option<&str>) -> J {
    match zone.and_then(|z| recurrence::zone(z).ok()) {
        Some(tz) => json!(
            recurrence::local(t, tz)
                .format("%Y-%m-%dT%H:%M:%S")
                .to_string()
        ),
        None => J::Null,
    }
}

pub(crate) fn occ_json(o: &Occurrence) -> J {
    json!({
        "id": o.id.0, "site_id": o.site_id, "provider_id": o.provider_id, "beneficiary_id": o.beneficiary_id,
        "substitute_id": o.substitute_id, "status": o.status, "title": o.title,
        "starts_at": rfc(o.starts_at), "ends_at": rfc(o.ends_at), "time_zone": o.time_zone,
        "local_start": local(o.starts_at, o.time_zone.as_deref()),
        "series_id": o.series_id, "original_start": o.original_start.map(rfc), "overridden": o.overridden,
        "closed_day_allowed": o.closed_day_allowed,
        "kind": o.kind, "parent_id": o.parent_id, "classroom_id": o.classroom_id, "version": o.version,
    })
}

pub(crate) fn series_json(s: &Series) -> J {
    json!({
        "id": s.id.0, "site_id": s.site_id, "provider_id": s.provider_id, "beneficiary_id": s.beneficiary_id,
        "period_id": s.period_id, "title": s.title, "status": s.status, "starts_at": rfc(s.starts_at),
        "local_start": local(s.starts_at, Some(&s.time_zone)), "time_zone": s.time_zone, "rrule": s.rrule,
        "duration_minutes": s.duration_minutes, "horizon_end": rfc(s.horizon_end), "split_from": s.split_from,
        "rules": s.rules.iter().map(|r| json!({"rrule": r.rrule, "starts_on": r.starts_on.to_string()})).collect::<Vec<_>>(),
        "rdates": s.rdates.iter().map(|d| d.to_string()).collect::<Vec<_>>(),
        "closed_day_policy": s.closed_days.as_str(), "until_on": s.until_on.map(|d| d.to_string()),
        "roster": s.roster.iter().map(|r| json!({"party_id": r.party_id, "role": r.role})).collect::<Vec<_>>(),
        "version": s.version,
    })
}

pub(crate) fn period_json(p: &Period) -> J {
    json!({
        "id": p.id.0, "org_unit_id": p.org_unit_id, "kind": p.kind, "name": p.name,
        "starts_on": p.starts_on.to_string(), "ends_on": p.ends_on.to_string(), "time_zone": p.time_zone,
        "closed_days": p.closed_days.iter().map(|d| d.to_string()).collect::<Vec<_>>(), "status": p.status,
    })
}

fn report_json(r: &Report) -> J {
    json!({
        "id": r.id.0, "occurrence_id": r.occurrence_id, "author_id": r.author_id,
        "beneficiary_id": r.beneficiary_id, "status": r.status, "body": r.body, "signed_at": r.signed_at.map(rfc),
    })
}

pub(crate) fn occurrences(s: &Shared) -> Occurrences<Arc<Kernel>, video::Wired, Arc<Kernel>> {
    Occurrences::new(
        s.kernel.clone(),
        video::Wired,
        s.kernel.clone(),
        s.occurrence_blueprint.clone(),
        crate::calendar,
    )
    .with_pairs(mod_occurrences::pair_table(
        s.manifest,
        &s.occurrence_blueprint,
    ))
    .with_rooms(video::enabled())
}

/// The video provider wired at the edge (row f-video-livekit): LiveKit when `AP_LIVEKIT_URL`, `AP_LIVEKIT_API_KEY`
/// and `AP_LIVEKIT_API_SECRET` are all set, else none (rooms are not opened, a stored LiveKit link offers no join).
/// Read once per process, at start-up (`from_env`, from `main`): a set but invalid configuration stops the server.
pub mod video {
    use adapter_video::livekit::{LiveKitConfig, LiveKitRooms};
    use kernel_api::{PortError, PortResult, Reason, RequestCtx, Room, RoomRequest, VideoRooms};

    pub enum Video {
        None,
        LiveKit(LiveKitRooms),
    }

    static VIDEO: std::sync::OnceLock<Video> = std::sync::OnceLock::new();

    /// Sets the provider from code instead of the environment (a test, an embedding binary). Only before the first
    /// use: once read, the provider never changes in this process, so a late call is refused.
    pub fn configure(cfg: LiveKitConfig) -> Result<(), String> {
        let rooms = LiveKitRooms::new(cfg)?;
        VIDEO
            .set(Video::LiveKit(rooms))
            .map_err(|_| "video: already set".to_string())
    }

    /// Reads the provider from the environment and keeps it for the process: `main` calls this at start-up, so a
    /// partial or invalid setup stops the server before it listens (review rev1 #14). Ok when already set.
    pub fn from_env() -> Result<&'static Video, String> {
        if let Some(v) = VIDEO.get() {
            return Ok(v);
        }
        let v = read_env()?;
        Ok(VIDEO.get_or_init(|| v))
    }

    fn read_env() -> Result<Video, String> {
        let var = |v: Result<String, std::env::VarError>| v.ok().filter(|v| !v.is_empty());
        match (
            var(std::env::var("AP_LIVEKIT_URL")),
            var(std::env::var("AP_LIVEKIT_API_KEY")),
            var(std::env::var("AP_LIVEKIT_API_SECRET")),
        ) {
            (None, None, None) => Ok(Video::None),
            (Some(url), Some(api_key), Some(api_secret)) => LiveKitRooms::new(LiveKitConfig {
                url,
                api_key,
                api_secret,
            })
            .map(Video::LiveKit),
            _ => Err(
                "video: AP_LIVEKIT_URL, AP_LIVEKIT_API_KEY and AP_LIVEKIT_API_SECRET go together"
                    .into(),
            ),
        }
    }

    /// The provider of this process. Never panics: a setup that `from_env` would refuse (only reachable where
    /// `main` did not run, as in tests) wires no provider, which offers no room and no join.
    pub fn configured() -> &'static Video {
        VIDEO.get_or_init(|| read_env().unwrap_or(Video::None))
    }

    /// Whether a provider opens rooms: without one, a session held by video is planned without its room.
    pub fn enabled() -> bool {
        matches!(configured(), Video::LiveKit(_))
    }

    /// The sources a page that joins a call must reach, for its Content-Security-Policy: none without LiveKit.
    pub fn browser_sources() -> Vec<String> {
        match configured() {
            Video::None => Vec::new(),
            Video::LiveKit(rooms) => rooms.browser_sources().to_vec(),
        }
    }

    /// The port as the occurrence module takes it: the configured provider.
    pub struct Wired;

    impl VideoRooms for Wired {
        async fn open_room(&self, ctx: &RequestCtx, req: RoomRequest) -> PortResult<Room> {
            match configured() {
                Video::LiveKit(l) => l.open_room(ctx, req).await,
                Video::None => Err(PortError::Unavailable(Reason::new("video.not_enabled"))),
            }
        }
        async fn close_room(&self, ctx: &RequestCtx, room_id: &str) -> PortResult<()> {
            match configured() {
                Video::LiveKit(l) => l.close_room(ctx, room_id).await,
                Video::None => Err(PortError::Unavailable(Reason::new("video.not_enabled"))),
            }
        }
    }
}

#[derive(Deserialize)]
pub struct ListParams {
    before: Option<DateTime<Utc>>,
    limit: Option<u32>,
    /// Joint sessions with their children nested under them (`children`), planning step 8.
    #[serde(default)]
    nested: bool,
}

async fn page(s: &Shared, c: &kernel_api::RequestCtx, asked: Option<u32>) -> Result<u32, Problem> {
    let max = settings::int(s.kernel.as_ref(), c, PAGE_SIZE_MAX).await?;
    Ok(asked
        .unwrap_or(50)
        .clamp(1, u32::try_from(max).unwrap_or(50)))
}

async fn list_occurrences(
    State(s): State<Shared>,
    h: HeaderMap,
    signed: Option<axum::Extension<crate::auth::SignedIn>>,
    Query(p): Query<ListParams>,
) -> Res {
    let c = ctx(&s, &h, signed.as_deref()).await?;
    let limit = page(&s, &c, p.limit).await?;
    let before = p
        .before
        .unwrap_or_else(|| s.clock.now(c.tenant) + chrono::TimeDelta::days(3650));
    let rows = occurrences(&s).list_rows(&c, before, limit).await?;
    // Row flags (`can`): the series edit's scopes per row, from the kernel's own flags.
    let flags = crate::modules::EditFlags::new(&s, &c)?.rows(&rows).await?;
    let can: BTreeMap<Uuid, J> = rows.iter().map(|(o, _)| o.id.0).zip(flags).collect();
    let row = |o: &Occurrence| {
        let mut j = occ_json(o);
        j["can"] = can.get(&o.id.0).cloned().unwrap_or_else(|| json!({}));
        j
    };
    let v: Vec<Occurrence> = rows.into_iter().map(|(o, _)| o).collect();
    if p.nested {
        let items: Vec<J> = mod_occurrences::groups::nest(v)
            .iter()
            .map(|n| {
                let mut j = row(&n.row);
                j["children"] = n.children.iter().map(row).collect();
                j
            })
            .collect();
        return Ok(Json(json!({ "items": items })));
    }
    Ok(Json(
        json!({ "items": v.iter().map(row).collect::<Vec<_>>() }),
    ))
}

async fn occurrence(
    State(s): State<Shared>,
    h: HeaderMap,
    signed: Option<axum::Extension<crate::auth::SignedIn>>,
    Path(i): Path<String>,
) -> Res {
    let c = ctx(&s, &h, signed.as_deref()).await?;
    let r = s.kernel.get(&c, mod_occurrences::ENTITY, id(&i)?).await?;
    let rows = [(Occurrence::from_record(&r)?, r)];
    let mut j = occ_json(&rows[0].0);
    j["can"] = crate::modules::EditFlags::new(&s, &c)?
        .rows(&rows)
        .await?
        .pop()
        .unwrap_or_else(|| json!({}));
    Ok(Json(j))
}

/// The demo machine's fake join page (`tools/demo/join.py`, env `AP_DEMO_JOIN_URL`): no video provider is wired at
/// the edge, so a test tenant's session without a room is joined there. Unset or empty: no such page.
fn demo_join_page() -> Option<&'static str> {
    static PAGE: std::sync::OnceLock<Option<String>> = std::sync::OnceLock::new();
    PAGE.get_or_init(|| {
        std::env::var("AP_DEMO_JOIN_URL")
            .ok()
            .filter(|v| !v.is_empty())
    })
    .as_deref()
}

/// How many times the page joins a LiveKit room again after the line is lost (row k-call-reconnect).
pub(crate) const RECONNECT_ATTEMPTS: kernel_api::ConfigKey =
    kernel_api::ConfigKey("video.reconnect_attempts");
/// How long a staff member's token to a meeting they take no part in lasts (row k-video-join-who).
pub(crate) const STAFF_PASS_MINUTES: kernel_api::ConfigKey =
    kernel_api::ConfigKey("video.staff_pass_minutes");

/// What the join rules take at the edge: a link of the demo join page for a test tenant's session without a room,
/// and who the signed-in person is (their own memberships, never the person they act for). The board's routes take
/// the same (row k-call-whiteboard).
pub(crate) async fn joiner(
    s: &Shared,
    c: &kernel_api::RequestCtx,
    occurrence: RecordId,
) -> Result<(Option<String>, mod_occurrences::join::Joiner), Problem> {
    let no_room = match demo_join_page() {
        Some(base)
            if s.kernel
                .is_test_tenant(c.tenant)
                .await
                .map_err(PortError::from)? =>
        {
            Some(format!(
                "{base}?tenant={}&session={}&party={}",
                c.tenant, occurrence.0, c.actor.0
            ))
        }
        _ => None,
    };
    // who the signed-in person is (their own memberships, never the person they act for)
    let signer = s.kernel.signer(c).await?;
    let own = kernel_api::RequestCtx::user(c.tenant, c.actor);
    let who = mod_occurrences::join::Joiner {
        roles: signer.roles,
        children: signer.children,
        in_scope: s
            .kernel
            .reads_without_lists(&own, mod_occurrences::ENTITY, occurrence)
            .await?,
    };
    Ok((no_room, who))
}

/// G11: the room link of one session (the scheduling module's `join`): only to a person who may join it (a participant,
/// an organiser, a guardian of its pupil, staff in scope on a meeting: row k-video-join-who), only inside its join
/// window, always as the signed-in person themself; before the window, only its opening time. The detail never carries
/// the link, so this is the one way to it. Anything else answers as an unknown session.
async fn join_occurrence(
    State(s): State<Shared>,
    h: HeaderMap,
    signed: Option<axum::Extension<crate::auth::SignedIn>>,
    Path(i): Path<String>,
) -> Result<axum::response::Response, Problem> {
    let c = ctx(&s, &h, signed.as_deref()).await?;
    let occurrence = id(&i)?;
    let (no_room, who) = joiner(&s, &c, occurrence).await?;
    let l = match s
        .derivation()?
        .join_link(&c, occurrence, no_room, &who)
        .await?
    {
        mod_occurrences::join::JoinAnswer::Link(l) => l,
        // before the window: when it opens, for the page to count down; nothing to join yet
        mod_occurrences::join::JoinAnswer::Opens(at) => {
            return Ok(credential(json!({ "opens_at": rfc(at) })));
        }
    };
    // A LiveKit room's link is a reference, not a page: the participant gets the server and a token of their own,
    // for that room only, until the window closes (row f-video-livekit). Without the adapter it offers no join.
    let body = if l.join_url.starts_with(adapter_video::livekit::LINK_PREFIX) {
        let video::Video::LiveKit(lk) = video::configured() else {
            return Err(Problem(PortError::NotFound));
        };
        // Opened again at each join (or for the first time, for a session planned without its room): the server
        // closes a room nobody is in, and a session planned in a series has none yet (k-video-rooms-open).
        // A server that cannot be reached does not stop the join: it opens the room itself when the first person
        // connects with their token. (A link of another tenant gets no token below.)
        if let Err(e) = lk.reopen(&c, &l.join_url).await {
            eprintln!("video: the room was not opened again before a join: {e:?}");
        }
        let now = s.clock.now(c.tenant);
        // staff on a meeting they take no part in: a short pass, renewed by the page like any token
        let until = if l.staff_pass {
            let m = kernel_api::settings::int(s.kernel.as_ref(), &c, STAFF_PASS_MINUTES).await?;
            l.closes_at.min(now + chrono::TimeDelta::minutes(m))
        } else {
            l.closes_at
        };
        // the token names the signed-in person, never someone they act for
        let g = lk.participant_token(
            &c,
            &l.join_url,
            &c.actor.0.to_string(),
            l.screen_share,
            now,
            until,
        )?;
        // A line lost mid-call is joined again by the page, at most this many times (row k-call-reconnect); it asks
        // this route again for a new token before `expires_at`.
        let attempts = kernel_api::settings::int(s.kernel.as_ref(), &c, RECONNECT_ATTEMPTS).await?;
        // The session assistant (f-ai-assistant): for a way `video.assistant.ways` lists, once the agency lists it.
        let assistant = l.assistant
            && crate::help_chat::listed(&s, &c, crate::session_assistant::FEATURE).await?;
        // The call controls this person gets, the agency's background pictures and the hands raised now (row
        // k-call-controls): the page shows only these. Whether it asks, after hanging up, how the call went (row
        // k-call-rating).
        json!({
            "room": {
                "service": "livekit", "url": g.url, "token": g.token, "screen_share": l.screen_share,
                "expires_at": rfc(g.expires_at), "reconnect": { "attempts": attempts },
                "controls": l.controls, "backgrounds": l.backgrounds, "hands": l.hands.list, "hands_version": l.hands.version,
                "rating": l.rating, "assistant": assistant,
            },
            "closes_at": rfc(l.closes_at),
        })
    } else {
        json!({ "join_url": l.join_url, "closes_at": rfc(l.closes_at) })
    };
    Ok(credential(body))
}

/// A join answer: a credential (or as good as one), never kept by a cache.
pub(crate) fn credential(body: J) -> axum::response::Response {
    (
        [(
            axum::http::header::CACHE_CONTROL,
            axum::http::HeaderValue::from_static("no-store"),
        )],
        Json(body),
    )
        .into_response()
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CreateOccurrence {
    site_id: Uuid,
    provider_id: Uuid,
    /// Required but for a meeting or an event planned for whoever comes.
    beneficiary_id: Option<Uuid>,
    title: String,
    starts_at: DateTime<Utc>,
    ends_at: DateTime<Utc>,
    /// Take place even on a closed day of the site's calendar.
    #[serde(default)]
    allow_closed_day: bool,
    /// `joint` for the parent of one child occurrence per provider (planning step 8); the blueprint's default kind
    /// otherwise.
    kind: Option<String>,
    /// The joint session this occurrence is one provider's part of.
    parent_id: Option<Uuid>,
    /// The room (a classroom) it takes.
    classroom_id: Option<Uuid>,
    /// A meeting's type (`information`, `welcome`, `collective`), fixed at creation (D12).
    meeting_type: Option<J>,
    /// Back-office details (D12): the blueprint's fields, typed and ranged by the kernel.
    audience: Option<J>,
    target_situation_ids: Option<J>,
    target_stages: Option<J>,
    max_participants: Option<J>,
    theme_id: Option<J>,
    event_type_id: Option<J>,
    activity_id: Option<J>,
    budget_other: Option<J>,
    staff_fte: Option<J>,
    staff_unit_cost: Option<J>,
    /// Party ids, each an organiser (G51); required for a field event and a collective meeting.
    #[serde(default)]
    organisers: Vec<Uuid>,
    /// Its teaching context (G-PCB-4): programme, levels, subjects, specialties and class, typed by the kernel.
    programme_id: Option<J>,
    level_ids: Option<J>,
    subject_ids: Option<J>,
    specialty_ids: Option<J>,
    class_name: Option<J>,
    /// The pair it serves: the delivery mode is the pair's (G60).
    engagement_id: Option<Uuid>,
    /// `in_person` or `remote` without a pair (default in person); with one, it must be the pair's.
    delivery_mode: Option<String>,
}

/// The present detail fields of a body as the kernel types them (a JSON null clears the field).
fn details(s: &Shared, fields: Vec<(&str, Option<J>)>) -> Result<kernel_api::Record, Problem> {
    let mut r = kernel_api::Record::new();
    for (name, v) in fields {
        let Some(v) = v else { continue };
        let value = match v {
            J::Null => Value::Null,
            v => s.kernel.value_of(mod_occurrences::ENTITY, name, &v)?,
        };
        r.insert(name.to_string(), value);
    }
    Ok(r)
}

/// A field present in the body, null included (`None` only when absent): an edit clears a detail with null.
fn present<'de, D: serde::Deserializer<'de>>(d: D) -> Result<Option<J>, D::Error> {
    J::deserialize(d).map(Some)
}

async fn create_occurrence(
    State(s): State<Shared>,
    h: HeaderMap,
    signed: Option<axum::Extension<crate::auth::SignedIn>>,
    Query(p): Query<BTreeMap<String, String>>,
    Json(b): Json<CreateOccurrence>,
) -> Result<(StatusCode, Json<J>), Problem> {
    let c = ctx(&s, &h, signed.as_deref()).await?;
    let run = crate::modules::run_of(&p)?;
    // Each organiser is a member of the agency the caller sees (KD3, D12 review): an unknown id, another agency's
    // person and a member the caller may not see are refused alike, so no id inflates a head count.
    let known = s.kernel.visible_members(&c, &b.organisers).await?;
    if b.organisers.iter().any(|o| !known.contains(o)) {
        return Err(bad("occurrence.organiser_not_a_member", "organisers"));
    }
    // G-PCB-5: the room's check counts its places when it has a cap, else its one beneficiary.
    let expected = b.max_participants.as_ref().and_then(J::as_i64);
    let o = occurrences(&s)
        .with_commitments(s.manifest)?
        .with_run(run)
        .create(
            &c,
            NewOccurrence {
                site_id: b.site_id,
                provider_id: b.provider_id,
                beneficiary_id: b.beneficiary_id,
                substitute_id: None,
                classroom_id: b.classroom_id,
                title: b.title,
                starts_at: b.starts_at,
                ends_at: b.ends_at,
                now: s.clock.now(c.tenant),
                online: false,
                allow_closed_day: b.allow_closed_day,
                kind: b.kind,
                parent_id: b.parent_id,
                more: NewDetails {
                    details: details(
                        &s,
                        vec![
                            ("meeting_type", b.meeting_type),
                            ("audience", b.audience),
                            ("target_situation_ids", b.target_situation_ids),
                            ("target_stages", b.target_stages),
                            ("max_participants", b.max_participants),
                            ("theme_id", b.theme_id),
                            ("event_type_id", b.event_type_id),
                            ("activity_id", b.activity_id),
                            ("budget_other", b.budget_other),
                            ("staff_fte", b.staff_fte),
                            ("staff_unit_cost", b.staff_unit_cost),
                            ("programme_id", b.programme_id),
                            ("level_ids", b.level_ids),
                            ("subject_ids", b.subject_ids),
                            ("specialty_ids", b.specialty_ids),
                            ("class_name", b.class_name),
                        ],
                    )?,
                    organisers: b.organisers,
                    engagement_id: b.engagement_id,
                    delivery_mode: b.delivery_mode,
                },
            },
        )
        .await?;
    if run == Run::Preview {
        // G-PCB-5: what the planner is warned of before saving (a clash refused the preview above already).
        let checks = occurrences(&s).preview_checks(&c, &o, expected).await?;
        return Ok((
            StatusCode::OK,
            Json(json!({ "dry_run": true, "record": occ_json(&o), "checks": checks })),
        ));
    }
    Ok((StatusCode::CREATED, Json(occ_json(&o))))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ParticipantBody {
    party_id: Uuid,
    role: String,
    /// `this` session (the default), or this one and the `following` ones of its series.
    #[serde(default)]
    scope: AddScope,
}

#[derive(Deserialize, Default, PartialEq)]
#[serde(rename_all = "snake_case")]
enum AddScope {
    #[default]
    This,
    Following,
}

/// Who to take off, from this session only: a body that asks for more (`scope`) is refused.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RemoveBody {
    party_id: Uuid,
}

/// G57: adds a party with a role to one session (the scheduling module's `participants`). The session is read under the
/// caller's view first (unknown: 404, before anything about the body), then the party must be a member of the agency
/// the caller sees, like an organiser at create: an unknown id, another agency's person and a member the caller may
/// not see are refused alike.
async fn add_participant(
    State(s): State<Shared>,
    h: HeaderMap,
    signed: Option<axum::Extension<crate::auth::SignedIn>>,
    Path(i): Path<String>,
    Query(p): Query<BTreeMap<String, String>>,
    Json(b): Json<ParticipantBody>,
) -> Result<(StatusCode, Json<J>), Problem> {
    let c = ctx(&s, &h, signed.as_deref()).await?;
    let run = crate::modules::run_of(&p)?;
    let id = id(&i)?;
    let module = occurrences(&s).with_run(run);
    module.detail(&c, id).await?;
    if !s
        .kernel
        .visible_members(&c, &[b.party_id])
        .await?
        .contains(&b.party_id)
        && !reads_learner(&s, &c, b.party_id).await?
    {
        return Err(bad("occurrence.participant_not_a_member", "party_id"));
    }
    let following = b.scope == AddScope::Following;
    let rows = module
        .with_roster(s.manifest)?
        .add_participant(&c, id, b.party_id, &b.role, following)
        .await?;
    let first = rows.first().map(participant_json).unwrap_or(J::Null);
    Ok(match run {
        Run::Preview => (
            StatusCode::OK,
            Json(json!({ "dry_run": true, "record": first, "sessions": rows.len() })),
        ),
        Run::Commit => {
            let mut j = first;
            j["sessions"] = json!(rows.len());
            (StatusCode::CREATED, Json(j))
        }
    })
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct NewPersonBody {
    /// The person's record: an entity of the generic records edge and its fields (never its person or its site).
    entity: String,
    fields: serde_json::Map<String, J>,
    /// Their role on the session: a seated one.
    role: String,
}

/// A session's provider brings in a person they meet there (k-tutor-creates-pupil): their record at the session's site,
/// a new member, and their place on the session, in one unit of work (`add_new_person`). The answer is the
/// participation and the person's id, not their record, which the provider may not read.
async fn add_new_person(
    State(s): State<Shared>,
    h: HeaderMap,
    signed: Option<axum::Extension<crate::auth::SignedIn>>,
    Path(i): Path<String>,
    Query(p): Query<BTreeMap<String, String>>,
    Json(b): Json<NewPersonBody>,
) -> Result<(StatusCode, Json<J>), Problem> {
    let c = ctx(&s, &h, signed.as_deref()).await?;
    let run = crate::modules::run_of(&p)?;
    let id = id(&i)?;
    let sessions = occurrences(&s).with_run(run);
    // The session is read under the caller's view first: one they may not see is unknown before the body is read.
    sessions.detail(&c, id).await?;
    let bp = crate::records::bp(&s, &b.entity)?;
    let entity = bp.table.as_str();
    // Read as the generic create reads its body: an empty optional text from a form is no value.
    let fields = crate::records::body_record(&s, bp, &J::Object(b.fields))?;
    let rows = sessions
        .with_roster(s.manifest)?
        .add_new_person(&c, id, &b.role, entity, fields)
        .await?;
    let seat = rows.get(1).map(participant_json).unwrap_or(J::Null);
    let j = json!({ "record": seat, "dry_run": run == Run::Preview });
    Ok(match run {
        Run::Preview => (StatusCode::OK, Json(j)),
        Run::Commit => (StatusCode::CREATED, Json(j)),
    })
}

/// Whether the caller reads the learner record of `person`: a provider reads those of their active pairs, and no
/// membership but their own.
async fn reads_learner(s: &Shared, c: &RequestCtx, person: Uuid) -> Result<bool, Problem> {
    let q = ListQuery::default()
        .filter("person_id", Op::Eq, Value::Uuid(person))
        .limit(1);
    Ok(!s.kernel.list(c, "learners", q).await?.is_empty())
}

fn participant_json(r: &Record) -> J {
    let uuid = |f: &str| match r.get(f) {
        Some(Value::Uuid(u)) => json!(u),
        _ => J::Null,
    };
    let text = |f: &str| match r.get(f) {
        Some(Value::Text(t)) => json!(t),
        _ => J::Null,
    };
    json!({ "id": uuid("id"), "occurrence_id": uuid("occurrence_id"), "party_id": uuid("party_id"),
        "role": text("role"), "status": text("status") })
}

/// A pupil without an account at an event (`mod_occurrences::event_guests`): only the contacts the agency asks for.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct GuestBody {
    first_name: String,
    last_name: String,
    #[serde(default)]
    phone: String,
    #[serde(default)]
    email: String,
    #[serde(default)]
    guardian_name: String,
}

/// Answers the guest's id and the event's, never the name back: the list shows it to whoever may read it.
async fn add_guest(
    State(s): State<Shared>,
    h: HeaderMap,
    signed: Option<axum::Extension<crate::auth::SignedIn>>,
    Path(i): Path<String>,
    Query(p): Query<BTreeMap<String, String>>,
    Json(b): Json<GuestBody>,
) -> Result<(StatusCode, Json<J>), Problem> {
    let c = ctx(&s, &h, signed.as_deref()).await?;
    let run = crate::modules::run_of(&p)?;
    let i = id(&i)?;
    let guest = mod_occurrences::event_guests::Guest {
        first_name: b.first_name,
        last_name: b.last_name,
        contacts: vec![
            ("phone", b.phone),
            ("email", b.email),
            ("guardian_name", b.guardian_name),
        ],
    };
    let r = occurrences(&s)
        .with_run(run)
        .add_guest(&c, i, guest)
        .await?;
    let j = json!({ "id": read::uuid(&r, "id")?, "occurrence_id": i.0, "keep_days": read::int(&r, "keep_days")? });
    let status = match run {
        Run::Preview => StatusCode::OK,
        Run::Commit => StatusCode::CREATED,
    };
    Ok((status, Json(crate::modules::previewed(run, j))))
}

/// Takes a person off one session (`mod_occurrences::participants`), never off the later ones of its series.
async fn remove_participant(
    State(s): State<Shared>,
    h: HeaderMap,
    signed: Option<axum::Extension<crate::auth::SignedIn>>,
    Path(i): Path<String>,
    Query(p): Query<BTreeMap<String, String>>,
    Json(b): Json<RemoveBody>,
) -> Result<Json<J>, Problem> {
    let c = ctx(&s, &h, signed.as_deref()).await?;
    let run = crate::modules::run_of(&p)?;
    let module = occurrences(&s).with_run(run);
    let r = module
        .with_roster(s.manifest)?
        .remove_participant(&c, id(&i)?, b.party_id)
        .await?;
    Ok(Json(match run {
        Run::Preview => json!({ "dry_run": true, "record": participant_json(&r) }),
        Run::Commit => participant_json(&r),
    }))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct EditBody {
    scope: String,
    local_time: Option<NaiveTime>,
    date: Option<NaiveDate>,
    duration_minutes: Option<i64>,
    title: Option<String>,
    /// Cancel this occurrence, with the cancel command's inputs (`{"reason": ..., "detail": ...}`).
    cancel: Option<serde_json::Map<String, J>>,
    /// The move command's inputs other than the slot (`{"reason": ..., "detail": ...}`), for a joint session whose
    /// slot the edit changes (it is moved by the command, its children with it).
    move_inputs: Option<serde_json::Map<String, J>>,
    /// "This" only: back-office details (D12); null clears one.
    #[serde(default, deserialize_with = "present")]
    audience: Option<J>,
    #[serde(default, deserialize_with = "present")]
    target_situation_ids: Option<J>,
    #[serde(default, deserialize_with = "present")]
    target_stages: Option<J>,
    #[serde(default, deserialize_with = "present")]
    max_participants: Option<J>,
    #[serde(default, deserialize_with = "present")]
    theme_id: Option<J>,
    #[serde(default, deserialize_with = "present")]
    event_type_id: Option<J>,
    #[serde(default, deserialize_with = "present")]
    activity_id: Option<J>,
    #[serde(default, deserialize_with = "present")]
    budget_other: Option<J>,
    #[serde(default, deserialize_with = "present")]
    staff_fte: Option<J>,
    #[serde(default, deserialize_with = "present")]
    staff_unit_cost: Option<J>,
}

async fn edit_occurrence(
    State(s): State<Shared>,
    h: HeaderMap,
    signed: Option<axum::Extension<crate::auth::SignedIn>>,
    Path(i): Path<String>,
    Query(p): Query<BTreeMap<String, String>>,
    Json(b): Json<EditBody>,
) -> Res {
    let c = ctx(&s, &h, signed.as_deref()).await?;
    let run = crate::modules::run_of(&p)?;
    let scope = EditScope::parse(&b.scope).ok_or_else(|| bad("series.edit_scope", "scope"))?;
    // Back-office details are staff's (KD3, D12 review): only a caller whose role may create sessions sets them, on top
    // of the row's own edit right, and whether or not the agency lists that role among who plans (`access.doers`). The same answer whatever the id (asked before the row is read).
    let asked = [
        &b.audience,
        &b.target_situation_ids,
        &b.target_stages,
        &b.max_participants,
        &b.theme_id,
        &b.event_type_id,
        &b.activity_id,
        &b.budget_other,
        &b.staff_fte,
        &b.staff_unit_cost,
    ];
    if asked.iter().any(|d| d.is_some())
        && !(s.kernel)
            .may_create_by_policy(&c, mod_occurrences::ENTITY)
            .await?
    {
        return Err(Problem(PortError::Forbidden));
    }
    let changed = s
        .planner()?
        .with_run(run)
        .edit(
            &c,
            id(&i)?,
            scope,
            SeriesChange {
                local_time: b.local_time,
                date: b.date,
                duration_minutes: b.duration_minutes,
                title: b.title,
                cancel: b.cancel.map(inputs),
                moved: b.move_inputs.map(inputs),
                details: details(
                    &s,
                    vec![
                        ("audience", b.audience),
                        ("target_situation_ids", b.target_situation_ids),
                        ("target_stages", b.target_stages),
                        ("max_participants", b.max_participants),
                        ("theme_id", b.theme_id),
                        ("event_type_id", b.event_type_id),
                        ("activity_id", b.activity_id),
                        ("budget_other", b.budget_other),
                        ("staff_fte", b.staff_fte),
                        ("staff_unit_cost", b.staff_unit_cost),
                    ],
                )?,
            },
        )
        .await?;
    Ok(Json(crate::modules::previewed(
        run,
        json!({ "items": changed.iter().map(occ_json).collect::<Vec<_>>() }),
    )))
}

async fn occurrence_report(
    State(s): State<Shared>,
    h: HeaderMap,
    signed: Option<axum::Extension<crate::auth::SignedIn>>,
    Path(i): Path<String>,
) -> Res {
    let c = ctx(&s, &h, signed.as_deref()).await?;
    match s.reports()?.of_occurrence(&c, id(&i)?).await? {
        Some(r) => Ok(Json(report_json(&r))),
        None => Err(Problem(PortError::NotFound)),
    }
}

#[derive(Deserialize)]
pub struct SeriesParams {
    limit: Option<u32>,
}

async fn list_series(
    State(s): State<Shared>,
    h: HeaderMap,
    signed: Option<axum::Extension<crate::auth::SignedIn>>,
    Query(p): Query<SeriesParams>,
) -> Res {
    let c = ctx(&s, &h, signed.as_deref()).await?;
    let limit = page(&s, &c, p.limit).await?;
    let v = s.planner()?.list(&c, limit).await?;
    Ok(Json(
        json!({ "items": v.iter().map(series_json).collect::<Vec<_>>() }),
    ))
}

async fn series(
    State(s): State<Shared>,
    h: HeaderMap,
    signed: Option<axum::Extension<crate::auth::SignedIn>>,
    Path(i): Path<String>,
) -> Res {
    let c = ctx(&s, &h, signed.as_deref()).await?;
    Ok(Json(series_json(&s.planner()?.get(&c, id(&i)?).await?)))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CreateSeries {
    site_id: Uuid,
    provider_id: Uuid,
    /// Required but for a series of meetings.
    beneficiary_id: Option<Uuid>,
    period_id: Uuid,
    title: String,
    starts_at: DateTime<Utc>,
    time_zone: Option<String>,
    /// The repeat, as a rule or as one of the plain ones (`repeat`): exactly one of the two.
    rrule: Option<String>,
    repeat: Option<Repeat>,
    duration_minutes: i64,
    /// The room (a classroom) every occurrence takes.
    classroom_id: Option<Uuid>,
    /// More rules of the set, each from its own first local day.
    #[serde(default)]
    rules: Vec<RuleBody>,
    /// Explicit local dates added to the set.
    #[serde(default)]
    rdates: Vec<NaiveDate>,
    /// `skip` or `allow`; the site's `series.closed_day_policy` when absent.
    closed_day_policy: Option<String>,
    until_on: Option<NaiveDate>,
    #[serde(default)]
    roster: Vec<RosterBody>,
    /// Party ids, each an organiser of every session; required for collective meetings.
    #[serde(default)]
    organisers: Vec<Uuid>,
    /// What the sessions are: `tutorial` (the default) or `meeting` with its type, audience, places and theme.
    kind: Option<J>,
    meeting_type: Option<J>,
    audience: Option<J>,
    target_situation_ids: Option<J>,
    target_stages: Option<J>,
    max_participants: Option<J>,
    theme_id: Option<J>,
    /// The teaching context every occurrence takes (G-PCB-4): programme, levels, subjects, specialties and class, typed by the kernel.
    programme_id: Option<J>,
    level_ids: Option<J>,
    subject_ids: Option<J>,
    specialty_ids: Option<J>,
    class_name: Option<J>,
    /// The pair it serves: every occurrence's delivery mode is the pair's (G60).
    engagement_id: Option<Uuid>,
    /// `in_person` or `remote` without a pair (default in person); with one, it must be the pair's.
    delivery_mode: Option<String>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RuleBody {
    rrule: String,
    starts_on: NaiveDate,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RosterBody {
    party_id: Uuid,
    role: String,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ExtendBody {
    until_on: NaiveDate,
}

/// Moves a series' last day (a provider commitment's new end) and adds the occurrences now missing; replaying it
/// adds nothing.
async fn extend_series(
    State(s): State<Shared>,
    h: HeaderMap,
    signed: Option<axum::Extension<crate::auth::SignedIn>>,
    Path(i): Path<String>,
    Query(p): Query<BTreeMap<String, String>>,
    Json(b): Json<ExtendBody>,
) -> Res {
    let c = ctx(&s, &h, signed.as_deref()).await?;
    let run = crate::modules::run_of(&p)?;
    let added = s
        .planner()?
        .with_run(run)
        .extend(&c, id(&i)?, b.until_on)
        .await?;
    Ok(Json(crate::modules::previewed(
        run,
        json!({ "items": added.iter().map(occ_json).collect::<Vec<_>>() }),
    )))
}

/// A plain repeat, from the first session's own day.
#[derive(Deserialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum Repeat {
    Daily,
    Weekly,
    Monthly,
    Yearly,
}

impl Repeat {
    pub(crate) fn rule(&self) -> &'static str {
        match self {
            Repeat::Daily => "FREQ=DAILY",
            Repeat::Weekly => "FREQ=WEEKLY",
            Repeat::Monthly => "FREQ=MONTHLY",
            Repeat::Yearly => "FREQ=YEARLY",
        }
    }
}

async fn create_series(
    State(s): State<Shared>,
    h: HeaderMap,
    signed: Option<axum::Extension<crate::auth::SignedIn>>,
    Query(p): Query<BTreeMap<String, String>>,
    Json(b): Json<CreateSeries>,
) -> Result<(StatusCode, Json<J>), Problem> {
    let c = ctx(&s, &h, signed.as_deref()).await?;
    let run = crate::modules::run_of(&p)?;
    let rrule = match (b.rrule, b.repeat) {
        (Some(r), None) => r,
        (None, Some(r)) => r.rule().to_string(),
        _ => return Err(bad("series.one_repeat", "rrule")),
    };
    let mut organisers = b.organisers;
    let mut roster: Vec<RosterEntry> = vec![];
    for r in b.roster {
        match r.role.as_str() {
            mod_occurrences::ORGANISER => organisers.push(r.party_id),
            _ => roster.push(RosterEntry {
                party_id: r.party_id,
                role: r.role,
            }),
        }
    }
    // Members the caller sees, like a single session's.
    let known = s.kernel.visible_members(&c, &organisers).await?;
    if organisers.iter().any(|o| !known.contains(o)) {
        return Err(bad("occurrence.organiser_not_a_member", "organisers"));
    }
    // Each once, in one order: every row locks its person.
    organisers.sort_unstable();
    organisers.dedup();
    roster.extend(organisers.into_iter().map(|party_id| RosterEntry {
        party_id,
        role: mod_occurrences::ORGANISER.into(),
    }));
    let (se, occ) = s
        .planner()?
        .with_run(run)
        .create(
            &c,
            NewSeries {
                site_id: b.site_id,
                provider_id: b.provider_id,
                beneficiary_id: b.beneficiary_id,
                period_id: b.period_id,
                title: b.title,
                starts_at: b.starts_at,
                time_zone: b.time_zone,
                rrule,
                duration_minutes: b.duration_minutes,
                options: SeriesOptions {
                    classroom_id: b.classroom_id,
                    rules: b
                        .rules
                        .into_iter()
                        .map(|r| ExtraRule {
                            rrule: r.rrule,
                            starts_on: r.starts_on,
                        })
                        .collect(),
                    rdates: b.rdates.into_iter().collect(),
                    closed_days: b
                        .closed_day_policy
                        .as_deref()
                        .map(ClosedDays::parse)
                        .transpose()?,
                    until_on: b.until_on,
                    roster,
                    engagement_id: b.engagement_id,
                    delivery_mode: b.delivery_mode,
                    context: details(
                        &s,
                        vec![
                            ("programme_id", b.programme_id),
                            ("level_ids", b.level_ids),
                            ("subject_ids", b.subject_ids),
                            ("specialty_ids", b.specialty_ids),
                            ("class_name", b.class_name),
                            ("kind", b.kind),
                            ("meeting_type", b.meeting_type),
                            ("audience", b.audience),
                            ("target_situation_ids", b.target_situation_ids),
                            ("target_stages", b.target_stages),
                            ("max_participants", b.max_participants),
                            ("theme_id", b.theme_id),
                        ],
                    )?,
                },
            },
        )
        .await?;
    let out = Outline::of(&occ, &se.time_zone)?;
    let body = json!({
        "series": series_json(&se),
        "occurrences": occ.iter().map(occ_json).collect::<Vec<_>>(),
        "recurrence": {
            "count": out.count, "first_start": out.first.map(rfc), "last_start": out.last.map(rfc),
            "last_on": out.last_on,
        },
    });
    let status = match run {
        Run::Preview => StatusCode::OK,
        Run::Commit => StatusCode::CREATED,
    };
    Ok((status, Json(crate::modules::previewed(run, body))))
}

async fn list_periods(
    State(s): State<Shared>,
    h: HeaderMap,
    signed: Option<axum::Extension<crate::auth::SignedIn>>,
) -> Res {
    let c = ctx(&s, &h, signed.as_deref()).await?;
    let v = s.periods().list(&c).await?;
    Ok(Json(
        json!({ "items": v.iter().map(period_json).collect::<Vec<_>>() }),
    ))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CreatePeriod {
    org_unit_id: Uuid,
    kind: String,
    name: String,
    starts_on: NaiveDate,
    ends_on: NaiveDate,
    time_zone: String,
    #[serde(default)]
    closed_days: Vec<NaiveDate>,
}

async fn create_period(
    State(s): State<Shared>,
    h: HeaderMap,
    signed: Option<axum::Extension<crate::auth::SignedIn>>,
    Json(b): Json<CreatePeriod>,
) -> Result<(StatusCode, Json<J>), Problem> {
    let c = ctx(&s, &h, signed.as_deref()).await?;
    let p = s
        .periods()
        .create(
            &c,
            NewPeriod {
                org_unit_id: b.org_unit_id,
                kind: b.kind,
                name: b.name,
                starts_on: b.starts_on,
                ends_on: b.ends_on,
                time_zone: b.time_zone,
                closed_days: b.closed_days,
            },
        )
        .await?;
    Ok((StatusCode::CREATED, Json(period_json(&p))))
}

async fn sign_report(
    State(s): State<Shared>,
    h: HeaderMap,
    signed: Option<axum::Extension<crate::auth::SignedIn>>,
    Path(i): Path<String>,
) -> Res {
    let c = ctx(&s, &h, signed.as_deref()).await?;
    Ok(Json(report_json(&s.reports()?.sign(&c, id(&i)?).await?)))
}

/// Command inputs as given: the kernel reads each one by the type the command declares and refuses unknown ones.
fn inputs(m: serde_json::Map<String, J>) -> Record {
    m.into_iter().map(|(k, v)| (k, Value::Json(v))).collect()
}

fn value_json(v: &Value) -> J {
    match v {
        Value::Null => J::Null,
        Value::Uuid(u) => json!(u),
        Value::Text(t) => json!(t),
        Value::Int(i) => json!(i),
        // Exact (x-decimal-field): the canonical text, never a JSON number.
        Value::Decimal(d) => json!(d),
        Value::Bool(b) => json!(b),
        Value::Time(t) => json!(rfc(*t)),
        Value::Date(d) => json!(d.to_string()),
        Value::Json(j) => j.clone(),
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CommandBody {
    #[serde(default)]
    inputs: serde_json::Map<String, J>,
}

/// Any command a blueprint declares, with its declared inputs. `?dry_run=true` runs every check (inputs, guards,
/// locks, lifecycle, access) in a transaction that is rolled back: the answer is the would-be record or the
/// refusal, and nothing is written.
async fn run_command(
    State(s): State<Shared>,
    h: HeaderMap,
    signed: Option<axum::Extension<crate::auth::SignedIn>>,
    Path((entity, i, command)): Path<(String, String, String)>,
    Query(p): Query<std::collections::BTreeMap<String, String>>,
    Json(b): Json<CommandBody>,
) -> Res {
    let c = ctx(&s, &h, signed.as_deref()).await?;
    let dry_run = crate::records::dry_run_of(&p)?;
    s.edge_command(&entity, &command)?;
    let rid = id(&i)?;
    let inputs = inputs(b.inputs);
    // A replay key (`Idempotency-Key`): a repeat within the window answers the first result and does nothing.
    if !dry_run && let Some(key) = crate::records::replay_key(&h)? {
        let once = s
            .kernel
            .command_once(&c, &key, &entity, rid, &command, inputs, Record::new())
            .await?;
        let replayed = once.replayed();
        return Ok(Json(
            json!({ "dry_run": false, "record": once.record, "replayed": replayed }),
        ));
    }
    let w = Write::Command {
        entity: entity.clone(),
        id: rid,
        command,
        inputs,
        fields: Record::new(),
    };
    let out = if dry_run {
        s.kernel.dry_run(&c, vec![w]).await?
    } else {
        s.kernel.batch(&c, vec![w]).await?
    };
    let rec: serde_json::Map<String, J> = out
        .first()
        .map(|r| r.iter().map(|(k, v)| (k.clone(), value_json(v))).collect())
        .unwrap_or_default();
    Ok(Json(
        json!({ "dry_run": dry_run, "record": rec, "replayed": false }),
    ))
}
