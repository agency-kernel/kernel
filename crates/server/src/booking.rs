//! Booking one's own meeting over HTTP (k-meeting-booking, `mod_occurrences::booking`): the slots open to the caller, or to
//! the child they act for (`X-Acting-For`), booking one and giving it back; and the attendance staff confirm. A slot
//! says how many places are left, never who holds the others.
use std::collections::BTreeMap;
use std::sync::Arc;

use axum::extract::{Path, Query, State};
use axum::http::HeaderMap;
use axum::routing::{get, post};
use axum::{Json, Router};
use kernel::Kernel;
use kernel_api::{PortError, RequestCtx, Uuid, read};
use mod_occurrences::Run;
use mod_occurrences::booking::{Booking, PRINCIPAL, Slot};
use serde::Deserialize;
use serde_json::{Value as J, json};

use crate::api::{id, rfc};
use crate::modules::{previewed, run_of};
use crate::{Problem, Shared, ctx};

pub fn routes() -> Router<Shared> {
    Router::new()
        .route("/v1/bookings/open", get(open))
        .route("/v1/bookings/{id}", get(detail).post(book))
        .route("/v1/bookings/{id}/invited", get(invited))
        .route("/v1/bookings/{id}/invite", post(invite))
        .route("/v1/bookings/{id}/cancel", post(cancel))
        .route("/v1/bookings/{id}/attendance", post(attendance))
}

fn module(s: &Shared, c: &RequestCtx, run: Run) -> Booking<Arc<Kernel>, Arc<Kernel>> {
    Booking {
        records: s.kernel.clone(),
        settings: s.kernel.clone(),
        clock: s.clock.clone(),
        manifest: s.manifest,
        blueprint: s.occurrence_blueprint.clone(),
        reader: kernel::automations::principal_ctx(c.tenant, PRINCIPAL),
        run,
    }
}

fn slot_json(s: &Slot) -> Result<J, Problem> {
    let m = &s.meeting;
    Ok(json!({
        "id": read::uuid(m, "id")?, "site_id": read::uuid(m, "site_id")?, "title": read::text(m, "title")?,
        "meeting_type": read::opt_text(m, "meeting_type")?, "delivery_mode": read::text(m, "delivery_mode")?,
        "starts_at": rfc(read::time(m, "starts_at")?), "ends_at": rfc(read::time(m, "ends_at")?),
        "time_zone": read::opt_text(m, "time_zone")?, "places_left": s.places_left, "booked": s.booked,
        "closes_at": rfc(s.closes_at), "to_book": s.to_book,
    }))
}

type Signed = Option<axum::Extension<crate::auth::SignedIn>>;

async fn open(State(s): State<Shared>, h: HeaderMap, signed: Signed) -> Result<Json<J>, Problem> {
    let c = ctx(&s, &h, signed.as_deref()).await?;
    let slots = module(&s, &c, Run::Commit).open(&c).await?;
    let items = slots.iter().map(slot_json).collect::<Result<Vec<_>, _>>()?;
    let to_book = slots.iter().filter(|s| s.to_book).count();
    Ok(Json(json!({ "items": items, "to_book": to_book })))
}

async fn detail(
    State(s): State<Shared>,
    h: HeaderMap,
    signed: Signed,
    Path(i): Path<String>,
) -> Result<Json<J>, Problem> {
    let c = ctx(&s, &h, signed.as_deref()).await?;
    let slot = module(&s, &c, Run::Commit).slot(&c, id(&i)?).await?;
    Ok(Json(slot_json(&slot)?))
}

/// Who is still to be invited is for staff of the school of the meeting: the module asks.
async fn invited(
    State(s): State<Shared>,
    h: HeaderMap,
    signed: Signed,
    Path(i): Path<String>,
) -> Result<Json<J>, Problem> {
    let c = ctx(&s, &h, signed.as_deref()).await?;
    let (people, more) = module(&s, &c, Run::Commit).invited(&c, id(&i)?).await?;
    Ok(Json(json!({ "items": people, "more": more })))
}

/// Invites them, by the same rule. A preview says how many, and tells nobody.
async fn invite(
    State(s): State<Shared>,
    h: HeaderMap,
    signed: Signed,
    Path(i): Path<String>,
    Query(p): Query<BTreeMap<String, String>>,
    body: axum::body::Bytes,
) -> Result<Json<J>, Problem> {
    // Everyone still to be invited is: a body that would name some of them is refused, never ignored.
    if !matches!(body.trim_ascii(), b"" | b"{}" | b"null") {
        return Err(Problem(PortError::invalid("field.unknown")));
    }
    let c = ctx(&s, &h, signed.as_deref()).await?;
    let run = run_of(&p)?;
    let i = id(&i)?;
    let (invited, more) = module(&s, &c, run).invite(&c, i).await?;
    let done = json!({ "id": i.0, "invited": invited, "more": more });
    Ok(Json(previewed(run, done)))
}

async fn book(
    State(s): State<Shared>,
    h: HeaderMap,
    signed: Signed,
    Path(i): Path<String>,
    Query(p): Query<BTreeMap<String, String>>,
) -> Result<Json<J>, Problem> {
    let c = ctx(&s, &h, signed.as_deref()).await?;
    let run = run_of(&p)?;
    let i = id(&i)?;
    module(&s, &c, run).book(&c, i).await?;
    Ok(Json(previewed(run, json!({ "id": i.0, "booked": true }))))
}

async fn cancel(
    State(s): State<Shared>,
    h: HeaderMap,
    signed: Signed,
    Path(i): Path<String>,
    Query(p): Query<BTreeMap<String, String>>,
) -> Result<Json<J>, Problem> {
    let c = ctx(&s, &h, signed.as_deref()).await?;
    let run = run_of(&p)?;
    let i = id(&i)?;
    module(&s, &c, run).cancel(&c, i).await?;
    Ok(Json(previewed(run, json!({ "id": i.0, "booked": false }))))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Attendance {
    party_id: Uuid,
    /// Whether they came; `false` takes a confirmation back.
    attended: bool,
}

async fn attendance(
    State(s): State<Shared>,
    h: HeaderMap,
    signed: Signed,
    Path(i): Path<String>,
    Query(p): Query<BTreeMap<String, String>>,
    Json(b): Json<Attendance>,
) -> Result<Json<J>, Problem> {
    let c = ctx(&s, &h, signed.as_deref()).await?;
    let run = run_of(&p)?;
    let i = id(&i)?;
    let on = module(&s, &c, run)
        .attendance(&c, i, b.party_id, b.attended)
        .await?;
    let j = json!({ "id": i.0, "party_id": b.party_id, "done_on": on });
    Ok(Json(previewed(run, j)))
}
