//! An agency's rules on the fields it added itself (ADR 033 decisions 15 and 17, ADR 038), through the real write path.
use kernel_api::{RecordId, Records, Value, Write};
use serde_json::{Value as J, json};
use uuid::Uuid;

use super::agency_rules::{admin_of, made_by_tutor, narrow, on, open, passes, rules, saved, store};
use super::fixtures::{at_version, version_of};
use super::form_rules::{People, T, answer, rec, text};
use crate::agency_rules::KEY;
use crate::config_versions::ConfigDraft;
use crate::{KernelError, PrincipalInfo as Who};

/// The agency adds a field to people; `more`: the rest of its definition.
pub(super) async fn add(p: &People, code: &str, ty: &str, more: J) -> Uuid {
    let mut r = rec(&[
        ("entity", text("individual")),
        ("code", text(code)),
        ("type", text(ty)),
        ("label", text(code)),
    ]);
    for (k, v) in more.as_object().unwrap() {
        let v = match v {
            J::Bool(b) => Value::Bool(*b),
            J::String(s) => Value::Uuid(s.parse().unwrap()),
            j => Value::Json(j.clone()),
        };
        r.insert(k.clone(), v);
    }
    make(p, "tenant_fields", r).await
}

async fn make(p: &People, table: &str, r: kernel_api::Record) -> Uuid {
    match p.k.create(&p.manager, table, r).await.expect("made")["id"] {
        Value::Uuid(id) => id,
        ref v => panic!("{v:?}"),
    }
}

/// An option list, and the id of each of its values.
async fn list(p: &People, codes: &[&str]) -> (Uuid, Vec<Uuid>) {
    let l = rec(&[("code", text(codes[0])), ("label", text("Sizes"))]);
    let l = make(p, "option_lists", l).await;
    let mut ids = vec![];
    for c in codes {
        ids.push(value(p, l, c).await);
    }
    (l, ids)
}

async fn value(p: &People, list: Uuid, code: &str) -> Uuid {
    let v = rec(&[
        ("list_id", Value::Uuid(list)),
        ("code", text(code)),
        ("label", text(code)),
    ]);
    make(p, "option_values", v).await
}

fn x(vals: J) -> (&'static str, Value) {
    ("x", Value::Json(vals))
}

/// The tutor of the world, on their site.
fn a_tutor(p: &People) {
    let site = vec![p.w.t.org.sites[0][0]];
    let info = Who {
        roles: vec!["tutor".into()],
        units: [("tutor".to_string(), site)].into(),
        ..Default::default()
    };
    p.w.dir.insert(p.w.t.id, p.w.tutor.actor, info);
}

/// What the record holds of the agency's fields.
async fn held(p: &People, id: RecordId) -> J {
    let q = "SELECT vals FROM tenant_field_values WHERE record_id = $1";
    let row = p.w.admin.query_opt(q, &[&id.0]).await.unwrap();
    row.map_or(json!({}), |r| r.get(0))
}

fn hidden(f: &str) -> (u16, String) {
    (422, format!("form.field_hidden {f}"))
}

fn required(f: &str) -> (u16, String) {
    (422, format!("form.field_required {f}"))
}

