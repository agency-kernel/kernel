//! The nightly round to an agency's CRM (ADR 041, c-crm-sync part 2), on the real kernel with the simulated CRM: who is
//! sent, that a person who leaves is removed and that no removal is lost, whatever happens in between.
#![cfg(feature = "testkit")]

use std::collections::{BTreeMap, BTreeSet};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};

use adapter_crm::simulator::{self, KEY, People, Simulator};
use adapter_crm::{Account, Failure, Gate, Reply, Service};
use base64::Engine;
use kernel::connections::{ConnectionPut, ProviderDecl};
use kernel::crm::{CrmReport, CrmSync};
use kernel::secrets::{Keyring, SecretValue};
use kernel::testkit::TestDb;
use kernel::{Kernel, SettingsChange, SystemClock};
use kernel_api::crm::{Crm, CrmPerson, CrmPlan};
use kernel_api::{ActorId, DateTime, PortResult, RequestCtx, TenantId, Utc, Uuid};
use serde_json::{Value as J, json};

/// The simulator, which can be out of reach, or do the work and lose the answer.
#[derive(Default, Clone)]
struct Shaky {
    crm: Simulator,
    down: Arc<AtomicBool>,
    mute: Arc<AtomicBool>,
    puts: Arc<AtomicUsize>,
    sent: Arc<Mutex<BTreeSet<String>>>,
}

impl Shaky {
    fn answer<'a>(&'a self, call: impl FnOnce() -> Reply<'a>) -> Reply<'a> {
        if self.down.load(Ordering::SeqCst) {
            return Box::pin(async { Err(Failure::NoAnswer) });
        }
        let done = call();
        if self.mute.load(Ordering::SeqCst) {
            return Box::pin(async { Err(Failure::NoAnswer) });
        }
        done
    }
}

impl Service for Shaky {
    fn declaration(&self) -> ProviderDecl {
        simulator::DECLARATION
    }
    fn put<'a>(
        &'a self,
        account: Account<'a>,
        person: Uuid,
        fields: &'a BTreeMap<String, Option<String>>,
    ) -> Reply<'a> {
        self.puts.fetch_add(1, Ordering::SeqCst);
        self.sent.lock().unwrap().extend(fields.keys().cloned());
        self.answer(|| self.crm.put(account, person, fields))
    }
    fn remove<'a>(&'a self, account: Account<'a>, person: Uuid) -> Reply<'a> {
        self.answer(|| self.crm.remove(account, person))
    }
}

/// What an admin sets between the round's plan and its send.
type Meanwhile = Arc<Mutex<Option<(RequestCtx, J)>>>;

/// The gate, with an admin at work in between.
struct Between {
    gate: Gate<Arc<Kernel>>,
    k: Arc<Kernel>,
    then: Meanwhile,
}

impl Crm for Between {
    async fn plan(&self, ctx: &RequestCtx) -> PortResult<CrmPlan> {
        self.gate.plan(ctx).await
    }
    async fn put(&self, ctx: &RequestCtx, person: &CrmPerson) -> PortResult<BTreeSet<String>> {
        let then = self.then.lock().unwrap().take();
        if let Some((admin, values)) = then {
            set(&self.k, &admin, values).await;
        }
        self.gate.put(ctx, person).await
    }
    async fn remove(&self, ctx: &RequestCtx, key: Uuid) -> PortResult<()> {
        self.gate.remove(ctx, key).await
    }
}

async fn set(k: &Kernel, admin: &RequestCtx, values: J) {
    let version = k.settings(admin).await.unwrap().version;
    let values = values.as_object().unwrap().clone();
    let change = SettingsChange {
        version,
        values: values.into_iter().map(|(k, v)| (k, Some(v))).collect(),
        ..Default::default()
    };
    k.change_settings(admin, change, false).await.unwrap();
}

struct W {
    db: TestDb,
    k: Arc<Kernel>,
    clock: Arc<testkit::ControlledClock>,
    crm: Shaky,
    sync: CrmSync<Between>,
    between: Meanwhile,
}

struct Agency {
    tenant: TenantId,
    net: Uuid,
    admin: RequestCtx,
}

fn at(s: &str) -> DateTime<Utc> {
    s.parse().unwrap()
}

