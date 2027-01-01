//! Who a message step reaches (`notify.recipients`, docs/messaging.md), on a real database: each declared set, one
//! row per person, staff by the units they manage, the agency's own cap, and another site or agency never reached.
use std::collections::BTreeMap;
use std::sync::Arc;

use adapter_channels::CaptureChannels;
use chrono::{DateTime, TimeDelta, Utc};
use kernel_api::{ActorId, Clock, Record, Records, RequestCtx, TenantId, Value};
use manifest::Manifest;
use uuid::Uuid;

use super::commands;
use crate::testkit::{ContactPoint, OutboxEntry, TestDb};
use crate::{Automations, Dispatcher, Kernel};

const NOON: &str = "2026-12-01T12:00:00Z";

struct Fixed(DateTime<Utc>);

impl Clock for Fixed {
    fn now(&self, _: TenantId) -> DateTime<Utc> {
        self.0
    }
}

fn noon() -> DateTime<Utc> {
    NOON.parse().unwrap()
}

/// The pack with `edits`, where a new session is announced by the test's own steps only, and no message file sends.
pub(super) fn pack_with(edits: &[(&str, &str, &str)]) -> &'static Manifest {
    const PLANNED: &str =
        "when: \"record.kind == 'tutorial' && record.status == 'planned' && record.series_id";
    let quiet = PLANNED.replace("'planned'", "'archived'");
    let mut all = vec![("packs/tutoring/automations.yaml", PLANNED, quiet.as_str())];
    all.extend(edits);
    commands::pack_of(commands::without_message_files(), &all)
}

/// The tutoring pack with one more automation: a new session tells `recipients`.
pub(super) fn telling(recipients: &str) -> &'static Manifest {
    telling_on(recipients, "in_app", "")
}

/// The same on a channel, with more lines of the step.
pub(super) fn telling_on(recipients: &str, channel: &str, more: &str) -> &'static Manifest {
    let auto = format!(
        "automations:\n  - id: told\n    version: 1\n    label: automation.report_nudge\n    run_as: reminders\n    \
         trigger: {{ record_created: {{ entity: occurrence }} }}\n    actions:\n      - notify:\n          id: tell\n          \
         recipients: {recipients}\n          channel: {channel}\n{more}          template: message.report.write_now\n          \
         purpose: session_updates\n          payload: {{ title: title }}\n"
    );
    pack_with(&[("packs/tutoring/automations.yaml", "automations:\n", &auto)])
}

pub(super) struct Agency {
    pub(super) id: TenantId,
    net: Uuid,
    /// Two schools under `net`.
    pub(super) here: Uuid,
    pub(super) there: Uuid,
    pub(super) admin: ActorId,
}

pub(super) struct W {
    pub(super) db: TestDb,
    pub(super) k: Arc<Kernel>,
}

pub(super) async fn world(recipients: &str) -> Option<W> {
    world_on(telling(recipients)).await
}

pub(super) async fn world_on(m: &'static Manifest) -> Option<W> {
    let db = TestDb::new().await?;
    let k = kernel(&db, m);
    Some(W { db, k })
}

pub(super) fn kernel(db: &TestDb, m: &'static Manifest) -> Arc<Kernel> {
    kernel_with(db, m, vec![])
}

/// The same kernel, with these providers a tenant may connect (ADR 037).
pub(super) fn kernel_with(
    db: &TestDb,
    m: &'static Manifest,
    providers: Vec<crate::connections::ProviderDecl>,
) -> Arc<Kernel> {
    let k = db.kernel_on(Arc::new(Fixed(noon())), m);
    let k = k.with_platform_setting("messaging.app_url", APP.into());
    Arc::new(k.unwrap().with_providers(providers).unwrap())
}

pub(super) struct Session {
    pub(super) id: Uuid,
    pub(super) provider: Uuid,
    pub(super) beneficiary: Uuid,
}

impl W {
    pub(super) async fn agency(&self) -> Agency {
        let id = TenantId(Uuid::new_v4());
        self.db.add_tenant(id, true).await;
        let [net, here, there] = [(); 3].map(|_| Uuid::new_v4());
        self.db
            .add_org(id, &[(net, None), (here, Some(net)), (there, Some(net))])
            .await;
        let admin = ActorId(Uuid::new_v4());
        self.db.bootstrap_admin(id, admin, net, &[net]).await;
        Agency {
            id,
            net,
            here,
            there,
            admin,
        }
    }

    pub(super) async fn member(&self, a: &Agency, role: &str, seat: Uuid, scope: &[Uuid]) -> Uuid {
        let p = Uuid::new_v4();
        self.db
            .bootstrap_member(a.id, ActorId(p), seat, role, scope)
            .await;
        p
    }

    pub(super) async fn session(&self, a: &Agency) -> Session {
        let [provider, beneficiary] = [(); 2].map(|_| Uuid::new_v4());
        let fields = Record::from([
            ("site_id".to_string(), Value::Uuid(a.here)),
            ("provider_id".to_string(), Value::Uuid(provider)),
            ("beneficiary_id".to_string(), Value::Uuid(beneficiary)),
            ("title".to_string(), Value::Text("Maths".into())),
            (
                "starts_at".to_string(),
                Value::Time(noon() + TimeDelta::days(2)),
            ),
            (
                "ends_at".to_string(),
                Value::Time(noon() + TimeDelta::days(2) + TimeDelta::hours(1)),
            ),
        ]);
        let ctx = RequestCtx::user(a.id, a.admin);
        let r = self.k.create(&ctx, "occurrences", fields).await.unwrap();
        let Value::Uuid(id) = r["id"] else {
            panic!("{r:?}")
        };
        Session {
            id,
            provider,
            beneficiary,
        }
    }

    async fn takes_part(&self, a: &Agency, s: &Session, party: Uuid, role: &str) {
        self.db
            .exec(&format!(
                "INSERT INTO participations (tenant_id, id, occurrence_id, site_id, party_id, role) \
                 VALUES ('{}', '{}', '{}', '{}', '{party}', '{role}')",
                a.id.0,
                Uuid::now_v7(),
                s.id,
                a.here
            ))
            .await;
    }

    pub(super) async fn phone(&self, a: &Agency, party: Uuid, value: &str, opted_out: bool) {
        self.db
            .add_contact_point(
                a.id,
                ContactPoint {
                    party,
                    channel: "sms",
                    value,
                    verified: true,
                    purposes: &["session_updates"],
                    preferred: false,
                    opted_out,
                },
            )
            .await;
    }

