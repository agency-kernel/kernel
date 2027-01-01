//! The console's check of an agency's form rules (ADR 033 decision 21): it says what a save would, draws each
//! condition, and writes nothing.
use kernel_api::PortError;
use serde_json::{Value as J, json};
use uuid::Uuid;

use super::agency_fields::add;
use super::agency_rules::{admin_of, on, open, rules, store};
use super::fixtures::{NOW, ctx};
use super::form_rules::People;
use crate::PrincipalInfo;
use crate::agency_rules::KEY;
use crate::agency_rules_check::{AgencyRulesCheck, Differs, FormFor};
use crate::config_versions::ConfigDraft;

fn codes(d: &AgencyRulesCheck) -> Vec<(String, J, J)> {
    let get = |r: &kernel_api::Reason, k: &str| r.params.get(k).cloned().unwrap_or(J::Null);
    let each = d.refusals.iter();
    each.map(|r| (r.code.clone(), get(r, "rule"), get(r, "field")))
        .collect()
}

fn ids(of: &[&str]) -> Vec<String> {
    of.iter().map(|x| x.to_string()).collect()
}

#[tokio::test]
async fn a_set_is_checked_drawn_and_compared_and_nothing_is_written() {
    let Some(p) = open(&[]).await else { return };
    let admin = admin_of(&p).await;
    let known = |v: &str| json!({ "read": "record.kind", "op": "==", "value": v });
    let noted = |mut r: J, note: &str| {
        r["note"] = json!(note);
        r
    };
    let kept = on(
        "kept",
        "notes",
        json!({ "required": "record.kind == 'tutor'" }),
    );
    let live = json!([
        kept,
        on(
            "other",
            "notes",
            json!({ "read_only": "record.kind == 'learner'" })
        ),
        on(
            "gone",
            "first_name",
            json!({ "read_only": "record.kind == 'learner'" })
        ),
    ]);
    rules(&p, live.clone()).await;
    let version = p.k.settings(&admin).await.unwrap().version;

    let set = json!([
        noted(kept, "why"),
        on(
            "other",
            "notes",
            json!({ "read_only": { "not": known("tutor") } })
        ),
        on(
            "new",
            "last_name",
            json!({ "read_only": "size(record.last_name + 'x') > 9" })
        ),
        on("seen", "first_name", json!({ "visible": known("learner") })),
    ]);
    let d = p.k.check_form_rules(&admin, Some(set), None).await.unwrap();
    let told = Differs {
        added: ids(&["new", "seen"]),
        changed: ids(&["other"]),
        removed: ids(&["gone"]),
    };
    assert_eq!(d.differs, told, "CHECK DIFFERS");
    assert_eq!(
        d.rules[1]["read_only"], "!(record.kind == 'tutor')",
        "CHECK TEXT"
    );
    let trees: Vec<_> = d.conditions.iter().map(|c| c.tree.clone()).collect();
    let drawn = [
        Some(known("tutor")),
        Some(json!({ "not": known("tutor") })),
        None,
        Some(known("learner")),
    ];
    assert_eq!(trees, drawn, "CHECK TREES");
    assert_eq!(d.conditions[1].property, "read_only", "CHECK PROPERTY");
    assert_eq!(
        d.conditions[3].property, "visible",
        "CHECK PROPERTY VISIBLE"
    );
    assert_eq!(
        d.rules[3]["visible"], "record.kind == 'learner'",
        "CHECK TEXT VISIBLE"
    );
    let now = p.k.settings(&admin).await.unwrap().version;
    assert_eq!(now, version, "CHECK WRITES");

    // Without a set: the rules in force, and the draft's where there is one.
    let d = p.k.check_form_rules(&admin, None, None).await.unwrap();
    assert_eq!(
        (d.rules, d.differs),
        (live, Differs::default()),
        "CHECK LIVE"
    );
    let draft = |set: Option<J>| ConfigDraft {
        base_version: version,
        changes: [(KEY.0.to_string(), set)].into(),
    };
    let one = json!([on("new", "notes", json!({ "read_only": "true" }))]);
    for (set, want) in [(Some(one.clone()), one), (None, json!([]))] {
        p.k.save_config_draft(&admin, draft(set)).await.unwrap();
        let d = p.k.check_form_rules(&admin, None, None).await.unwrap();
        assert_eq!(d.rules, want, "CHECK DRAFT");
    }
}

