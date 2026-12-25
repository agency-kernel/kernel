//! People enrolled on an outside training platform (ADR 044, c-training-platform part 1), on the real kernel with the
//! simulated platform: nobody leaves while enrolment is off or the connection is not proven, each goes to the group of
//! their mode, two agencies do not mix, and a removal needs the connection alone.
#![cfg(feature = "testkit")]

use std::sync::Arc;

use adapter_training::simulator::{self, KEY, Simulator};
use adapter_training::{Failure, Gate};
use base64::Engine;
use kernel::connections::ConnectionPut;
use kernel::secrets::{Keyring, SecretValue};
use kernel::testkit::TestDb;
use kernel::{Kernel, SystemClock};
use kernel_api::training::{Trainee, Training};
use kernel_api::{ActorId, PortError, PortResult, RequestCtx, TenantId, Uuid};
use serde_json::{Value as J, json};

struct W {
    db: TestDb,
    k: Arc<Kernel>,
    platform: Simulator,
    gate: Gate<Arc<Kernel>>,
}

async fn world() -> Option<W> {
    let db = TestDb::new().await?;
    let key = base64::engine::general_purpose::STANDARD.encode([7u8; 32]);
    let k = Arc::new(
        db.kernel(Arc::new(SystemClock))
            .with_manifest(manifest::tutoring())
            .with_providers(vec![simulator::DECLARATION])
            .unwrap()
            .with_secrets(Keyring::parse(&format!("k1:{key}")).unwrap()),
    );
    let platform = Simulator::default();
    let gate = Gate::new(k.clone(), vec![Box::new(platform.clone())]);
    Some(W {
        db,
        k,
        platform,
        gate,
    })
}

fn code(r: PortResult<()>) -> Result<(), String> {
    r.map_err(|e| e.reason().code)
}

fn refused(c: &str) -> Result<(), String> {
    Err(c.to_string())
}

fn person(modes: &[&str]) -> Trainee {
    Trainee {
        key: Uuid::new_v4(),
        first_name: "Ana".into(),
        last_name: "Martin".into(),
        email: "ana@example.test".into(),
        modes: modes.iter().map(|m| m.to_string()).collect(),
    }
}

impl W {
    async fn agency(&self) -> RequestCtx {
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
        RequestCtx::user(tenant, who)
    }

    async fn connect(&self, a: &RequestCtx, key: &str) {
        let put = ConnectionPut {
            provider: simulator::ID.into(),
            settings: Default::default(),
            off: None,
        };
        self.k.put_connection(a, "training", put).await.unwrap();
        let key = SecretValue::new(key);
        self.k.set_secret(a, KEY.0, key).await.unwrap();
    }

    async fn state(&self, a: &RequestCtx, state: &str) {
        let t = a.tenant.0;
        self.db
            .exec(&format!(
                "UPDATE tenant_connections SET state = '{state}' WHERE tenant_id = '{t}'"
            ))
            .await;
    }

    async fn set(&self, a: &RequestCtx, key: &str, v: J) {
        self.k.set_tenant_setting(a, key, v).await.unwrap();
    }

    /// An agency that enrols, with these groups.
    async fn enrolling(&self, key: &str, groups: J) -> RequestCtx {
        let a = self.agency().await;
        self.connect(&a, key).await;
        self.state(&a, "on").await;
        self.set(&a, "training.enrol", json!(true)).await;
        self.set(&a, "training.groups", groups).await;
        a
    }

    fn groups(&self, key: &str, p: &Trainee) -> Vec<String> {
        let people = self.platform.people(key);
        let held = people.get(&p.key);
        held.map(|e| e.groups.iter().cloned().collect())
            .unwrap_or_default()
    }
}

#[tokio::test]
async fn nobody_is_enrolled_until_switched_on_connected_and_proven() {
    let Some(w) = world().await else { return };
    let a = w.agency().await;
    let p = person(&["remote"]);
    let enrol = async || code(w.gate.enrol(&a, &p).await);
    let nobody = |why: &str| assert!(w.platform.people("key-a").is_empty(), "{why}");
    w.connect(&a, "key-a").await;
    w.state(&a, "on").await;
    w.set(&a, "training.groups", json!(["remote=online"])).await;
    let r = enrol().await;
    nobody("A PERSON WAS ENROLLED WITH ENROLMENT OFF");
    assert_eq!(r, refused("training.switched_off"));
    w.set(&a, "training.enrol", json!(true)).await;
    for state in ["testing", "off"] {
        w.state(&a, state).await;
        let r = enrol().await;
        nobody("A PERSON WAS ENROLLED OVER AN UNPROVEN CONNECTION");
        assert_eq!(r, refused("training.not_connected"), "{state}");
    }
    w.state(&a, "on").await;
    assert_eq!(enrol().await, Ok(()));
    assert_eq!(w.groups("key-a", &p), ["online"]);
    w.db.drop_db().await;
}