    /// Sends what is due (captured) and returns how each person's row ended: its state and reason.
    async fn sent(&self, a: &Agency) -> BTreeMap<Uuid, (String, Option<String>)> {
        let cap = Arc::new(CaptureChannels::new());
        let d = Dispatcher::new(self.k.clone(), cap).unwrap();
        d.drain(a.id).await.unwrap();
        let rows = self.db.deliveries(a.id).await;
        let end = |r: OutboxEntry| (r.recipient, (r.state, r.reason));
        rows.into_iter().map(end).collect()
    }

    /// Sends what is due and returns the messages as an adapter gets them.
    pub(super) async fn captured(&self, a: &Agency) -> Vec<kernel_api::messaging::Message> {
        let cap = Arc::new(CaptureChannels::new());
        let d = Dispatcher::new(self.k.clone(), cap.clone()).unwrap();
        d.drain(a.id).await.unwrap();
        cap.captured(a.id)
    }

    /// Runs what is due and returns the people the agency's outbox holds, sorted.
    pub(super) async fn told(&self, a: &Agency) -> Vec<Uuid> {
        Automations::new(self.k.clone()).drain(a.id).await.unwrap();
        let rows = self.db.deliveries(a.id).await;
        sorted(rows.iter().map(|r| r.recipient).collect())
    }
}

fn sorted(mut v: Vec<Uuid>) -> Vec<Uuid> {
    v.sort();
    v
}

/// Participants by role: every pupil who takes part, not the tutor's row, nor a row of another session.
#[tokio::test]
async fn participants_are_reached_by_role() {
    let Some(w) = world(
        "[{ related: { entity: participation, by: occurrence_id, party: party_id, where: { role: [beneficiary] } } }]",
    )
    .await
    else {
        return;
    };
    let a = w.agency().await;
    let (s, other) = (w.session(&a).await, w.session(&a).await);
    let [one, two, elsewhere] = [(); 3].map(|_| Uuid::new_v4());
    w.takes_part(&a, &s, one, "beneficiary").await;
    w.takes_part(&a, &s, two, "beneficiary").await;
    w.takes_part(&a, &s, s.provider, "provider").await;
    w.takes_part(&a, &other, elsewhere, "beneficiary").await;
    // Rows, not a set: a pupil reached for the other session too would show twice.
    let told = w.told(&a).await;
    assert!(
        !told.contains(&s.provider),
        "a row of another role was reached"
    );
    let want = sorted(vec![one, two, elsewhere]);
    assert_eq!(told, want, "each session's own pupils");
    w.db.drop_db().await;
}

/// Staff by role and unit: those who manage the session's school or a unit above it, by the units their membership
/// manages, or its own unit when it manages none. Never the other school's, another role's or another agency's.
#[tokio::test]
async fn staff_are_those_whose_membership_reaches_the_site() {
    let Some(w) = world("[{ staff: { roles: [coordinator, referent], at: site_id } }]").await
    else {
        return;
    };
    let (a, b) = (w.agency().await, w.agency().await);
    let here = w.member(&a, "coordinator", a.here, &[a.here]).await;
    let seated = w.member(&a, "referent", a.here, &[]).await;
    // Seated at the top, but managing the other school only.
    let narrow = w.member(&a, "coordinator", a.net, &[a.there]).await;
    let there = w.member(&a, "referent", a.there, &[]).await;
    let tutor = w.member(&a, "tutor", a.here, &[]).await;
    let stranger = w.member(&b, "coordinator", b.here, &[b.here]).await;
    w.session(&a).await;
    let told = w.told(&a).await;
    for (p, who) in [
        (narrow, "a coordinator of the other school only"),
        (there, "staff of the other school"),
        (tutor, "a tutor"),
        (stranger, "another agency's coordinator"),
    ] {
        assert!(!told.contains(&p), "{who} was reached");
    }
    assert_eq!(told, sorted(vec![a.admin.0, here, seated]));
    assert!(
        w.told(&b).await.is_empty(),
        "the other agency has no message"
    );
    w.db.drop_db().await;
}

/// A party's guardians always, and one row per person when several sets name them: the tutor is also a guardian.
#[tokio::test]
async fn guardians_are_reached_and_nobody_twice() {
    let Some(w) = world(
        "[{ field: provider_id }, { guardians_of: beneficiary_id }, { field: beneficiary_id }, { field: provider_id }]",
    )
    .await
    else {
        return;
    };
    let a = w.agency().await;
    let s = w.session(&a).await;
    let guardian = Uuid::new_v4();
    for (g, child) in [
        (guardian, s.beneficiary),
        (s.provider, s.beneficiary),
        (Uuid::new_v4(), Uuid::new_v4()),
    ] {
        w.db.add_guardian(a.id, ActorId(g), a.here, &[child]).await;
    }
    // The cap counts people, not mentions: three people named five times fit a cap of three.
    let ctx = RequestCtx::user(a.id, a.admin);
    w.k.set_tenant_setting(&ctx, "messaging.recipients_max", serde_json::json!(3))
        .await
        .unwrap();
    let want = sorted(vec![s.provider, s.beneficiary, guardian]);
    assert_eq!(w.told(&a).await, want, "each once, and no other guardian");
    assert_eq!(w.told(&a).await, want, "a second run adds nobody");
    w.db.drop_db().await;
}

/// The pair's referent, one reference away; a session without a pair, or a pair without a referent, reaches nobody.
#[tokio::test]
async fn the_pairs_referent_is_reached_through_the_session() {
    let Some(w) = world("[{ through: { on: engagement_id, field: referent_id } }]").await else {
        return;
    };
    let a = w.agency().await;
    let referent = Uuid::new_v4();
    let (with, bare) = (w.session(&a).await, w.session(&a).await);
    w.session(&a).await;
    for (s, r) in [(&with, format!("'{referent}'")), (&bare, "NULL".into())] {
        let pair = Uuid::now_v7();
        w.db.exec(&format!(
            "INSERT INTO service_types (tenant_id, id, name, status) VALUES ('{t}', '{pair}', 'Mentoring {pair}', 'active'); \
             INSERT INTO engagements (tenant_id, id, site_id, title, service_type_id, provider_id, beneficiary_id, \
             referent_id, starts_on, status) VALUES ('{t}', '{pair}', '{site}', 'Pair', '{pair}', '{p}', '{b}', {r}, \
             '2026-12-01', 'active'); \
             UPDATE occurrences SET engagement_id = '{pair}' WHERE tenant_id = '{t}' AND id = '{s}'",
            t = a.id.0,
            site = a.here,
            p = s.provider,
            b = s.beneficiary,
            s = s.id,
        ))
        .await;
    }
    assert_eq!(w.told(&a).await, vec![referent]);
}

