//! The AI assistant's gate and the kernel's record of calls (c-ai-port), with the simulated provider and one that
//! does as the test says. Nothing is sent before every check passed; the month's limit holds, also for calls at the
//! same time; an agency's key, limits and record are its own; no word of a question or an answer is stored.
#![cfg(feature = "testkit")]

use std::sync::{Arc, Mutex};

use adapter_ai::simulator::{self, KEY, Simulator};
use adapter_ai::{Failure, Gate, Question, Reply, Service, ServiceSettings};
use base64::Engine;
use kernel::connections::{ConnectionPut, ProviderDecl};
use kernel::secrets::{Keyring, SecretValue};
use kernel::testkit::TestDb;
use kernel::{Kernel, SettingsChange, SystemClock};
use kernel_api::assistant::{
    AiAnswer, AiCall, AiMessage, AiRequest, AiUsage, AiUse, Assistant, Speaker,
};
use kernel_api::{ActorId, DateTime, PortError, RequestCtx, TenantId, Utc, Uuid};
use serde_json::{Value as J, json};

/// A provider that keeps the key of every call it got, and answers or fails as told.
#[derive(Default)]
struct Script {
    keys: Mutex<Vec<String>>,
    fails: Mutex<Option<Failure>>,
}

struct Scripted(Arc<Script>);

/// What the scripted provider uses for every answer.
const USED: AiUse = AiUse {
    tokens_in: 6,
    tokens_out: 4,
};

impl Service for Scripted {
    fn declaration(&self) -> ProviderDecl {
        simulator::DECLARATION
    }
    fn model(&self, _: &ServiceSettings) -> String {
        "scripted".into()
    }
    fn answer<'a>(&'a self, q: Question<'a>) -> Reply<'a> {
        self.0.keys.lock().unwrap().push(q.key.expose().to_string());
        let fails = *self.0.fails.lock().unwrap();
        Box::pin(async move {
            // Calls at the same time overlap.
            tokio::task::yield_now().await;
            match fails {
                Some(f) => Err(f),
                None => Ok((
                    AiAnswer {
                        text: "ANSWERWORD".into(),
                        complete: true,
                    },
                    USED,
                )),
            }
        })
    }
}

struct W {
    db: TestDb,
    k: Arc<Kernel>,
    clock: Arc<testkit::ControlledClock>,
    script: Arc<Script>,
    gate: Gate<Arc<Kernel>>,
}

struct Agency {
    tenant: TenantId,
    net: Uuid,
    admin: RequestCtx,
}

/// The shipped pack plus a feature that carries personal data.
fn pack() -> &'static manifest::Manifest {
    let owned: Vec<(String, String)> = manifest::tutoring_sources()
        .files
        .iter()
        .map(|(p, t)| {
            let mut t = t.to_string();
            if *p == manifest::ai_features::PATH {
                t.push_str(
                    "  - { id: session_notes, personal_data: true, label: ai.feature.help_chat }\n",
                );
            }
            // the closed list's first choice, whatever follows it (a choice added later stays)
            let choices = "allowed: [help_chat, ";
            (
                p.to_string(),
                t.replace(choices, "allowed: [help_chat, session_notes, "),
            )
        })
        .collect();
    let files = owned.iter().map(|(p, t)| (p.as_str(), t.as_str()));
    let m = manifest::Manifest::from_sources(&manifest::Sources {
        files: files.collect(),
    });
    Box::leak(Box::new(m.unwrap_or_else(|e| panic!("{e}"))))
}

async fn world() -> Option<W> {
    let db = TestDb::new().await?;
    let clock = Arc::new(testkit::ControlledClock::new(Arc::new(SystemClock)));
    let key = base64::engine::general_purpose::STANDARD.encode([7u8; 32]);
    let k = Arc::new(
        db.kernel(clock.clone())
            .with_manifest(pack())
            .with_providers(vec![simulator::DECLARATION])
            .unwrap()
            .with_secrets(Keyring::parse(&format!("k1:{key}")).unwrap()),
    );
    let script = Arc::new(Script::default());
    let gate = Gate::new(k.clone(), vec![Box::new(Scripted(script.clone()))]);
    Some(W {
        db,
        k,
        clock,
        script,
        gate,
    })
}