/// Its own fields ask, hide and lock like the pack's, on what they hold and on what they are sent, a choice by its code.
#[tokio::test]
async fn an_agencys_own_field_follows_its_rules() {
    let Some(p) = open(&[]).await else { return };
    let (sizes, v) = list(&p, &["small", "large"]).await;
    let (small, large) = (v[0], v[1]);
    add(&p, "size", "choice", json!({ "list_id": sizes })).await;
    add(&p, "sizes", "choices", json!({ "list_id": sizes })).await;
    add(&p, "badge", "text", json!({})).await;
    add(&p, "rank", "int", json!({})).await;
    let id = p.made(&[]).await;
    let set = async |vals: J| answer(&p.update(id, &[x(vals)]).await);

    let large_only = |fate: &str| {
        json!([on(
            "a",
            "x.badge",
            json!({ "visible": "record.x.size == 'large'", "when_hidden": fate }),
        )])
    };
    rules(&p, large_only("keep")).await;
    // By what is sent beside it, then by what is stored.
    let both = json!({ "size": small, "badge": "First" });
    assert_eq!(set(both).await, hidden("x.badge"), "OWN HIDDEN BY SENT");
    assert_eq!(set(json!({ "size": large })).await, passes());
    assert_eq!(set(json!({ "badge": "First" })).await, passes(), "OWN CODE");
    // Hidden and kept: what is there stays.
    assert_eq!(set(json!({ "size": small })).await, passes());
    assert_eq!(held(&p, id).await["badge"], "First", "OWN KEPT VALUE GONE");
    let r = set(json!({ "badge": "Second" })).await;
    assert_eq!(r, hidden("x.badge"), "OWN HIDDEN BY STORED");

    // Cleared with what hides it, and the trail says so, never what it held.
    assert_eq!(set(json!({ "size": large })).await, passes());
    rules(&p, large_only("clear")).await;
    assert_eq!(set(json!({ "size": small })).await, passes());
    assert_eq!(held(&p, id).await.get("badge"), None, "OWN NOT CLEARED");
    let q = "SELECT string_agg(trail::text, ' ') FROM trail WHERE record_id = $1";
    let told: String = p.w.admin.query_one(q, &[&id.0]).await.unwrap().get(0);
    assert!(told.contains("cleared"), "OWN CLEARED UNTOLD {told}");
    assert!(!told.contains("First"), "{told}");
    // Sent and cleared at once: nothing of it is written.
    let q = "SELECT count(*) FROM trail WHERE record_id = $1 AND trail::text LIKE '%badge%'";
    let named = async || -> i64 { p.w.admin.query_one(q, &[&id.0]).await.unwrap().get(0) };
    let before = named().await;
    let both = json!({ "size": small, "badge": "Third" });
    assert_eq!(set(both).await, passes());
    assert_eq!(held(&p, id).await.get("badge"), None, "OWN CLEARED IS KEPT");
    assert!(before > 0);
    assert_eq!(named().await, before, "OWN TRAIL OF NOTHING");

    // Asked for by several choices, by a column, and locked.
    let holds = "record.x.sizes != null && 'small' in record.x.sizes";
    rules(
        &p,
        json!([
            on("a", "x.rank", json!({ "required": holds })),
            on(
                "b",
                "x.badge",
                json!({ "required": "record.city == 'Town'" })
            ),
            on(
                "c",
                "x.size",
                json!({ "read_only": "record.x.rank != null && record.x.rank > 4" })
            ),
        ]),
    )
    .await;
    assert_eq!(set(json!({ "sizes": [large] })).await, passes());
    let r = set(json!({ "sizes": [large, small] })).await;
    assert_eq!(r, required("x.rank"), "OWN NOT ASKED");
    let r = set(json!({ "sizes": [small], "rank": 5 })).await;
    assert_eq!(r, passes());
    let town = [("city", text("Town"))];
    let r = answer(&p.update(id, &town).await);
    assert_eq!(r, required("x.badge"), "OWN ASKED BY A COLUMN");
    let both = [town[0].clone(), x(json!({ "badge": "b" }))];
    assert_eq!(answer(&p.update(id, &both).await), passes());
    let r = set(json!({ "size": large })).await;
    let locked = (409, "form.field_read_only x.size".into());
    assert_eq!(r, locked, "OWN LOCK");
}