async fn world() -> Option<W> {
    let db = TestDb::new().await?;
    let clock = Arc::new(testkit::ControlledClock::new(Arc::new(SystemClock)));
    let key = base64::engine::general_purpose::STANDARD.encode([7u8; 32]);
    let k = Arc::new(
        db.kernel(clock.clone())
            .with_manifest(manifest::tutoring())
            .with_providers(vec![simulator::DECLARATION])
            .unwrap()
            .with_secrets(Keyring::parse(&format!("k1:{key}")).unwrap()),
    );
    let crm = Shaky::default();
    let gate = Gate::new(k.clone(), vec![Box::new(crm.clone())]);
    let between = Meanwhile::default();
    let gate = Between {
        gate,
        k: k.clone(),
        then: between.clone(),
    };
    let sync = CrmSync::new(k.clone(), gate);
    Some(W {
        db,
        k,
        clock,
        crm,
        sync,
        between,
    })
}

impl W {
    async fn set(&self, a: &Agency, values: J) {
        set(&self.k, &a.admin, values).await;
    }

    async fn state(&self, a: &Agency, state: &str) {
        let t = a.tenant.0;
        self.db
            .exec(&format!(
                "UPDATE tenant_connections SET state = '{state}' WHERE tenant_id = '{t}'"
            ))
            .await;
    }

    async fn key(&self, a: &Agency, key: &str) {
        self.k
            .set_secret(&a.admin, KEY.0, SecretValue::new(key))
            .await
            .unwrap();
        self.state(a, "on").await;
    }

    /// An agency that sends its learners at 02:00, at noon (UTC) on 1 March.
    async fn agency(&self, key: &str, more: J) -> Agency {
        let tenant = TenantId(Uuid::new_v4());
        self.db.add_tenant(tenant, true).await;
        let net = Uuid::new_v4();
        self.db
            .add_org_named(tenant, &[(net, None, "Network")])
            .await;
        let who = ActorId(Uuid::new_v4());
        self.db
            .bootstrap_member(tenant, who, net, "coordinator", &[net])
            .await;
        let a = Agency {
            tenant,
            net,
            admin: RequestCtx::user(tenant, who),
        };
        self.clock.set(tenant, at("2027-03-01T12:00:00Z"));
        let mut values = json!({ "crm.sync": true, "crm.people": ["learner"] });
        for (k, v) in more.as_object().unwrap() {
            values[k] = v.clone();
        }
        self.set(&a, values).await;
        let put = ConnectionPut {
            provider: simulator::ID.into(),
            settings: Default::default(),
            off: None,
        };
        self.k.put_connection(&a.admin, "crm", put).await.unwrap();
        self.key(&a, key).await;
        a
    }

    async fn person(&self, a: &Agency, first: &str, kind: &str) -> Uuid {
        let (t, net, id) = (a.tenant.0, a.net, Uuid::new_v4());
        self.db
            .exec(&format!(
                "INSERT INTO individuals (tenant_id, id, site_id, first_name, last_name, kind, email) \
                 VALUES ('{t}', '{id}', '{net}', '{first}', 'Martin', '{kind}', '{first}@example.test')"
            ))
            .await;
        id
    }

    async fn update(&self, person: Uuid, set: &str) {
        self.db
            .exec(&format!(
                "UPDATE individuals SET {set} WHERE id = '{person}'"
            ))
            .await;
    }

    async fn rows(&self, a: &Agency, which: &str) -> i64 {
        let t = a.tenant.0;
        self.db
            .scalar(&format!(
                "SELECT count(*) FROM crm_people WHERE tenant_id = '{t}' AND {which}"
            ))
            .await
    }

    async fn run(&self, a: &Agency) -> CrmReport {
        self.sync.run_once(a.tenant).await.unwrap()
    }

    /// The round of a later day in March, at noon.
    async fn day(&self, a: &Agency, day: u32) -> CrmReport {
        self.clock
            .set(a.tenant, at(&format!("2027-03-{day:02}T12:00:00Z")));
        self.run(a).await
    }

    fn names(&self, key: &str) -> Vec<String> {
        let people: People = self.crm.crm.people(key);
        let mut names: Vec<String> = people
            .values()
            .filter_map(|p| p.get("first_name").cloned())
            .collect();
        names.sort();
        names
    }
}

