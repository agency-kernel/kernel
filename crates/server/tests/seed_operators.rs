//! The seeded server's operator tokens (ADR 029): one per role, each opening the platform routes as that role and no
//! tenant route; a member's token opens no platform route.
#![cfg(feature = "testkit")]

mod seed;

use serde_json::{Value as J, json};
use server::OPERATOR_ISSUER;

const ME: &str = "/v1/platform/me";

fn spec() -> J {
    json!({
        "operators": ["platform_admin", "support", "read_only"],
        "tenants": [{
            "key": "agency",
            "org": [["net", null, "Network"]],
            "members": [{ "key": "admin", "role": "coordinator", "unit": "net", "scope": ["net"] }],
        }],
    })
}

#[tokio::test]
async fn each_seeded_operator_signs_in_as_their_role_and_only_to_the_platform() {
    let Some((db, s)) = seed::world_with_operators().await else {
        return;
    };
    let agency = seed::seed(&db, &s, &spec()).await.remove(0).1;
    let operators = seed::operators(&db, &s, &spec()).await;
    assert_eq!(operators.len(), 3, "one token per role");
    let get = async |path: &str, token: &str| {
        let (st, b) = seed::call(&s, "GET", path, token, None, None).await;
        (st, b)
    };
    for (role, token) in &operators {
        let (st, b) = get("/v1/settings", token).await;
        assert_eq!(
            (st, &b["code"]),
            (401, &json!("auth.invalid_token")),
            "A TENANT ROUTE OPEN to an operator's token"
        );
        let (st, me) = get(ME, token).await;
        assert_eq!((st, &me["role"]), (200, &json!(role)), "{me}");
        let adds = me["can"]["Tenants"]
            .as_array()
            .unwrap()
            .contains(&json!("create"));
        assert_eq!(adds, role == "platform_admin", "{me}");
    }
    assert_eq!(get("/v1/settings", agency.tok("admin")).await.0, 200);
    let (st, b) = get(ME, agency.tok("admin")).await;
    assert_eq!(
        (st, &b["code"]),
        (401, &json!("auth.invalid_token")),
        "A PLATFORM ROUTE OPEN to a member's token"
    );
    // The token alone is not enough: its subject must be a listed operator.
    let stranger = s.auth.issue_operator("stranger", 60).unwrap();
    let (_, b) = get(ME, &stranger).await;
    assert_eq!(b["code"], json!("platform.not_operator"));
    let late = s.auth.issue_operator("support", -3600).unwrap();
    assert_eq!(get(ME, &late).await.0, 401, "AN EXPIRED TOKEN is let in");
    db.drop_db().await;
}

/// Dev tokens open no operator door by themselves: a test server that did not ask for one has no platform route, even
/// for a listed operator with a well signed token.
#[tokio::test]
async fn without_being_asked_for_there_is_no_operator_door() {
    let Some((db, s)) = seed::world().await else {
        return;
    };
    db.add_operator(OPERATOR_ISSUER, "support", "support").await;
    let token = s.auth.issue_operator("support", 60).expect("token");
    let (st, b) = seed::call(&s, "GET", ME, &token, None, None).await;
    assert_eq!(
        (st, &b["code"]),
        (404, &json!("route.not_found")),
        "AN OPERATOR DOOR nobody asked for"
    );
    db.drop_db().await;
}