/// A guardian whose role has ended is not in `guardians_of`; one whose end is still to come is (k-access-end).
#[tokio::test]
async fn an_ended_guardian_is_not_in_the_guardians_set() {
    let Some(w) = world("[{ guardians_of: beneficiary_id }]").await else {
        return;
    };
    let a = w.agency().await;
    let s = w.session(&a).await;
    let (gone, kept) = (Uuid::new_v4(), Uuid::new_v4());
    for (g, ends) in [
        (gone, "'2026-12-01T11:59:00Z'"),
        (kept, "'2026-12-01T12:01:00Z'"),
    ] {
        w.db.add_guardian(a.id, ActorId(g), a.here, &[s.beneficiary])
            .await;
        w.db.exec(&format!(
            "UPDATE memberships SET ends_at = {ends} WHERE tenant_id = '{}' AND actor_id = '{g}'",
            a.id.0
        ))
        .await;
    }
    assert_eq!(
        w.told(&a).await,
        vec![kept],
        "a guardian whose role has ended is not in the guardians set"
    );
    w.db.drop_db().await;
}

/// The cap is each agency's own: over it the step is refused with its reason and reaches nobody, never the first few.
#[tokio::test]
async fn a_step_over_the_agencys_cap_reaches_nobody() {
    let Some(w) = world("[{ field: provider_id }, { guardians_of: beneficiary_id }]").await else {
        return;
    };
    let (small, large) = (w.agency().await, w.agency().await);
    for (a, max) in [(&small, 2), (&large, 3)] {
        let ctx = RequestCtx::user(a.id, a.admin);
        w.k.set_tenant_setting(&ctx, "messaging.recipients_max", serde_json::json!(max))
            .await
            .unwrap();
        let s = w.session(a).await;
        for _ in 0..2 {
            w.db.add_guardian(a.id, ActorId(Uuid::new_v4()), a.here, &[s.beneficiary])
                .await;
        }
    }
    assert!(w.told(&small).await.is_empty(), "nobody, not the first two");
    let jobs = w.db.jobs(small.id).await;
    let told = jobs.iter().find(|j| j.flow == "told").unwrap();
    assert_eq!(
        (told.state.as_str(), told.reason.as_deref()),
        ("dead", Some("messaging.too_many_recipients"))
    );
    assert_eq!(
        w.told(&large).await.len(),
        3,
        "the other agency allows three"
    );
    w.db.drop_db().await;
}

const NOT_ALLOWED: &str = "messaging.recipient_not_allowed";

fn sent() -> (String, Option<String>) {
    ("sent".into(), None)
}

fn refused(reason: &str) -> (String, Option<String>) {
    ("refused".into(), Some(reason.into()))
}

/// Being named by a step is not being allowed: whoever it reaches must be able to view the record when it is sent.
#[tokio::test]
async fn a_message_reaches_only_those_who_may_see_its_record_when_it_is_sent() {
    let Some(w) = world(
        "[{ field: provider_id }, { field: beneficiary_id }, { staff: { roles: [coordinator, tutor], at: site_id } }]",
    )
    .await
    else {
        return;
    };
    let a = w.agency().await;
    let left = w.member(&a, "coordinator", a.here, &[a.here]).await;
    let colleague = w.member(&a, "tutor", a.here, &[]).await;
    let s = w.session(&a).await;
    // The session's own tutor is a member; its pupil is not (no account).
    w.db.bootstrap_member(a.id, ActorId(s.provider), a.here, "tutor", &[])
        .await;
    assert_eq!(w.told(&a).await.len(), 5, "all are queued");
    // One coordinator loses the school between the queue and the send.
    w.db.exec(&format!(
        "UPDATE memberships SET scope = '[\"{}\"]' WHERE tenant_id = '{}' AND actor_id = '{left}'",
        a.there, a.id.0
    ))
    .await;
    let end = w.sent(&a).await;
    assert_eq!(end[&left], refused(NOT_ALLOWED), "a right lost since");
    assert_eq!(end[&colleague], refused(NOT_ALLOWED), "another tutor");
    assert_eq!(end[&s.beneficiary], refused(NOT_ALLOWED), "no membership");
    assert_eq!(end[&s.provider], sent(), "the session's own tutor");
    assert_eq!(end[&a.admin.0], sent(), "the coordinator who manages it");
    w.db.drop_db().await;
}

/// Two pupils without a phone and one guardian: two rows, one message. The guardian is judged on their own access.
#[tokio::test]
async fn a_guardian_of_two_participants_gets_one_message() {
    let Some(w) = world_on(telling_on(
        "[{ related: { entity: participation, by: occurrence_id, party: party_id } }]",
        "sms",
        "          fallback: guardian\n",
    ))
    .await
    else {
        return;
    };
    let a = w.agency().await;
    let s = w.session(&a).await;
    let [sibling, friend, guardian, outsider] = [(); 4].map(|_| Uuid::new_v4());
    for p in [s.beneficiary, sibling, friend] {
        w.takes_part(&a, &s, p, "beneficiary").await;
    }
    w.db.add_guardian(a.id, ActorId(guardian), a.here, &[s.beneficiary, sibling])
        .await;
    w.db.add_guardian(a.id, ActorId(outsider), a.here, &[friend])
        .await;
    w.phone(&a, guardian, "+15550101", false).await;
    w.phone(&a, outsider, "+15550102", false).await;
    assert_eq!(w.told(&a).await.len(), 3);
    let end = w.sent(&a).await;
    let mut both = [end[&s.beneficiary].clone(), end[&sibling].clone()];
    both.sort();
    assert!(
        both.contains(&sent()),
        "the guardian is judged on their own access: {both:?}"
    );
    assert_eq!(
        both,
        [refused("messaging.already_reached"), sent()],
        "one message for the guardian of both"
    );
    assert_eq!(
        end[&friend],
        refused(NOT_ALLOWED),
        "a guardian who may not see this session"
    );
    w.db.drop_db().await;
}