#[tokio::test]
async fn each_night_the_chosen_people_are_sent_once_and_the_ones_who_left_are_removed() {
    let Some(w) = world().await else { return };
    let a = w.agency("key-a", json!({})).await;
    let b = w
        .agency("key-b", json!({ "crm.people": ["tutor", "learner"] }))
        .await;
    let ana = w.person(&a, "Ana", "learner").await;
    let bo = w.person(&a, "Bo", "learner").await;
    w.person(&a, "Tom", "tutor").await;
    let gone = w.person(&a, "Gus", "learner").await;
    w.update(gone, "status = 'archived'").await;
    w.person(&b, "Zoe", "tutor").await;
    let first = w.run(&a).await;
    assert_eq!(
        (first.kept, first.removed, first.failed),
        (2, 0, 0),
        "SOMEONE NOT CHOSEN GOT A ROW"
    );
    w.run(&b).await;
    assert_eq!(
        w.names("key-a"),
        ["Ana", "Bo"],
        "SOMEONE WHO WAS NOT CHOSEN WAS SENT"
    );
    assert_eq!(w.names("key-b"), ["Zoe"], "TWO AGENCIES MIXED IN A ROUND");
    assert!(
        !w.crm.crm.people("key-a").contains_key(&ana),
        "THE CRM GOT THE RECORD'S ID"
    );
    // The same day, and a night with no change: nobody is sent again.
    let puts = w.crm.puts.load(Ordering::SeqCst);
    assert_eq!(w.run(&a).await, CrmReport::default());
    assert_eq!(w.day(&a, 2).await.kept, 2);
    assert_eq!(
        w.crm.puts.load(Ordering::SeqCst),
        puts,
        "A PERSON WHO DID NOT CHANGE WAS SENT AGAIN"
    );
    // One changed, one archived, and later one whose record is gone.
    w.update(ana, "first_name = 'Anna'").await;
    w.update(bo, "status = 'archived'").await;
    let r = w.day(&a, 3).await;
    assert_eq!(
        w.names("key-a"),
        ["Anna"],
        "A PERSON WHO LEFT STAYED IN THE CRM"
    );
    assert_eq!((r.kept, r.removed, r.failed), (1, 1, 0));
    w.db.exec(&format!("DELETE FROM individuals WHERE id = '{ana}'"))
        .await;
    assert_eq!(w.day(&a, 4).await.removed, 1);
    assert!(w.crm.crm.people("key-a").is_empty());
    assert_eq!(w.rows(&a, "true").await, 0);
    // Back again: a new person for the CRM.
    w.update(bo, "status = 'active'").await;
    w.day(&a, 5).await;
    assert_eq!(w.names("key-a"), ["Bo"]);
    // A kind no longer chosen leaves.
    w.set(&a, json!({ "crm.people": ["tutor"] })).await;
    w.day(&a, 6).await;
    assert_eq!(
        w.names("key-a"),
        ["Tom"],
        "A KIND NO LONGER CHOSEN STAYED IN THE CRM"
    );
    assert_eq!(w.names("key-b"), ["Zoe"]);
}

#[tokio::test]
async fn a_removal_waits_for_the_crm_through_a_lost_connection_and_a_switched_off_sync() {
    let Some(w) = world().await else { return };
    let a = w.agency("key-a", json!({})).await;
    let ana = w.person(&a, "Ana", "learner").await;
    w.person(&a, "Bo", "learner").await;
    w.run(&a).await;
    // Ana leaves while the CRM does not answer; then the connection is stopped and the sync is off.
    w.update(ana, "status = 'archived'").await;
    w.crm.down.store(true, Ordering::SeqCst);
    assert_eq!(w.day(&a, 2).await.failed, 1);
    w.set(&a, json!({ "crm.sync": false })).await;
    w.state(&a, "off").await;
    for day in 3..20 {
        w.day(&a, day).await;
    }
    // Every try of one day used up: the row waits for the next night.
    for hour in 13..24 {
        w.clock
            .set(a.tenant, at(&format!("2027-03-19T{hour}:59:00Z")));
        for _ in 0..3 {
            w.run(&a).await;
        }
    }
    let dead = format!("state = 'dead' AND person_id = '{ana}'");
    assert_eq!(w.rows(&a, &dead).await, 1);
    assert_eq!(w.names("key-a"), ["Ana", "Bo"]);
    w.crm.down.store(false, Ordering::SeqCst);
    w.state(&a, "on").await;
    let removed = w.day(&a, 20).await.removed;
    let left = w.names("key-a");
    assert!(!left.contains(&"Ana".to_string()), "A REMOVAL WAS LOST");
    assert_eq!(
        left,
        ["Bo"],
        "SWITCHING OFF REMOVED PEOPLE NOBODY ASKED TO REMOVE"
    );
    assert_eq!(removed, 1);
    // Off, nobody new and no change is sent.
    w.person(&a, "Cy", "learner").await;
    w.day(&a, 21).await;
    assert_eq!(
        w.names("key-a"),
        ["Bo"],
        "A PERSON WAS SENT WITH THE SYNC OFF"
    );
    // The agency asks for the removal of everyone.
    w.set(&a, json!({ "crm.remove_when_off": true })).await;
    w.day(&a, 24).await;
    assert!(
        w.crm.crm.people("key-a").is_empty(),
        "THE REMOVAL ASKED FOR DID NOT GO"
    );
}

