//! `POST /v1/sign-in/invitations/{id}/redeem`: the first sign-in of an invited person (ADR 006, `server::auth`). The
//! caller has the identity provider's token and names the tenant (`X-Tenant`); the kernel redeems the invitation
//! (`Kernel::accept_invitation`) when the provider's verified email is the invited one, links the account to the
//! invited person, and answers who the caller now signs in as. Dev-token builds have no identity provider: the
//! route then answers `auth.idp_unavailable`. Attempts are limited per client address (the edge's header) and per
//! signed-in subject (`identity.redeem_per_minute_*`), and the invitation is looked up before the provider's userinfo is
//! asked. The body may name the round of the link opened (`{ "round": 2 }`): one sent before the newest answers
//! `identity.invitation_replaced`.
//!
//! `GET /v1/sign-in/invitations/{id}?round=2` (k-page-invitation): what the link's page shows before any sign-in, so with
//! no token: `{ "from", "roles", "expires_at" }`, the unit that invites, the invitee's role codes there and the end. Never
//! an address or a person's name. Any link that would not sign its invitee in answers `identity.invitation_unusable`,
//! whatever the reason; no cache keeps an answer. It takes the attempts of the client address that a redeem takes.
use std::collections::BTreeMap;

use axum::Json;
use axum::Router;
use axum::body::Bytes;
use axum::extract::{Path, Query, State};
use axum::http::header::CACHE_CONTROL;
use axum::http::{HeaderMap, HeaderValue};
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post};
use kernel_api::{PortError, Reason};
use serde_json::{Value as J, json};

use crate::auth::Auth;
use crate::{Problem, Shared};

pub fn routes() -> Router<Shared> {
    Router::new()
        .route("/v1/sign-in/invitations/{id}/redeem", post(redeem))
        .route("/v1/sign-in/invitations/{id}", get(show))
}

/// Dead a moment later, once used, and a dead one may work again: no cache keeps the answer, a refusal included.
async fn show(
    s: State<Shared>,
    h: HeaderMap,
    id: Path<String>,
    q: Query<BTreeMap<String, String>>,
) -> Response {
    let mut answer = looked_at(s, h, id, q).await.into_response();
    let no_store = HeaderValue::from_static("no-store");
    answer.headers_mut().insert(CACHE_CONTROL, no_store);
    answer
}

async fn looked_at(
    State(s): State<Shared>,
    h: HeaderMap,
    Path(id): Path<String>,
    Query(q): Query<BTreeMap<String, String>>,
) -> Result<Json<J>, Problem> {
    let Auth::Oidc(sign_in) = &s.auth else {
        return Err(Problem(PortError::Unavailable(Reason::new(
            "auth.idp_unavailable",
        ))));
    };
    let round = q.get("round").map(String::as_str);
    let i = sign_in.shown_invitation(&s.kernel, &h, &id, round).await?;
    let until = i.expires_at.map(crate::api::rfc);
    Ok(Json(
        json!({ "from": i.from, "roles": i.roles, "expires_at": until }),
    ))
}

async fn redeem(
    State(s): State<Shared>,
    h: HeaderMap,
    Path(id): Path<String>,
    body: Bytes,
) -> Result<Json<J>, Problem> {
    let Auth::Oidc(sign_in) = &s.auth else {
        return Err(Problem(PortError::Unavailable(Reason::new(
            "auth.idp_unavailable",
        ))));
    };
    let actor = sign_in.redeem(&s.kernel, &h, &id, &body).await?;
    Ok(Json(json!({ "actor": actor.0 })))
}