/// The first message to a guardian of two pupils is on its way, its result not known yet: the second waits, its attempt
/// not counted, and is not sent once the first turns out to have arrived.
#[tokio::test]
async fn a_message_waits_while_the_same_one_is_on_its_way() {
    let Some(w) = world_on(telling_on(
        "[{ related: { entity: participation, by: occurrence_id, party: party_id } }]",
        "sms",
        "          fallback: guardian\n",
    ))
    .await
    else {
        return;
    };
    for state in ["sending", "unknown", "checking"] {
        let a = w.agency().await;
        let s = w.session(&a).await;
        let [sibling, guardian] = [(); 2].map(|_| Uuid::new_v4());
        for p in [s.beneficiary, sibling] {
            w.takes_part(&a, &s, p, "beneficiary").await;
        }
        w.db.add_guardian(a.id, ActorId(guardian), a.here, &[s.beneficiary, sibling])
            .await;
        w.phone(&a, guardian, "+15550101", false).await;
        assert_eq!(w.told(&a).await.len(), 2);
        let set = async |who: Uuid, what: &str| {
            w.db.exec(&format!(
                "UPDATE deliveries SET {what} WHERE tenant_id = '{}' AND recipient_id = '{who}'",
                a.id.0
            ))
            .await
        };
        // Another dispatcher has the first row in hand, or asks about it later: not this round's work.
        let lease = match state {
            "unknown" => String::new(),
            _ => format!(", lease_owner = '{guardian}', lease_until = '2100-01-01'"),
        };
        let first =
            format!("state = '{state}', reached_id = '{guardian}', next_at = '2100-01-01'{lease}");
        set(s.beneficiary, &first).await;
        let end = w.sent(&a).await;
        assert_eq!(
            end[&sibling].0, "pending",
            "sent twice while one is {state}"
        );
        let rows = w.db.deliveries(a.id).await;
        let second = rows.iter().find(|r| r.recipient == sibling).unwrap();
        assert_eq!(second.attempts, 0, "waiting is not an attempt");
        assert!(second.next_at > noon(), "tried again later");
        set(
            s.beneficiary,
            "state = 'sent', sent_at = now(), lease_owner = NULL, lease_until = NULL",
        )
        .await;
        set(sibling, "next_at = '2026-12-01'").await;
        let end = w.sent(&a).await;
        assert_eq!(end[&sibling], refused("messaging.already_reached"));
    }
    w.db.drop_db().await;
}

/// A single set over the cap is over it: it is not cut to the cap and sent.
#[tokio::test]
async fn one_set_over_the_cap_reaches_nobody() {
    let Some(w) = world("[{ staff: { roles: [coordinator], at: site_id } }]").await else {
        return;
    };
    let a = w.agency().await;
    let ctx = RequestCtx::user(a.id, a.admin);
    w.k.set_tenant_setting(&ctx, "messaging.recipients_max", serde_json::json!(2))
        .await
        .unwrap();
    for _ in 0..4 {
        w.member(&a, "coordinator", a.here, &[a.here]).await;
    }
    w.session(&a).await;
    assert!(w.told(&a).await.is_empty(), "a set cut to the cap was sent");
    w.db.drop_db().await;
}

/// Staff the step's own record names are left out, and a set over the cap stays over it without them.
#[tokio::test]
async fn staff_the_record_names_are_left_out() {
    let set = "[{ staff: { roles: [coordinator], at: site_id, except: [provider_id] } }]";
    let Some(w) = world(set).await else { return };
    let a = w.agency().await;
    let ctx = RequestCtx::user(a.id, a.admin);
    let other = w.member(&a, "coordinator", a.here, &[a.here]).await;
    let s = w.session(&a).await;
    let coordinate = async |who| {
        w.db.bootstrap_member(a.id, ActorId(who), a.here, "coordinator", &[a.here])
            .await
    };
    coordinate(s.provider).await;
    assert_eq!(
        w.told(&a).await,
        sorted(vec![a.admin.0, other]),
        "WHOM the record names"
    );
    // Four without the one left out, and room for three. The last by id is never the one left out, so a read of only
    // the cap and one more would miss them.
    w.k.set_tenant_setting(&ctx, "messaging.recipients_max", serde_json::json!(3))
        .await
        .unwrap();
    coordinate(Uuid::from_u128(u128::MAX)).await;
    let s = w.session(&a).await;
    coordinate(s.provider).await;
    let told = w.told(&a).await;
    assert_eq!(told.len(), 2, "CUT to the cap: {told:?}");
    w.db.drop_db().await;
}

/// Whoever acted is not written to, so takes no place under the cap; one more than it allows is still too many.
#[tokio::test]
async fn whoever_acted_takes_no_place_under_the_cap() {
    let Some(w) = world_on(telling_on(
        "[{ staff: { roles: [coordinator], at: site_id } }]",
        "in_app",
        "          except_actor: true\n",
    ))
    .await
    else {
        return;
    };
    let a = w.agency().await;
    let ctx = RequestCtx::user(a.id, a.admin);
    w.k.set_tenant_setting(&ctx, "messaging.recipients_max", serde_json::json!(2))
        .await
        .unwrap();
    // Three coordinate, and the one who acts is not told. The last by id is never that one.
    let (other, last) = (
        w.member(&a, "coordinator", a.here, &[a.here]).await,
        Uuid::from_u128(u128::MAX),
    );
    w.db.bootstrap_member(a.id, ActorId(last), a.here, "coordinator", &[a.here])
        .await;
    w.session(&a).await;
    let two = sorted(vec![other, last]);
    assert_eq!(w.told(&a).await, two, "WHO acted takes a place");
    // Three to tell, and room for two: a read of only the cap and one more would miss the last, and tell two.
    w.member(&a, "coordinator", a.here, &[a.here]).await;
    w.session(&a).await;
    assert_eq!(w.told(&a).await, two, "CUT to the cap, not refused");
    w.db.drop_db().await;
}

/// The person whose act caused the message is left out; an opt-out wins in a set as anywhere.
#[tokio::test]
async fn the_actor_is_left_out_and_an_opt_out_wins() {
    let Some(w) = world_on(telling_on(
        "[{ staff: { roles: [coordinator], at: site_id } }, { guardians_of: beneficiary_id }]",
        "sms",
        "          except_actor: true\n",
    ))
    .await
    else {
        return;
    };
    let a = w.agency().await;
    let other = w.member(&a, "coordinator", a.here, &[a.here]).await;
    let s = w.session(&a).await;
    let [reached, silent] = [(); 2].map(|_| Uuid::new_v4());
    for (g, phone, out) in [(reached, "+15550103", false), (silent, "+15550104", true)] {
        w.db.add_guardian(a.id, ActorId(g), a.here, &[s.beneficiary])
            .await;
        w.phone(&a, g, phone, out).await;
    }
    w.phone(&a, other, "+15550105", false).await;
    w.phone(&a, a.admin.0, "+15550106", false).await;
    let told = w.told(&a).await;
    assert!(!told.contains(&a.admin.0), "the person who acted was told");
    assert_eq!(told, sorted(vec![other, reached, silent]));
    let end = w.sent(&a).await;
    assert_eq!(end[&other], sent());
    assert_eq!(end[&reached], sent());
    assert_eq!(end[&silent], refused("messaging.opted_out"));
    w.db.drop_db().await;
}