#[tokio::test]
async fn the_check_refuses_what_a_save_would() {
    let Some(p) = open(&[]).await else { return };
    let admin = admin_of(&p).await;
    let check = async |set: J| p.k.check_form_rules(&admin, Some(set), None).await.unwrap();
    let never = on(
        "a",
        "notes",
        json!({ "required": "record.kind == 'x' && record.kind == 'y'" }),
    );
    let d = check(json!([never.clone()])).await;
    assert!(!d.refusals.is_empty(), "CHECK REFUSES");
    let saved = p.k.set_tenant_setting(&admin, KEY.0, json!([never])).await;
    let saved = format!("{saved:?}");
    for r in &d.refusals {
        assert!(saved.contains(&r.code), "CHECK SAYS ANOTHER: {saved}");
    }
    let d = check(json!([on(
        "a",
        "notes",
        json!({ "required": { "read": "x" } })
    )]))
    .await;
    let not = (
        "config.form_rule_format".into(),
        json!("a"),
        json!("required"),
    );
    assert_eq!(codes(&d), vec![not.clone()], "CHECK NO TREE");
    // A rule past a limit is not read further; the others still are.
    let long = format!("record.kind == '{}'", "x".repeat(20_000));
    let set = json!([
        on("long", "notes", json!({ "required": long })),
        on("b", "notes", json!({ "read_only": "true" })),
    ]);
    let d = check(set).await;
    let drawn: Vec<_> = d.conditions.iter().map(|c| c.tree.is_some()).collect();
    assert_eq!(drawn, [false, true], "CHECK LONG");
    let d = check(json!([on(
        "a",
        "notes",
        json!({ "note": "x".repeat(200_000), "required": "true" })
    )]))
    .await;
    assert!(
        d.conditions.is_empty() && !d.refusals.is_empty(),
        "CHECK LONG SET"
    );
    // Nor is one of a rule that is none, or of a pack that takes no rules: a deep one would end the process.
    let deep = format!("{}true{}", "(".repeat(2000), ")".repeat(2000));
    let mut none = on("a", "notes", json!({ "required": deep }));
    let shut =
        p.k.check_form_rules(&admin, Some(json!([none.clone()])), None)
            .await;
    assert_eq!(shut.unwrap().conditions[0].tree, None, "CHECK DEEP");
    none["more"] = json!(1);
    let d = check(json!([none.clone()])).await;
    assert_eq!(d.conditions[0].tree, None, "CHECK DEEP RULE THAT IS NONE");
    let k = p.w.kernel(manifest::tutoring(), NOW);
    let d = k
        .check_form_rules(&admin, Some(json!([none])), None)
        .await
        .unwrap();
    assert!(d.conditions.is_empty(), "CHECK DEEP WHERE NONE IS TAKEN");
    // All that is wrong is told at once, each rule by its name; one without a name is compared with nothing.
    let set = json!([
        on("t", "notes", json!({ "required": { "read": "x" } })),
        on("u", "notes", json!({ "required": "record.kind ==" })),
        { "entity": "individual" },
    ]);
    let d = check(set).await;
    let mut named: Vec<_> = codes(&d).into_iter().map(|(_, rule, _)| rule).collect();
    named.sort_by_key(|r| r.to_string());
    assert_eq!(
        named,
        [json!(""), json!("t"), json!("u")],
        "CHECK ALL AT ONCE"
    );
    assert_eq!(d.differs.added, ids(&["t", "u"]), "CHECK NO ID");
    // Another wrong of the same rule is still told beside a tree that is none: here a second rule with its id, also
    // when the first has two such trees (one rule read as none, one refusal of the set left out).
    let twice = ("config.form_rule_format".into(), json!("a"), J::Null);
    let other = (
        "config.form_rule_format".into(),
        json!("a"),
        json!("read_only"),
    );
    for (first, told, wall) in [
        (
            json!({ "required": { "read": "x" } }),
            vec![not.clone(), twice.clone()],
            "CHECK NO TREE HIDES",
        ),
        (
            json!({ "required": { "read": "x" }, "read_only": { "read": "x" } }),
            vec![not, other, twice],
            "CHECK NO TREE HIDES ONCE PER RULE",
        ),
    ] {
        let set = json!([
            on("a", "notes", first),
            on("a", "notes", json!({ "required": "true" }))
        ]);
        assert_eq!(codes(&check(set).await), told, "{wall}");
    }
    for no in [json!("x"), json!([1]), json!({})] {
        assert!(!check(no.clone()).await.refusals.is_empty(), "CHECK {no}");
    }
}

