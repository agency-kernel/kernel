//! Followed fields (ADR 046) through the real write path: a pupil's address is their contact's while one flag says so.
//! Who may make it start, who moves with whom, what the source's writer learns (nothing), and two saves at once. The
//! pack's own fields play the parts: `managed_by` is the link, a staff member the source.
use kernel_api::{PortError, Record, RecordId, Records, RequestCtx, Value, Write};
use uuid::Uuid;

use super::commands::{World, until_waiters, world};
use super::fixtures::*;
use crate::{Kernel, PrincipalInfo};

const PERSON: &str = "packs/tutoring/blueprints/individual.yaml";
const PERIOD: &str = "packs/tutoring/blueprints/period.yaml";
const CONFIG: &str = "packs/tutoring/config.yaml";
const AUTO: &str = "packs/tutoring/automations.yaml";
const T: &str = "individuals";

const HOME: &str = "follows:
  - { id: home, from: manager, when: { kind: learner }, source: { kind: staff }, while: \"record.locale == 'en'\", fields: { address_line: address_line, postal_code: postal_code, city: city } }
  - { id: start, from: manager, when: { kind: learner }, source: { kind: staff }, fields: { second_contact_name: first_name } }
  - { id: own, fields: { notes: last_name } }
relations:
";
const LINKED: &str =
    "indexes:\n  - { name: individuals_tenant_manager, columns: [tenant_id, managed_by] }\n";

fn text(s: &str) -> Value {
    Value::Text(s.into())
}
fn rec(p: &[(&str, Value)]) -> Record {
    p.iter().map(|(k, v)| (k.to_string(), v.clone())).collect()
}

/// `(status, code, field)` of a refusal; zero for a write that passes.
fn answer<T: std::fmt::Debug>(r: &Result<T, PortError>) -> (u16, String) {
    let one = |r: &kernel_api::Reason| {
        let f = r.params.get("field").and_then(|v| v.as_str());
        format!("{} {}", r.code, f.unwrap_or(""))
    };
    match r {
        Ok(_) => (0, String::new()),
        Err(PortError::Invalid(r)) => (422, one(r)),
        Err(PortError::Refused(r)) => (409, one(r)),
        Err(e) => (1, format!("{e:?}")),
    }
}

struct Home {
    w: World,
    k: Kernel,
    /// Sees the whole agency.
    manager: RequestCtx,
    /// Each sees one site: the pupils' and the staff member's.
    here: RequestCtx,
    there: RequestCtx,
}

impl Home {
    async fn new() -> Option<Home> {
        Self::with(&[]).await
    }
    async fn with(more: &[(&str, &str, &str)]) -> Option<Home> {
        let w = world().await?;
        let who = |role: &str, unit: Uuid| {
            let id = Uuid::new_v4();
            let p = PrincipalInfo::single(role, vec![unit], vec![]);
            w.dir.insert(w.t.id, kernel_api::ActorId(id), p);
            ctx(w.t.id, id)
        };
        let manager = who("manager", w.t.org.net);
        let here = who("coordinator", w.t.org.sites[0][0]);
        let there = who("coordinator", w.t.org.sites[1][0]);
        let edits = [
            (CONFIG, "pupil_roles: [", "pupil_roles: [coordinator, "),
            (PERSON, "\nindexes:\n", ""),
            (PERSON, "\nrelations:\n", ""),
        ];
        let linked = format!("\n{LINKED}");
        let home = format!("\n{HOME}");
        let mut edits = edits.to_vec();
        edits[1].2 = &linked;
        edits[2].2 = &home;
        edits.extend(more);
        let k = w.kernel(super::commands::pack_with(&edits), NOW);
        Some(Home {
            manager,
            here,
            there,
            k,
            w,
        })
    }
    async fn person(&self, site: usize, kind: &str, more: &[(&str, Value)]) -> RecordId {
        self.made(site, kind, more, "created").await
    }
    /// The same, `wall` being what a refusal breaks.
    async fn made(&self, site: usize, kind: &str, more: &[(&str, Value)], wall: &str) -> RecordId {
        let mut r = rec(&[
            ("site_id", Value::Uuid(self.w.t.org.sites[site][0])),
            ("first_name", text("Ada")),
            ("last_name", text("Example")),
            ("kind", text(kind)),
        ]);
        r.extend(rec(more));
        let made = self.k.create(&self.manager, T, r).await.expect(wall);
        match &made["id"] {
            Value::Uuid(id) => RecordId(*id),
            v => panic!("id {v:?}"),
        }
    }
    /// A staff member of the other site, at the first address.
    async fn staff(&self) -> RecordId {
        let at = [("address_line", text("1 Elm Row")), ("city", text("Alder"))];
        self.person(1, "staff", &at).await
    }
    /// A pupil who follows `staff`.
    async fn pupil(&self, staff: RecordId) -> RecordId {
        let id = self
            .person(0, "learner", &[("managed_by", Value::Uuid(staff.0))])
            .await;
        let on = [("locale", text("en"))];
        self.update(&self.manager, id, &on).await.expect("follows");
        id
    }
    async fn update(
        &self,
        c: &RequestCtx,
        id: RecordId,
        set: &[(&str, Value)],
    ) -> Result<Record, PortError> {
        let v = version_of(&self.w.admin, T, id.0).await;
        self.k.update(c, T, id, at_version(rec(set), v)).await
    }
    async fn stored(&self, id: RecordId, col: &str) -> Option<String> {
        let q = format!("SELECT {col}::text FROM individuals WHERE id = $1");
        self.w.admin.query_one(&q, &[&id.0]).await.unwrap().get(0)
    }
    async fn city(&self, id: RecordId) -> String {
        self.stored(id, "city").await.unwrap_or_default()
    }
    async fn put(&self, id: RecordId, set: &str) {
        let q = format!("UPDATE individuals SET {set} WHERE id = $1");
        self.w.admin.execute(&q, &[&id.0]).await.unwrap();
    }
    /// The actions on a record's trail, oldest first.
    async fn trail(&self, id: RecordId) -> Vec<String> {
        let q = "SELECT action FROM trail WHERE record_id = $1 ORDER BY at, id";
        let rows = self.w.admin.query(q, &[&id.0]).await.unwrap();
        rows.iter().map(|r| r.get(0)).collect()
    }
}

fn city(s: &str) -> [(&'static str, Value); 1] {
    [("city", text(s))]
}

#[tokio::test]
async fn a_followed_field_is_the_sources_while_the_condition_holds() {
    let Some(h) = Home::new().await else {
        return;
    };
    let staff = h.staff().await;
    let link = ("managed_by", Value::Uuid(staff.0));
    let pupil = h
        .person(0, "learner", &[link.clone(), ("city", text("Birch"))])
        .await;
    assert_eq!(h.city(pupil).await, "Birch", "FOLLOW OFF: copied too early");
    let on = [("locale", text("en"))];
    let made = h.update(&h.manager, pupil, &on).await.expect("follows");
    assert_eq!(made["city"], text("Alder"), "FOLLOW ON: not the source's");
    assert_eq!(h.city(pupil).await, "Alder");

    let other = h.update(&h.manager, pupil, &city("Cedar")).await;
    assert_eq!(
        answer(&other),
        (409, "form.field_read_only city".into()),
        "FOLLOW LOCKED: another value was taken"
    );
    // What the record stores, sent back, is no change; nor is it when the source has moved on, and it moves too.
    assert_eq!(
        answer(&h.update(&h.manager, pupil, &city("Alder")).await).0,
        0
    );
    h.put(staff, "city = 'Dale'").await;
    let same = h.update(&h.manager, pupil, &city("Alder")).await;
    assert_eq!(answer(&same), (0, String::new()), "FOLLOW SAME VALUE");
    assert_eq!(h.city(pupil).await, "Dale", "FOLLOW LATE: left behind");
    // Nor is the source's own value, sent by who sees it before the record has it.
    h.put(staff, "city = 'Esk'").await;
    let right = h.update(&h.manager, pupil, &city("Esk")).await;
    assert_eq!(answer(&right), (0, String::new()), "FOLLOW AGREED: refused");
    // An automation's value is not refused, and not kept either.
    let flow = RequestCtx {
        cause: kernel_api::Cause::Flow,
        ..h.manager
    };
    let t = h.k.catalog.table(T).unwrap();
    let s = h.k.open(&h.manager, true).await.unwrap();
    let now = h.k.followed(&s, &h.manager, t, pupil.0).await.unwrap();
    let sent = rec(&city("Cedar"));
    let taken = h.k.follow(&s, &flow, t, now.as_ref(), &sent, &sent).await;
    s.tx.rollback().await.unwrap();
    let taken = taken.unwrap();
    assert_eq!(taken.refused, [], "FOLLOW FLOW: refused");
    assert_eq!(taken.fields, rec(&city("Esk")), "FOLLOW FLOW: kept");
    h.put(staff, "city = 'Dale'").await;
    h.update(&h.manager, pupil, &on).await.unwrap();

    // Off: the values stay, and are the record's own.
    let off = [("locale", text("fr"))];
    h.update(&h.manager, pupil, &off).await.unwrap();
    assert_eq!(h.city(pupil).await, "Dale", "FOLLOW END: emptied");
    assert_eq!(
        answer(&h.update(&h.manager, pupil, &city("Cedar")).await).0,
        0
    );
    h.update(&h.manager, staff, &city("Elder")).await.unwrap();
    assert_eq!(h.city(pupil).await, "Cedar", "FOLLOW END: still moved");
    // Another kind of record follows nobody.
    let kept = [
        link.clone(),
        ("city", text("Birch")),
        ("locale", text("en")),
    ];
    let tutor = h.person(0, "tutor", &kept).await;
    assert_eq!(h.city(tutor).await, "Birch", "FOLLOW WHO: a tutor followed");
    // Another kind of source is nobody to follow.
    let tutor = h.person(1, "tutor", &city("Fern")).await;
    h.put(pupil, &format!("managed_by = '{}'", tutor.0)).await;
    h.update(&h.manager, pupil, &on).await.unwrap();
    assert_eq!(
        h.city(pupil).await,
        "Cedar",
        "FOLLOW KIND: a tutor's was taken"
    );
    assert_eq!(
        answer(&h.update(&h.manager, pupil, &city("Gorse")).await).0,
        0
    );
}

#[tokio::test]
async fn a_start_value_is_written_once() {
    let Some(h) = Home::new().await else {
        return;
    };
    let staff = h.staff().await;
    let link = ("managed_by", Value::Uuid(staff.0));
    let left = h.person(0, "learner", std::slice::from_ref(&link)).await;
    let name = h.stored(left, "second_contact_name").await;
    assert_eq!(name.as_deref(), Some("Ada"), "START VALUE: not written");
    let own = [link, ("second_contact_name", text("Bea"))];
    let sent = h.person(0, "learner", &own).await;
    let name = h.stored(sent, "second_contact_name").await;
    assert_eq!(name.as_deref(), Some("Bea"), "START VALUE: a sent one lost");
    let none = [("second_contact_name", Value::Null)];
    h.update(&h.manager, left, &none).await.unwrap();
    let first = [("first_name", text("Cleo"))];
    h.update(&h.manager, staff, &first).await.unwrap();
    h.update(&h.manager, left, &city("Birch")).await.unwrap();
    let name = h.stored(left, "second_contact_name").await;
    assert_eq!(name, None, "START VALUE: written again");
    // An entry that names no kind is everyone's, and its source the record itself.
    let link = h.stored(staff, "notes").await;
    assert_eq!(link.as_deref(), Some("Example"), "START VALUE: of any kind");
}

#[tokio::test]
async fn followers_move_with_a_source_whose_writer_never_sees_them() {
    let Some(h) = Home::new().await else {
        return;
    };
    let staff = h.staff().await;
    let pupil = h.pupil(staff).await;
    let apart = h
        .person(
            0,
            "learner",
            &[
                ("managed_by", Value::Uuid(staff.0)),
                ("city", text("Birch")),
            ],
        )
        .await;
    assert!(matches!(
        h.k.get(&h.there, T, pupil).await,
        Err(PortError::NotFound)
    ));
    let (v, seen) = (
        version_of(&h.w.admin, T, pupil.0).await,
        h.trail(staff).await,
    );
    let said = h.update(&h.there, staff, &city("Dale")).await;
    assert_eq!(answer(&said), (0, String::new()), "FOLLOW SOURCE REFUSED");
    assert_eq!(h.city(pupil).await, "Dale", "FOLLOW MOVE: left behind");
    assert_eq!(h.city(apart).await, "Birch", "FOLLOW MOVE: not a follower");
    assert_eq!(
        version_of(&h.w.admin, T, pupil.0).await,
        v + 1,
        "FOLLOW VERSION"
    );
    assert_eq!(
        h.trail(pupil).await.last().unwrap(),
        "follow",
        "FOLLOW TRAIL"
    );
    let q = "SELECT changes->'city' FROM trail WHERE record_id = $1 AND action = 'follow'";
    let row = h.w.admin.query_one(q, &[&pupil.0]).await.unwrap();
    let kept: Option<serde_json::Value> = row.get(0);
    let kept = kept.map(|v| v[1].clone());
    assert_eq!(kept, Some("Dale".into()), "FOLLOW VALUES");
    // The source's own trail holds its update, and its answer nothing of the pupil.
    assert_eq!(h.trail(staff).await.len(), seen.len() + 1, "FOLLOW TOLD");
    assert!(!format!("{said:?}").contains(&pupil.0.to_string()));
    // A write that changes no followed field moves nothing.
    let other = [("department", text("7"))];
    h.update(&h.there, staff, &other).await.unwrap();
    assert_eq!(version_of(&h.w.admin, T, pupil.0).await, v + 1);
    // The preview moves nothing.
    let sv = version_of(&h.w.admin, T, staff.0).await;
    let preview = Write::Update {
        entity: T.into(),
        id: staff,
        fields: at_version(rec(&city("Elder")), sv),
    };
    h.k.dry_run(&h.there, vec![preview]).await.expect("preview");
    assert_eq!(h.city(pupil).await, "Dale", "FOLLOW PREVIEW: stored");

    // A staff member no more: followed no more, nothing refused, the pupil keeps the values.
    let gone = [("kind", text("tutor")), ("city", text("Fern"))];
    assert_eq!(answer(&h.update(&h.manager, staff, &gone).await).0, 0);
    assert_eq!(h.city(pupil).await, "Dale", "FOLLOW KIND: moved by a tutor");
    // The entry tells when an internal field changed: hidden from who may not see it (ADR 004).
    let all = h.k.history(&h.manager, T, pupil, 50).await.unwrap();
    assert!(all.entries.iter().any(|e| e.action == "follow"));
    let t = h.k.catalog.table(T).unwrap();
    assert!(
        crate::masks::actions_setting_internal(t).contains("follow"),
        "FOLLOW HISTORY: shown to who may not see the copy"
    );
}

#[tokio::test]
async fn only_who_sees_the_source_makes_a_record_follow_it() {
    let Some(h) = Home::new().await else {
        return;
    };
    let staff = h.staff().await;
    let link = [
        ("managed_by", Value::Uuid(staff.0)),
        ("city", text("Birch")),
    ];
    let pupil = h.person(0, "learner", &link).await;
    let on = [("locale", text("en"))];
    let unseen = (422, "field.ref_not_found managed_by".to_string());
    // The answer of an unknown id, in the write and in its preview, and nothing kept.
    let unknown = [("managed_by", Value::Uuid(Uuid::new_v4()))];
    assert_eq!(answer(&h.update(&h.here, pupil, &unknown).await), unseen);
    assert_eq!(
        answer(&h.update(&h.here, pupil, &on).await),
        unseen,
        "FOLLOW START: an address they may not open was copied"
    );
    let v = version_of(&h.w.admin, T, pupil.0).await;
    let write = Write::Update {
        entity: T.into(),
        id: pupil,
        fields: at_version(rec(&on), v),
    };
    let preview = h.k.dry_run(&h.here, vec![write]).await;
    assert_eq!(
        answer(&preview),
        unseen,
        "FOLLOW START: the preview showed it"
    );
    assert_eq!(h.city(pupil).await, "Birch");
    // The same answer for a record that is nobody to follow: the refusal does not tell its kind.
    h.put(staff, "kind = 'tutor'").await;
    assert_eq!(
        answer(&h.update(&h.here, pupil, &on).await),
        unseen,
        "FOLLOW START: the refusal told the kind of an unseen record"
    );
    h.put(staff, "kind = 'staff'").await;

    // It follows by someone who sees both: then whoever may edit the pupil goes on, and changes no copy.
    h.update(&h.manager, pupil, &on).await.unwrap();
    h.put(staff, "city = 'Dale'").await;
    let name = [("first_name", text("Bea"))];
    assert_eq!(answer(&h.update(&h.here, pupil, &name).await).0, 0);
    assert_eq!(
        h.city(pupil).await,
        "Alder",
        "FOLLOW UNSEEN: a write brought in what its writer may not open"
    );
    // The source's own value is refused like any other: agreeing with a guess would tell it.
    let read_only = (409, "form.field_read_only city".to_string());
    assert_eq!(
        answer(&h.update(&h.here, pupil, &city("Cedar")).await),
        read_only
    );
    assert_eq!(
        answer(&h.update(&h.here, pupil, &city("Dale")).await),
        read_only,
        "FOLLOW GUESS: the refusal told the source's value"
    );
    // Nor does it tell what the source is by now, in the write or in its preview.
    h.put(staff, "kind = 'tutor'").await;
    assert_eq!(
        answer(&h.update(&h.here, pupil, &city("Cedar")).await),
        read_only,
        "FOLLOW KIND: the refusal told what the source became"
    );
    let v = version_of(&h.w.admin, T, pupil.0).await;
    let write = Write::Update {
        entity: T.into(),
        id: pupil,
        fields: at_version(rec(&city("Cedar")), v),
    };
    let preview = h.k.dry_run(&h.here, vec![write]).await;
    assert_eq!(answer(&preview), read_only, "FOLLOW KIND: the preview");
    // Who sees the source sees that it is nobody to follow, and the field is free.
    let r = h.update(&h.manager, pupil, &city("Elm")).await;
    assert_eq!(answer(&r).0, 0, "FOLLOW KIND: {r:?}");
    h.put(staff, "kind = 'staff'").await;
    let off = [("locale", text("fr")), ("city", text("Cedar"))];
    assert_eq!(answer(&h.update(&h.here, pupil, &off).await).0, 0);
    assert_eq!(h.city(pupil).await, "Cedar", "FOLLOW STOP");
}

/// A command that writes the link, the condition or a copy meets the same walls as an update, and its source is locked
/// first. The person's own command brings a copy along without asking for the right to write it.
#[tokio::test]
async fn a_command_follows_like_an_update() {
    let commands = "\ncommands:
  settle:
    label: command.individual.onboarding_step
    by: [user]
    module_only: true
    fields: [managed_by, locale, city, first_name]
  my_name:
    label: command.individual.onboarding_step
    by: [user]
    module_only: true
    fields: [first_name, second_contact_name]
";
    let kept =
        "id: own, while: \"record.kind == 'tutor'\", fields: { second_contact_name: first_name }";
    let edits = [
        (PERSON, "\ncommands:\n", commands),
        (
            PERSON,
            "{ second_contact_name: first_name }",
            "{ notes: first_name }",
        ),
        (PERSON, "id: own, fields: { notes: last_name }", kept),
        // Open to its readers: only the right to edit is in the way of who sends it.
        (
            PERSON,
            "profile_flags, second_contact_name, ",
            "profile_flags, ",
        ),
        (PERSON, "gender, second_contact_name, ", "gender, "),
    ];
    let Some(h) = Home::with(&edits).await else {
        return;
    };
    let run = async |c: &RequestCtx, id: RecordId, name: &str, set: &[(&str, Value)]| {
        let v = version_of(&h.w.admin, T, id.0).await;
        let set = at_version(rec(set), v);
        h.k.command(c, T, id, name, Record::new(), set).await
    };
    let staff = h.staff().await;
    let link = [("managed_by", Value::Uuid(staff.0))];
    let pupil = h.person(0, "learner", &link).await;
    let on = [("locale", text("en"))];
    assert_eq!(
        answer(&run(&h.here, pupil, "settle", &on).await),
        (422, "field.ref_not_found managed_by".into()),
        "FOLLOW COMMAND: an address they may not open was copied"
    );
    assert_eq!(h.city(pupil).await, "");
    let r = run(&h.manager, pupil, "settle", &on).await;
    assert_eq!(answer(&r).0, 0, "{r:?}");
    assert_eq!(h.city(pupil).await, "Alder", "FOLLOW COMMAND: not copied");
    for c in [&h.here, &h.manager] {
        assert_eq!(
            answer(&run(c, pupil, "settle", &city("Cedar")).await),
            (409, "form.field_read_only city".into()),
            "FOLLOW COMMAND: another value was taken"
        );
    }
    let bea = [("first_name", text("Bea"))];
    let write = run(&h.manager, pupil, "settle", &bea);
    assert!(
        waits_first(&h, staff, pupil, write).await,
        "FOLLOW COMMAND ORDER: the follower was locked before its source"
    );

    // Their own name, copied to a field they read and may not write: the copy is the server's, and no command or update
    // lets them send it.
    let me = h.w.t.tutors[0];
    let mut p = PrincipalInfo::single("tutor", vec![], vec![]);
    p.units = [("tutor".to_string(), vec![h.w.t.org.sites[0][0]])].into();
    h.w.dir.insert(h.w.t.id, kernel_api::ActorId(me), p);
    let own = h.person(0, "tutor", &[]).await;
    h.put(own, &format!("actor_id = '{me}'")).await;
    let name = |s: &str| ("first_name", text(s));
    let r = run(&h.w.tutor, own, "my_name", &[name("Second")]).await;
    assert_eq!(answer(&r).0, 0, "FOLLOW COMMAND OWN: {r:?}");
    assert_eq!(
        h.stored(own, "second_contact_name").await.as_deref(),
        Some("Second")
    );
    let r = h.update(&h.w.tutor, own, &[name("Third")]).await;
    assert_eq!(answer(&r).0, 0, "FOLLOW OWN: {r:?}");
    assert_eq!(
        h.stored(own, "second_contact_name").await.as_deref(),
        Some("Third")
    );
    let both = [name("Fourth"), ("second_contact_name", text("Fourth"))];
    let r = run(&h.w.tutor, own, "my_name", &both).await;
    assert!(r.is_err(), "FOLLOW COMMAND OWN: a staff field was sent");
    let r = h.update(&h.w.tutor, own, &both).await;
    assert!(r.is_err(), "FOLLOW OWN: a staff field was sent");
    assert_eq!(
        h.stored(own, "second_contact_name").await.as_deref(),
        Some("Third")
    );
}

/// A masked field of a source they do see: the same refusal.
#[tokio::test]
async fn a_masked_source_field_makes_nobody_follow() {
    let Some(h) = Home::new().await else {
        return;
    };
    let staff = h.staff().await;
    let link = [("managed_by", Value::Uuid(staff.0))];
    let pupil = h.person(0, "learner", &link).await;
    let t = h.k.catalog.table(T).unwrap();
    let e = &t.follows[0].decl;
    let who = Uuid::new_v4();
    let p = PrincipalInfo::single("remote_coordinator", vec![h.w.t.org.net], vec![]);
    h.w.dir.insert(h.w.t.id, kernel_api::ActorId(who), p);
    let c = ctx(h.w.t.id, who);
    h.k.get(&c, T, staff).await.expect("they see the record");
    let start = &t.follows[1].decl;
    // A tutor reads their own record's address, as its person.
    let own = h.person(0, "tutor", &[]).await;
    h.put(own, &format!("actor_id = '{}'", h.w.t.tutors[0]))
        .await;
    let unit = vec![h.w.t.org.sites[0][0]];
    let mut p = PrincipalInfo::single("tutor", vec![], vec![]);
    p.units = [("tutor".to_string(), unit)].into();
    h.w.dir
        .insert(h.w.t.id, kernel_api::ActorId(h.w.t.tutors[0]), p);
    // Never shown to the person themself: only who reads every internal field hands it on.
    let mut staffs = e.clone();
    staffs.fields = [("notes".to_string(), "notes".to_string())].into();
    for (who, c, id, e, sees) in [
        ("who reads every field", &h.manager, staff, e, true),
        ("a coordinator of its site", &h.there, staff, e, true),
        ("a masked field", &c, staff, e, false),
        ("an open field", &c, staff, start, true),
        ("another site", &h.here, staff, start, false),
        ("the person", &h.w.tutor, own, e, true),
        ("the person, a staff field", &h.w.tutor, own, &staffs, false),
        ("staff, a staff field", &h.there, staff, &staffs, true),
    ] {
        let s = h.k.open(c, true).await.unwrap();
        let r = h.k.sees_source(&s, c, t, id.0, e).await.unwrap();
        s.tx.rollback().await.unwrap();
        assert_eq!(r, sees, "FOLLOW MASK {who}: handed on, or not");
    }
    assert_eq!(h.city(pupil).await, "");
}

#[tokio::test]
async fn one_more_follower_than_allowed_is_refused_to_the_follower() {
    let limit = [(CONFIG, "values:\n", "values:\n  forms.followers_max: 2\n")];
    let Some(h) = Home::with(&limit).await else {
        return;
    };
    let staff = h.staff().await;
    let link = [("managed_by", Value::Uuid(staff.0))];
    let (a, b) = (h.pupil(staff).await, h.pupil(staff).await);
    let c = h.person(0, "learner", &link).await;
    let on = [("locale", text("en"))];
    assert_eq!(
        answer(&h.update(&h.manager, c, &on).await),
        (409, "form.too_many_followers managed_by".into()),
        "FOLLOW LIMIT: one too many"
    );
    // The two go on, and past the limit (it was lowered) the source is saved and moves them all.
    assert_eq!(
        answer(&h.update(&h.manager, a, &[("department", text("7"))]).await).0,
        0
    );
    h.put(c, "locale = 'en'").await;
    let r = h.update(&h.there, staff, &city("Dale")).await;
    assert_eq!(
        answer(&r),
        (0, String::new()),
        "FOLLOW LIMIT: asked of the source"
    );
    for x in [a, b, c] {
        assert_eq!(h.city(x).await, "Dale", "FOLLOW LIMIT: left behind");
    }
    let name = [("first_name", text("Bea"))];
    assert_eq!(
        answer(&h.update(&h.manager, a, &name).await),
        (0, String::new()),
        "FOLLOW LIMIT: asked of who follows already"
    );
    // Who names the record and does not follow it does not count; who moves to it does.
    let next = h.staff().await;
    let named = [("managed_by", Value::Uuid(next.0))];
    h.person(0, "learner", &named).await;
    let d = h.pupil(next).await;
    h.pupil(next).await;
    assert_eq!(
        answer(&h.update(&h.manager, d, &link).await),
        (409, "form.too_many_followers managed_by".into()),
        "FOLLOW LIMIT: not asked of who moves to it"
    );
}

/// A condition that fails is false: the person's own value stays theirs.
#[tokio::test]
async fn a_condition_that_fails_replaces_nothing() {
    let fails = [(
        PERSON,
        "record.locale == 'en'",
        "record.engagement_months > 2",
    )];
    let Some(h) = Home::with(&fails).await else {
        return;
    };
    let staff = h.staff().await;
    let link = [
        ("managed_by", Value::Uuid(staff.0)),
        ("city", text("Birch")),
    ];
    let pupil = h.made(0, "learner", &link, "FOLLOW ERROR: replaced").await;
    assert_eq!(h.city(pupil).await, "Birch", "FOLLOW ERROR: replaced");
    h.update(&h.there, staff, &city("Dale")).await.unwrap();
    assert_eq!(h.city(pupil).await, "Birch", "FOLLOW ERROR: moved");
    let months = [("engagement_months", Value::Int(3))];
    h.update(&h.manager, pupil, &months).await.unwrap();
    assert_eq!(h.city(pupil).await, "Dale");
}

/// A form rule that empties the condition's field ends the following in the same write.
#[tokio::test]
async fn a_cleared_condition_copies_nothing() {
    let rule = "form_rules:\n  - { id: shared, fields: [hours_target], visible: \"record.support_kind == 'individual'\" }\nrelations:\n";
    let edits = [
        (PERSON, "relations:\n", rule),
        (
            PERSON,
            "record.locale == 'en'",
            "record.hours_target != null",
        ),
    ];
    let Some(h) = Home::with(&edits).await else {
        return;
    };
    let staff = h.staff().await;
    let set = [
        ("managed_by", Value::Uuid(staff.0)),
        ("city", text("Birch")),
        ("hours_target", Value::Int(20)),
    ];
    let wall = "FOLLOW CLEARED: a copy was kept from a condition the write emptied";
    let pupil = h.made(0, "learner", &set, wall).await;
    assert_eq!(
        (h.stored(pupil, "hours_target").await, h.city(pupil).await),
        (None, "Birch".into()),
        "{wall}"
    );
}

/// The same for a rule that empties the link, or the field that says who follows.
#[tokio::test]
async fn a_cleared_link_or_kind_copies_nothing() {
    let rule = |f: &str| {
        format!(
            "form_rules:\n  - {{ id: shared, fields: [{f}], visible: \"record.hours_target != null\" }}\nrelations:\n"
        )
    };
    let who = "when: { kind: learner }, source: { kind: staff }, while";
    let by = "when: { support_kind: individual }, source: { support_kind: collective }, while";
    for (f, kind) in [("managed_by", who), ("support_kind", by)] {
        let rule = rule(f);
        let (start, begun) = (
            who.replace("while", "fields"),
            kind.replace("while", "fields"),
        );
        let edits = [
            (PERSON, "relations:\n", &*rule),
            (PERSON, who, kind),
            (PERSON, &*start, &*begun),
        ];
        let Some(h) = Home::with(&edits).await else {
            return;
        };
        let staff = h.staff().await;
        h.put(staff, "support_kind = 'collective'").await;
        let set = [
            ("managed_by", Value::Uuid(staff.0)),
            ("support_kind", text("individual")),
            ("locale", text("en")),
            ("city", text("Birch")),
        ];
        let wall = format!("FOLLOW CLEARED {f}: a copy was kept");
        let pupil = h.made(0, "learner", &set, &wall).await;
        assert_eq!(
            (h.stored(pupil, f).await, h.city(pupil).await),
            (None, "Birch".into()),
            "{wall}"
        );
    }
}

/// The rule judged the value on the source: an old one that no longer passes stops nobody who follows it.
#[tokio::test]
async fn a_rule_is_asked_of_the_source_alone() {
    let rule = "\nrules:\n  - { require: \"record.postal_code == null || size(record.postal_code) == 5\", refused: individual.postal_code_invalid }\n";
    let Some(h) = Home::with(&[(PERSON, "\nrules:\n", rule)]).await else {
        return;
    };
    let staff = h.staff().await;
    let pupil = h.pupil(staff).await;
    h.put(staff, "postal_code = 'old'").await;
    let r = h
        .update(&h.manager, pupil, &[("first_name", text("Bea"))])
        .await;
    assert_eq!(answer(&r), (0, String::new()), "FOLLOW RULE: asked again");
    assert_eq!(h.stored(pupil, "postal_code").await.as_deref(), Some("old"));
    // Its own value is judged as ever.
    let own = [("locale", text("fr")), ("postal_code", text("x"))];
    assert_eq!(
        answer(&h.update(&h.manager, pupil, &own).await).0,
        422,
        "FOLLOW RULE: skipped"
    );
}

/// The copy's rule is skipped for a copy of this source, kept by this entry, and for nothing else.
#[tokio::test]
async fn a_rule_is_skipped_for_a_kept_copy_only() {
    let rules = "\nrules:\n  - { require: \"record.postal_code == null || size(record.postal_code) == 5\", refused: individual.postal_code_invalid }\n  - { require: \"record.engagement_months == null || record.engagement_months < 10\", refused: individual.postal_code_invalid }\n  - { require: \"record.department != 'x'\", refused: individual.postal_code_invalid }\n";
    let started = "second_contact_name: first_name, engagement_months: engagement_months }";
    let edits = [
        (PERSON, "\nrules:\n", rules),
        (PERSON, "second_contact_name: first_name }", started),
    ];
    let Some(h) = Home::with(&edits).await else {
        return;
    };
    let staff = h.staff().await;
    let pupil = h.pupil(staff).await;
    let old = "postal_code = 'old', engagement_months = 20, department = 'x'";
    h.put(staff, old).await;
    let name = ("first_name", text("Bea"));
    let judged = async |set: &[(&str, Value)], wall: &str| {
        let r = h.update(&h.manager, pupil, set).await;
        assert_eq!(answer(&r).0, 422, "FOLLOW JUDGED {wall}: not asked");
    };
    judged(&[("department", text("x"))], "no copy").await;
    let months = [("engagement_months", Value::Int(20))];
    judged(&months, "a start value").await;
    h.put(pupil, "postal_code = 'old'").await;
    judged(&[("locale", text("fr"))], "no more a follower").await;
    h.put(staff, "kind = 'tutor'").await;
    judged(std::slice::from_ref(&name), "no more a source").await;
    // Who may not open the source gets one answer whatever it holds and is: the copy is not theirs to mend.
    for (kind, code) in [("tutor", "odd"), ("staff", "odd"), ("staff", "12345")] {
        h.put(staff, &format!("kind = '{kind}', postal_code = '{code}'"))
            .await;
        h.put(pupil, "postal_code = 'odd'").await;
        let r = h.update(&h.here, pupil, std::slice::from_ref(&name)).await;
        let wall = "FOLLOW JUDGED unseen: the answer told what the source holds";
        assert_eq!(answer(&r), (0, String::new()), "{wall}: {kind} {code}");
        assert_eq!(h.stored(pupil, "postal_code").await.as_deref(), Some("odd"));
    }
    // A rule that reads no field of the record was asked of no source.
    let t = h.k.catalog.table(T).unwrap();
    let s = h.k.open(&h.manager, true).await.unwrap();
    let now =
        h.k.followed(&s, &h.manager, t, pupil.0)
            .await
            .unwrap()
            .unwrap();
    let r = h.k.judged_on_source(&s, &h.manager, t, &now, "1 == 2");
    assert!(!r.await.unwrap(), "FOLLOW JUDGED no field: not asked");
    s.tx.rollback().await.unwrap();
}

/// Terms whose zone is their school year's: records without a masked field, and with a state that takes no writes.
struct Year {
    h: Home,
    year: RecordId,
    terms: Vec<RecordId>,
}

impl Year {
    async fn with(more: &[(&str, &str, &str)]) -> Option<Year> {
        let follows = "\nfollows:\n  - { id: zone, from: school_year, when: { kind: term }, source: { kind: school_year }, while: \"record.recurring == true\", fields: { zone: zone, description: description } }\nrelations:\n";
        let mut edits = vec![(PERIOD, "\nrelations:\n", follows)];
        edits.extend(more);
        let h = Home::with(&edits).await?;
        let day = |s: &str| Value::Date(s.parse().unwrap());
        let make = async |kind: &str, more: Vec<(&str, Value)>| {
            let mut r = rec(&[
                ("org_unit_id", Value::Uuid(h.w.t.org.net)),
                ("kind", text(kind)),
                ("name", text("Autumn")),
                ("starts_on", day("2026-09-01")),
                ("ends_on", day("2026-12-20")),
                ("time_zone", text("Europe/Paris")),
            ]);
            r.extend(rec(&more));
            let r = h.k.create(&h.manager, "periods", r).await.expect("period");
            match r["id"] {
                Value::Uuid(id) => RecordId(id),
                _ => panic!("id"),
            }
        };
        let year = make("school_year", vec![("zone", text("A"))]).await;
        let mut terms = vec![];
        for _ in 0..2 {
            let more = vec![
                ("school_year_id", Value::Uuid(year.0)),
                ("recurring", Value::Bool(true)),
            ];
            terms.push(make("term", more).await);
        }
        Some(Year { h, year, terms })
    }
    async fn rezone(&self, zone: &str) {
        let v = version_of(&self.h.w.admin, "periods", self.year.0).await;
        let set = at_version(rec(&[("zone", text(zone))]), v);
        let r = self.h.k.update(&self.h.manager, "periods", self.year, set);
        r.await.expect("a source is never refused");
    }
    async fn zone(&self, id: RecordId) -> String {
        let q = "SELECT zone FROM periods WHERE id = $1";
        self.h.w.admin.query_one(q, &[&id.0]).await.unwrap().get(0)
    }
}

/// A follower in a read-only state is left alone, and nobody is told.
#[tokio::test]
async fn an_archived_follower_is_left_alone() {
    let Some(y) = Year::with(&[]).await else {
        return;
    };
    let q = "UPDATE periods SET status = 'archived' WHERE id = $1";
    let archived = y.terms[1];
    y.h.w.admin.execute(q, &[&archived.0]).await.unwrap();
    y.rezone("B").await;
    assert_eq!(
        (y.zone(y.terms[0]).await, y.zone(archived).await),
        ("B".into(), "A".into()),
        "FOLLOW ARCHIVED: a closed record was written"
    );
}

/// Its automations run, one level deeper than the write that moved it, and can tell why.
#[tokio::test]
async fn a_followers_automations_run_one_level_deeper() {
    let auto = "automations:\n  - id: moved_note\n    version: 1\n    label: automation.report_nudge\n    run_as: reminders\n    trigger: { record_changed: { entity: period, fields: [zone] } }\n    actions:\n      - notify:\n          id: tell\n          to: school_year_id\n          channel: in_app\n          template: message.report.write_now\n          purpose: session_updates\n          payload: { title: name }\n";
    let Some(y) = Year::with(&[(AUTO, "automations:\n", auto)]).await else {
        return;
    };
    y.rezone("B").await;
    let q = "SELECT record_id, depth, event->>'cascade' FROM jobs WHERE flow = 'moved_note' ORDER BY depth, record_id";
    let rows = y.h.w.admin.query(q, &[]).await.unwrap();
    let jobs: Vec<(Uuid, i64, Option<String>)> = rows
        .iter()
        .map(|r| (r.get(0), r.get(1), r.get(2)))
        .collect();
    let mut terms: Vec<Uuid> = y.terms.iter().map(|t| t.0).collect();
    terms.sort();
    let why = || Some("follow".to_string());
    assert_eq!(
        jobs,
        [
            (y.year.0, 0, None),
            (terms[0], 1, why()),
            (terms[1], 1, why())
        ],
        "FOLLOW DEPTH: a follower's job is no deeper, or does not say why"
    );
}

/// Only a copy that changed is a change, and what follows in the same request is no follower's.
#[tokio::test]
async fn a_move_says_only_what_changed() {
    let auto = "automations:\n  - id: moved_note\n    version: 1\n    label: automation.report_nudge\n    run_as: reminders\n    trigger: { record_changed: { entity: period, fields: [zone] } }\n    actions:\n      - notify:\n          id: tell\n          to: school_year_id\n          channel: in_app\n          template: message.report.write_now\n          purpose: session_updates\n          payload: { title: name }\n";
    let Some(y) = Year::with(&[(AUTO, "automations:\n", auto)]).await else {
        return;
    };
    let (h, admin) = (&y.h, &y.h.w.admin);
    let update = async |id: RecordId, set: &[(&str, Value)]| Write::Update {
        entity: "periods".into(),
        id,
        fields: at_version(rec(set), version_of(admin, "periods", id.0).await),
    };
    let jobs = async || -> Vec<(Uuid, i64, Option<String>)> {
        let q = "SELECT record_id, depth, event->>'cascade' FROM jobs WHERE flow = 'moved_note' ORDER BY depth";
        let rows = admin.query(q, &[]).await.unwrap();
        rows.iter()
            .map(|r| (r.get(0), r.get(1), r.get(2)))
            .collect()
    };
    let told = update(y.year, &[("description", text("Hours"))]).await;
    h.k.batch(&h.manager, vec![told]).await.unwrap();
    let q = "SELECT description FROM periods WHERE id = $1";
    let got = admin.query_one(q, &[&y.terms[0].0]).await.unwrap();
    assert_eq!(got.get::<_, Option<String>>(0).as_deref(), Some("Hours"));
    assert_eq!(jobs().await, [], "FOLLOW EVENT: a zone nobody changed");
    // A copy that is right already is not written.
    let set = "UPDATE periods SET zone = 'B' WHERE id = $1";
    admin.execute(set, &[&y.terms[0].0]).await.unwrap();
    let v = version_of(admin, "periods", y.terms[0].0).await;
    // A term that follows nobody, changed after the year in one request.
    let off = "UPDATE periods SET recurring = false WHERE id = $1";
    admin.execute(off, &[&y.terms[1].0]).await.unwrap();
    let both = vec![
        update(y.year, &[("zone", text("B"))]).await,
        update(y.terms[1], &[("zone", text("C"))]).await,
    ];
    h.k.batch(&h.manager, both).await.unwrap();
    assert_eq!(
        version_of(admin, "periods", y.terms[0].0).await,
        v,
        "FOLLOW EQUAL: written again"
    );
    // One that is moved, and the same term after it.
    let both = vec![
        update(y.year, &[("zone", text("D"))]).await,
        update(y.terms[1], &[("zone", text("E"))]).await,
    ];
    h.k.batch(&h.manager, both).await.unwrap();
    let (mut got, own) = (jobs().await, |id: RecordId| (id.0, 0, None));
    let (year, other) = (own(y.year), own(y.terms[1]));
    let moved = (y.terms[0].0, 1, Some("follow".to_string()));
    let mut want = vec![year.clone(), year, other.clone(), other, moved];
    got.sort();
    want.sort();
    assert_eq!(
        got, want,
        "FOLLOW AFTER: a later write passed for a follower's"
    );
}

/// A source moved inside a command's cascade: the cascade's next writes name the command again.
#[tokio::test]
async fn a_move_gives_back_the_cascade_it_ran_in() {
    let Some(h) = Home::new().await else {
        return;
    };
    let s = h.k.open(&h.manager, true).await.unwrap();
    let of = || s.cascade_of.lock().unwrap().clone();
    let command = Some("person.archive".to_string());
    *s.cascade_of.lock().unwrap() = command.clone();
    let moving = crate::follows::Moving::of(&s);
    assert_eq!((of().as_deref(), s.job_depth()), (Some("follow"), 1));
    drop(moving);
    assert_eq!(of(), command, "FOLLOW AFTER: the command is forgotten");
    assert_eq!(s.job_depth(), 0);
    s.tx.rollback().await.unwrap();
}

/// More followers than one page holds all move.
#[tokio::test]
async fn followers_past_one_page_move() {
    let Some(mut h) = Home::new().await else {
        return;
    };
    let staff = h.staff().await;
    let pupils = [
        h.pupil(staff).await,
        h.pupil(staff).await,
        h.pupil(staff).await,
    ];
    h.k.limits.list.max = 1;
    h.update(&h.there, staff, &city("Dale")).await.unwrap();
    for p in pupils {
        assert_eq!(h.city(p).await, "Dale", "FOLLOW PAGE: left behind");
    }
}

/// Between the list and the lock a record may have stopped following: it is asked again.
#[tokio::test]
async fn who_stopped_following_is_not_moved() {
    let Some(h) = Home::new().await else {
        return;
    };
    let staff = h.staff().await;
    let link = [
        ("managed_by", Value::Uuid(staff.0)),
        ("city", text("Birch")),
    ];
    let off = h.person(0, "learner", &link).await;
    let gone = h.pupil(h.staff().await).await;
    h.put(gone, "city = 'Birch'").await;
    let t = h.k.catalog.table(T).unwrap();
    let s = h.k.open(&h.manager, true).await.unwrap();
    let rec = h.k.followed(&s, &h.manager, t, staff.0).await.unwrap();
    let by = &t.followed[0];
    for id in [off, gone] {
        let to = (t, by.on, &by.decl);
        h.k.move_one(&s, &h.manager, to, id.0, staff.0, rec.as_ref().unwrap())
            .await
            .unwrap();
    }
    s.tx.commit().await.unwrap();
    for (id, why) in [(off, "stopped"), (gone, "follows another")] {
        assert_eq!(h.city(id).await, "Birch", "FOLLOW AGAIN: {why}");
    }
}

/// A record of a module the agency does not use is neither followed nor moved.
#[tokio::test]
async fn a_module_that_is_off_takes_no_part() {
    let Some(y) = Year::with(&[]).await else {
        return;
    };
    let (k, c) = (&y.h.k, &y.h.manager);
    let t = k.catalog.table("periods").unwrap();
    let e = &t.follows[0].decl;
    let sees = async || {
        let s = k.open(c, true).await.unwrap();
        let r = k.sees_source(&s, c, t, y.year.0, e).await.unwrap();
        s.tx.rollback().await.unwrap();
        r
    };
    assert!(sees().await);
    let q = "INSERT INTO public.config_values (tenant_id, id, key, value) VALUES ($1, $2, 'modules.enabled', $3)";
    let on = serde_json::json!(["roster"]);
    let admin = &y.h.w.admin;
    let set = admin
        .execute(q, &[&y.h.w.t.id.0, &Uuid::new_v4(), &on])
        .await;
    set.expect("the module off");
    assert!(!sees().await, "FOLLOW MODULE: followed");
    let s = k.open(c, true).await.unwrap();
    let before = k.followed(&s, c, t, y.year.0).await.unwrap().unwrap();
    let mut after = before.clone();
    after.insert("zone".into(), text("B"));
    k.move_followers(&s, c, t, Some(&before), &after)
        .await
        .unwrap();
    s.tx.commit().await.unwrap();
    assert_eq!(y.zone(y.terms[0]).await, "A", "FOLLOW MODULE: moved");
}

/// The form shows what the server does (decision 10), and says nothing of a copy its reader never sees.
#[tokio::test]
async fn a_form_is_told_which_fields_follow() {
    let Some(h) = Home::new().await else {
        return;
    };
    let forms = h.k.field_forms(&h.manager, T).await.unwrap();
    let said = serde_json::to_value(&forms.follows["city"]).unwrap();
    assert_eq!(
        said,
        serde_json::json!({
            "from": "manager", "field": "city", "while": "record.locale == 'en'",
            "when": { "kind": "learner" }, "source": { "kind": "staff" }
        }),
        "FOLLOW META"
    );
    assert!(forms.time_zone.is_some());
    let start = &forms.follows["second_contact_name"];
    assert_eq!((start.field.as_str(), &start.holds), ("first_name", &None));
    let forms = h.k.field_forms(&h.w.tutor, T).await.unwrap();
    assert!(
        !forms.follows.contains_key("city"),
        "FOLLOW META: a masked field was named"
    );
}

/// The source first, then the record's own row: a write that waits for the source holds nothing its writer waits for.
#[tokio::test]
async fn the_source_is_locked_before_its_follower() {
    let Some(h) = Home::new().await else {
        return;
    };
    let staff = h.staff().await;
    let pupil = h.pupil(staff).await;
    let name = [("first_name", text("Bea"))];
    let first = source_first(&h, staff, pupil, &name).await;
    assert!(
        first,
        "FOLLOW ORDER: the follower was locked before its source"
    );
    // The one it is to follow next, too.
    let next = h.staff().await;
    let link = [("managed_by", Value::Uuid(next.0))];
    let first = source_first(&h, next, pupil, &link).await;
    assert!(first, "FOLLOW ORDER: locked before the next source");
}

/// Does `set` on `pupil` wait for `staff` holding no row of its own?
async fn source_first(h: &Home, staff: RecordId, pupil: RecordId, set: &[(&str, Value)]) -> bool {
    waits_first(h, staff, pupil, h.update(&h.manager, pupil, set)).await
}

async fn waits_first(
    h: &Home,
    staff: RecordId,
    pupil: RecordId,
    write: impl Future<Output = Result<Record, PortError>>,
) -> bool {
    let gate = h.w.db.admin().await;
    let held = format!(
        "BEGIN; SELECT 1 FROM individuals WHERE id = '{}' FOR UPDATE",
        staff.0
    );
    gate.batch_execute(&held).await.unwrap();
    let ctl = async {
        assert!(
            until_waiters(&h.w.admin, 1, || false).await,
            "it never waited"
        );
        let own = format!(
            "SELECT 1 FROM individuals WHERE id = '{}' FOR UPDATE NOWAIT",
            pupil.0
        );
        let free = gate.batch_execute(&own).await.is_ok();
        gate.batch_execute("ROLLBACK").await.unwrap();
        free
    };
    let (r, free) = tokio::join!(write, ctl);
    assert_eq!(answer(&r).0, 0);
    free
}

/// A record that starts to follow and a change of its source, at the same moment: whichever is first, both end equal,
/// and neither waits on the other for ever.
#[tokio::test]
async fn a_start_and_a_move_at_once_end_equal() {
    let Some(h) = Home::new().await else {
        return;
    };
    let staff = h.staff().await;
    for i in 0..12 {
        let link = [
            ("managed_by", Value::Uuid(staff.0)),
            ("city", text("Birch")),
        ];
        let pupil = h.person(0, "learner", &link).await;
        let on = [("locale", text("en"))];
        let next = city(&format!("Town {i}"));
        let (a, b) = tokio::join!(
            h.update(&h.manager, pupil, &on),
            h.update(&h.there, staff, &next)
        );
        assert_eq!(
            (answer(&a).0, answer(&b).0),
            (0, 0),
            "FOLLOW RACE: {a:?} {b:?}"
        );
        assert_eq!(h.city(pupil).await, format!("Town {i}"), "FOLLOW RACE");
        // Already following, two saves at once.
        let name = [("first_name", text("Bea"))];
        let next = city(&format!("Port {i}"));
        let (a, b) = tokio::join!(
            h.update(&h.manager, pupil, &name),
            h.update(&h.there, staff, &next)
        );
        // The pupil's may be stale: the source moved it first.
        assert_eq!(answer(&b).0, 0, "FOLLOW RACE: {b:?}");
        assert!([0, 409].contains(&answer(&a).0), "FOLLOW RACE: {a:?}");
        assert_eq!(h.city(pupil).await, format!("Port {i}"), "FOLLOW RACE");
    }
}