/// An address in a domain the agency lists receives nothing, whoever the step reaches; the others are sent.
#[tokio::test]
async fn an_address_in_an_unsent_domain_receives_nothing() {
    let Some(w) = world_on(telling_on("[{ field: beneficiary_id }]", "email", "")).await else {
        return;
    };
    let a = w.agency().await;
    let ctx = RequestCtx::user(a.id, a.admin);
    let list = serde_json::json!(["pupils.example.test"]);
    w.k.set_tenant_setting(&ctx, "messaging.unsent_domains", list)
        .await
        .unwrap();
    let mut told = vec![];
    for value in ["kid@pupils.example.test", "kid@example.test"] {
        let s = w.session(&a).await;
        w.db.bootstrap_member(a.id, ActorId(s.beneficiary), a.here, "learner", &[])
            .await;
        let point = ContactPoint {
            party: s.beneficiary,
            channel: "email",
            value,
            verified: true,
            purposes: &["session_updates"],
            preferred: true,
            opted_out: false,
        };
        w.db.add_contact_point(a.id, point).await;
        told.push(s.beneficiary);
    }
    assert_eq!(w.told(&a).await, sorted(told.clone()));
    let end = w.sent(&a).await;
    assert_eq!(
        end[&told[0]],
        refused("messaging.unsent_domain"),
        "an address in a listed domain was written to"
    );
    assert_eq!(end[&told[1]], sent());
    w.db.drop_db().await;
}

/// Whose erase was asked is told the day even when their access ended, and a pupil without an address through their
/// guardian, who may not view the record.
#[tokio::test]
async fn whose_erase_was_asked_is_told_whatever_they_may_view() {
    let Some(w) = world_on(manifest::tutoring()).await else {
        return;
    };
    let a = w.agency().await;
    let pupil = w.member(&a, "learner", a.here, &[]).await;
    let (gone, guardian) = (Uuid::new_v4(), Uuid::new_v4());
    w.db.add_guardian(a.id, ActorId(guardian), a.here, &[pupil])
        .await;
    for (party, value) in [(gone, "gone@example.test"), (guardian, "home@example.test")] {
        let point = ContactPoint {
            party,
            channel: "email",
            value,
            verified: true,
            purposes: &["session_updates"],
            preferred: true,
            opted_out: false,
        };
        w.db.add_contact_point(a.id, point).await;
    }
    let ctx = RequestCtx::user(a.id, a.admin);
    for (who, kind) in [(gone, "tutor"), (pupil, "learner")] {
        let id = Uuid::new_v4();
        w.db.exec(&format!(
            "INSERT INTO individuals (tenant_id, id, site_id, first_name, last_name, kind, actor_id) \
             VALUES ('{}', '{id}', '{}', 'Ana', 'Test', '{kind}', '{who}')",
            a.id.0, a.here
        ))
        .await;
        let ask = crate::erase::EraseAct::Ask;
        w.k.erase_act(&ctx, "individuals", kernel_api::RecordId(id), &ask)
            .await
            .unwrap();
    }
    w.told(&a).await;
    let mut to: Vec<String> = vec![];
    for m in w.captured(&a).await {
        to.extend(m.address);
    }
    to.sort();
    assert_eq!(
        to,
        ["gone@example.test", "home@example.test"],
        "NOT TOLD, FOR THEY MAY NOT VIEW IT"
    );
    w.db.drop_db().await;
}

