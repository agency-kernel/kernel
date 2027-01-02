//! Form rules (ADR 033) through the real write path: hidden values cleared, kept and refused, required and read-only
//! fields, whose view a condition reads with, field masks, and who is asked. Each refusal is next to the same write
//! with the condition the other way.
use kernel_api::{Cause, PortError, Reason, Record, RecordId, Records, RequestCtx, Value};
use uuid::Uuid;

use super::commands::{OCC, World, inputs, world};
use super::fixtures::*;
use crate::{Kernel, PrincipalInfo};

pub(super) const PERSON: &str = "packs/tutoring/blueprints/individual.yaml";
const CONFIG: &str = "packs/tutoring/config.yaml";
pub(super) const T: &str = "individuals";

pub(super) const RULES: &str = "form_rules:
  - { id: support, fields: [support_kind], visible: \"record.kind == 'learner'\" }
  - { id: target, fields: [hours_target], visible: \"record.support_kind == 'individual'\" }
  - { id: place_kept, fields: [department], visible: \"record.kind != 'staff'\", when_hidden: keep, read_only: \"record.status == 'suspended'\" }
  - { id: language, fields: [locale], visible: \"record.kind != 'staff'\", when_hidden: refuse }
  - { id: entry, fields: [entered_on], required: \"related.manager != null && related.manager.kind == 'staff'\" }
  - { id: meeting, fields: [engagement_starts_on], required: \"record.engagement_months > 10\" }
  - { id: months_office, fields: [engagement_months], applies_when: { audience: [coordinator] }, visible: \"record.kind == 'learner'\", when_hidden: keep }
  - { id: note, fields: [notes], required: \"record.last_name == 'Secret'\" }
relations:
";

/// The pack with `edits`, for an agency whose coordinators and tutors create people (`create.by_role`): the
/// writers of these tests, inside what the policies give them.
pub(super) fn pack_with(edits: &[(&str, &str, &str)]) -> &'static manifest::Manifest {
    const LISTED: [(&str, &str, &str); 4] = [
        (
            CONFIG,
            "teaching_roles: [",
            "teaching_roles: [tutor, coordinator, ",
        ),
        (
            CONFIG,
            "pupil_roles: [",
            "pupil_roles: [tutor, coordinator, ",
        ),
        (
            CONFIG,
            "family_roles: [",
            "family_roles: [tutor, coordinator, ",
        ),
        (
            CONFIG,
            "staff_roles: [",
            "staff_roles: [tutor, coordinator, ",
        ),
    ];
    super::commands::pack_with(&[&LISTED, edits].concat())
}

pub(super) fn text(s: &str) -> Value {
    Value::Text(s.into())
}
pub(super) fn rec(p: &[(&str, Value)]) -> Record {
    p.iter().map(|(k, v)| (k.to_string(), v.clone())).collect()
}
fn day(s: &str) -> Value {
    Value::Date(s.parse().unwrap())
}

/// `(status, "code field, ...")` of a refusal; `(0, "")` for a write that passes.
pub(super) fn answer(r: &Result<Record, PortError>) -> (u16, String) {
    let list = |r: &Reason| {
        r.clone()
            .each()
            .iter()
            .map(|x| {
                let f = x.params.get("field").and_then(|v| v.as_str());
                format!("{} {}", x.code, f.unwrap_or(""))
            })
            .collect::<Vec<_>>()
            .join(", ")
    };
    match r {
        Ok(_) => (0, String::new()),
        Err(PortError::Invalid(r)) => (422, list(r)),
        Err(PortError::Refused(r)) => (409, list(r)),
        Err(e) => (1, format!("{e:?}")),
    }
}

/// The cases both evaluators run (decision 12): this one and the renderer's. `holds` counts an error as true.
#[test]
fn the_shared_cases_hold_on_the_server() {
    let file = include_str!("../../../manifest/tests/form-rules.cases.json");
    let file: serde_json::Value = serde_json::from_str(file).unwrap();
    let cases = file["cases"].as_array().unwrap();
    assert!(cases.len() > 30);
    let cel = |j: &serde_json::Value| crate::command::cel_of(&Value::Json(j.clone()));
    let drawn_cases = std::cell::Cell::new(0);
    let wrong: Vec<&str> = cases
        .iter()
        .filter(|c| {
            let env = crate::command::Env::default()
                .with("record", cel(&c["record"]))
                .with("related", cel(&c["related"]))
                .with("settings", cel(&c["settings"]))
                .with("today", cel(&file["today"]));
            let src = c["expr"].as_str().unwrap();
            // Drawn as a tree and written back, it says the same.
            let drawn = manifest::form_rules_agency::tree(src, 1000);
            let back = drawn.map(|t| manifest::form_rules_agency::text(&t).unwrap());
            drawn_cases.set(drawn_cases.get() + usize::from(back.is_some()));
            [src, back.as_deref().unwrap_or(src)]
                .iter()
                .any(|src| env.form_holds(src) != c["holds"].as_bool().unwrap())
        })
        .map(|c| c["name"].as_str().unwrap())
        .collect();
    assert!(wrong.is_empty(), "FORM CASES: {wrong:?}");
    let drawn = drawn_cases.get();
    assert!(drawn > 30, "FORM CASES DRAWN: {drawn} of {}", cases.len());
}

pub(super) struct People {
    pub(super) w: World,
    pub(super) k: Kernel,
    pub(super) manager: RequestCtx,
}

impl People {
    pub(super) async fn new() -> Option<People> {
        let w = world().await?;
        let m = Uuid::new_v4();
        let net = vec![w.t.org.net];
        w.dir.insert(
            w.t.id,
            kernel_api::ActorId(m),
            PrincipalInfo::single("manager", net, vec![]),
        );
        let k = w.kernel(pack_with(&[(PERSON, "relations:\n", RULES)]), NOW);
        Some(People {
            manager: ctx(w.t.id, m),
            k,
            w,
        })
    }
    pub(super) fn person(&self, more: &[(&str, Value)]) -> Record {
        let mut r = rec(&[
            ("site_id", Value::Uuid(self.w.t.org.sites[0][0])),
            ("first_name", text("Ada")),
            ("last_name", text("Example")),
            ("kind", text("learner")),
            ("engagement_months", Value::Int(3)),
        ]);
        r.extend(rec(more));
        r
    }
    pub(super) async fn create(&self, more: &[(&str, Value)]) -> Result<Record, PortError> {
        self.k.create(&self.manager, T, self.person(more)).await
    }
    pub(super) async fn made(&self, more: &[(&str, Value)]) -> RecordId {
        match &self.create(more).await.expect("created")["id"] {
            Value::Uuid(id) => RecordId(*id),
            v => panic!("id {v:?}"),
        }
    }
    pub(super) async fn update_as(
        &self,
        c: &RequestCtx,
        id: RecordId,
        set: &[(&str, Value)],
    ) -> Result<Record, PortError> {
        let v = version_of(&self.w.admin, T, id.0).await;
        self.k.update(c, T, id, at_version(rec(set), v)).await
    }
    pub(super) async fn update(
        &self,
        id: RecordId,
        set: &[(&str, Value)],
    ) -> Result<Record, PortError> {
        self.update_as(&self.w.coord, id, set).await
    }
    pub(super) async fn stored(&self, id: RecordId, col: &str) -> Option<String> {
        self.w
            .admin
            .query_one(
                &format!("SELECT {col}::text FROM individuals WHERE id = $1"),
                &[&id.0],
            )
            .await
            .unwrap()
            .get(0)
    }
    pub(super) async fn put(&self, id: RecordId, set: &str) {
        self.w
            .admin
            .execute(
                &format!("UPDATE individuals SET {set} WHERE id = $1"),
                &[&id.0],
            )
            .await
            .unwrap();
    }
}

#[tokio::test]
async fn a_hidden_field_is_cleared_with_what_follows_it() {
    let Some(p) = People::new().await else {
        return;
    };
    let shown = [
        ("support_kind", text("individual")),
        ("hours_target", Value::Int(20)),
    ];
    let id = p.made(&shown).await;
    assert_eq!(p.stored(id, "hours_target").await.as_deref(), Some("20"));
    // A create that sends values for hidden fields stores none of them, and says so in its answer.
    let mut hidden = shown.to_vec();
    hidden.push(("kind", text("tutor")));
    let made = p.create(&hidden).await.expect("clear refuses nothing");
    assert_eq!(
        (&made["support_kind"], &made["hours_target"]),
        (&Value::Null, &Value::Null),
        "FORM CLEAR ON CREATE: a hidden field's value was stored"
    );
    // The preview answers the same and stores nothing; then the write clears both, the second through the first.
    let v = version_of(&p.w.admin, T, id.0).await;
    let set = at_version(rec(&[("kind", text("tutor"))]), v);
    let write = kernel_api::Write::Update {
        entity: T.into(),
        id,
        fields: set,
    };
    let seen = p.k.dry_run(&p.w.coord, vec![write]).await.expect("preview");
    assert_eq!(
        seen[0]["hours_target"],
        Value::Null,
        "FORM CLEAR CHAIN: the preview kept it"
    );
    assert_eq!(p.stored(id, "hours_target").await.as_deref(), Some("20"));
    p.update(id, &[("kind", text("tutor"))]).await.unwrap();
    assert_eq!(
        (
            p.stored(id, "support_kind").await,
            p.stored(id, "hours_target").await
        ),
        (None, None),
        "FORM CLEAR CHAIN: a field hidden by a cleared one kept its value"
    );
}

#[tokio::test]
async fn a_hidden_field_is_kept_or_refused_as_declared() {
    let Some(p) = People::new().await else {
        return;
    };
    let id = p.made(&[("department", text("12"))]).await;
    p.update(id, &[("kind", text("staff"))]).await.unwrap();
    assert_eq!(
        p.stored(id, "department").await.as_deref(),
        Some("12"),
        "FORM KEEP: a kept value was erased"
    );
    let r = p.update(id, &[("department", text("13"))]).await;
    assert_eq!(
        answer(&r),
        (422, "form.field_hidden department".into()),
        "FORM KEEP CHANGE: a hidden field was changed"
    );
    // The same value again changes nothing.
    let same = p.update(id, &[("department", text("12"))]).await;
    assert_eq!(answer(&same).0, 0);

    let id = p.made(&[("locale", text("fr"))]).await;
    let r = p.update(id, &[("kind", text("staff"))]).await;
    assert_eq!(
        answer(&r),
        (422, "form.field_hidden locale".into()),
        "FORM REFUSE: a field was hidden with its value"
    );
    let emptied = [("kind", text("staff")), ("locale", Value::Null)];
    assert_eq!(answer(&p.update(id, &emptied).await).0, 0);
}

#[tokio::test]
async fn required_and_read_only_fields_ask_the_person() {
    let Some(p) = People::new().await else {
        return;
    };
    let id = p.made(&[]).await;
    let long = [("engagement_months", Value::Int(12))];
    assert_eq!(
        answer(&p.update(id, &long).await),
        (422, "form.field_required engagement_starts_on".into()),
        "FORM REQUIRED: an empty required field was accepted"
    );
    // An error (null > 10) counts as true: the field is required, never skipped.
    let none = [("engagement_months", Value::Null)];
    assert_eq!(
        answer(&p.update(id, &none).await),
        (422, "form.field_required engagement_starts_on".into()),
        "FORM ERROR: a failed condition opened the form"
    );
    let both = [long[0].clone(), ("engagement_starts_on", day("2026-01-05"))];
    assert_eq!(answer(&p.update(id, &both).await).0, 0);
    // An old record that misses it stays editable elsewhere: the rule is checked when a write touches it.
    p.put(id, "engagement_starts_on = NULL").await;
    let other = [("first_name", text("Bea"))];
    assert_eq!(
        answer(&p.update(id, &other).await).0,
        0,
        "FORM UNTOUCHED: an unrelated edit was refused"
    );
    // A create checks every field.
    let r = p.create(&[("engagement_months", Value::Int(12))]).await;
    assert_eq!(
        answer(&r),
        (422, "form.field_required engagement_starts_on".into())
    );

    // Read-only, judged on the record as written.
    let set = [("status", text("suspended")), ("department", text("7"))];
    assert_eq!(
        answer(&p.update(id, &set).await),
        (409, "form.field_read_only department".into()),
        "FORM READ ONLY: a read-only field was changed"
    );
    // Sent again unchanged, it is no change.
    p.put(id, "department = '7'").await;
    assert_eq!(answer(&p.update(id, &set).await), (0, String::new()));
    p.put(id, "department = NULL, status = 'active'").await;
    assert_eq!(answer(&p.update(id, &set[..1]).await).0, 0);
    let back = [("status", text("active")), ("department", text("7"))];
    assert_eq!(answer(&p.update(id, &back).await).0, 0);
}

#[tokio::test]
async fn a_condition_reads_a_related_record_as_the_caller_sees_it() {
    let Some(p) = People::new().await else {
        return;
    };
    let staff = p.made(&[("kind", text("staff"))]).await;
    let r = p.create(&[("managed_by", Value::Uuid(staff.0))]).await;
    assert_eq!(
        answer(&r),
        (422, "form.field_required entered_on".into()),
        "FORM RELATED: the chosen record's attribute was not read"
    );
    // The same staff member in another tenant, or out of the caller's reach, reads as nobody: no refusal tells it.
    let id = p.made(&[]).await;
    let near = p.w.coord;
    p.w.dir.insert(
        p.w.t.id,
        near.actor,
        PrincipalInfo::single("coordinator", vec![p.w.t.org.sites[0][0]], vec![]),
    );
    p.put(id, &format!("managed_by = '{}'", staff.0)).await;
    let empty = [("entered_on", Value::Null)];
    assert_eq!(answer(&p.update(id, &empty).await).0, 422, "seen: required");
    p.put(staff, &format!("site_id = '{}'", p.w.t.org.sites[2][0]))
        .await;
    assert_eq!(
        answer(&p.update(id, &empty).await),
        (0, String::new()),
        "FORM RELATED HIDDEN: a record out of reach decided a condition"
    );
}

#[tokio::test]
async fn a_role_is_asked_its_own_fields_and_erases_nothing() {
    let Some(p) = People::new().await else {
        return;
    };
    let id = p.made(&[]).await;
    p.update(id, &[("kind", text("tutor"))]).await.unwrap();
    assert_eq!(
        p.stored(id, "engagement_months").await.as_deref(),
        Some("3")
    );
    let months = [("engagement_months", Value::Int(6))];
    assert_eq!(
        answer(&p.update(id, &months).await),
        (422, "form.field_hidden engagement_months".into()),
        "FORM ROLE: the rule of the caller's role was not applied"
    );
    let r = p.update_as(&p.manager, id, &months).await;
    assert_eq!(
        answer(&r),
        (0, String::new()),
        "no rule hides it from a manager"
    );
}

/// Someone who may not see an internal field gets one answer for a write its rule reads, whatever the field holds.
#[tokio::test]
async fn a_rule_on_an_internal_field_tells_nothing() {
    let Some(p) = People::new().await else {
        return;
    };
    let me = p.w.tutor.actor.0;
    let id = p.made(&[]).await;
    p.put(id, &format!("actor_id = '{me}', kind = 'tutor'"))
        .await;
    p.w.dir.insert(
        p.w.t.id,
        p.w.tutor.actor,
        PrincipalInfo {
            roles: vec!["tutor".into()],
            units: [("tutor".to_string(), vec![p.w.t.org.sites[0][0]])].into(),
            ..Default::default()
        },
    );
    let phone = [("phone", text("+33100000000"))];
    let r = p.update_as(&p.w.tutor, id, &phone).await;
    assert_eq!(
        answer(&r),
        (0, String::new()),
        "their own phone is theirs to change"
    );
    for held in ["NULL", "'x'"] {
        p.put(id, &format!("notes = {held}")).await;
        let r = p
            .update_as(&p.w.tutor, id, &[("last_name", text("Secret"))])
            .await;
        assert_eq!(
            answer(&r),
            (409, "field.hidden notes".into()),
            "FORM MASK: a rule answered from an internal field ({held})"
        );
    }
}

/// The same on a create, where the mask is decided on the inserted row: the form's refusal waits for it.
#[tokio::test]
async fn a_create_answers_the_field_mask_before_the_form() {
    let Some(w) = world().await else {
        return;
    };
    const POLICIES: &str = "packs/tutoring/access/policies.cedar";
    const AT: &str = "@id(\"self-profile-tutor\")";
    let grant = format!(
        "@id(\"test-tutor-creates\")\npermit (principal in Role::\"tutor\", action in [Action::\"create\", Action::\"view\"], resource is Individual)\nwhen {{ resource.tenant == principal.tenant }};\n@id(\"test-tutor-sees-units\")\npermit (principal in Role::\"tutor\", action == Action::\"view\", resource is OrgUnitRecord)\nwhen {{ resource.tenant == principal.tenant }};\n{AT}"
    );
    let m = pack_with(&[(PERSON, "relations:\n", RULES), (POLICIES, AT, &grant)]);
    let policies = crate::access::AccessEngine::from_manifest(m).expect("policies");
    let k = w.db.kernel_under(w.dir.clone(), NOW, m, policies);
    let make = |last: &str| {
        let mut r = rec(&[
            ("site_id", Value::Uuid(w.t.org.sites[0][0])),
            ("first_name", text("Ada")),
            ("last_name", text(last)),
            ("kind", text("learner")),
        ]);
        r.insert("engagement_months".into(), Value::Int(3));
        k.create(&w.tutor, T, r)
    };
    assert_eq!(
        answer(&make("Secret").await),
        (
            409,
            // The form reads the hidden notes; the person rules read only fields this create leaves empty (birth
            // date, exit reason, postal code), which count for nothing.
            "field.hidden notes".into()
        ),
        "FORM MASK ON CREATE: the form answered before the field mask"
    );
}

/// Who may change a person and reads their contacts, but not the rest of what is internal: a write's answer shows the
/// contacts as a read does, and a contact is not theirs to change.
#[tokio::test]
async fn a_contact_is_read_and_not_written() {
    let Some(w) = world().await else {
        return;
    };
    const POLICIES: &str = "packs/tutoring/access/policies.cedar";
    const AT: &str = "@id(\"self-profile-tutor\")";
    let grant = format!(
        "@id(\"test-tutor-edits\")\npermit (principal in Role::\"tutor\", action in [Action::\"view\", Action::\"edit\", Action::\"view_contact\"], resource is Individual)\nwhen {{ resource.tenant == principal.tenant }};\n{AT}"
    );
    let m = pack_with(&[(POLICIES, AT, &grant)]);
    let policies = crate::access::AccessEngine::from_manifest(m).expect("policies");
    let k = w.db.kernel_under(w.dir.clone(), NOW, m, policies);
    let id = Uuid::now_v7();
    w.admin
        .batch_execute(&format!(
            "INSERT INTO individuals (tenant_id, id, site_id, first_name, last_name, kind, email, phone, notes) \
             VALUES ('{}', '{id}', '{}', 'Ada', 'Example', 'learner', 'ada@example.test', '+33600000001', 'a note')",
            w.t.id.0, w.t.org.sites[0][0]
        ))
        .await
        .unwrap();
    let set = async |f: &str, v: &str| {
        let version = version_of(&w.admin, T, id).await;
        let r = at_version(rec(&[(f, text(v))]), version);
        k.update(&w.tutor, T, RecordId(id), r).await
    };
    let r = set("first_name", "Ida").await;
    assert_eq!(answer(&r), (0, String::new()));
    let r = r.unwrap();
    let got = ["email", "phone", "notes"].map(|f| r[f].clone());
    let want = [text("ada@example.test"), text("+33600000001"), Value::Null];
    assert_eq!(got, want, "THE WRITE'S ANSWER");
    let r = set("phone", "+33600000009").await;
    // The pack's rule on contacts reads both.
    let hidden = (409, "field.hidden email, field.hidden phone".into());
    assert_eq!(answer(&r), hidden, "A CONTACT THEY ONLY READ");
}

const STATED: &str = "form_rules:
  - { id: support, fields: [support_kind], visible: \"record.kind == 'learner'\" }
  - { id: state, fields: [status], visible: \"record.kind != 'guardian'\" }
  - { id: town, fields: [city], visible: \"record.kind == 'learner'\", required: \"record.status != 'archived'\", read_only: \"record.department == 'fixed'\" }
  - { id: follower, fields: [managed_by], visible: \"record.kind == 'learner'\" }
  - { id: entry, fields: [entered_on], required: \"related.manager != null\" }
  - { id: end, fields: [exited_on], required: \"record.department == today\" }
relations:
";

/// What ADR 033 states of a hidden field, and of what a write does not touch.
#[tokio::test]
async fn a_hidden_field_asks_nothing_and_an_unrelated_edit_erases_nothing() {
    let Some(mut p) = People::new().await else {
        return;
    };
    p.k =
        p.w.kernel(pack_with(&[(PERSON, "relations:\n", STATED)]), NOW);
    // Hidden, it is neither required nor read-only: its value is cleared, and nobody is refused over it.
    let hidden = p.create(&[("kind", text("tutor"))]).await;
    assert_eq!(
        answer(&hidden),
        (0, String::new()),
        "FORM HIDDEN ASKS: a hidden field was required"
    );
    let id = p.made(&[("kind", text("tutor"))]).await;
    let fixed = [("department", text("fixed")), ("city", text("Lyon"))];
    assert_eq!(
        answer(&p.update(id, &fixed).await),
        (0, String::new()),
        "FORM HIDDEN ASKS: a hidden field was read-only"
    );
    assert_eq!(p.stored(id, "city").await, None);
    // Shown again by the field its `visible` reads, it is asked.
    assert_eq!(
        answer(&p.update(id, &[("kind", text("learner"))]).await),
        (422, "form.field_required city".into()),
        "FORM SHOWN AGAIN: a field shown by the write was not asked"
    );

    // An old record holding a hidden value keeps it through an edit of something else.
    p.put(id, "support_kind = 'individual'").await;
    let other = p.update(id, &[("first_name", text("Bea"))]).await;
    assert_eq!(answer(&other), (0, String::new()));
    assert_eq!(
        p.stored(id, "support_kind").await.as_deref(),
        Some("individual"),
        "FORM UNTOUCHED VALUE: an unrelated edit erased a hidden value"
    );

    // A field that is not nullable goes back to its declared default.
    let id = p
        .made(&[("city", text("Paris")), ("status", text("suspended"))])
        .await;
    let r = p.update(id, &[("kind", text("guardian"))]).await;
    assert_eq!(
        (answer(&r), p.stored(id, "status").await.as_deref()),
        ((0, String::new()), Some("active")),
        "FORM CLEAR DEFAULT: a cleared field did not take its default"
    );

    // The key of a related record cleared by the same write: the record is no longer there to ask for anything.
    let staff = p.made(&[("kind", text("staff"))]).await;
    let id = p.made(&[("city", text("Paris"))]).await;
    p.put(id, &format!("managed_by = '{}'", staff.0)).await;
    let entry = [("entered_on", Value::Null)];
    assert_eq!(answer(&p.update(id, &entry).await).0, 422);
    let gone = [("kind", text("tutor")), ("entered_on", Value::Null)];
    assert_eq!(
        answer(&p.update(id, &gone).await),
        (0, String::new()),
        "FORM CLEARED KEY: a condition read the record of a cleared key"
    );
}

/// `today` is the tenant's day: 13:33 in UTC is the next one at UTC+14.
#[tokio::test]
async fn today_is_the_tenants_day() {
    let Some(mut p) = People::new().await else {
        return;
    };
    p.k =
        p.w.kernel(pack_with(&[(PERSON, "relations:\n", STATED)]), NOW);
    let id = p.made(&[("kind", text("tutor"))]).await;
    p.w.admin
        .execute(
            "INSERT INTO public.config_values (tenant_id, id, key, value) VALUES ($1, $2, 'tenant.time_zone', $3)",
            &[&p.w.t.id.0, &Uuid::new_v4(), &serde_json::json!("Pacific/Kiritimati")],
        )
        .await
        .unwrap();
    let on = async |day: &str| answer(&p.update(id, &[("department", text(day))]).await);
    assert_eq!(on("2026-09-21").await, (0, String::new()), "FORM TODAY");
    assert_eq!(
        on("2026-09-22").await,
        (422, "form.field_required exited_on".into()),
        "FORM TODAY: not the tenant's day"
    );
}

/// What each agency asks is its own setting: the tenant's value decides, on the next write.
#[tokio::test]
async fn a_condition_reads_the_tenants_settings() {
    const SET: &str = "form_rules:
  - { id: long, fields: [engagement_starts_on], settings: { most: report.section_due_days }, required: \"record.engagement_months > settings.most\" }
  - { id: town, fields: [city], settings: { kinds: report.section_roles }, visible: \"record.kind in settings.kinds\" }
relations:
";
    const FROM: &str = "        required_when: \"inputs.reason == 'other'\"
        label: input.occurrence.cancel.detail
";
    const TO: &str = "        label: input.occurrence.cancel.detail
    form_rules:
      - { id: detail, fields: [detail], settings: { most: report.section_due_days }, required: \"settings.most > 5\" }
";
    let Some(mut p) = People::new().await else {
        return;
    };
    p.k = p.w.kernel(
        pack_with(&[(PERSON, "relations:\n", SET), (OCC, FROM, TO)]),
        NOW,
    );
    let set = async |key: &str, v: serde_json::Value| {
        p.w.admin
            .execute(
                "INSERT INTO public.config_values (tenant_id, id, key, value) VALUES ($1, $2, $3, $4)",
                &[&p.w.t.id.0, &Uuid::new_v4(), &key, &v],
            )
            .await
            .unwrap();
    };
    let cancel = async || {
        let id = p.w.occ("Maths").await;
        let i = inputs(&[("reason", "other")]);
        let c = &p.w.coord;
        let r =
            p.k.command(c, "occurrences", id, "cancel", i, Record::new());
        answer(&r.await)
    };
    let nice = [("city", text("Nice"))];
    // The declared defaults: 2 months, no kind.
    assert_eq!(
        answer(&p.create(&nice).await),
        (422, "form.field_required engagement_starts_on".into())
    );
    assert_eq!(cancel().await, (0, String::new()));
    set("report.section_due_days", serde_json::json!(6)).await;
    assert_eq!(
        cancel().await,
        (422, "form.field_required detail".into()),
        "FORM SETTING INPUT: the tenant's value did not decide an input"
    );
    let id = p.made(&nice).await;
    assert_eq!(
        p.stored(id, "city").await,
        None,
        "no kind has a town by default"
    );
    set("report.section_roles", serde_json::json!(["learner"])).await;
    let id = p.made(&nice).await;
    assert_eq!(
        p.stored(id, "city").await.as_deref(),
        Some("Nice"),
        "FORM SETTING LIST: the tenant's list did not decide"
    );
}

/// A write whose cleared field sets off a rule on an internal field: one answer, whatever that field holds.
#[tokio::test]
async fn a_cleared_field_sets_off_no_rule_that_tells() {
    let Some(w) = world().await else {
        return;
    };
    const POLICIES: &str = "packs/tutoring/access/policies.cedar";
    const AT: &str = "@id(\"self-profile-tutor\")";
    const FORM: &str = "form_rules:\n  - { id: support, fields: [support_kind], visible: \"record.department == 'North'\" }\nrelations:\n";
    const RULE: &str = "\nrules:\n  - { require: \"record.support_kind != null || record.notes == null\", refused: individual.name_too_short, on_set: [support_kind] }\n";
    let grant = format!(
        "@id(\"test-tutor-edits\")\npermit (principal in Role::\"tutor\", action in [Action::\"edit\", Action::\"view\"], resource is Individual)\nwhen {{ resource.tenant == principal.tenant }};\n{AT}"
    );
    let of = |form: &str| {
        let m = pack_with(&[
            (PERSON, "relations:\n", form),
            (PERSON, "\nrules:\n", RULE),
            (POLICIES, AT, &grant),
        ]);
        let policies = crate::access::AccessEngine::from_manifest(m).expect("policies");
        w.db.kernel_under(w.dir.clone(), NOW, m, policies)
    };
    let (plain, k) = (of("relations:\n"), of(FORM));
    let id = Uuid::new_v4();
    w.admin
        .execute(
            "INSERT INTO individuals (tenant_id, id, site_id, first_name, last_name, kind, status, department, support_kind) \
             VALUES ($1, $2, $3, 'Ada', 'Example', 'learner', 'active', 'North', 'individual')",
            &[&w.t.id.0, &id, &w.t.org.sites[0][0]],
        )
        .await
        .unwrap();
    for held in ["NULL", "'x'"] {
        let q = format!(
            "UPDATE individuals SET notes = {held}, department = 'North', support_kind = 'individual' WHERE id = $1"
        );
        w.admin.execute(&q, &[&id]).await.unwrap();
        for (k, want) in [
            (&k, (409, "field.hidden notes".to_string())),
            (&plain, (0, String::new())),
        ] {
            let v = version_of(&w.admin, T, id).await;
            let set = at_version(rec(&[("department", text("South"))]), v);
            assert_eq!(
                answer(&k.update(&w.tutor, T, RecordId(id), set).await),
                want,
                "FORM MASK OF A CLEARED FIELD: notes = {held}"
            );
        }
    }
}

/// A related record whose module is off for the tenant reads as nobody, like the module's own routes. The loader
/// refuses a relation to a module its entity does not need, so the pack is changed after it loaded.
#[tokio::test]
async fn a_related_record_of_an_off_module_reads_as_null() {
    let Some(w) = world().await else {
        return;
    };
    const SITE: &str = "form_rules:
  - { id: class, fields: [class_name], required: \"record.status != 'planned' && related.place != null\" }
relations:
  place: { entity: org_unit, on: site_id }
";
    let mut m = pack_with(&[(OCC, "relations:\n", SITE)]).clone();
    let roster = m.modules.iter_mut().find(|x| x.id == "roster");
    roster
        .expect("module")
        .provides
        .entities
        .push("org_unit".into());
    let id = w.occ("Maths").await;
    for (on, want) in [
        (
            vec!["scheduling", "roster"],
            (422, "form.field_required class_name".to_string()),
        ),
        (vec!["scheduling"], (0, String::new())),
    ] {
        m.pack_config
            .insert("modules.enabled".into(), serde_json::json!(on));
        let k = w.db.kernel_for(w.dir.clone(), NOW, &m);
        let i = inputs(&[("reason", "site_closed")]);
        let r = k
            .command(&w.coord, "occurrences", id, "cancel", i, Record::new())
            .await;
        assert_eq!(
            answer(&r),
            want,
            "FORM RELATED MODULE: a record of an off module was read ({on:?})"
        );
    }
}

const ON_STATUS: &str = "form_rules:
  - { id: class, fields: [class_name], required: \"record.status != 'planned'\" }
  - { id: cost, fields: [staff_fte], visible: \"record.status == 'planned'\" }
  - { id: own, fields: [overridden], read_only: \"record.status == 'cancelled'\" }
relations:
";

/// A command is held to the rules on the record as it leaves it; a timer is asked nothing, and clears like anyone.
#[tokio::test]
async fn a_command_and_a_timer_follow_the_rules() {
    let Some(w) = world().await else {
        return;
    };
    let k = w.kernel(pack_with(&[(OCC, "relations:\n", ON_STATUS)]), NOW);
    let cancel = |id| {
        let i = inputs(&[("reason", "site_closed")]);
        k.command(&w.coord, "occurrences", id, "cancel", i, Record::new())
    };
    let get = async |id: RecordId, col: &str| -> Option<String> {
        let q = format!("SELECT {col}::text FROM occurrences WHERE id = $1");
        w.admin.query_one(&q, &[&id.0]).await.unwrap().get(0)
    };
    let set = async |id: RecordId, set: &str| {
        let q = format!("UPDATE occurrences SET {set} WHERE id = $1");
        w.admin.execute(&q, &[&id.0]).await.unwrap();
    };
    let id = w.occ("Maths").await;
    set(id, "staff_fte = 5").await;
    assert_eq!(
        answer(&cancel(id).await),
        (422, "form.field_required class_name".into()),
        "FORM COMMAND: a command left a required field empty"
    );
    assert_eq!(get(id, "staff_fte").await.as_deref(), Some("5"));
    set(id, "class_name = 'A'").await;
    // What the command sets itself (`overridden`, read-only once cancelled) is not the caller's change.
    assert_eq!(
        answer(&cancel(id).await),
        (0, String::new()),
        "FORM COMMAND SET: the caller was refused for what the command sets"
    );
    assert_eq!(get(id, "overridden").await.as_deref(), Some("true"));
    assert_eq!(get(id, "staff_fte").await, None, "the command clears");

    let id = w.occ("Later").await;
    set(id, "staff_fte = 5").await;
    let timer = RequestCtx::system(w.t.id, Cause::Timer);
    let v = version_of(&w.admin, "occurrences", id.0).await;
    let go = at_version(rec(&[("status", text("in_progress"))]), v);
    assert_eq!(
        answer(&k.update(&timer, "occurrences", id, go).await),
        (0, String::new()),
        "FORM TIMER: a timer was asked for an answer"
    );
    assert_eq!(
        get(id, "staff_fte").await,
        None,
        "FORM TIMER CLEARS: a timer's write kept a hidden value"
    );
}

/// What a rule clears is changed by the write: the locks and the edit check see it, and so do the automations.
#[tokio::test]
async fn a_cleared_field_is_a_changed_field() {
    let Some(w) = world().await else {
        return;
    };
    const FORM: &str = "form_rules:\n  - { id: support, fields: [support_kind], visible: \"record.kind == 'learner'\" }\nrelations:\n";
    const LOCK: &str = "\nlocks:\n  - { fields: [support_kind], when: \"record.last_name == 'Locked'\", refused: individual.kind_locked_while_linked }\n";
    let k = w.kernel(
        pack_with(&[(PERSON, "relations:\n", FORM), (PERSON, "\nlocks:\n", LOCK)]),
        NOW,
    );
    for (name, want, left) in [
        (
            "Locked",
            (
                409,
                "individual.kind_locked_while_linked support_kind".to_string(),
            ),
            Some("individual".to_string()),
        ),
        ("Example", (0, String::new()), None),
    ] {
        let id = Uuid::new_v4();
        w.admin
            .execute(
                "INSERT INTO individuals (tenant_id, id, site_id, first_name, last_name, kind, status, support_kind) \
                 VALUES ($1, $2, $3, 'Ada', $4, 'learner', 'active', 'individual')",
                &[&w.t.id.0, &id, &w.t.org.sites[0][0], &name],
            )
            .await
            .unwrap();
        let v = version_of(&w.admin, T, id).await;
        let set = at_version(rec(&[("kind", text("tutor"))]), v);
        let r = k.update(&w.coord, T, RecordId(id), set).await;
        assert_eq!(answer(&r), want, "FORM CLEARED LOCK: {name}");
        let q = "SELECT support_kind FROM individuals WHERE id = $1";
        let stored: Option<String> = w.admin.query_one(q, &[&id]).await.unwrap().get(0);
        assert_eq!(stored, left, "FORM CLEARED LOCK: {name}");
    }

    const AUTOS: &str = "packs/tutoring/automations.yaml";
    const ON_FTE: &str = "automations:\n  - id: fte_cleared\n    version: 1\n    label: automation.requested_cancellation\n    run_as: planning\n    trigger: { record_changed: { entity: occurrence, fields: [staff_fte] } }\n    actions:\n      - command: { name: cancel, inputs: { reason: beneficiary_unavailable } }\n";
    const SHORT: &str = "form_rules:\n  - { id: cost, fields: [staff_fte], visible: \"record.title == 'Maths'\" }\nrelations:\n";
    let m = pack_with(&[
        (OCC, "relations:\n", SHORT),
        (AUTOS, "automations:\n", ON_FTE),
    ]);
    let k = w.kernel(m, NOW);
    let id = w.occ("Maths").await;
    let q = "UPDATE occurrences SET staff_fte = 5 WHERE id = $1";
    w.admin.execute(q, &[&id.0]).await.unwrap();
    for (title, jobs) in [("Maths", 0i64), ("Chess", 1)] {
        let v = version_of(&w.admin, "occurrences", id.0).await;
        let set = at_version(rec(&[("title", text(title))]), v);
        let r = k.update(&w.coord, "occurrences", id, set).await;
        assert_eq!(answer(&r), (0, String::new()), "FORM CLEARED EVENT");
        let q = "SELECT count(*) FROM jobs WHERE tenant_id = $1 AND flow = 'fte_cleared'";
        let planned: i64 = w.admin.query_one(q, &[&w.t.id.0]).await.unwrap().get(0);
        assert_eq!(planned, jobs, "FORM CLEARED EVENT: {title}");
    }
}

/// A condition on a file reads the one this write brings (a port's value), not the one before it.
#[tokio::test]
async fn a_condition_reads_the_file_a_port_writes() {
    const PARTNER: &str = "packs/tutoring/blueprints/partner.yaml";
    const FORM: &str = "form_rules:\n  - { id: why, fields: [notes], visible: \"record.agreement == null\" }\nrelations:\n";
    let Some(p) = People::new().await else {
        return;
    };
    let k =
        p.w.kernel(pack_with(&[(PARTNER, "relations:\n", FORM)]), NOW);
    let club = rec(&[
        ("kind", text("partner")),
        ("name", text("A club")),
        ("notes", text("Not signed yet")),
    ]);
    let made = k
        .create(&p.manager, "partners", club)
        .await
        .expect("partner");
    let Value::Uuid(id) = made["id"] else {
        panic!("no id")
    };
    assert_eq!(made["notes"], text("Not signed yet"));
    let meta = serde_json::json!({ "name": "a.pdf", "type": "pdf", "size": 9, "sha256": "00" });
    let file = rec(&[("agreement", Value::Json(meta.clone()))]);
    let v = version_of(&p.w.admin, "partners", id).await;
    let at = at_version(Record::new(), v);
    let r = k
        .k_update_as(&p.manager, "partners", RecordId(id), at, file)
        .await
        .expect("the port's write");
    assert_eq!(r["agreement"], Value::Json(meta), "the file is written");
    assert_eq!(
        r["notes"],
        Value::Null,
        "FORM PORT VALUE: judged on the old file"
    );
}

/// A command's inputs (ADR 033 decisions 1 and 5): what a rule hides is dropped before anything reads or keeps it, with
/// the input that follows it, or refused; what it asks a person for must be given, on the record as it is now.
#[tokio::test]
async fn a_commands_inputs_follow_its_form_rules() {
    const FROM: &str = "        required_when: \"inputs.reason == 'other'\"
        label: input.occurrence.cancel.detail
";
    const TO: &str = "        label: input.occurrence.cancel.detail
      - { name: next_step, type: text, label: input.occurrence.cancel.detail }
      - { name: call, type: text, label: input.occurrence.cancel.detail }
    form_rules:
      - { id: detail, fields: [detail], visible: \"inputs.reason == 'other'\", required: \"record.title == 'Maths'\" }
      - { id: next, fields: [next_step], visible: \"inputs.detail != null\" }
      - { id: call, fields: [call], visible: \"inputs.reason != 'site_closed'\", when_hidden: refuse }
";
    let Some(w) = world().await else {
        return;
    };
    let k = w.kernel(pack_with(&[(OCC, FROM, TO)]), NOW);
    let run = async |title: &str, i: &[(&str, &str)]| {
        let id = w.occ(title).await;
        let c = &w.coord;
        let r = k.command(c, "occurrences", id, "cancel", inputs(i), Record::new());
        let r = answer(&r.await);
        let kept: Option<String> = w
            .admin
            .query_opt(
                "SELECT inputs::text FROM trail WHERE record_id = $1 AND action = 'cancel'",
                &[&id.0],
            )
            .await
            .unwrap()
            .and_then(|r| r.get(0));
        (r.0, r.1, kept.unwrap_or_default())
    };
    let ok = |kept: &str| (0, String::new(), kept.to_string());
    let no = |why: &str| (422, why.to_string(), String::new());
    assert_eq!(
        run(
            "Maths",
            &[
                ("reason", "site_closed"),
                ("detail", "x"),
                ("next_step", "y")
            ]
        )
        .await,
        ok("{\"reason\": \"site_closed\"}"),
        "FORM INPUT CLEAR: a hidden input was kept, or one that follows it"
    );
    assert_eq!(
        run("Maths", &[("reason", "other")]).await,
        no("form.field_required detail"),
        "FORM INPUT REQUIRED: a shown input was not asked for"
    );
    assert_eq!(
        run("French", &[("reason", "other")]).await,
        ok("{\"reason\": \"other\"}"),
        "FORM INPUT RECORD: the condition reads the record"
    );
    let full = [
        ("reason", "other"),
        ("detail", "x"),
        ("next_step", "y"),
        ("call", "z"),
    ];
    let (st, _, kept) = run("Maths", &full).await;
    assert_eq!(st, 0);
    for v in [
        "\"detail\": \"x\"",
        "\"next_step\": \"y\"",
        "\"call\": \"z\"",
    ] {
        assert!(kept.contains(v), "a shown input is kept: {kept}");
    }
    assert_eq!(
        run("Maths", &[("reason", "site_closed"), ("call", "z")]).await,
        no("form.field_hidden call"),
        "FORM INPUT REFUSE: a hidden input was taken"
    );
}

/// A create checks the related reads of every record rule (each runs on a create), `on_set` or not: here a probe
/// rule set off by `exit_reason`, which the create leaves empty, reads the internal `notes` of the people of the new
/// row's site (a relation keyed on `site_id`, which the create gives). A tutor who may see the internal fields of the
/// row they create but not those of the others is refused `field.hidden`, so no refusal tells what a note holds.
#[tokio::test]
async fn a_create_checks_the_related_reads_of_every_rule() {
    let Some(w) = world().await else {
        return;
    };
    const POLICIES: &str = "packs/tutoring/access/policies.cedar";
    const AT: &str = "@id(\"self-profile-tutor\")";
    let grant = format!(
        "@id(\"test-tutor-creates\")\npermit (principal in Role::\"tutor\", action in [Action::\"create\", Action::\"view\"], resource is Individual)\nwhen {{ resource.tenant == principal.tenant }};\n@id(\"test-tutor-own-staff\")\npermit (principal in Role::\"tutor\", action == Action::\"view_internal\", resource is Individual)\nwhen {{ resource.tenant == principal.tenant && resource.kind == \"staff\" }};\n@id(\"test-tutor-sees-units\")\npermit (principal in Role::\"tutor\", action == Action::\"view\", resource is OrgUnitRecord)\nwhen {{ resource.tenant == principal.tenant }};\n{AT}"
    );
    const PEOPLE: &str =
        "relations:\n  site_people: { entity: individual, on: site_id, to: site_id, many: true }\n";
    const PROBE: &str = "\nrules:\n  - { require: \"related.site_people.all(p, p.notes != 'secret')\", refused: individual.other_with_choice, on_set: [exit_reason] }\n";
    let m = pack_with(&[
        (PERSON, "relations:\n", PEOPLE),
        (PERSON, "\nrules:\n", PROBE),
        (POLICIES, AT, &grant),
    ]);
    let policies = crate::access::AccessEngine::from_manifest(m).expect("policies");
    let k = w.db.kernel_under(w.dir.clone(), NOW, m, policies);
    w.admin
        .execute(
            "INSERT INTO individuals (tenant_id, id, site_id, first_name, last_name, kind, status, notes) \
             VALUES ($1, $2, $3, 'Ada', 'Example', 'learner', 'active', 'secret')",
            &[&w.t.id.0, &Uuid::new_v4(), &w.t.org.sites[0][0]],
        )
        .await
        .unwrap();
    let r = rec(&[
        ("site_id", Value::Uuid(w.t.org.sites[0][0])),
        ("first_name", text("Bo")),
        ("last_name", text("Staff")),
        ("kind", text("staff")),
    ]);
    let (_, why) = answer(&k.create(&w.tutor, T, r).await);
    assert!(
        why.contains("field.hidden site_people.notes"),
        "a create checks the related reads of a rule whose on_set it leaves empty: {why}"
    );
}