/// A field of the agency that a write does not send is not asked for, refused or erased by it, whatever a rule on it
/// says now.
#[tokio::test]
async fn an_agencys_own_field_not_sent_is_left_alone() {
    let Some(p) = open(&[]).await else { return };
    add(&p, "badge", "text", json!({})).await;
    add(&p, "rank", "int", json!({})).await;
    let hide = |fate: &str| json!({ "visible": "false", "when_hidden": fate });
    for (stored, rule) in [
        (json!({ "rank": 1 }), json!({ "required": "true" })),
        (json!({ "badge": "First" }), hide("refuse")),
        (json!({ "badge": "First" }), hide("clear")),
    ] {
        store(&p, json!([])).await;
        let id = p.made(&[x(stored.clone())]).await;
        rules(&p, json!([on("a", "x.badge", rule.clone())])).await;
        let r = answer(&p.update(id, &[x(json!({ "rank": 2 }))]).await);
        assert_eq!(r, passes(), "OWN NOT SENT IS JUDGED {rule}");
        let now = held(&p, id).await;
        assert_eq!(now["badge"], stored["badge"], "OWN NOT SENT IS GONE");
    }
}

/// A hidden question whose answer is kept takes none at a create either.
#[tokio::test]
async fn an_agencys_own_field_hidden_and_kept_is_refused_at_a_create() {
    let Some(p) = open(&[]).await else { return };
    add(&p, "badge", "text", json!({})).await;
    let shown = json!({ "visible": "record.kind == 'tutor'", "when_hidden": "keep" });
    rules(&p, json!([on("a", "x.badge", shown)])).await;
    for (kind, want) in [("learner", hidden("x.badge")), ("tutor", passes())] {
        let new = [("kind", text(kind)), x(json!({ "badge": "First" }))];
        assert_eq!(answer(&p.create(&new).await), want, "OWN CREATE HIDDEN");
    }
}

/// The check of a save knows who reads each field of the agency, and the options of each of its lists; the live set
/// leaves out what the check would refuse.
#[tokio::test]
async fn the_check_knows_the_agencys_own_fields() {
    let Some(p) = open(&[]).await else { return };
    add(&p, "badge", "text", json!({ "read_by": ["tutor"] })).await;
    add(&p, "secret", "text", json!({})).await;
    a_tutor(&p);
    let on_secret = json!({ "visible": "record.x.secret == 'yes'" });
    let set = json!([on("a", "x.badge", on_secret)]);
    let r = saved(&p, &set).await;
    let named = format!("{r:?}").contains("config.form_rule_reads");
    assert!(named, "OWN READERS UNKNOWN: saved {r:?}");
    store(&p, set).await;
    let form = p.k.field_forms(&p.w.tutor, T).await.unwrap().fields;
    assert!(!form.contains_key("x.badge"), "OWN READERS UNKNOWN: live");

    let (sizes, _) = list(&p, &["small", "large"]).await;
    let (shades, _) = list(&p, &["light", "dark"]).await;
    add(&p, "size", "choice", json!({ "list_id": sizes })).await;
    add(&p, "shade", "choice", json!({ "list_id": shades })).await;
    for (cel, known) in [
        ("record.x.size == 'large'", true),
        ("record.x.shade == 'dark'", true),
        ("record.x.shade == 'large'", false),
    ] {
        let ask = json!({ "required": cel });
        let r = saved(&p, &json!([on("a", "notes", ask)])).await;
        assert_eq!(r.is_ok(), known, "OWN LISTS {cel}: {r:?}");
    }
}

/// A definition's bounds hold for later writes alone (ADR 038 decision 1): what is stored still reads as what it is.
#[tokio::test]
async fn a_stored_value_past_its_bounds_is_still_a_number() {
    let Some(p) = open(&[]).await else { return };
    let rate = add(&p, "rate", "decimal", json!({})).await;
    let id = p.made(&[x(json!({ "rate": "50" }))]).await;
    let asks = "record.x.rate != null && record.x.rate > 100.0";
    rules(&p, json!([on("a", "notes", json!({ "required": asks }))])).await;
    let bound = "UPDATE tenant_fields SET max_value = 10 WHERE id = $1";
    p.w.admin.execute(bound, &[&rate]).await.unwrap();
    let r = answer(&p.update(id, &[("notes", Value::Null)]).await);
    assert_eq!(r, passes(), "OWN STORED PAST ITS BOUNDS");
}