#[tokio::test]
async fn someone_who_leaves_while_the_sync_is_off_is_still_removed() {
    let Some(w) = world().await else { return };
    let a = w.agency("key-a", json!({})).await;
    let ana = w.person(&a, "Ana", "learner").await;
    w.run(&a).await;
    w.set(&a, json!({ "crm.sync": false })).await;
    w.update(ana, "status = 'archived'").await;
    w.day(&a, 2).await;
    assert!(
        w.names("key-a").is_empty(),
        "A PERSON WHO LEFT WITH THE SYNC OFF STAYED IN THE CRM"
    );
}

#[tokio::test]
async fn a_lost_answer_leaves_no_field_behind() {
    let Some(w) = world().await else { return };
    let fields = json!({ "crm.fields": ["first_name", "email"] });
    let a = w.agency("key-a", fields).await;
    let ana = w.person(&a, "Ana", "learner").await;
    // The CRM took the address, and its answer was lost.
    w.crm.mute.store(true, Ordering::SeqCst);
    assert_eq!(w.run(&a).await.failed, 1);
    assert_eq!(w.rows(&a, "sent_hash IS NULL").await, 1);
    w.crm.mute.store(false, Ordering::SeqCst);
    w.set(&a, json!({ "crm.fields": ["first_name"] })).await;
    w.day(&a, 2).await;
    let only = BTreeMap::from([("first_name".to_string(), "Ana".to_string())]);
    let people = w.crm.crm.people("key-a");
    assert_eq!(
        people.values().collect::<Vec<_>>(),
        [&only],
        "A FIELD SENT WITHOUT AN ANSWER STAYED IN THE CRM"
    );
    // No value of hers is stored beside the record.
    let leaked = "(crm_people.*)::text ILIKE '%ana%'";
    assert_eq!(w.rows(&a, leaked).await, 0, "A VALUE WAS STORED");
    // The same if she leaves before the next try.
    w.crm.mute.store(true, Ordering::SeqCst);
    w.update(ana, "last_name = 'Petit', first_name = 'An'")
        .await;
    w.day(&a, 3).await;
    w.crm.mute.store(false, Ordering::SeqCst);
    w.update(ana, "status = 'archived'").await;
    w.day(&a, 4).await;
    assert!(w.crm.crm.people("key-a").is_empty());
}

#[tokio::test]
async fn a_field_chosen_during_a_call_is_not_sent_before_it_is_noted() {
    let Some(w) = world().await else { return };
    let a = w.agency("key-a", json!({ "crm.fields": [] })).await;
    let ana = w.person(&a, "Ana", "learner").await;
    // Planned with no field; one is chosen before the send, and the answer is lost.
    let chosen = json!({ "crm.fields": ["first_name"] });
    *w.between.lock().unwrap() = Some((a.admin, chosen));
    w.crm.mute.store(true, Ordering::SeqCst);
    assert_eq!(w.run(&a).await.failed, 1);
    assert!(w.between.lock().unwrap().is_none());
    w.crm.mute.store(false, Ordering::SeqCst);
    w.update(ana, "status = 'archived'").await;
    w.day(&a, 2).await;
    assert!(
        w.crm.crm.people("key-a").is_empty(),
        "A PERSON SENT WITHOUT A NOTE STAYED IN THE CRM"
    );
    // One who stays is sent at the next try, with the field chosen in between.
    w.set(&a, json!({ "crm.fields": ["first_name"] })).await;
    w.person(&a, "Bo", "learner").await;
    let more = json!({ "crm.fields": ["first_name", "email"] });
    *w.between.lock().unwrap() = Some((a.admin, more));
    assert_eq!(w.day(&a, 3).await.failed, 1);
    assert!(w.names("key-a").is_empty());
    w.day(&a, 4).await;
    assert_eq!(w.names("key-a"), ["Bo"]);
}

