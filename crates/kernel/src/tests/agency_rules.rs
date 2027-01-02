//! The form rules an agency writes, through the real write path (ADR 033 decisions 14 to 20): they join the pack's and
//! only narrow, bind who can answer, and one that no longer passes leaves records writable.
use kernel_api::{PortError, Records, Value};
use serde_json::{Value as J, json};
use uuid::Uuid;

use super::commands::{OCC, inputs};
use super::fixtures::*;
use super::form_rules::{PERSON, People, RULES, T, answer, pack_with, rec, text};
use crate::agency_rules::Sends;
use crate::{PrincipalInfo, automations};

const KEY: &str = crate::agency_rules::KEY.0;
const OPEN: (&str, &str, &str) = (
    PERSON,
    "tenant_fields: open\n",
    "agency_rules: open\ntenant_fields: open\n",
);

/// Sessions take an agency's rules too, once their writes are listed.
const SESSIONS: [(&str, &str, &str); 2] = [
    (
        OCC,
        "generic_api: true\n",
        "agency_rules: open\ngeneric_api: true\n",
    ),
    (
        OCC,
        "create: { module_only: true }\nupdate: { module_only: true }\n",
        "create: { module_only: true, fields: [class_name] }\nupdate: { module_only: true, fields: [class_name] }\n",
    ),
];

/// The people of the form rule tests, in a pack that takes an agency's rules on them.
pub(super) async fn open(more: &[(&str, &str, &str)]) -> Option<People> {
    open_with(RULES, more).await
}

async fn open_with(rules: &str, more: &[(&str, &str, &str)]) -> Option<People> {
    let mut p = People::new().await?;
    let edits = [&[(PERSON, "relations:\n", rules), OPEN], more].concat();
    p.k = p.w.kernel(pack_with(&edits), NOW);
    Some(p)
}

pub(super) fn on(id: &str, field: &str, more: J) -> J {
    let mut r = json!({ "id": id, "entity": "individual", "fields": [field] });
    r.as_object_mut()
        .unwrap()
        .extend(more.as_object().unwrap().clone());
    r
}

/// Stores `set` as it is, whatever a save would say: what a pack upgrade may leave.
pub(super) async fn store(p: &People, set: J) {
    let q = "INSERT INTO public.config_values (tenant_id, id, key, value) VALUES ($1, $2, $3, $4)";
    let old = "DELETE FROM public.config_values WHERE tenant_id = $1 AND key = $2";
    p.w.admin.execute(old, &[&p.w.t.id.0, &KEY]).await.unwrap();
    let with: [&(dyn tokio_postgres::types::ToSql + Sync); 4] =
        [&p.w.t.id.0, &Uuid::new_v4(), &KEY, &set];
    p.w.admin.execute(q, &with).await.unwrap();
}

/// The check of a save, with the fields the agency added.
pub(super) async fn saved(p: &People, set: &J) -> Result<(), crate::KernelError> {
    let s = p.k.open(&p.manager, false).await.unwrap();
    let own = p.k.own_fields(&s, &p.manager, set).await?;
    p.k.check_agency_rules(set, &own)
}

/// Stores a set that passes its check.
pub(super) async fn rules(p: &People, set: J) {
    saved(p, &set).await.unwrap_or_else(|e| panic!("{e:?}"));
    store(p, set).await;
}

pub(super) fn passes() -> (u16, String) {
    (0, String::new())
}