/// A command that writes a field of the record goes by the agency's rule on it, which reads what the record holds.
#[tokio::test]
async fn a_command_reads_an_agencys_own_field() {
    let step = "commands:\n  onboarding_step:";
    let ours = "commands:\n  note: { label: command.individual.onboarding_step, by: [user], module_only: true, fields: [notes] }\n  onboarding_step:";
    let Some(p) = open(&[(super::form_rules::PERSON, step, ours)]).await else {
        return;
    };
    add(&p, "rank", "int", json!({})).await;
    let asks = "record.x.rank != null && record.x.rank > 2";
    for (rank, want) in [(2, passes()), (3, required("notes"))] {
        let id = p.made(&[x(json!({ "rank": rank }))]).await;
        rules(&p, json!([on("a", "notes", json!({ "required": asks }))])).await;
        let version = version_of(&p.w.admin, T, id.0).await;
        let w = Write::Command {
            entity: T.into(),
            id,
            command: "note".into(),
            inputs: Default::default(),
            fields: at_version(rec(&[("notes", Value::Null)]), version),
        };
        let r = p.k.k_dry_run(&p.w.coord, vec![w]).await;
        assert_eq!(
            answer(&r.map(|_| rec(&[])).map_err(Into::into)),
            want,
            "OWN COMMAND {rank}"
        );
        store(&p, json!([])).await;
    }
}

/// A question of the pack may wait for a field the agency added, on a change and on a create.
#[tokio::test]
async fn a_pack_field_waits_for_an_agencys_own() {
    let Some(p) = open(&[]).await else { return };
    add(&p, "rank", "int", json!({})).await;
    let asks = "record.x.rank != null && record.x.rank > 2";
    rules(&p, json!([on("a", "notes", json!({ "required": asks }))])).await;
    let id = p.made(&[]).await;
    let set = async |rank: i64| answer(&p.update(id, &[x(json!({ "rank": rank }))]).await);
    assert_eq!(set(2).await, passes());
    assert_eq!(set(3).await, required("notes"), "OWN CONDITION");
    let r = p.create(&[x(json!({ "rank": 3 }))]).await;
    assert_eq!(answer(&r), required("notes"), "OWN CONDITION AT A CREATE");
    let r = p.create(&[x(json!({ "rank": 2 }))]).await;
    assert_eq!(answer(&r), passes());
}

/// A field that its definition asks for is asked while its question is shown: an agency that hides it does not ask.
#[tokio::test]
async fn a_required_field_of_the_agency_is_not_asked_while_hidden() {
    let Some(p) = open(&[]).await else { return };
    add(&p, "badge", "text", json!({ "required": true })).await;
    let shown =
        json!({ "visible": "record.kind == 'tutor'", "when_hidden": "clear", "read_only": "true" });
    rules(&p, json!([on("a", "x.badge", shown)])).await;
    let new = async |kind: &str, vals: J| {
        let mut vals = vals;
        vals["?"] = json!(true);
        p.create(&[("kind", text(kind)), x(vals)]).await
    };
    let r = new("learner", json!({})).await;
    assert_eq!(answer(&r), passes(), "OWN HIDDEN IS ASKED");
    let missing = (422, "field.missing x.badge".to_string());
    assert_eq!(answer(&new("tutor", json!({})).await), missing);
    // Locked, but not before it is filled: the definition asks for it.
    let r = new("tutor", json!({ "badge": "First" })).await;
    assert_eq!(answer(&r), passes(), "OWN ASKED AND LOCKED");
    // Nor is it asked for on a change that sends it empty, as a form may send what it hides.
    let id = p.made(&[("kind", text("learner"))]).await;
    let none = [x(json!({ "badge": null }))];
    let r = answer(&p.update(id, &none).await);
    assert_eq!(r, passes(), "OWN HIDDEN EMPTY IS REFUSED");
    p.put(id, "kind = 'tutor'").await;
    let r = answer(&p.update(id, &none).await);
    let empty = (422, "field.null_not_allowed x.badge".to_string());
    assert_eq!(r, empty, "OWN SHOWN EMPTY PASSES");
    // One sent under a hidden question is not written.
    let made = new("learner", json!({ "badge": "First" })).await.unwrap();
    let Value::Uuid(id) = made["id"] else {
        panic!()
    };
    assert_eq!(held(&p, RecordId(id)).await, json!({}), "OWN CREATE KEEPS");
}