fn ask(feature: &str, text: &str) -> AiRequest {
    AiRequest {
        feature: feature.into(),
        instructions: "Help.".into(),
        messages: vec![AiMessage {
            speaker: Speaker::Person,
            text: text.into(),
        }],
    }
}

fn code<T: std::fmt::Debug>(r: Result<T, PortError>) -> String {
    match r {
        Err(PortError::Refused(r) | PortError::Invalid(r) | PortError::Unavailable(r)) => r.code,
        r => format!("{r:?}"),
    }
}

impl W {
    async fn agency(&self) -> Agency {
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
        Agency {
            tenant,
            net,
            admin: RequestCtx::user(tenant, who),
        }
    }

    async fn set(&self, a: &Agency, version: i64, values: J) {
        let values = values.as_object().unwrap().clone();
        let change = SettingsChange {
            version,
            values: values.into_iter().map(|(k, v)| (k, Some(v))).collect(),
            ..Default::default()
        };
        self.k
            .change_settings(&a.admin, change, false)
            .await
            .unwrap();
    }

    async fn connect(&self, a: &Agency) {
        let put = ConnectionPut {
            provider: simulator::ID.into(),
            settings: Default::default(),
            off: None,
        };
        self.k.put_connection(&a.admin, "ai", put).await.unwrap();
    }

    async fn key(&self, a: &Agency, key: &str) {
        self.k
            .set_secret(&a.admin, KEY.0, SecretValue::new(key))
            .await
            .unwrap();
    }

    async fn state(&self, a: &Agency, state: &str) {
        let t = a.tenant.0;
        self.db
            .exec(&format!(
                "UPDATE tenant_connections SET state = '{state}' WHERE tenant_id = '{t}'"
            ))
            .await;
    }

    /// An agency whose help chat works, with settings of its own.
    async fn ready(&self, key: &str, settings: J) -> Agency {
        let a = self.agency().await;
        let mut values = json!({ "ai.features": ["help_chat"] });
        for (k, v) in settings.as_object().unwrap() {
            values[k] = v.clone();
        }
        self.set(&a, 0, values).await;
        self.connect(&a).await;
        self.key(&a, key).await;
        self.state(&a, "on").await;
        a
    }

    fn calls(&self) -> usize {
        self.script.keys.lock().unwrap().len()
    }

    fn fail(&self, f: Option<Failure>) {
        *self.script.fails.lock().unwrap() = f;
    }

    async fn tokens(&self, a: &Agency) -> i64 {
        let t = a.tenant.0;
        self.db
            .scalar(&format!(
                "SELECT coalesce(sum(tokens), 0)::int8 FROM ai_calls WHERE tenant_id = '{t}'"
            ))
            .await
    }

    async fn is(&self, a: &Agency, state: &str) -> bool {
        let t = a.tenant.0;
        self.db
            .scalar(&format!(
                "SELECT count(*) FROM tenant_connections WHERE tenant_id = '{t}' AND state = '{state}'"
            ))
            .await
            == 1
    }
}