/// A rule that broke after it was saved is told, and nobody but an editor of the settings asks.
#[tokio::test]
async fn the_check_tells_a_broken_rule_and_only_to_an_editor() {
    let Some(p) = open(&[]).await else { return };
    let admin = admin_of(&p).await;
    store(
        &p,
        json!([on("a", "nowhere", json!({ "required": "true" }))]),
    )
    .await;
    let d = p.k.check_form_rules(&admin, None, None).await.unwrap();
    assert_eq!(
        d.refusals[0].code, "config.form_rule_unknown",
        "CHECK BROKEN"
    );
    // One may not edit settings at all, the other (coordinator and manager over one site) not for the whole agency.
    let r = p.k.check_form_rules(&p.w.tutor, None, None).await;
    assert!(matches!(r, Err(PortError::Forbidden)), "CHECK ACCESS {r:?}");
    let r = p.k.check_form_rules(&one_site(&p).await, None, None).await;
    assert!(
        matches!(&r, Err(PortError::Refused(r)) if r.code == "access.not_admin"),
        "CHECK ONE SITE {r:?}"
    );
}

/// The form of a role as it would be with these rules, before anyone saves them; nobody else's is changed by asking.
#[tokio::test]
async fn the_check_tells_the_form_a_role_would_get() {
    let Some(p) = open(&[]).await else { return };
    let admin = admin_of(&p).await;
    // An agency's own fields: one a tutor reads, one only a manager does.
    add(&p, "badge", "text", json!({ "read_by": ["tutor"] })).await;
    add(&p, "secret", "text", json!({ "read_by": ["manager"] })).await;
    // And one the person answers themself, which a tutor's form asks of them on their own record.
    add(&p, "answer", "text", json!({ "by_person": true })).await;
    let mut set = json!([
        on("own", "x.badge", json!({ "required": "true" })),
        on("hid", "x.secret", json!({ "required": "true" })),
        on("mine", "x.answer", json!({ "required": "true" })),
        on(
            "a",
            "notes",
            json!({ "required": "record.kind == 'tutor'" })
        ),
        on(
            "b",
            "last_name",
            json!({ "read_only": "true", "applies_when": { "audience": "tutor" } })
        ),
        on("c", "nowhere", json!({ "read_only": "true" })),
    ]);
    let of = |entity: &str, role: &str| {
        let (entity, role) = (entity.into(), role.into());
        Some(FormFor { entity, role })
    };
    let form = async |set: &J, role: &str| {
        let of = of("individual", role);
        let d = p.k.check_form_rules(&admin, Some(set.clone()), of).await;
        d.unwrap().forms.unwrap().fields
    };
    let asked = |f: &std::collections::BTreeMap<String, manifest::form_rules::FieldForm>| {
        f.get("notes")
            .and_then(|f| f.required.clone())
            .unwrap_or_default()
    };
    let managers = form(&set, "manager").await;
    let tutors = form(&set, "tutor").await;
    assert!(
        asked(&managers).contains("record.kind == 'tutor'"),
        "CHECK FORM"
    );
    let locked = |f: &manifest::form_rules::FieldForm| {
        f.read_only.is_some() || f.read_only_once_filled.is_some()
    };
    assert!(
        tutors.get("last_name").is_some_and(locked),
        "CHECK FORM OF A ROLE"
    );
    let others = form(&set, "coordinator").await;
    assert!(
        others.get("last_name").is_none_or(|f| !locked(f)),
        "CHECK FORM OF ANOTHER ROLE"
    );
    // What the role reads nowhere is no question of theirs, though the one who asks reads it.
    assert!(!tutors.contains_key("notes"), "CHECK FORM TELLS MORE");
    // So also of the agency's own fields: each told to the roles that read it.
    let own = |f: &std::collections::BTreeMap<String, manifest::form_rules::FieldForm>| {
        let has = |k: &str| f.get(k).is_some_and(|f| f.required.is_some());
        (has("x.badge"), has("x.secret"))
    };
    assert_eq!(own(&tutors), (true, false), "CHECK FORM OWN UNREAD");
    let answers = tutors.get("x.answer").is_some_and(|f| f.required.is_some());
    assert!(answers, "CHECK FORM OWN ANSWERED");
    assert!(own(&managers).1, "CHECK FORM OWN READ");
    // One that is broken is left out of the form, as it would be of a write.
    assert!(!tutors.contains_key("nowhere"), "CHECK FORM BROKEN");
    let meta = p.k.field_forms(&admin, "individuals").await.unwrap();
    assert!(!asked_in(&meta.fields), "CHECK FORM IS IN FORCE");
    set = json!([]);
    let none =
        p.k.check_form_rules(&admin, Some(set), of("nothing", "tutor"))
            .await;
    let set = Some(json!([]));
    let r =
        p.k.check_form_rules(&admin, set, of("individual", "nobody"))
            .await;
    assert!(r.is_err(), "CHECK FORM OF NOBODY");
    assert!(
        matches!(&none, Err(PortError::Invalid(r)) if r.code == "entity.unknown"),
        "CHECK FORM OF NOTHING"
    );
}