/// Every message step the shipped pack runs today reaches people who may view its record, each with the membership
/// such a person holds. A step on another entity or field fails here until its people are listed.
#[tokio::test]
async fn the_shipped_steps_reach_people_who_may_see_their_records() {
    let Some(w) = world_on(manifest::tutoring()).await else {
        return;
    };
    let a = w.agency().await;
    let s = w.session(&a).await;
    for (p, role) in [(s.provider, "tutor"), (s.beneficiary, "learner")] {
        w.db.bootstrap_member(a.id, ActorId(p), a.here, role, &[])
            .await;
    }
    let guardian = Uuid::new_v4();
    w.db.add_guardian(a.id, ActorId(guardian), a.here, &[s.beneficiary])
        .await;
    let section = Uuid::now_v7();
    w.db.exec(&format!(
        "INSERT INTO report_sections (tenant_id, id, report_id, occurrence_id, site_id, author_id, beneficiary_id, \
         role, status, due_at) VALUES ('{}', '{section}', '{section}', '{}', '{}', '{}', '{}', 'provider', 'draft', '{NOON}')",
        a.id.0, s.id, a.here, s.provider, s.beneficiary
    ))
    .await;
    // The pair as it is when its end is announced: ended, and who follows it.
    let (pair, referent) = (Uuid::now_v7(), Uuid::new_v4());
    w.db.bootstrap_member(a.id, ActorId(referent), a.here, "referent", &[])
        .await;
    w.db.exec(&format!(
        "INSERT INTO engagements (tenant_id, id, site_id, title, service_type_id, provider_id, beneficiary_id, \
         starts_on, status, referent_id) \
         VALUES ('{0}', '{pair}', '{1}', 'Pair', '{pair}', '{2}', '{3}', '2026-09-01', 'ended', '{referent}')",
        a.id.0, a.here, s.provider, s.beneficiary
    ))
    .await;
    let series = super::session_messages::series(&w, &a, &s, "2026-12-08T15:00:00Z", None).await;
    // A manager who manages no unit, the narrowest staff seat the digest goes to.
    let (manager, seat) = (Uuid::new_v4(), Uuid::now_v7());
    w.db.exec(&format!(
        "INSERT INTO memberships (tenant_id, id, actor_id, org_unit_id, role) \
         VALUES ('{}', '{seat}', '{manager}', '{}', 'manager')",
        a.id.0, a.here
    ))
    .await;
    let coordinator = Uuid::new_v4();
    w.db.bootstrap_member(a.id, ActorId(coordinator), a.here, "coordinator", &[a.here])
        .await;
    // A guardian booked the child's place on a meeting, and a tutor's sign-up goes on.
    let (place, person) = (Uuid::new_v4(), Uuid::new_v4());
    w.db.exec(&format!(
        "INSERT INTO participations (tenant_id, id, occurrence_id, site_id, party_id, role, booked_by) \
         VALUES ('{0}', '{place}', '{1}', '{2}', '{3}', 'beneficiary', '{guardian}'); \
         INSERT INTO individuals (tenant_id, id, site_id, first_name, last_name, kind, actor_id) \
         VALUES ('{0}', '{person}', '{2}', 'Ana', 'Test', 'tutor', '{4}')",
        a.id.0, s.id, a.here, s.beneficiary, s.provider
    ))
    .await;
    let report = Uuid::now_v7();
    w.db.exec(&format!(
        "INSERT INTO daily_reports (tenant_id, id, site_id, day, status) \
         VALUES ('{}', '{report}', '{}', '2026-12-08', 'to_complete')",
        a.id.0, a.here
    ))
    .await;
    let check = Uuid::now_v7();
    w.db.exec(&format!(
        "INSERT INTO background_checks (tenant_id, id, person_id, site_id, document, issued_on, sworn, status) \
         VALUES ('{}', '{check}', '{}', '{}', 'criminal_record', '2026-12-01', true, 'to_check')",
        a.id.0, s.provider, a.here
    ))
    .await;
    let m = manifest::tutoring();
    let sources = manifest::tutoring_sources().files;
    let files: Vec<&str> = (sources.iter())
        .filter_map(|(p, _)| p.strip_prefix("packs/tutoring/messaging.d/"))
        .filter_map(|p| p.strip_suffix(".yaml"))
        .collect();
    assert!(!files.is_empty(), "no message FILE is looked at");
    for auto in m.live_automations() {
        for act in &auto.actions {
            let manifest::Action::Notify(n) = act else {
                continue;
            };
            // An invited person has no access yet: the step writes to the record's own address (`notify_address`). Whose
            // erase was asked is told whatever they may still view.
            let erase = matches!(auto.trigger, manifest::Trigger::EraseAsked { .. });
            if n.address.is_some() || erase {
                continue;
            }
            let entity = auto.trigger.entity();
            let to = n.to.as_deref().unwrap_or_default();
            // A message file names its people by audience, so each set says who they are.
            let from_file = files.contains(&auto.id.as_str());
            let (id, mut people) = match (entity, to) {
                (e, _) if from_file => {
                    let id = match e {
                        "occurrence" => s.id,
                        "participation" => place,
                        "engagement" => pair,
                        "series" => series,
                        "daily_report" => report,
                        other => panic!("{}: which {other} is it", auto.id),
                    };
                    let one = |r: &manifest::RecipientSet| match r {
                        manifest::RecipientSet::Field(f) => match f.as_str() {
                            "provider_id" => s.provider,
                            "beneficiary_id" | "party_id" => s.beneficiary,
                            "referent_id" => referent,
                            other => panic!("{}: list who {other} is", auto.id),
                        },
                        manifest::RecipientSet::GuardiansOf(_)
                        | manifest::RecipientSet::FamilyOf(_) => guardian,
                        manifest::RecipientSet::Staff(_) => coordinator,
                        // A pair's referent reads its sessions by another role only; one who has none is refused
                        // (server `a_referent_has_a_copy_once_the_agency_asks`).
                        manifest::RecipientSet::Through(_) => coordinator,
                        // On the session's roster.
                        manifest::RecipientSet::Related(_) => s.beneficiary,
                    };
                    (id, n.recipients.iter().map(one).collect())
                }
                ("occurrence", "") if auto.id.starts_with("session_") => {
                    (s.id, vec![s.beneficiary, guardian, s.provider])
                }
                ("occurrence", "") if auto.id.starts_with("meeting_") => (s.id, vec![guardian]),
                ("occurrence", "") if auto.id.starts_with("report_reminder_") => {
                    (s.id, vec![s.provider])
                }
                ("occurrence", "") if auto.id == "pupil_missing" => {
                    (s.id, vec![s.provider, s.beneficiary, guardian, a.admin.0])
                }
                ("occurrence", "") if auto.id == "tutor_missing" => (s.id, vec![a.admin.0]),
                ("occurrence", "") if auto.id == "pair_cancels_often" => {
                    (s.id, vec![s.provider, a.admin.0])
                }
                ("participation", "") if auto.id == "session_joined_roster" => {
                    (place, vec![s.beneficiary])
                }
                ("participation", "") => (place, vec![guardian]),
                ("background_check", "") => (check, vec![coordinator]),
                ("individual", "") => (person, vec![s.provider]),
                ("series", "") => (series, vec![s.beneficiary, guardian, s.provider]),
                ("engagement", "") => (pair, vec![s.beneficiary, guardian, s.provider]),
                ("occurrence", "beneficiary_id") => (s.id, vec![s.beneficiary]),
                ("occurrence", "provider_id") => (s.id, vec![s.provider]),
                ("engagement", "beneficiary_id") => (pair, vec![s.beneficiary]),
                ("engagement", "provider_id") => (pair, vec![s.provider]),
                ("report_section", "") => (section, vec![coordinator]),
                ("report_section", "author_id") => (section, vec![s.provider]),
                ("membership", "actor_id") => (seat, vec![manager]),
                ("daily_report", "") => (report, vec![manager]),
                ("individual", "actor_id") => (person, vec![s.provider]),
                ("background_check", "person_id") => (check, vec![s.provider]),
                other => panic!("{}: list who {other:?} is", auto.id),
            };
            if n.fallback == manifest::Fallback::Guardian {
                people.push(guardian);
            }
            let table = &m.blueprint(entity).unwrap().table;
            for p in people {
                let ok =
                    w.k.may_view(a.id, p, table, id, auto.internal)
                        .await
                        .unwrap();
                assert!(ok, "{} {} would be refused", auto.id, n.id);
            }
        }
    }
    w.db.drop_db().await;
}

/// A staff member whose role has ended is not in a staff set; one whose end is still to come is (k-access-end).
#[tokio::test]
async fn an_ended_staff_member_is_not_in_the_staff_set() {
    let Some(w) = world("[{ staff: { roles: [referent], at: site_id } }]").await else {
        return;
    };
    let a = w.agency().await;
    let gone = w.member(&a, "referent", a.here, &[]).await;
    let kept = w.member(&a, "referent", a.here, &[]).await;
    for (m, ends) in [
        (gone, "'2026-12-01T11:59:00Z'"),
        (kept, "'2026-12-01T12:01:00Z'"),
    ] {
        w.db.exec(&format!(
            "UPDATE memberships SET ends_at = {ends} WHERE tenant_id = '{}' AND actor_id = '{m}'",
            a.id.0
        ))
        .await;
    }
    w.session(&a).await;
    assert_eq!(
        w.told(&a).await,
        vec![kept],
        "a staff member whose role has ended is not in the staff set"
    );
}