#[tokio::test]
async fn an_agencys_rule_only_narrows_what_the_pack_says() {
    let Some(p) = open(&[]).await else { return };
    let id = p.made(&[]).await;
    let kind = async |k: &str| p.put(id, &format!("kind = '{k}'")).await;
    // Another agency's rules are nobody's here.
    let city = [("city", text("Town"))];
    assert_eq!(answer(&p.update(id, &city).await), passes());
    let hidden = "record.kind == 'learner'";
    rules(
        &p,
        json!([
            // The pack shows this one to learners alone; the agency to everyone.
            on("a", "support_kind", json!({ "visible": "true" })),
            // The pack asks for it where the manager is staff; the agency hides it always.
            on("b", "entered_on", json!({ "visible": "false" })),
            // The pack locks it for a suspended person; the agency for an archived one.
            on(
                "c",
                "department",
                json!({ "read_only": "record.status == 'archived'" })
            ),
            on("d", "city", json!({ "visible": hidden })),
        ]),
    )
    .await;
    kind("tutor").await;
    p.update(id, &[("support_kind", text("individual"))])
        .await
        .unwrap();
    assert_eq!(
        p.stored(id, "support_kind").await,
        None,
        "AGENCY SHOWS WHAT THE PACK HIDES"
    );
    // Hidden by the agency: a value sent is refused, the one that is there stays.
    let r = p.update(id, &[("city", text("Other"))]).await;
    assert_eq!(
        answer(&r),
        (422, "form.field_hidden city".into()),
        "AGENCY HIDES"
    );
    assert_eq!(
        p.stored(id, "city").await.as_deref(),
        Some("Town"),
        "AGENCY HIDDEN VALUE GONE"
    );
    kind("learner").await;
    assert_eq!(
        answer(&p.update(id, &[("city", text("Other"))]).await),
        passes()
    );
    // Each side locks alone.
    for status in ["suspended", "archived"] {
        p.put(id, &format!("status = '{status}'")).await;
        let r = p.update(id, &[("department", text("X"))]).await;
        assert_eq!(
            answer(&r),
            (409, "form.field_read_only department".into()),
            "AGENCY LOCK {status}"
        );
    }
    p.put(id, "status = 'active'").await;
    // The pack still asks, and what it asks for is shown, so it can be given.
    let staff = p
        .made(&[("kind", text("staff")), ("entered_on", Value::Null)])
        .await;
    let managed = [("managed_by", Value::Uuid(staff.0))];
    let r = p.update(id, &managed).await;
    assert_eq!(
        answer(&r),
        (422, "form.field_required entered_on".into()),
        "AGENCY HIDES WHAT IS ASKED"
    );
    let day = Value::Date("2026-09-01".parse().unwrap());
    let both = [managed[0].clone(), ("entered_on", day)];
    assert_eq!(
        answer(&p.update(id, &both).await),
        passes(),
        "AGENCY LEAVES NO WAY TO SAVE"
    );
}

#[tokio::test]
async fn an_agency_asks_and_locks_and_leaves_a_way_to_save() {
    let Some(p) = open(&[]).await else { return };
    let id = p.made(&[]).await;
    let asked = json!({ "required": "record.kind == 'learner'", "read_only": "true" });
    rules(&p, json!([on("a", "city", asked)])).await;
    assert_eq!(
        answer(&p.create(&[]).await),
        (422, "form.field_required city".into()),
        "AGENCY ASKS ON CREATE"
    );
    // Locked and empty: it can be given once, then it stands.
    let town = [("city", text("Town"))];
    assert_eq!(
        answer(&p.update(id, &town).await),
        passes(),
        "AGENCY LOCKS AN EMPTY FIELD"
    );
    let filled = p.made(&town).await;
    for id in [id, filled] {
        let r = p.update(id, &[("city", text("Other"))]).await;
        assert_eq!(
            answer(&r),
            (409, "form.field_read_only city".into()),
            "AGENCY LOCK ONCE FILLED"
        );
    }
    // A write beside it is not refused.
    assert_eq!(
        answer(&p.update(id, &[("first_name", text("Eva"))]).await),
        passes()
    );
    // For one role alone.
    let by_role = json!({ "visible": "false", "applies_when": { "audience": ["coordinator"] } });
    rules(&p, json!([on("a", "city", by_role)])).await;
    let other = [("city", text("Other"))];
    assert_eq!(
        answer(&p.update(id, &other).await),
        (422, "form.field_hidden city".into())
    );
    let r = p.update_as(&p.manager, id, &other).await;
    assert_eq!(answer(&r), passes(), "AGENCY RULE OF ANOTHER ROLE");
}

/// The value a command writes itself is no answer of its caller: the question is hidden, the command runs.
#[tokio::test]
async fn an_agencys_rule_stops_no_command_of_the_pack() {
    let Some(p) = open(&SESSIONS).await else {
        return;
    };
    let occ = |id: &str, field: &str, more: J| {
        let mut r = on(id, field, more);
        r["entity"] = json!("occurrence");
        r
    };
    let mut input = occ(
        "b",
        "reason_id",
        json!({ "visible": "inputs.reason == 'other'" }),
    );
    input["command"] = json!("cancel");
    input["when_hidden"] = json!("refuse");
    rules(
        &p,
        json!([
            occ(
                "a",
                "class_name",
                json!({ "required": "record.status == 'cancelled'" })
            ),
            input
        ]),
    )
    .await;
    let cancel = async |reason: &str, more: &[(&str, Value)]| {
        let id = p.w.occ("Maths").await;
        let c = &p.w.coord;
        let mut asked = inputs(&[("reason", reason)]);
        asked.extend(more.iter().map(|(k, v)| (k.to_string(), v.clone())));
        let r =
            p.k.command(c, "occurrences", id, "cancel", asked, Default::default());
        answer(&r.await)
    };
    // The command's list of fields does not hold the class: nobody could give it there.
    assert_eq!(
        cancel("site_closed", &[]).await,
        passes(),
        "AGENCY STOPS A COMMAND"
    );
    let r = cancel("site_closed", &[("reason_id", Value::Uuid(Uuid::new_v4()))]).await;
    assert_eq!(
        r,
        (422, "form.field_hidden reason_id".into()),
        "AGENCY INPUT RULE"
    );
    assert_eq!(cancel("other", &[("detail", text("x"))]).await, passes());
}