fn asked_in(f: &std::collections::BTreeMap<String, manifest::form_rules::FieldForm>) -> bool {
    let notes = f.get("notes").and_then(|f| f.required.as_deref());
    notes.is_some_and(|r| r.contains("record.kind == 'tutor'"))
}

/// A person who is coordinator and manager over one site: may edit settings, never the whole agency's.
async fn one_site(p: &People) -> kernel_api::RequestCtx {
    let who = ctx(p.w.t.id, Uuid::new_v4());
    let site = p.w.t.org.sites[0][0];
    let q = "INSERT INTO memberships (tenant_id, id, actor_id, org_unit_id, role, scope) VALUES ($1, $2, $3, $4, $5, $6)";
    let scope = json!([site.to_string()]);
    for role in ["coordinator", "manager"] {
        let with: [&(dyn tokio_postgres::types::ToSql + Sync); 6] = [
            &p.w.t.id.0,
            &Uuid::new_v4(),
            &who.actor.0,
            &site,
            &role,
            &scope,
        ];
        p.w.admin.execute(q, &with).await.unwrap();
    }
    let mut info = PrincipalInfo::single("coordinator", vec![site], vec![]);
    info.roles.push("manager".into());
    info.scopes.insert("manager".into(), vec![site]);
    info.units
        .insert("manager".into(), info.units_of("coordinator").to_vec());
    p.w.dir.insert(p.w.t.id, who.actor, info);
    who
}