/// A guardian whose access is closed (their own record suspended, k-access-end) views nothing: the message to them is
/// refused at once as not allowed, never sent back for another try.
#[tokio::test]
async fn a_message_to_a_guardian_whose_access_is_closed_is_refused_at_once() {
    let Some(w) = world_on(telling_on(
        "[{ related: { entity: participation, by: occurrence_id, party: party_id } }]",
        "sms",
        "          fallback: guardian\n",
    ))
    .await
    else {
        return;
    };
    let a = w.agency().await;
    let s = w.session(&a).await;
    let guardian = Uuid::new_v4();
    w.takes_part(&a, &s, s.beneficiary, "beneficiary").await;
    w.db.add_guardian(a.id, ActorId(guardian), a.here, &[s.beneficiary])
        .await;
    w.phone(&a, guardian, "+15550101", false).await;
    w.db.exec(&format!(
        "INSERT INTO individuals (tenant_id, id, site_id, first_name, last_name, kind, actor_id, status) \
         VALUES ('{}', '{}', '{}', 'Gil', 'Bee', 'guardian', '{guardian}', 'suspended')",
        a.id.0,
        Uuid::new_v4(),
        a.here
    ))
    .await;
    assert_eq!(w.told(&a).await.len(), 1);
    let end = w.sent(&a).await;
    assert_eq!(
        end[&s.beneficiary],
        refused(NOT_ALLOWED),
        "a guardian whose access is closed is refused as not allowed"
    );
    let row = w.db.deliveries(a.id).await.remove(0);
    assert_eq!(
        (row.state.as_str(), row.attempts),
        ("refused", 1),
        "a guardian whose access is closed is refused in one attempt"
    );
    w.db.drop_db().await;
}

pub(super) const APP: &str = "https://app.example.test/app/";

/// The family's message names the tutor for replies; the staff copy is its own step, with its own text and link.
fn with_a_staff_copy() -> &'static Manifest {
    let auto = "automations:
  - id: told
    version: 1
    label: automation.report_nudge
    run_as: reminders
    trigger: { record_created: { entity: occurrence } }
    actions:
      - notify:
          id: family
          recipients: [{ guardians_of: beneficiary_id }]
          reply_to: { field: provider_id }
          channel: sms
          template: message.report.write_now
          purpose: session_updates
          payload: { title: title }
      - notify:
          id: staff_copy
          recipients: [{ staff: { roles: [coordinator], at: site_id } }]
          link: { page: page.sessions, arg: occurrence }
          channel: in_app
          template: message.report.staff_copy
          purpose: session_updates
          payload: { title: title }
";
    let template = "templates:
  - key: message.report.staff_copy
    variables: { title: text, open: link }
    variants:
      - { id: default, text: message.report.staff_copy }
";
    let text = "message.report.write_now:";
    let copy = format!("message.report.staff_copy: \"{{title}} {{open}}\"\n{text}");
    pack_with(&[
        ("packs/tutoring/automations.yaml", "automations:\n", auto),
        ("packs/tutoring/messaging.yaml", "templates:\n", template),
        ("packs/tutoring/i18n/en.yaml", text, &copy),
        ("packs/tutoring/i18n/fr.yaml", text, &copy),
    ])
}

/// Staff get their own delivery with their own link; a reply to the family's message goes to the session's tutor, whose
/// address is read when the message is sent.
#[tokio::test]
async fn a_staff_copy_has_its_own_link_and_replies_go_to_the_tutor() {
    let Some(w) = world_on(with_a_staff_copy()).await else {
        return;
    };
    let a = w.agency().await;
    let s = w.session(&a).await;
    let guardian = Uuid::new_v4();
    w.db.add_guardian(a.id, ActorId(guardian), a.here, &[s.beneficiary])
        .await;
    w.db.bootstrap_member(a.id, ActorId(s.provider), a.here, "tutor", &[])
        .await;
    w.phone(&a, guardian, "+15550110", false).await;
    assert_eq!(w.told(&a).await, sorted(vec![a.admin.0, guardian]));
    w.phone(&a, s.provider, "+15550111", false).await;
    let got = w.captured(&a).await;
    let family = got.iter().find(|m| m.to == guardian).unwrap();
    assert_eq!(
        family.reply_to.as_deref(),
        Some("+15550111"),
        "replies go to the session's tutor"
    );
    assert!(
        family.params.get("open").is_none(),
        "no link for the family"
    );
    let copy = got.iter().find(|m| m.to == a.admin.0).unwrap();
    assert_eq!(
        copy.params["open"],
        serde_json::json!(format!("{APP}#/page.sessions?occurrence={}", s.id)),
        "the staff copy opens the session"
    );
    // The app's inbox has the same link, made when it is read: the outbox keeps none.
    let ctx = RequestCtx::user(a.id, a.admin);
    let page = w.k.inbox(&ctx, false).await.unwrap();
    assert_eq!(page.items.len(), 1, "{page:?}");
    let (id, link) = (page.items[0].id, copy.params["open"].clone());
    assert_eq!(page.items[0].params["open"], link, "the inbox link");
    let marked = w.k.mark_inbox(&ctx, id, true).await.unwrap();
    assert_eq!(marked.params["open"], link, "the marked message's link");
    let kept = "SELECT count(*) FROM deliveries WHERE params ? 'open'";
    assert_eq!(w.db.scalar(kept).await, 0, "a link is stored");
    // The address was removed since: no link, and no raw variable either.
    let no_address = w.db.kernel_on(Arc::new(Fixed(noon())), with_a_staff_copy());
    let page = no_address.inbox(&ctx, false).await.unwrap();
    assert_eq!(page.items[0].params["open"], "", "a link to nowhere");
    assert_eq!(copy.reply_to, None);
    w.db.drop_db().await;
}

/// A tutor who opted out, or who may no longer see the session, gets no replies; the message still goes.
#[tokio::test]
async fn replies_go_to_nobody_who_opted_out_or_left() {
    let Some(w) = world_on(with_a_staff_copy()).await else {
        return;
    };
    let a = w.agency().await;
    let (quiet, left) = (w.session(&a).await, w.session(&a).await);
    let mut family = vec![];
    for (s, n) in [(&quiet, 120), (&left, 130)] {
        let g = Uuid::new_v4();
        w.db.add_guardian(a.id, ActorId(g), a.here, &[s.beneficiary])
            .await;
        w.phone(&a, g, &format!("+15550{n}"), false).await;
        family.push(g);
    }
    // One is still the session's tutor but opted out; the other has a phone and no membership any more.
    w.db.bootstrap_member(a.id, ActorId(quiet.provider), a.here, "tutor", &[])
        .await;
    w.phone(&a, quiet.provider, "+15550121", true).await;
    w.phone(&a, left.provider, "+15550131", false).await;
    w.told(&a).await;
    let got = w.captured(&a).await;
    let reply = |g: Uuid| {
        got.iter()
            .find(|m| m.to == g)
            .expect("sent")
            .reply_to
            .clone()
    };
    assert_eq!(reply(family[0]), None, "an opted-out tutor's address");
    assert_eq!(reply(family[1]), None, "the address of a tutor who left");
    w.db.drop_db().await;
}