/// What the pack does by itself goes on, whatever an agency hides, refuses or asks for: its automations, its cascades,
/// and a value that a person's write brings without their sending it.
#[tokio::test]
async fn an_agencys_rule_stops_nothing_the_pack_does_by_itself() {
    let Some(p) = open(&[]).await else { return };
    let staff = p.made(&[("kind", text("staff"))]).await;
    let managed = [("managed_by", Value::Uuid(staff.0))];
    let unmanaged = json!({ "visible": "record.managed_by == null", "when_hidden": "refuse" });
    let bot = automations::principal_ctx(p.w.t.id, "pair_referent");
    for (rule, field) in [
        (
            on("a", "managed_by", json!({ "visible": "false" })),
            "managed_by",
        ),
        (
            on("a", "engagement_starts_on", unmanaged),
            "engagement_starts_on",
        ),
    ] {
        let day = Value::Date("2026-11-01".parse().unwrap());
        let id = p
            .made(&[("engagement_starts_on", day.clone()), ("entered_on", day)])
            .await;
        rules(&p, json!([rule])).await;
        let refused = (422, format!("form.field_hidden {field}"));
        assert_eq!(answer(&p.update(id, &managed).await), refused);
        let r = p.update_as(&bot, id, &managed).await;
        assert_eq!(answer(&r), passes(), "AGENCY STOPS AN AUTOMATION {field}");
        store(&p, json!([])).await;
    }

    // A cascade writes as the person whose write it follows.
    let id = p.made(&[]).await;
    let hides = json!({ "visible": "false" });
    let both = json!([
        on("a", "department", hides),
        on(
            "b",
            "city",
            json!({ "visible": "false", "when_hidden": "keep" })
        )
    ]);
    rules(&p, both).await;
    let s = p.k.open(&p.w.coord, true).await.unwrap();
    let t = p.k.catalog.table(T).unwrap();
    let write = Sends::Update(id.0);
    let own = p.k.rules_of(&s, &p.w.coord, t, write).await.unwrap();
    assert_eq!(own.agencys().len(), 2);
    let on_its_way = |v| s.cascading.store(v, std::sync::atomic::Ordering::SeqCst);
    on_its_way(true);
    let its = p.k.rules_of(&s, &p.w.coord, t, write).await.unwrap();
    assert!(its.agencys().is_empty(), "AGENCY STOPS A CASCADE");
    on_its_way(false);

    // A value copied beside what a person sent: the agency's word is for what they sent, the pack's for both.
    let cur = p.k.get(&p.w.coord, T, id).await.unwrap();
    for (kind, field, stands) in [
        ("learner", "department", true),
        ("staff", "department", false),
        ("staff", "city", true),
    ] {
        let mut row = cur.clone();
        row.insert("kind".into(), text(kind));
        let mut copied = rec(&[(field, text("X"))]);
        let sent = rec(&[]);
        let of = (t, &own);
        let r =
            p.k.form_rules(&s, &p.w.coord, of, Some(&row), &sent, &mut copied);
        let refused = r.await.unwrap();
        assert_eq!(
            refused.refused.is_none(),
            stands,
            "AGENCY STOPS A COPY {kind} {field}"
        );
    }
}

/// The rules on a command's questions are for the person who runs it.
#[tokio::test]
async fn an_agencys_question_is_not_for_an_automation() {
    let Some(p) = open(&SESSIONS).await else {
        return;
    };
    let set = json!([{ "id": "a", "entity": "occurrence", "command": "cancel", "fields": ["reason_id"], "visible": "false", "when_hidden": "refuse" }]);
    rules(&p, set).await;
    let t = p.k.catalog.table("occurrences").unwrap();
    let bot = automations::principal_ctx(p.w.t.id, "pair_end");
    for (who, asked) in [(&p.w.coord, 1), (&bot, 0)] {
        let s = p.k.open(who, true).await.unwrap();
        let of = p.k.input_rules_of(&s, who, t, "cancel").await.unwrap();
        assert_eq!(of.len(), asked, "AGENCY ASKS AN AUTOMATION");
    }
}

