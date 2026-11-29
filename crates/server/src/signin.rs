//! `POST /v1/sign-in/invitations/{id}/redeem`: the first sign-in of an invited person (ADR 006, `server::auth`). The
//! caller has the identity provider's token and names the tenant (`X-Tenant`); the kernel redeems the invitation
//! (`Kernel::accept_invitation`) when the provider's verified email is the invited one, links the account to the
//! invited person, and answers who the caller now signs in as. Dev-token builds have no identity provider: the
//! route then answers `auth.idp_unavailable`. Attempts are limited per client address and per signed-in subject
//! (`identity.redeem_per_minute_*`), and the invitation is looked up before the provider's userinfo is asked.
use axum::Json;
use axum::Router;
use axum::extract::{Path, State};
use axum::http::HeaderMap;
use axum::routing::post;
use kernel_api::{PortError, Reason};
use serde_json::{Value as J, json};

use crate::auth::Auth;
use crate::records::bad_id;
use crate::{Problem, Shared};

pub fn routes() -> Router<Shared> {
    Router::new().route("/v1/sign-in/invitations/{id}/redeem", post(redeem))
}

async fn redeem(
    State(s): State<Shared>,
    h: HeaderMap,
    peer: Option<axum::Extension<axum::extract::ConnectInfo<std::net::SocketAddr>>>,
    Path(id): Path<String>,
) -> Result<Json<J>, Problem> {
    let Auth::Oidc(sign_in) = &s.auth else {
        return Err(Problem(PortError::Unavailable(Reason::new(
            "auth.idp_unavailable",
        ))));
    };
    let peer = peer.map(|axum::Extension(axum::extract::ConnectInfo(a))| a);
    let actor = sign_in.redeem(&s.kernel, &h, peer, bad_id(&id)?.0).await?;
    Ok(Json(json!({ "actor": actor.0 })))
}