/// Without the app's address no link can be right: the staff copy is refused with its reason, the family's goes.
#[tokio::test]
async fn a_message_with_a_link_is_not_sent_without_the_apps_address() {
    let Some(mut w) = world_on(with_a_staff_copy()).await else {
        return;
    };
    w.k = Arc::new(w.db.kernel_on(Arc::new(Fixed(noon())), with_a_staff_copy()));
    let a = w.agency().await;
    let s = w.session(&a).await;
    let guardian = Uuid::new_v4();
    w.db.add_guardian(a.id, ActorId(guardian), a.here, &[s.beneficiary])
        .await;
    w.phone(&a, guardian, "+15550140", false).await;
    w.told(&a).await;
    let end = w.sent(&a).await;
    assert_eq!(end[&guardian], sent());
    let no_link = ("dead".to_string(), Some("messaging.no_app_url".to_string()));
    assert_eq!(end[&a.admin.0], no_link, "a link to nowhere");
    w.db.drop_db().await;
}

/// A session cancelled while its message waits for the recipient's turn, after it was prepared, is not announced.
#[tokio::test]
async fn a_message_prepared_before_a_cancel_is_not_sent_after_it() {
    let m = telling_on(
        "[{ field: provider_id }]",
        "sms",
        "          while_in: [planned]\n",
    );
    let Some(w) = world_on(m).await else { return };
    let a = w.agency().await;
    let s = w.session(&a).await;
    w.db.bootstrap_member(a.id, ActorId(s.provider), a.here, "tutor", &[a.here])
        .await;
    w.phone(&a, s.provider, "+15550102", false).await;
    assert_eq!(w.told(&a).await, [s.provider]);
    // Another dispatcher holds the recipient's turn.
    let turn = format!(
        "SELECT pg_advisory_xact_lock(hashtextextended('{}/{}/sms', 0))",
        a.id.0, s.provider
    );
    let held = w.db.hold(&turn).await;
    let d = Dispatcher::new(w.k.clone(), Arc::new(CaptureChannels::new())).unwrap();
    let id = a.id;
    let run = tokio::spawn(async move { d.drain(id).await.unwrap() });
    super::connection_gate::until_waiting(&w.db, &run).await;
    held.exec(&format!(
        "UPDATE occurrences SET status = 'cancelled' WHERE id = '{}'",
        s.id
    ))
    .await;
    held.release().await;
    let r = run.await.unwrap();
    assert_eq!(
        (r.sent, r.refused),
        (0, 1),
        "A SESSION CANCELLED MEANWHILE IS ANNOUNCED: {r:?}"
    );
    let end = w.sent(&a).await;
    assert_eq!(end[&s.provider], refused("messaging.no_longer_due"));
    w.db.drop_db().await;
}

/// A person's own settings row (G35): `session_reminders` and `report_reminders` as given.
async fn settings(w: &W, a: &Agency, who: Uuid, on: bool) {
    w.db.exec(&format!(
        "INSERT INTO notification_settings (tenant_id, id, actor_id, session_reminders, report_reminders) \
         VALUES ('{}', '{}', '{who}', {on}, {on})",
        a.id.0,
        Uuid::now_v7(),
    ))
    .await;
}

const HONOURS: &str = "          honours: { entity: notification_setting, party: actor_id, field: report_reminders }\n";

/// G35, f-support-notifs: a step that honours a choice leaves out whoever turned it off in their own settings row; a
/// person with no row gets the field's default (true here), one who left it on is told as before.
#[tokio::test]
async fn a_person_who_turned_a_message_off_is_left_out() {
    let set = "[{ staff: { roles: [coordinator], at: site_id } }]";
    let Some(w) = world_on(telling_on(set, "in_app", HONOURS)).await else {
        return;
    };
    let a = w.agency().await;
    let off = w.member(&a, "coordinator", a.here, &[a.here]).await;
    let on = w.member(&a, "coordinator", a.here, &[a.here]).await;
    let none = w.member(&a, "coordinator", a.here, &[a.here]).await;
    settings(&w, &a, off, false).await;
    settings(&w, &a, on, true).await;
    w.session(&a).await;
    let told = w.told(&a).await;
    assert!(
        !told.contains(&off),
        "A PERSON WHO TURNED A MESSAGE OFF IS LEFT OUT"
    );
    assert!(
        told.contains(&on) && told.contains(&none),
        "one who left it on, or has no settings, is told: {told:?}"
    );
    w.db.drop_db().await;
}

/// The same choice with a default of false: only a person who turned it on is told.
#[tokio::test]
async fn a_choice_off_by_default_tells_only_who_turned_it_on() {
    let m = pack_with(&[
        (
            "packs/tutoring/blueprints/notification_setting.yaml",
            "name: report_reminders, type: bool, default: true",
            "name: report_reminders, type: bool, default: false",
        ),
        (
            "packs/tutoring/automations.yaml",
            "automations:\n",
            &format!(
                "automations:\n  - id: told\n    version: 1\n    label: automation.report_nudge\n    run_as: reminders\n    \
                 trigger: {{ record_created: {{ entity: occurrence }} }}\n    actions:\n      - notify:\n          id: tell\n          \
                 recipients: [{{ staff: {{ roles: [coordinator], at: site_id }} }}]\n          channel: in_app\n{HONOURS}          \
                 template: message.report.write_now\n          purpose: session_updates\n          payload: {{ title: title }}\n"
            ),
        ),
    ]);
    let Some(w) = world_on(m).await else { return };
    let a = w.agency().await;
    let on = w.member(&a, "coordinator", a.here, &[a.here]).await;
    let none = w.member(&a, "coordinator", a.here, &[a.here]).await;
    settings(&w, &a, on, true).await;
    w.session(&a).await;
    assert_eq!(
        w.told(&a).await,
        vec![on],
        "A CHOICE OFF BY DEFAULT TELLS ONLY WHO TURNED IT ON (not {none}, nor the admin)"
    );
    w.db.drop_db().await;
}