/// Who does not read such a field is not asked for it and is told nothing of it: by the row, on a create and a change,
/// and in the form.
#[tokio::test]
async fn an_agencys_own_field_binds_who_reads_it() {
    let Some(p) = narrow("").await else { return };
    add(&p, "badge", "text", json!({})).await;
    let ask = json!({ "required": "record.department != null" });
    rules(&p, json!([on("a", "x.badge", ask)])).await;
    let set = [("department", text("X"))];
    for (kind, want) in [("learner", passes()), ("staff", required("x.badge"))] {
        let r = made_by_tutor(&p, kind, &set).await;
        assert_eq!(r, want, "OWN CREATE TOLD {kind}");
        let id = p.made(&[]).await;
        p.put(id, &format!("kind = '{kind}', department = NULL"))
            .await;
        let r = p.update_as(&p.w.tutor, id, &set).await;
        assert_eq!(answer(&r), want, "OWN CHANGE TOLD {kind}");
    }
    let Some(p) = open(&[]).await else { return };
    add(&p, "badge", "text", json!({})).await;
    add(&p, "card", "text", json!({ "read_by": ["tutor"] })).await;
    a_tutor(&p);
    let shown = json!({ "visible": "record.kind == 'tutor'" });
    let set = json!([on("a", "x.badge", shown.clone()), on("b", "x.card", shown)]);
    rules(&p, set).await;
    let forms = async |c| {
        let f = p.k.field_forms(c, T).await.unwrap().fields;
        let own = f.into_keys().filter(|f| f.starts_with("x."));
        own.collect::<Vec<_>>().join(",")
    };
    assert_eq!(forms(&p.w.coord).await, "x.badge,x.card");
    assert_eq!(forms(&p.w.tutor).await, "x.card", "OWN FORM TOLD");
}

/// A person's edit of their own fields sends none the agency added, so it is not asked for one, read or not.
#[tokio::test]
async fn an_agencys_own_field_is_not_asked_of_a_self_edit() {
    let Some(p) = open(&[]).await else { return };
    add(&p, "badge", "text", json!({ "read_by": ["tutor"] })).await;
    let id = p.made(&[]).await;
    let me = p.w.tutor.actor.0;
    p.put(id, &format!("actor_id = '{me}', kind = 'tutor'"))
        .await;
    a_tutor(&p);
    let ask = json!({ "required": "record.first_name == 'Bell'" });
    rules(&p, json!([on("a", "x.badge", ask)])).await;
    let bell = [("first_name", text("Bell"))];
    let r = p.update_as(&p.w.tutor, id, &bell).await;
    assert_eq!(answer(&r), passes(), "OWN ASKED OF A SELF EDIT");
    p.put(id, "first_name = 'Ada'").await;
    let r = answer(&p.update(id, &bell).await);
    assert_eq!(r, required("x.badge"));
}

/// A field the person answers themself is theirs to send, so a rule on it holds for their own edit; one beside it that
/// they only read is not asked of them.
#[tokio::test]
async fn an_agencys_own_field_the_person_answers_is_asked_of_them() {
    let Some(p) = open(&[]).await else { return };
    add(&p, "badge", "text", json!({ "by_person": true })).await;
    add(&p, "card", "text", json!({ "read_by": ["tutor"] })).await;
    let id = p.made(&[]).await;
    let me = p.w.tutor.actor.0;
    p.put(id, &format!("actor_id = '{me}', kind = 'tutor'"))
        .await;
    a_tutor(&p);
    let ask = json!({ "required": "record.first_name == 'Bell'" });
    let set = json!([on("a", "x.badge", ask.clone()), on("b", "x.card", ask)]);
    rules(&p, set).await;
    let bell = [("first_name", text("Bell"))];
    let r = p.update_as(&p.w.tutor, id, &bell).await;
    assert_eq!(
        answer(&r),
        required("x.badge"),
        "THEIR OWN ANSWER NOT ASKED"
    );
    let x = ("x", Value::Json(json!({ "badge": "b" })));
    let r = p.update_as(&p.w.tutor, id, &[bell[0].clone(), x]).await;
    assert_eq!(answer(&r), passes(), "THEIR OWN ANSWER REFUSED");
}