/// One write goes by one set, and another agency's is nobody's.
#[tokio::test]
async fn a_write_goes_by_one_set_and_its_own_agencys() {
    let Some(p) = open(&[]).await else { return };
    let hides = |f: &str| json!([on("a", f, json!({ "visible": "false" }))]);
    rules(&p, hides("city")).await;
    let t = p.k.catalog.table(T).unwrap();
    let s = p.k.open(&p.w.coord, true).await.unwrap();
    let on = async |s: &crate::Session, c: &kernel_api::RequestCtx| {
        let all = p.k.agency_rules(s, c, t).await.unwrap();
        let of = all.map(|j| j.fields.agencys().into_iter().collect::<Vec<_>>());
        of.unwrap_or_default().join(",")
    };
    assert_eq!(on(&s, &p.w.coord).await, "city");
    rules(&p, hides("phone")).await;
    assert_eq!(on(&s, &p.w.coord).await, "city", "AGENCY TWO SETS IN ONE");
    let next = p.k.open(&p.w.coord, true).await.unwrap();
    assert_eq!(on(&next, &p.w.coord).await, "phone", "AGENCY SET BEFORE");

    let other = kernel_api::TenantId(Uuid::new_v4());
    add_tenant(&p.w.admin, other.0, "shared", None, None).await;
    let theirs = ctx(other, Uuid::new_v4());
    let info = PrincipalInfo::single("coordinator", vec![], vec![]);
    p.w.dir.insert(other, theirs.actor, info);
    let s = p.k.open(&theirs, true).await.unwrap();
    assert_eq!(on(&s, &theirs).await, "", "AGENCY RULES OF ANOTHER");
}

/// A create asks for what a create takes, a change for what a change takes.
#[tokio::test]
async fn a_rule_asks_where_its_field_may_be_sent() {
    const SENT: &str = "fields: [site_id, first_name, last_name, kind, actor_id, status, gender, birth_date, email, phone, locale, address_line, postal_code, city, department, managed_by, modes, volunteer_roles,";
    const CHANGED: &str = "fields: [site_id, first_name, last_name, kind, status, actor_id, gender, birth_date, email, phone, locale, address_line, postal_code, city, department, managed_by, modes, volunteer_roles,";
    let less = |l: &str| l.replace(" volunteer_roles,", "");
    let ask = json!([on(
        "a",
        "volunteer_roles",
        json!({ "required": "record.first_name != null" })
    )]);
    let name = [("first_name", text("Eva"))];
    let asked = (422, "form.field_required volunteer_roles".to_string());
    for (list, create, update) in [(SENT, passes(), asked.clone()), (CHANGED, asked, passes())] {
        let Some(p) = open(&[(PERSON, list, &less(list))]).await else {
            return;
        };
        let id = p.made(&[]).await;
        p.put(id, "volunteer_roles = NULL").await;
        rules(&p, ask.clone()).await;
        assert_eq!(
            answer(&p.create(&name).await),
            create,
            "AGENCY ASKS A CREATE"
        );
        let r = p.update(id, &name).await;
        assert_eq!(answer(&r), update, "AGENCY ASKS A CHANGE");
    }
}

/// Whoever cannot answer is asked, refused and told nothing.
#[tokio::test]
async fn a_rule_binds_who_can_answer() {
    let Some(p) = open(&[]).await else { return };
    let id = p.made(&[]).await;
    let me = p.w.tutor.actor.0;
    p.put(id, &format!("actor_id = '{me}', kind = 'tutor'"))
        .await;
    let site = vec![p.w.t.org.sites[0][0]];
    let info = PrincipalInfo {
        roles: vec!["tutor".into()],
        units: [("tutor".to_string(), site)].into(),
        ..Default::default()
    };
    p.w.dir.insert(p.w.t.id, p.w.tutor.actor, info);
    let phone = [("phone", text("+33100000000"))];
    rules(
        &p,
        json!([
            on("a", "city", json!({ "required": "record.phone != null" })),
            // Internal: the tutor does not read it.
            on("b", "notes", json!({ "required": "record.phone != null" })),
        ]),
    )
    .await;
    // Their own city is theirs to give until their file is validated.
    let r = p.update_as(&p.w.tutor, id, &phone).await;
    let city = "form.field_required city";
    assert_eq!(answer(&r), (422, city.into()), "AGENCY ASKS THE PERSON");
    p.put(id, "record_validated_on = '2026-10-02'").await;
    let r = p.update_as(&p.w.tutor, id, &phone).await;
    assert_eq!(answer(&r), passes(), "AGENCY ASKS WHO CANNOT ANSWER");
    p.put(id, "phone = NULL").await;
    let r = p.update(id, &phone).await;
    let both = "form.field_required city, form.field_required notes";
    assert_eq!(answer(&r), (422, both.into()), "AGENCY ASKS WHO CAN");
}