#[tokio::test]
async fn nothing_is_asked_until_connected_proven_and_switched_on() {
    let Some(w) = world().await else { return };
    let a = w.agency().await;
    let q = ask("help_chat", "How do I move a series?");
    let to = async |f: &str| code(w.gate.ask(&a.admin, &ask(f, "How?")).await);
    assert_eq!(to("help_chat").await, "ai.not_connected");
    w.connect(&a).await;
    w.state(&a, "on").await;
    assert_eq!(to("help_chat").await, "ai.not_connected", "no key is set");
    w.key(&a, "key-a").await;
    assert_eq!(
        to("help_chat").await,
        "ai.not_connected",
        "AN UNPROVEN CONNECTION WAS USED"
    );
    w.state(&a, "on").await;
    assert_eq!(
        to("help_chat").await,
        "ai.switched_off",
        "A FEATURE NOBODY SWITCHED ON WAS USED"
    );
    w.set(
        &a,
        0,
        json!({ "ai.features": ["help_chat", "session_notes"] }),
    )
    .await;
    assert_eq!(
        to("session_notes").await,
        "ai.consent_required",
        "PERSONAL DATA WAS SENT WITHOUT CONSENT"
    );
    assert_eq!(to("mind_reading").await, "ai.unknown_feature");
    w.state(&a, "off").await;
    assert_eq!(to("help_chat").await, "ai.not_connected");
    w.state(&a, "on").await;
    let stranger = RequestCtx::user(a.tenant, ActorId(Uuid::new_v4()));
    assert_eq!(
        w.gate.ask(&stranger, &q).await,
        Err(PortError::Forbidden),
        "SOMEONE OUTSIDE THE AGENCY ASKED"
    );
    assert_eq!((w.calls(), w.tokens(&a).await), (0, 0));
    assert!(w.gate.ask(&a.admin, &q).await.unwrap().complete);
    assert_eq!((w.calls(), w.tokens(&a).await), (1, 10));
}

#[tokio::test]
async fn the_monthly_limit_is_the_agencys_and_starts_again_each_month() {
    let Some(w) = world().await else { return };
    // A call holds its bytes ("Help." and "How?": 9, and 16 more for each) and the longest answer (64): 105. It uses 10.
    let small = json!({ "ai.tokens_per_month": 110, "ai.answer_max_tokens": 64,
                        "tenant.time_zone": "Pacific/Auckland" });
    let a = w.ready("key-a", small).await;
    let b = w
        .ready(
            "key-b",
            json!({ "ai.tokens_per_month": 2000, "ai.answer_max_tokens": 64 }),
        )
        .await;
    let q = ask("help_chat", "How?");
    // 1 March in Auckland, still 28 February in UTC.
    let at = |s: &str| s.parse::<DateTime<Utc>>().unwrap();
    w.clock.set(a.tenant, at("2027-02-28T10:00:00Z"));
    w.gate.ask(&a.admin, &q).await.unwrap();
    assert_eq!(
        code(w.gate.ask(&a.admin, &q).await),
        "ai.monthly_limit",
        "THE MONTHLY LIMIT WAS PASSED"
    );
    assert_eq!(w.calls(), 1, "a refused call reached the provider");
    w.gate.ask(&b.admin, &q).await.unwrap();
    w.gate.ask(&b.admin, &q).await.unwrap();
    w.clock.set(a.tenant, at("2027-02-28T11:30:00Z"));
    assert!(
        w.gate.ask(&a.admin, &q).await.is_ok(),
        "THE MONTH DID NOT START IN THE AGENCY'S TIME ZONE"
    );
    assert_eq!((w.tokens(&a).await, w.tokens(&b).await), (20, 20));
}

#[tokio::test]
async fn calls_at_the_same_time_cannot_pass_the_limit_together() {
    let Some(w) = world().await else { return };
    let settings = json!({ "ai.tokens_per_month": 220, "ai.answer_max_tokens": 64 });
    let a = w.ready("key-a", settings).await;
    let call = AiCall {
        feature: "help_chat".into(),
        service: "s".into(),
        model: "m".into(),
        most_tokens: 73,
    };
    // Another call has taken 200 tokens and has not committed yet: this one waits for it, then has no room. Without
    // the lock it reads a month with nothing used, long before the other commits.
    let (t, who) = (a.tenant.0, a.admin.actor.0);
    let other = format!(
        "BEGIN; SELECT pg_advisory_xact_lock(hashtextextended('{t}/ai_calls', 0)); \
         INSERT INTO ai_calls (tenant_id, id, feature, service, model, person_id, tokens, made_at) \
         VALUES ('{t}', gen_random_uuid(), 'help_chat', 's', 'm', '{who}', 200, now()); \
         SELECT pg_sleep(3); COMMIT"
    );
    let ours = async {
        let held = "SELECT count(*) FROM pg_locks WHERE locktype = 'advisory' AND granted AND database = \
                    (SELECT oid FROM pg_database WHERE datname = current_database())";
        while w.db.scalar(held).await == 0 {
            tokio::time::sleep(std::time::Duration::from_millis(10)).await;
        }
        w.k.take(&a.admin, &call).await
    };
    let ((), ours) = tokio::join!(w.db.exec(&other), ours);
    assert_eq!(
        code(ours),
        "ai.monthly_limit",
        "CALLS AT THE SAME TIME PASSED THE LIMIT"
    );
    assert_eq!(w.tokens(&a).await, 200);
}

