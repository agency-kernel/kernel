//! Self sign-up (f-self-signup, kernel `identity::signup`).
//!
//! - `POST /v1/sign-up`: a person signed in with the identity provider (its token, not a member's) asks to join the
//!   tenant the request names (`X-Tenant`). The body holds the requester's own fields of the pack's sign-up table
//!   (a name, a message); the kernel adds the provider's subject and verified email and files a request a coordinator answers.
//!   Limited per client address and per subject with the invitation redeems (`SignIn::sign_up`). Dev-token builds
//!   have no identity provider: `auth.idp_unavailable`.
//! - `GET /v1/sign-up` (k-signup-screen): the same caller and limits; answers the agency's terms version, which the
//!   requester consents to, the address of its text (`terms_url`, `null` while unpublished: no request is taken then,
//!   `identity.signup_terms_unpublished`), and the id of their own open request (`open_request`, `null` when none). It closes like a request
//!   (`identity.not_member`) and says nothing else about the agency.
//! - `POST /v1/sign-up/code` `{"channel": "email" | "sms", "address": "..."}`: sends a code to that address
//!   for the signed-in subject (kernel `identity::codes`; the dispatcher's adapters, capture outside production);
//!   answers `{}`. `POST /v1/sign-up/code/check` `{"channel", "address", "code"}` answers `{"proof"}`: a one-use proof
//!   of the address for that sign-in. Both are admitted like the sign-up (client address, subject).
//! - `POST /v1/signups/{id}/approve`: a coordinator approves an open request for a person of their reach
//!   (`{"actor_id": "<uuid>"}`); the requester signs in as that person from then on. The pack's approving command is
//!   module-only, so the generic command route never runs it without the link.
use axum::Json;
use axum::Router;
use axum::extract::{Path, State};
use axum::http::HeaderMap;
use axum::routing::post;
use kernel_api::{PortError, Reason};
use serde_json::{Value as J, json};

use crate::auth::Auth;
use crate::{Problem, Shared, ctx};

pub fn routes() -> Router<Shared> {
    Router::new()
        .route("/v1/sign-up", post(sign_up).get(status))
        .route("/v1/sign-up/code", post(code))
        .route("/v1/sign-up/code/check", post(code_check))
        .route("/v1/signups/{id}/approve", post(approve))
}

async fn sign_up(
    State(s): State<Shared>,
    h: HeaderMap,
    body: Option<Json<J>>,
) -> Result<Json<J>, Problem> {
    let Auth::Oidc(sign_in) = &s.auth else {
        return Err(Problem(PortError::Unavailable(Reason::new(
            "auth.idp_unavailable",
        ))));
    };
    // Typed by the pack's sign-up table; a pack without one answers like a tenant that takes none.
    let body = match body {
        Some(Json(j)) if !j.is_null() => j,
        _ => json!({}),
    };
    // `opened`: the agency let the requester in at once (`identity.signup_opens`); they sign in now.
    let (id, opened) = sign_in.sign_up(&s.kernel, &h, &body).await?;
    Ok(Json(json!({ "id": id.0, "opened": opened })))
}

async fn status(State(s): State<Shared>, h: HeaderMap) -> Result<Json<J>, Problem> {
    let Auth::Oidc(sign_in) = &s.auth else {
        return Err(Problem(PortError::Unavailable(Reason::new(
            "auth.idp_unavailable",
        ))));
    };
    let st = sign_in.signup_status(&s.kernel, &h).await?;
    Ok(Json(json!({
        "terms_version": st.terms_version,
        "terms_url": st.terms_url,
        "open_request": st.open_request,
    })))
}

fn text<'j>(body: &'j J, field: &str) -> Result<&'j str, Problem> {
    body.get(field).and_then(J::as_str).ok_or_else(|| {
        Problem(PortError::Invalid(
            Reason::new("field.wrong_type").with("field", field),
        ))
    })
}

fn oidc(s: &Shared) -> Result<&crate::auth::SignIn, Problem> {
    match &s.auth {
        Auth::Oidc(sign_in) => Ok(sign_in),
        _ => Err(Problem(PortError::Unavailable(Reason::new(
            "auth.idp_unavailable",
        )))),
    }
}

async fn code(
    State(s): State<Shared>,
    h: HeaderMap,
    Json(body): Json<J>,
) -> Result<Json<J>, Problem> {
    let sign_in = oidc(&s)?;
    let (channel, address) = (text(&body, "channel")?, text(&body, "address")?);
    sign_in
        .signup_code(&s.dispatcher()?, &h, channel, address)
        .await?;
    Ok(Json(json!({})))
}

async fn code_check(
    State(s): State<Shared>,
    h: HeaderMap,
    Json(body): Json<J>,
) -> Result<Json<J>, Problem> {
    let sign_in = oidc(&s)?;
    let args = (
        text(&body, "channel")?,
        text(&body, "address")?,
        text(&body, "code")?,
    );
    let proof = sign_in.signup_code_check(&s.kernel, &h, args).await?;
    Ok(Json(json!({ "proof": proof })))
}

async fn approve(
    State(s): State<Shared>,
    h: HeaderMap,
    signed: Option<axum::Extension<crate::auth::SignedIn>>,
    Path(id): Path<String>,
    Json(body): Json<J>,
) -> Result<Json<J>, Problem> {
    let c = ctx(&s, &h, signed.as_deref()).await?;
    let id = crate::records::bad_id(&id)?;
    let actor = body
        .get("actor_id")
        .and_then(J::as_str)
        .and_then(|a| a.parse::<uuid::Uuid>().ok())
        .ok_or_else(|| {
            Problem(PortError::Invalid(
                Reason::new("field.wrong_type").with("field", "actor_id"),
            ))
        })?;
    let actor = s
        .kernel
        .accept_signup(&c, id.0, actor)
        .await
        .map_err(PortError::from)?;
    Ok(Json(json!({ "actor": actor.0 })))
}
