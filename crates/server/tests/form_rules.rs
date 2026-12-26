//! Form rules in `/v1/meta/{entity}` (ADR 033 decision 12): each field's conditions as the caller's own roles resolve
//! them, and the relations those conditions read. The write path itself is tested in the kernel (`tests::form_rules`).
#![cfg(feature = "testkit")]
use std::sync::Arc;

use adapter_channels::CaptureChannels;
use axum::body::Body;
use axum::http::{Request, StatusCode};
use http_body_util::BodyExt;
use kernel::SystemClock;
use kernel::testkit::TestDb;
use kernel_api::{ActorId, Clock, TenantId, Uuid};
use manifest::form_rules::without_rules;
use manifest::{Manifest, Sources, tutoring_sources};
use serde_json::{Value as J, json};
use server::{AppState, DevAuth, app};
use tower::ServiceExt;

const RULES: &str = "form_rules:
  - { id: support, fields: [support_kind], visible: \"record.kind == 'learner' && record.status != 'archived'\" }
  - { id: entry, fields: [entered_on], required: \"related.manager.kind == 'staff'\" }
  - { id: months, fields: [engagement_months], applies_when: { audience: [coordinator] }, read_only: \"true\" }
  - { id: note, fields: [notes], required: \"record.last_name == 'x' && settings.wide\", settings: { wide: tenant.show_both_times } }
  - { id: start, fields: [engagement_starts_on], applies_when: { audience: [coordinator] }, settings: { most: report.section_due_days }, required: \"record.engagement_months > settings.most\" }
relations:
";
/// A condition on an input of the occurrence's cancel.
const DETAIL: &str = "        required_when: \"inputs.reason == 'other'\"\n        label: input.occurrence.cancel.detail\n";
const ASKED: &str = "        label: input.occurrence.cancel.detail
    form_rules:
      - { id: detail, fields: [detail], visible: \"inputs.reason == 'other' && related.parent != null && !settings.both\", settings: { both: tenant.show_both_times } }
      - { id: office, fields: [detail], applies_when: { audience: [coordinator] }, required: \"true\" }
";

fn pack() -> &'static Manifest {
    const PERSON: &str = "packs/tutoring/blueprints/individual.yaml";
    let mut files = tutoring_sources().files;
    for (p, text) in &mut files {
        if p.ends_with("blueprints/occurrence.yaml") {
            assert!(text.contains(DETAIL));
            *text = Box::leak(text.replacen(DETAIL, ASKED, 1).into_boxed_str());
        }
        if *p == PERSON {
            *text = Box::leak(
                without_rules(text)
                    .replacen("relations:\n", RULES, 1)
                    .into_boxed_str(),
            );
        }
    }
    Box::leak(Box::new(
        Manifest::from_sources(&Sources { files }).expect("the pack with form rules"),
    ))
}

#[tokio::test]
async fn meta_serves_the_conditions_of_the_callers_roles() {
    let Some(db) = TestDb::new().await else {
        return;
    };
    let tenant = TenantId(Uuid::new_v4());
    db.add_tenant(tenant, true).await;
    let net = Uuid::new_v4();
    db.add_org(tenant, &[(net, None)]).await;
    let test_clock = Arc::new(testkit::ControlledClock::new(Arc::new(SystemClock)));
    let clock: Arc<dyn Clock> = test_clock.clone();
    let m = pack();
    let s = Arc::new(AppState {
        kernel: Arc::new(db.kernel_on(clock.clone(), m)),
        channels: Arc::new(CaptureChannels::new()),
        clock,
        manifest: m,
        occurrence_blueprint: Arc::new(m.blueprint("occurrence").cloned().unwrap()),
        auth: DevAuth::generate().into(),
        edge: Default::default(),
        test_clock,
    });
    let (mut seen, mut commands) = (vec![], vec![]);
    for role in ["manager", "coordinator", "tutor", "learner"] {
        let who = ActorId(Uuid::new_v4());
        db.bootstrap_member(tenant, who, net, role, &[]).await;
        let token = s.auth.issue(tenant, who, 3600).unwrap();
        for (entity, out) in [("individual", &mut seen), ("occurrence", &mut commands)] {
            let req = Request::builder()
                .uri(format!("/v1/meta/{entity}"))
                .header("authorization", format!("Bearer {token}"))
                .body(Body::empty())
                .unwrap();
            let r = app(s.clone()).oneshot(req).await.unwrap();
            assert_eq!(r.status(), StatusCode::OK);
            let body = r.into_body().collect().await.unwrap().to_bytes();
            out.push(serde_json::from_slice::<J>(&body).unwrap());
        }
    }
    let form = |j: &J, f: &str| {
        let all = j["fields"].as_array().unwrap();
        all.iter().find(|x| x["name"] == f).unwrap()["form"].clone()
    };
    // What decides a field they never see is theirs to know no more than the field.
    assert_eq!(
        form(&seen[0], "notes")["required"],
        "record.last_name == 'x' && settings.wide"
    );
    assert_eq!(
        form(&seen[2], "notes"),
        J::Null,
        "FORM META INTERNAL: the rule of a field they may not see is served"
    );
    for j in &seen[..3] {
        assert_eq!(
            form(j, "support_kind"),
            json!({ "visible": "record.kind == 'learner' && record.status != 'archived'", "when_hidden": "clear" })
        );
        assert_eq!(
            form(j, "first_name"),
            J::Null,
            "a field without a rule has none"
        );
        assert_eq!(
            j["form"]["relations"],
            json!([{ "name": "manager", "entity": "individual", "on": "managed_by", "to": "id", "where": {}, "also": {} }])
        );
        assert!(j["form"]["time_zone"].is_string());
        assert_eq!(
            j["form"]["defaults"],
            json!({ "status": "active" }),
            "a create form starts from the defaults its conditions read"
        );
        assert!(
            !j["fields"].to_string().contains("audience\":"),
            "no role list is sent"
        );
    }
    // A setting is told only to a caller whose own conditions read it: a manager has no rule on `most`, a coordinator
    // never sees the notes, a tutor has neither.
    let settings =
        |js: &[J]| -> Vec<J> { js.iter().map(|j| j["form"]["settings"].clone()).collect() };
    assert_eq!(
        settings(&seen[..3]),
        [json!({ "wide": true }), json!({ "most": 2 }), json!({})],
        "FORM META SETTINGS: a value no condition of the caller reads is served"
    );
    assert_eq!(form(&seen[0], "engagement_months"), J::Null);
    assert_eq!(
        form(&seen[1], "engagement_months")["read_only"],
        "true",
        "FORM META ROLE: the rule of the caller's own role is served"
    );
    // A command's input carries its conditions too, and the entity says which relations they read.
    let shown = "inputs.reason == 'other' && related.parent != null && !settings.both";
    for (j, required) in commands.iter().zip([J::Null, json!("true")]) {
        let all = j["commands"]["cancel"]["inputs"].as_array().unwrap();
        let of = |n: &str| all.iter().find(|x| x["name"] == n).unwrap()["form"].clone();
        assert_eq!(of("detail")["visible"], shown);
        assert_eq!(of("detail")["required"], required, "FORM META INPUT ROLE");
        assert_eq!(of("reason"), J::Null);
        assert_eq!(j["form"]["relations"][0]["name"], "parent");
    }
    // The rule names no audience, so it is everyone's; its setting is for those who may run the command: in this pack a
    // tutor. A manager and a learner only view sessions, and this coordinator has no unit whose sessions to edit.
    let both = json!({ "both": true });
    assert_eq!(
        settings(&commands),
        [json!({}), json!({}), both, json!({})],
        "FORM META COMMAND: a setting only a command reads is served to who can never run it"
    );
}