#[tokio::test]
async fn an_agencys_key_is_used_for_that_agency_only() {
    let Some(w) = world().await else { return };
    let a = w.ready("key-a", json!({})).await;
    let b = w.ready("key-b", json!({})).await;
    let q = ask("help_chat", "How?");
    w.gate.ask(&a.admin, &q).await.unwrap();
    w.gate.ask(&b.admin, &q).await.unwrap();
    let keys = w.script.keys.lock().unwrap().clone();
    assert_eq!(keys, ["key-a", "key-b"], "ANOTHER AGENCY'S KEY WAS USED");
}

#[tokio::test]
async fn a_failed_call_counts_what_it_may_have_used_and_the_connection_says_so() {
    let Some(w) = world().await else { return };
    let a = w
        .ready("key-a", json!({ "ai.answer_max_tokens": 64 }))
        .await;
    let q = ask("help_chat", "How?");
    let mut tokens = 0;
    for (f, answer, held, state) in [
        (Failure::Busy, "ai.unavailable", 0, "on"),
        (Failure::QuestionRefused, "ai.question_refused", 0, "on"),
        (Failure::KeyRefused, "ai.unavailable", 0, "failing"),
        (Failure::NoAnswer, "ai.unavailable", 105, "failing"),
    ] {
        w.state(&a, "on").await;
        w.fail(Some(f));
        assert_eq!(code(w.gate.ask(&a.admin, &q).await), answer, "{f:?}");
        tokens += held;
        assert_eq!(
            w.tokens(&a).await,
            tokens,
            "A CALL'S TOKENS ARE NOT WHAT IT MAY HAVE USED: {f:?}"
        );
        assert!(
            w.is(&a, state).await,
            "THE CONNECTION IS NOT {state}: {f:?}"
        );
    }
    w.fail(None);
    w.gate.ask(&a.admin, &q).await.unwrap();
    assert!(w.is(&a, "on").await, "an answer did not bring it back");
}

#[tokio::test]
async fn the_record_of_a_call_holds_no_word_and_is_settled_once_by_its_person() {
    let Some(w) = world().await else { return };
    let a = w.ready("key-a", json!({})).await;
    let q = ask("help_chat", "QUESTIONWORD");
    w.gate.ask(&a.admin, &q).await.unwrap();
    let t = a.tenant.0;
    let n = async |q: &str| {
        let q = format!("SELECT count(*) FROM ai_calls c WHERE tenant_id = '{t}' AND {q}");
        w.db.scalar(&q).await
    };
    assert_eq!(
        n("(c::text LIKE '%QUESTIONWORD%' OR c::text LIKE '%ANSWERWORD%' OR c::text LIKE '%key-a%')").await,
        0,
        "A WORD OF THE CALL WAS STORED"
    );
    let who = a.admin.actor.0;
    let row = format!(
        "feature = 'help_chat' AND service = 'ai-simulator' AND model = 'scripted' AND person_id = '{who}' \
         AND tokens_in = 6 AND tokens_out = 4 AND settled_at IS NOT NULL"
    );
    assert_eq!(n(&row).await, 1);
    let call = AiCall {
        feature: "help_chat".into(),
        service: "s".into(),
        model: "m".into(),
        most_tokens: 50,
    };
    let id = w.k.take(&a.admin, &call).await.unwrap();
    let other = w.ready("key-b", json!({})).await;
    let zero = AiUse::default();
    assert_eq!(
        w.k.settle(&other.admin, id, zero).await,
        Err(PortError::NotFound),
        "ANOTHER AGENCY SETTLED THE CALL"
    );
    let who = ActorId(Uuid::new_v4());
    w.db.bootstrap_member(a.tenant, who, a.net, "coordinator", &[a.net])
        .await;
    let colleague = RequestCtx::user(a.tenant, who);
    assert_eq!(
        w.k.settle(&colleague, id, zero).await,
        Err(PortError::NotFound),
        "SOMEONE ELSE SETTLED THE CALL"
    );
    w.k.settle(&a.admin, id, USED).await.unwrap();
    assert_eq!(
        w.k.settle(&a.admin, id, zero).await,
        Err(PortError::NotFound),
        "A CALL WAS SETTLED TWICE"
    );
}

