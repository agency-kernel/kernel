//! `GET /v1/me/landing` (k-landing-by-state, G-TRI-AUTH-2): where the signed-in member lands, by their roles and
//! their sign-up state, not their roles alone. The state is the member's own onboarding dossier status (ADR 032,
//! read in their own view), else `member`; the page is the first `role:state=page` pair of `identity.landing_by_state`
//! that matches one of their roles (`*`: any) and that state. No pair: `page` is null and the app keeps its own
//! landing page. The caller's own answer only, under the check of their own preferences' read (`Prefs`).
use axum::extract::State;
use axum::http::HeaderMap;
use axum::routing::get;
use axum::{Json, Router};
use kernel_api::{ConfigKey, Settings};
use serde_json::{Value as J, json};

use crate::{Problem, Shared, ctx};

/// The agency's `role:state=page` pairs.
const BY_STATE: ConfigKey = ConfigKey("identity.landing_by_state");

pub fn routes() -> Router<Shared> {
    Router::new().route("/v1/me/landing", get(landing))
}

/// `{state, page}`: the member's state and the page they land on (null: the app's own landing page).
async fn landing(
    State(s): State<Shared>,
    h: HeaderMap,
    signed: Option<axum::Extension<crate::auth::SignedIn>>,
) -> Result<Json<J>, Problem> {
    let c = ctx(&s, &h, signed.as_deref()).await?;
    let roles = s.kernel.own_roles(&c).await?;
    // a tenant with the onboarding module off onboards nobody: every member is `member`
    let state = match s
        .kernel
        .enabled_modules(&c)
        .await?
        .contains(mod_onboarding::MODULE)
    {
        true => s.onboarding(&c).await?.own(&c).await?.map(|d| d.status),
        false => None,
    };
    let state = state.unwrap_or_else(|| manifest::onboarding::NO_DOSSIER.to_string());
    let pairs = Settings::setting(&*s.kernel, &c, BY_STATE).await?;
    let pairs = pairs.as_array().into_iter().flatten().filter_map(J::as_str);
    let page = pick(pairs, &roles, &state);
    Ok(Json(json!({ "state": state, "page": page })))
}

/// The page of the first `role:state=page` pair for one of `roles` (`*`: any) and `state`. A pair of another shape
/// matches nothing.
pub fn pick<'a>(
    pairs: impl IntoIterator<Item = &'a str>,
    roles: &std::collections::BTreeSet<String>,
    state: &str,
) -> Option<&'a str> {
    pairs.into_iter().find_map(|p| {
        let (who, rest) = p.split_once(':')?;
        let (st, page) = rest.split_once('=')?;
        let who_ok = who == "*" || roles.contains(who);
        (who_ok && st == state && !page.is_empty()).then_some(page)
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn roles(r: &[&str]) -> std::collections::BTreeSet<String> {
        r.iter().map(|s| s.to_string()).collect()
    }

    #[test]
    fn the_first_pair_for_a_role_and_the_state_wins() {
        let pairs = [
            "tutor:pre_registered=page.onboarding",
            "*:pre_registered=page.welcome",
            "*:active=page.home",
        ];
        let tutor = roles(&["tutor"]);
        assert_eq!(
            pick(pairs, &tutor, "pre_registered"),
            Some("page.onboarding"),
            "LANDING: THE ROLE'S PAIR FIRST"
        );
        assert_eq!(
            pick(pairs, &roles(&["parent"]), "pre_registered"),
            Some("page.welcome"),
            "LANDING: A STAR IS ANY ROLE"
        );
        assert_eq!(
            pick(pairs, &tutor, "to_validate"),
            None,
            "LANDING: ANOTHER STATE TAKES NO PAGE"
        );
        assert_eq!(
            pick(["tutor=page.x", "tutor:member=", "nope"], &tutor, "member"),
            None,
            "LANDING: A BAD PAIR IS NOTHING"
        );
    }
}