/// A guardian of a child of theirs, who reads them as a summary and changes a few of their fields.
fn guardian_of(p: &People, child: Uuid) -> kernel_api::RequestCtx {
    let parent = ctx(p.w.t.id, Uuid::new_v4());
    let of = |v: Vec<Uuid>| [("parent".to_string(), v)].into();
    let info = PrincipalInfo {
        roles: vec!["parent".into()],
        children: of(vec![child]),
        units: of(vec![p.w.t.org.sites[0][0]]),
        ..Default::default()
    };
    p.w.dir.insert(p.w.t.id, parent.actor, info);
    parent
}

/// What a guardian may send for their child is asked, hidden and locked for them as for staff.
#[tokio::test]
async fn an_agencys_rule_binds_a_guardian_as_it_does_staff() {
    let Some(p) = open(&[]).await else { return };
    let child = Uuid::new_v4();
    let parent = guardian_of(&p, child);
    let id = p.made(&[("city", text("Town"))]).await;
    p.put(id, &format!("actor_id = '{child}'")).await;
    let town = |v: &str| [("city", text(v))];
    assert_eq!(
        answer(&p.update_as(&parent, id, &town("Village")).await),
        passes()
    );
    for (rule, sent, want) in [
        (
            json!({ "read_only": "record.kind == 'learner'" }),
            text("Other"),
            (409, "form.field_read_only city"),
        ),
        (
            json!({ "visible": "false" }),
            text("Other"),
            (422, "form.field_hidden city"),
        ),
        (
            json!({ "required": "true" }),
            Value::Null,
            (422, "form.field_required city"),
        ),
    ] {
        rules(&p, json!([on("a", "city", rule)])).await;
        for who in [&p.w.coord, &parent] {
            let r = p.update_as(who, id, &[("city", sent.clone())]).await;
            assert_eq!(answer(&r), (want.0, want.1.into()), "AGENCY GUARDIAN");
        }
    }
    // Until the child's file is validated, like the child's own answers.
    p.put(id, "city = NULL").await;
    let phone = [("phone", text("+33100000000"))];
    let ask = json!({ "required": "record.phone != null" });
    rules(&p, json!([on("a", "city", ask)])).await;
    let r = p.update_as(&parent, id, &phone).await;
    assert_eq!(answer(&r), (422, "form.field_required city".into()));
    p.put(id, "record_validated_on = '2026-10-02'").await;
    let r = p.update_as(&parent, id, &phone).await;
    assert_eq!(answer(&r), passes(), "AGENCY ASKS A GUARDIAN TOO LATE");
}

/// A summary reads the rest of a record as null: no answer to a guardian follows from what that rest holds.
#[tokio::test]
async fn a_refusal_tells_a_guardian_nothing_their_summary_hides() {
    // One relation hangs on a field the summary shows, one on a field it hides.
    let place = "relations:\n  place: { entity: org_unit, on: site_id }\n";
    let more = RULES.replace("relations:\n", place);
    let Some(p) = open_with(&more, &[]).await else {
        return;
    };
    let child = Uuid::new_v4();
    let parent = guardian_of(&p, child);
    let staff = p.made(&[("kind", text("staff"))]).await;
    let id = p.made(&[("department", text("secret"))]).await;
    p.put(
        id,
        &format!("actor_id = '{child}', managed_by = '{}'", staff.0),
    )
    .await;
    let lock = |f: &str, cel: &str| json!([on("a", f, json!({ "read_only": cel }))]);
    let locked = |f: &str| (409, format!("form.field_read_only {f}"));
    for (field, value) in [
        ("first_name", "Eva"),
        ("email", "eva@example.test"),
        ("city", "Town"),
    ] {
        for (cel, told) in [
            ("record.department == 'secret'", false),
            ("related.manager.kind == 'staff'", false),
            ("related.place != null", false),
            ("record.kind == 'learner'", true),
        ] {
            p.put(
                id,
                "first_name = 'Ada', email = 'ada@example.test', city = 'Village'",
            )
            .await;
            rules(&p, lock(field, cel)).await;
            let sent = [(field, text(value))];
            let r = p.update(id, &sent).await;
            assert_eq!(answer(&r), locked(field), "{cel}");
            let want = if told { locked(field) } else { passes() };
            let r = p.update_as(&parent, id, &sent).await;
            assert_eq!(answer(&r), want, "AGENCY SUMMARY TOLD {field}: {cel}");
        }
    }
}

