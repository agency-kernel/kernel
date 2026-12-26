//! Inviting someone the agency has a record of (f-invites-email, kernel `identity::invite`).
//!
//! `POST /v1/people/{id}/invite` with `{ "email", "org_unit_id", "membership"?, "kind"?, "valid_hours" }`: the
//! role (`membership`: `role`, and `scope`, `children`, `groups`, `areas` as a new membership takes them) is given unless the
//! person holds it there, and the invitation goes to the address on their record, which is the one the caller
//! was shown and sends as `email`, or nothing is written (`identity.invitee_email_changed`). One unit of work, each part under the
//! caller's own rights; answers `{ "record" }`, the invitation, as the caller sees it. A user id in the body is
//! refused.
use axum::Json;
use axum::Router;
use axum::extract::{Path, State};
use axum::http::HeaderMap;
use axum::routing::post;
use kernel::PersonInvite;
use kernel_api::{PortError, Record, RecordId, Uuid, Value};
use serde::Deserialize;
use serde_json::{Value as J, json};

use crate::{Problem, Shared, ctx};

pub fn routes() -> Router<Shared> {
    Router::new().route("/v1/people/{id}/invite", post(invite))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Body {
    email: String,
    org_unit_id: Uuid,
    membership: Option<Membership>,
    kind: Option<String>,
    valid_hours: i64,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Membership {
    role: String,
    scope: Option<Vec<Uuid>>,
    children: Option<Vec<Uuid>>,
    groups: Option<Vec<Uuid>>,
    areas: Option<Vec<String>>,
}

impl Membership {
    fn fields(self) -> Record {
        let lists = [
            ("scope", self.scope.map(|v| json!(v))),
            ("children", self.children.map(|v| json!(v))),
            ("groups", self.groups.map(|v| json!(v))),
            ("areas", self.areas.map(|v| json!(v))),
        ];
        let given = lists
            .into_iter()
            .filter_map(|(k, v)| Some((k.to_string(), Value::Json(v?))));
        given
            .chain([("role".to_string(), Value::Text(self.role))])
            .collect()
    }
}

async fn invite(
    State(s): State<Shared>,
    h: HeaderMap,
    signed: Option<axum::Extension<crate::auth::SignedIn>>,
    Path(id): Path<Uuid>,
    Json(b): Json<Body>,
) -> Result<Json<J>, Problem> {
    let c = ctx(&s, &h, signed.as_deref()).await?;
    // The entity the pack keeps people in, as its messages name them.
    let people = (s.manifest.messaging.person_names.as_ref())
        .and_then(|p| s.manifest.blueprint(&p.entity))
        .ok_or_else(|| PortError::NotFound)?;
    let what = PersonInvite {
        email: b.email,
        org_unit: b.org_unit_id,
        membership: b.membership.map(Membership::fields),
        invitation: (b.kind.into_iter())
            .map(|k| ("kind".to_string(), Value::Text(k)))
            .collect(),
        inputs: Record::from([("valid_hours".to_string(), Value::Int(b.valid_hours))]),
    };
    let sent = s
        .kernel
        .invite_person(&c, &people.table, RecordId(id), &what)
        .await
        .map_err(PortError::from)?;
    Ok(Json(json!({ "record": kernel::record_json(&sent) })))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Everything sent with the role reaches the membership.
    #[test]
    fn a_role_keeps_all_that_was_sent_with_it() {
        let u = Uuid::nil();
        let sent =
            json!({ "role": "r", "scope": [u], "children": [u, u], "groups": [], "areas": ["a"] });
        let m: Membership = serde_json::from_value(sent.clone()).unwrap();
        let got: serde_json::Map<String, J> = (m.fields().into_iter())
            .map(|(k, v)| match v {
                Value::Json(j) => (k, j),
                Value::Text(t) => (k, json!(t)),
                other => panic!("{k}: {other:?}"),
            })
            .collect();
        assert_eq!(J::Object(got), sent, "part of the role is lost");
        let bare: Membership = serde_json::from_value(json!({ "role": "r" })).unwrap();
        assert_eq!(bare.fields().len(), 1, "a list nobody sent is written");
    }
}