#[tokio::test]
async fn each_mode_has_its_group_and_each_agency_its_platform() {
    let Some(w) = world().await else { return };
    let a = w
        .enrolling("key-a", json!(["remote=online", "in_person=site"]))
        .await;
    let b = w.enrolling("key-b", json!(["remote=b-online"])).await;
    let mut p = person(&["remote"]);
    let q = person(&["remote"]);
    w.gate.enrol(&a, &p).await.unwrap();
    w.gate.enrol(&b, &q).await.unwrap();
    assert_eq!(
        w.platform.people("key-a").len(),
        1,
        "TWO AGENCIES SHARED A PLATFORM"
    );
    assert_eq!(w.groups("key-b", &q), ["b-online"]);
    // Asked again: the same. Another mode: out of the group of the first.
    w.gate.enrol(&a, &p).await.unwrap();
    assert_eq!(w.groups("key-a", &p), ["online"]);
    p.modes = vec!["in_person".into()];
    w.gate.enrol(&a, &p).await.unwrap();
    assert_eq!(
        w.groups("key-a", &p),
        ["site"],
        "A PERSON STAYED IN THE GROUP OF A MODE THEY LEFT"
    );
    p.modes = vec!["remote".into(), "in_person".into()];
    w.gate.enrol(&a, &p).await.unwrap();
    assert_eq!(
        w.groups("key-a", &p),
        ["online", "site"],
        "A PERSON WITH TWO MODES MISSED A GROUP"
    );
    // A mode without a group enrols nobody.
    let r = person(&["in_person"]);
    assert_eq!(
        code(w.gate.enrol(&b, &r).await),
        refused("training.no_group"),
        "A PERSON WAS ENROLLED IN NO GROUP"
    );
    assert_eq!(w.platform.people("key-b").len(), 1);
    w.db.drop_db().await;
}

#[tokio::test]
async fn a_removal_needs_the_connection_alone() {
    let Some(w) = world().await else { return };
    let a = w.enrolling("key-a", json!(["remote=online"])).await;
    let p = person(&["remote"]);
    w.gate.enrol(&a, &p).await.unwrap();
    w.set(&a, "training.enrol", json!(false)).await;
    for again in 0..2 {
        let r = code(w.gate.withdraw(&a, p.key).await);
        assert_eq!(
            r,
            Ok(()),
            "A REMOVAL WAITS FOR ENROLMENT TO BE ON ({again})"
        );
    }
    assert!(w.platform.people("key-a").is_empty());
    w.state(&a, "off").await;
    let r = code(w.gate.withdraw(&a, p.key).await);
    assert_eq!(r, refused("training.not_connected"));
    w.db.drop_db().await;
}

/// One case per answer: what the caller does next, and what the connection's state learns.
#[tokio::test]
async fn each_answer_of_a_platform() {
    let Some(w) = world().await else { return };
    let a = w.enrolling("key-a", json!(["remote=online"])).await;
    let p = person(&["remote"]);
    for (answer, want, state) in [
        (Failure::PersonRefused, "training.refused", "on"),
        (Failure::Busy, "training.unavailable", "on"),
        (Failure::KeyRefused, "training.unavailable", "failing"),
        (Failure::NoAnswer, "training.unavailable", "failing"),
    ] {
        w.platform.fail_next(answer);
        let r = w.gate.enrol(&a, &p).await;
        let later = matches!(r, Err(PortError::Unavailable(_)));
        assert_eq!(code(r), refused(want), "WRONG ANSWER FOR {answer:?}");
        assert_eq!(later, want == "training.unavailable");
        let c = w.k.connection(&a, "training").await.unwrap().unwrap();
        assert_eq!(c.state.as_str(), state, "{answer:?}");
        // A person who goes through ends the failure.
        w.gate.enrol(&a, &p).await.unwrap();
        let c = w.k.connection(&a, "training").await.unwrap().unwrap();
        assert_eq!(c.state.as_str(), "on");
    }
    w.db.drop_db().await;
}