/// Nor of a child they add: neither by what a rule reads, nor by the field it is on.
#[tokio::test]
async fn a_guardian_who_adds_a_child_is_told_nothing_their_summary_hides() {
    // Without the pack's rule on the notes, which keeps a guardian from any create.
    let note = "  - { id: note, fields: [notes], required: \"record.last_name == 'Secret'\" }\n";
    let Some(p) = open_with(&RULES.replace(note, ""), &[]).await else {
        return;
    };
    let ask = |f: &str, cel: &str| json!([on("a", f, json!({ "required": cel }))]);
    let city = (422, "form.field_required city".to_string());
    for (why, set, want) in [
        ("READS", ask("city", "record.department == null"), passes()),
        (
            "LATER",
            ask("level_id", "record.department == null"),
            passes(),
        ),
        ("ON", ask("department", "true"), passes()),
        (
            "SHOWN",
            ask("city", "record.kind == 'learner'"),
            city.clone(),
        ),
        ("GIVEN", ask("city", "record.locale == 'fr'"), city),
    ] {
        rules(&p, set.clone()).await;
        let child = Uuid::new_v4();
        let parent = guardian_of(&p, child);
        let q = "INSERT INTO memberships (tenant_id, id, actor_id, org_unit_id, role) VALUES ($1, $2, $3, $4, 'learner')";
        let site = p.w.t.org.sites[0][0];
        let with: [&(dyn tokio_postgres::types::ToSql + Sync); 4] =
            [&p.w.t.id.0, &Uuid::new_v4(), &child, &site];
        p.w.admin.execute(q, &with).await.unwrap();
        let new = p.person(&[("actor_id", Value::Uuid(child)), ("locale", text("fr"))]);
        let r = p.k.create(&parent, T, new).await;
        assert_eq!(answer(&r), want, "AGENCY SUMMARY CREATE {why}");
    }
}

/// People under a tutor who writes them and reads the internal fields of staff alone; `more`: a pack rule.
pub(super) async fn narrow(more: &str) -> Option<People> {
    const POLICIES: &str = "packs/tutoring/access/policies.cedar";
    const AT: &str = "@id(\"self-profile-tutor\")";
    let tenant = "when { resource.tenant == principal.tenant";
    let grant = format!(
        "@id(\"test-writes\")\npermit (principal in Role::\"tutor\", action in [Action::\"create\", Action::\"view\", Action::\"edit\"], resource is Individual)\n{tenant} }};\n@id(\"test-reads-staff\")\npermit (principal in Role::\"tutor\", action == Action::\"view_internal\", resource is Individual)\n{tenant} && resource.kind == \"staff\" }};\n@id(\"test-units\")\npermit (principal in Role::\"tutor\", action == Action::\"view\", resource is OrgUnitRecord)\n{tenant} }};\n{AT}"
    );
    let plain = format!(
        "form_rules:\n  - {{ id: x, fields: [locale], visible: \"record.kind != 'guardian'\" }}\n{more}relations:\n"
    );
    let edits = [
        (PERSON, "relations:\n", plain.as_str()),
        OPEN,
        (POLICIES, AT, &grant),
    ];
    let mut p = People::new().await?;
    let m = pack_with(&edits);
    let policies = crate::access::AccessEngine::from_manifest(m).expect("policies");
    p.k = p.w.db.kernel_under(p.w.dir.clone(), NOW, m, policies);
    Some(p)
}

/// What the tutor of [`narrow`] is told of a new person.
pub(super) async fn made_by_tutor(p: &People, kind: &str, more: &[(&str, Value)]) -> (u16, String) {
    let mut new = rec(&[
        ("site_id", Value::Uuid(p.w.t.org.sites[0][0])),
        ("first_name", text("Ada")),
        ("last_name", text("Bell")),
        ("kind", text(kind)),
    ]);
    new.extend(rec(more));
    answer(&p.k.create(&p.w.tutor, T, new).await)
}

/// What the pack asks for, it still asks for: an agency's lock on the same field, which the writer does not read, frees
/// nobody.
#[tokio::test]
async fn an_agencys_rule_frees_no_create_of_what_the_pack_asks() {
    let asks = "  - { id: y, fields: [notes], required: \"record.department == null\" }\n";
    let Some(p) = narrow(asks).await else { return };
    let lock = json!([on("a", "notes", json!({ "read_only": "true" }))]);
    for set in [json!([]), lock] {
        rules(&p, set).await;
        let asked = (422, "form.field_required notes".to_string());
        assert_eq!(
            made_by_tutor(&p, "learner", &[]).await,
            asked,
            "AGENCY FREES A CREATE"
        );
    }
}

/// Someone who writes people and reads the internal fields of staff alone: a rule on such a field is not told on
/// anyone else, on a change and on a create, where the row is there only after.
#[tokio::test]
async fn a_refusal_names_no_field_its_writer_does_not_read() {
    let Some(p) = narrow("").await else { return };
    let x = [("department", text("X"))];
    let ask = json!({ "required": "record.department != null" });
    rules(&p, json!([on("a", "notes", ask)])).await;
    let notes = (422, "form.field_required notes".to_string());
    for (kind, want) in [("learner", passes()), ("staff", notes)] {
        assert_eq!(
            made_by_tutor(&p, kind, &x).await,
            want,
            "AGENCY CREATE TOLD {kind}"
        );
        let id = p.made(&[]).await;
        p.put(id, &format!("kind = '{kind}', department = NULL"))
            .await;
        let r = p.update_as(&p.w.tutor, id, &x).await;
        assert_eq!(answer(&r), want, "AGENCY CHANGE TOLD {kind}");
    }
}