/// Every way to save a set reads the fields there are; one that goes takes its rule with it, never a record, and one
/// that comes back brings it back though the set did not change.
#[tokio::test]
async fn a_rule_lives_as_long_as_the_field_it_names() {
    let Some(p) = open(&[]).await else { return };
    let (sizes, _) = list(&p, &["small"]).await;
    let set = json!([on(
        "a",
        "notes",
        json!({ "required": "record.x.size == 'large'" })
    )]);
    let unknown = async || match saved(&p, &set).await {
        Err(KernelError::Invalid(r)) => r.code == "config.form_rule_unknown",
        r => panic!("{r:?}"),
    };
    assert!(unknown().await, "OWN NO FIELD");
    let def = add(&p, "size", "choice", json!({ "list_id": sizes })).await;
    assert!(unknown().await, "OWN NO CODE");
    let id = p.made(&[]).await;
    let small = "SELECT id FROM option_values WHERE code = 'small'";
    let small: Uuid = p.w.admin.query_one(small, &[]).await.unwrap().get(0);
    let write = async |v: Uuid| answer(&p.update(id, &[x(json!({ "size": v }))]).await);
    // Stored before its code is there: left out, then there with the code.
    store(&p, set.clone()).await;
    assert_eq!(write(small).await, passes());
    let large = value(&p, sizes, "large").await;
    assert_eq!(write(large).await, required("notes"), "OWN STALE JOIN");

    let admin = admin_of(&p).await;
    // The one-key write takes it, and so does the settings document.
    let ok = p.k.set_tenant_setting(&admin, KEY.0, set.clone()).await;
    assert!(ok.is_ok(), "OWN KEY SAVE {ok:?}");
    let version = p.k.settings(&admin).await.unwrap().version;
    let change = crate::SettingsChange {
        version,
        values: [(KEY.0.to_string(), Some(set.clone()))].into(),
        reason: Some("asked by the agency".into()),
        ..Default::default()
    };
    let ok = p.k.change_settings(&admin, change, false).await;
    assert!(ok.is_ok(), "OWN DOCUMENT SAVE {ok:?}");
    let why = "asked by the agency";
    let draft = ConfigDraft {
        base_version: ok.unwrap().version,
        changes: [(KEY.0.to_string(), Some(set.clone()))].into(),
    };
    let ok = p.k.save_config_draft(&admin, draft).await;
    assert!(ok.is_ok(), "OWN DRAFT SAVE {ok:?}");
    let ok = p.k.publish_config_draft(&admin, why).await;
    let v = ok.unwrap_or_else(|e| panic!("OWN PUBLISH {e:?}"));
    let ok = p.k.restore_config_version(&admin, v, why).await;
    assert!(ok.is_ok(), "OWN RESTORE {ok:?}");

    let gone = "UPDATE tenant_fields SET status = 'archived' WHERE id = $1";
    p.w.admin.execute(gone, &[&def]).await.unwrap();
    let r = answer(&p.update(id, &[("department", text("X"))]).await);
    assert_eq!(r, passes(), "OWN ARCHIVED STOPS A WRITE");
    assert!(unknown().await, "OWN ARCHIVED IS SAVED");
    let old = p.k.restore_config_version(&admin, v, why).await;
    assert!(old.is_err(), "OWN ARCHIVED IS RESTORED");
}