#[tokio::test]
async fn with_no_field_left_everyone_is_emptied_and_can_still_be_removed() {
    let Some(w) = world().await else { return };
    let a = w.agency("key-a", json!({})).await;
    let ana = w.person(&a, "Ana", "learner").await;
    w.run(&a).await;
    w.set(&a, json!({ "crm.fields": [] })).await;
    w.day(&a, 2).await;
    let people = w.crm.crm.people("key-a");
    assert_eq!(
        people.values().collect::<Vec<_>>(),
        [&BTreeMap::new()],
        "THE ROUND LEFT THE LAST FIELD IN THE CRM"
    );
    let bo = w.person(&a, "Bo", "learner").await;
    w.update(ana, "status = 'archived'").await;
    w.day(&a, 3).await;
    assert!(
        w.crm.crm.people("key-a").is_empty(),
        "AN EMPTIED PERSON WAS NEVER REMOVED"
    );
    // One who changes between the two: nothing is sent, and the CRM still has them.
    w.set(&a, json!({ "crm.fields": ["first_name"] })).await;
    w.day(&a, 4).await;
    w.set(&a, json!({ "crm.fields": [] })).await;
    w.day(&a, 5).await;
    w.update(bo, "first_name = 'Bob'").await;
    w.day(&a, 6).await;
    assert_eq!(w.crm.crm.people("key-a").len(), 1);
    w.update(bo, "status = 'archived'").await;
    w.day(&a, 7).await;
    assert!(
        w.crm.crm.people("key-a").is_empty(),
        "A PERSON WHO CHANGED ONCE EMPTIED STAYED IN THE CRM"
    );
}

#[tokio::test]
async fn another_account_or_mapping_sends_everyone_again() {
    let Some(w) = world().await else { return };
    let a = w.agency("key-a", json!({})).await;
    w.person(&a, "Ana", "learner").await;
    w.run(&a).await;
    w.key(&a, "key-new").await;
    w.day(&a, 2).await;
    assert_eq!(w.names("key-new"), ["Ana"], "THE NEW ACCOUNT STAYED EMPTY");
    w.set(
        &a,
        json!({ "crm.names": ["first_name=last_name", "last_name=first_name"] }),
    )
    .await;
    w.day(&a, 3).await;
    assert_eq!(w.names("key-new"), ["Martin"], "A NEW MAPPING WAS NOT SENT");
}

#[tokio::test]
async fn the_round_is_at_the_agencys_hour_in_its_time_zone() {
    let Some(w) = world().await else { return };
    // 03:30 in Auckland is 14:30 the day before in UTC.
    let zone = json!({ "tenant.time_zone": "Pacific/Auckland", "crm.sync_at": "03:30" });
    let a = w.agency("key-a", zone).await;
    let b = w
        .agency(
            "key-b",
            json!({ "crm.sync_at": "13:00", "tenant.time_zone": "UTC" }),
        )
        .await;
    w.person(&b, "Zoe", "learner").await;
    w.person(&a, "Ana", "learner").await;
    w.clock.set(a.tenant, at("2027-03-01T14:29:00Z"));
    w.run(&a).await;
    assert!(w.names("key-a").is_empty(), "THE ROUND CAME TOO EARLY");
    w.clock.set(a.tenant, at("2027-03-01T14:31:00Z"));
    w.run(&a).await;
    assert_eq!(
        w.names("key-a"),
        ["Ana"],
        "THE ROUND IS NOT AT THE AGENCY'S HOUR"
    );
    w.run(&b).await;
    assert!(w.names("key-b").is_empty());
    w.clock.set(b.tenant, at("2027-03-01T13:00:00Z"));
    w.run(&b).await;
    assert_eq!(w.names("key-b"), ["Zoe"]);
}