#[tokio::test]
async fn a_broken_rule_is_left_out_and_records_stay_writable() {
    let Some(p) = open(&[]).await else { return };
    let id = p.made(&[]).await;
    let ask = |id: &str, cel: &str| on(id, "city", json!({ "required": cel }));
    let first = [("first_name", text("Eva"))];
    let town = [("city", Value::Null)];
    for (name, bad) in [
        ("a field that is gone", ask("x", "record.gone == null")),
        ("no rule at all", json!(["x"])),
        (
            "no entity",
            json!({ "id": "x", "entity": "nobody", "fields": ["a"], "visible": "true" }),
        ),
        (
            "a loop",
            on(
                "x",
                "level_id",
                json!({ "visible": "record.level_id == null" }),
            ),
        ),
        ("too long", ask("x", &format!("true{}", " ".repeat(2000)))),
    ] {
        let refused =
            p.k.check_agency_rules(&json!([bad.clone()]), &Default::default());
        assert!(refused.is_err(), "AGENCY SAVES {name}");
        store(&p, json!([bad, ask("sound", "record.kind == 'learner'")])).await;
        assert_eq!(
            answer(&p.update(id, &first).await),
            passes(),
            "AGENCY STUCK BY {name}"
        );
        // The sound one still holds, and so do the pack's.
        let r = p.update(id, &town).await;
        assert_eq!(
            answer(&r),
            (422, "form.field_required city".into()),
            "AGENCY SOUND RULE BESIDE {name}"
        );
        let r = p.update(id, &[("engagement_months", Value::Int(11))]).await;
        assert_eq!(answer(&r).0, 422, "THE PACK BESIDE {name}");
    }
}

/// A form is told the joined rules, for the caller's own roles.
#[tokio::test]
async fn a_form_is_told_the_joined_rules() {
    let Some(p) = open(&[]).await else { return };
    let lock = json!({ "read_only": "true", "required": "record.kind == 'learner'" });
    rules(
        &p,
        json!([
            on(
                "a",
                "support_kind",
                json!({ "visible": "record.department == null" })
            ),
            on("b", "city", lock),
            on(
                "c",
                "locale",
                json!({ "read_only": "true", "applies_when": { "audience": ["manager"] } })
            ),
        ]),
    )
    .await;
    let forms = p.k.field_forms(&p.w.coord, T).await.unwrap();
    let shown = forms.fields["support_kind"].visible.clone().unwrap();
    assert_eq!(
        shown, "(record.kind == 'learner') && (record.department == null)",
        "AGENCY FORM JOINED"
    );
    assert_eq!(
        forms.fields["city"].read_only_once_filled.as_deref(),
        Some("true")
    );
    assert_eq!(forms.fields["locale"].read_only, None);
    let forms = p.k.field_forms(&p.manager, T).await.unwrap();
    assert_eq!(
        forms.fields["locale"].read_only.as_deref(),
        Some("true"),
        "AGENCY FORM BY ROLE"
    );
}

/// A command's form is told the agency's rules on what it asks, beside the pack's.
#[tokio::test]
async fn a_form_is_told_the_agencys_rules_on_a_command() {
    let Some(p) = open(&SESSIONS).await else {
        return;
    };
    let rule = json!({ "id": "a", "entity": "occurrence", "command": "cancel", "fields": ["reason_id"], "visible": "inputs.reason == 'other'", "when_hidden": "refuse" });
    let told = async || {
        let forms = p.k.field_forms(&p.w.coord, "occurrences").await.unwrap();
        let of = forms.inputs.get("cancel").and_then(|c| c.get("reason_id"));
        of.and_then(|f| f.visible.clone())
    };
    assert_eq!(told().await, None);
    rules(&p, json!([rule])).await;
    let want = Some("inputs.reason == 'other'");
    assert_eq!(told().await.as_deref(), want, "AGENCY FORM OF A COMMAND");
}

/// A pack without rules of its own on an entity says the agency's all the same.
#[tokio::test]
async fn a_form_is_told_the_agencys_rules_alone() {
    let Some(p) = open_with("form_rules:\n  []\nrelations:\n", &[]).await else {
        return;
    };
    let t = p.k.catalog.table(T).unwrap();
    assert!(t.form.rules.is_empty());
    rules(&p, json!([on("a", "city", json!({ "required": "true" }))])).await;
    let forms = p.k.field_forms(&p.w.coord, T).await.unwrap();
    let city = forms.fields.get("city").and_then(|f| f.required.as_deref());
    assert_eq!(city, Some("true"), "AGENCY FORM ALONE");
}