#[tokio::test]
async fn an_agency_shortens_its_questions_and_answers_for_itself_only() {
    let Some(w) = world().await else { return };
    let gate = Gate::new(w.k.clone(), vec![Box::new(Simulator)]);
    let a = w
        .ready("key-a", json!({ "ai.request_max_bytes": 1024 }))
        .await;
    let b = w
        .ready("key-b", json!({ "ai.request_max_bytes": 4096 }))
        .await;
    let long = ask("help_chat", &"x".repeat(2000));
    assert_eq!(
        code(gate.ask(&a.admin, &long).await),
        "ai.question_too_long",
        "A QUESTION OVER THE AGENCY'S LIMIT WAS SENT"
    );
    assert!(gate.ask(&b.admin, &long).await.unwrap().complete);
    // Messages with nothing in them are counted too: a provider charges for each.
    let mut many = ask("help_chat", "How?");
    let empty = AiMessage {
        speaker: Speaker::Assistant,
        text: String::new(),
    };
    many.messages.splice(0..0, vec![empty; 100]);
    assert_eq!(
        code(gate.ask(&a.admin, &many).await),
        "ai.question_too_long",
        "EMPTY MESSAGES WERE NOT COUNTED"
    );
    assert!(gate.ask(&b.admin, &many).await.unwrap().complete);
    let answered = gate.ask(&a.admin, &ask("help_chat", "How?")).await;
    assert!(answered.unwrap().text.contains("simulated"));
    assert_eq!(
        code(gate.ask(&a.admin, &ask("help_chat", "  ")).await),
        "ai.no_question"
    );
}

#[tokio::test]
async fn a_call_cannot_lower_the_months_count() {
    let Some(w) = world().await else { return };
    let a = w.ready("key-a", json!({})).await;
    let call = |most_tokens| AiCall {
        feature: "help_chat".into(),
        service: "s".into(),
        model: "m".into(),
        most_tokens,
    };
    for held in [0, -50] {
        assert!(
            w.k.take(&a.admin, &call(held)).await.is_err(),
            "A CALL HELD NOTHING"
        );
    }
    let id = w.k.take(&a.admin, &call(50)).await.unwrap();
    for (tokens_in, tokens_out) in [(-60, 0), (0, -60)] {
        let used = AiUse {
            tokens_in,
            tokens_out,
        };
        assert!(
            w.k.settle(&a.admin, id, used).await.is_err(),
            "A CALL USED LESS THAN NOTHING"
        );
    }
    assert_eq!(w.tokens(&a).await, 50);
}

/// Anthropic, Groq, OpenAI and Gemini are not on offer yet; what they declare (kind and secret keys) is what the core pack knows.
#[tokio::test]
async fn the_core_pack_takes_the_declarations_not_yet_on_offer() {
    let Some(db) = TestDb::new().await else {
        return;
    };
    let k = db
        .kernel(Arc::new(SystemClock))
        .with_manifest(manifest::tutoring())
        .with_providers(vec![
            simulator::DECLARATION,
            adapter_ai_http::anthropic::DECLARATION,
            adapter_ai_http::groq::DECLARATION,
            adapter_ai_http::openai::DECLARATION,
            adapter_ai_http::gemini::DECLARATION,
        ]);
    assert!(k.is_ok(), "{:?}", k.err());
}
