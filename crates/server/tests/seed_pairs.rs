//! A seed that holds a pair: its `records` are created straight through the kernel, before any request reaches
//! `app`, so the matching module's write check must already be registered (kmod/match-pair-by-hand made the kernel
//! refuse an engagement without it). The same path the seeded example and every pack demo use.
#![cfg(feature = "testkit")]

mod seed;

use serde_json::{Value as J, json};

#[tokio::test]
async fn a_seed_with_a_pair_in_its_records_seeds() {
    let Some((db, s)) = seed::world().await else {
        return;
    };
    let spec: J = json!({ "tenants": [{
        "key": "agency",
        "org": [["net", null, "Network"], ["north", "net", "North site"]],
        "members": [
            // The first member creates the records: a manager may make a service type and a pair.
            { "key": "manager", "role": "manager", "unit": "net", "scope": ["net"] },
            { "key": "tutor", "role": "tutor", "unit": "north" },
            { "key": "child", "role": "learner", "unit": "north" }
        ],
        "records": {
          "service_type": [
            { "key": "tutoring", "name": "Tutoring", "delivery_mode": "in_person", "needs_report": false }
          ],
          "engagement": [
            { "key": "pair", "site_id": "@north", "title": "Maths", "delivery_mode": "in_person",
              "service_type_id": "@tutoring",
              "provider_id": "@tutor", "beneficiary_id": "@child", "starts_on": "2026-09-01",
              "commitment_ends_on": "2027-06-30" }
        ] },
        "steps": []
    }]});
    let seeded = seed::seed(&db, &s, &spec).await;
    assert_eq!(
        seeded.len(),
        1,
        "SEEDED WRITE CHECKS: A SEED WITH A PAIR DOES NOT SEED"
    );
}