/// Clearing a field an internal one hangs on would tell the writer what that one holds.
#[tokio::test]
async fn a_value_an_internal_field_hangs_on_is_not_cleared() {
    let by_kind = RULES.replace(
        "record.last_name == 'Secret'",
        "record.support_kind == null",
    );
    assert_ne!(by_kind, RULES);
    // The pack asks for the internal notes where no kind of support is given.
    let Some(p) = open_with(&by_kind, &[]).await else {
        return;
    };
    let clear = |f: &str| {
        let how = json!({ "visible": "record.department != null", "when_hidden": "clear" });
        json!([on("a", f, how)])
    };
    assert!(
        p.k.check_agency_rules(&clear("city"), &Default::default())
            .is_ok()
    );
    // The pack's own rule on contacts hangs the phone on the email.
    for f in ["support_kind", "email"] {
        let Err(crate::KernelError::Invalid(r)) =
            p.k.check_agency_rules(&clear(f), &Default::default())
        else {
            panic!("AGENCY CLEARS WHAT TELLS: {f}");
        };
        assert_eq!(r.code, "config.form_rule_fate");
    }
    // One that is stored all the same, the pack having changed since, is left out.
    let id = p.made(&[("support_kind", text("individual"))]).await;
    store(&p, clear("support_kind")).await;
    let r = p.update(id, &[("department", Value::Null)]).await;
    assert_eq!(answer(&r), passes(), "AGENCY STORED TELLS");
    let kept = p.stored(id, "support_kind").await;
    assert_eq!(kept.as_deref(), Some("individual"), "AGENCY STORED TELLS");
}

/// An admin of the whole agency: who saves its settings.
pub(super) async fn admin_of(p: &People) -> kernel_api::RequestCtx {
    let admin = ctx(p.w.t.id, Uuid::new_v4());
    let net = vec![p.w.t.org.net];
    let q = "INSERT INTO memberships (tenant_id, id, actor_id, org_unit_id, role, scope) VALUES ($1, $2, $3, $4, $5, $6)";
    let scope = json!([net[0].to_string()]);
    // The admin role (`admin.roles`) is the manager: the admin coordinates the network too.
    for role in ["coordinator", "manager"] {
        let with: [&(dyn tokio_postgres::types::ToSql + Sync); 6] = [
            &p.w.t.id.0,
            &Uuid::new_v4(),
            &admin.actor.0,
            &net[0],
            &role,
            &scope,
        ];
        p.w.admin.execute(q, &with).await.unwrap();
    }
    let mut who = PrincipalInfo::single("coordinator", net.clone(), vec![]);
    who.roles.push("manager".into());
    who.scopes.insert("manager".into(), net);
    who.children.insert("manager".into(), vec![]);
    p.w.dir.insert(p.w.t.id, admin.actor, who);
    admin
}

/// A save names each rule and field at fault, and an admin's save is refused with them.
#[tokio::test]
async fn a_save_is_refused_by_rule_and_field() {
    let Some(p) = open(&[]).await else { return };
    let admin = admin_of(&p).await;
    let set = json!([
        on("a", "city", json!({ "visible": "record.city == null" })),
        on("b", "nothing", json!({ "visible": "true" })),
    ]);
    // The settings page and the one-key write alike.
    let page = p.k.tenant_value_refusal(KEY, &set).unwrap();
    assert!(page.is_some(), "AGENCY SAVED BY THE PAGE");
    let r = p.k.set_tenant_setting(&admin, KEY, set).await;
    let Err(PortError::Invalid(r)) = r else {
        panic!("AGENCY SAVE {r:?}")
    };
    let all: Vec<_> = r.each().into_iter().map(|x| (x.code, x.params)).collect();
    assert_eq!(all.len(), 2, "{all:?}");
    assert_eq!(all[0].0, "config.form_rule_unknown");
    assert_eq!(all[0].1["rule"], "b");
    assert_eq!(all[1].0, "config.form_rule_loop");
    assert_eq!(all[1].1["field"], "city");
    // A pack that opens no entity takes none.
    let k = p.w.kernel(pack_with(&[]), NOW);
    let set = json!([on("a", "city", json!({ "visible": "true" }))]);
    let r = k.set_tenant_setting(&admin, KEY, set).await;
    assert!(
        matches!(&r, Err(PortError::Invalid(r)) if r.code == "config.form_rule_not_open"),
        "{r:?}"
    );
}
