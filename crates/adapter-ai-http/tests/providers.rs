//! Anthropic and Groq behind the gate, each against a fake of its own on this machine: who is asked, what is asked,
//! and what each answer becomes. Nothing here reaches a provider.
use std::collections::BTreeMap;
use std::sync::{Arc, Mutex};

use adapter_ai::{Gate, Service};
use adapter_ai_http::{Anthropic, Groq, MODEL, anthropic, groq};
use axum::http::{HeaderMap, StatusCode, Uri};
use axum::{Router, extract::State, response::IntoResponse};
use kernel_api::assistant::{
    AiAnswer, AiCall, AiMessage, AiRequest, AiUsage, AiUse, Assistant, Speaker,
};
use kernel_api::connections::{Connection, ConnectionState, Connections, Outcome, SettingValue};
use kernel_api::secrets::{SecretValue, Secrets};
use kernel_api::{
    ActorId, ConfigKey, PortError, PortResult, RequestCtx, Settings, TenantId, Uuid, targets,
};
use serde_json::{Value as J, json};

/// One request a fake got.
struct Call {
    path: String,
    headers: HeaderMap,
    body: J,
}

#[derive(Clone, Default)]
struct Fake {
    calls: Arc<Mutex<Vec<Call>>>,
    answer: Arc<Mutex<(u16, String)>>,
}

async fn answer(State(f): State<Fake>, uri: Uri, h: HeaderMap, body: String) -> impl IntoResponse {
    f.calls.lock().unwrap().push(Call {
        path: uri.to_string(),
        headers: h,
        body: serde_json::from_str(&body).unwrap(),
    });
    let (status, body) = f.answer.lock().unwrap().clone();
    let to = [("location", "/elsewhere")];
    (StatusCode::from_u16(status).unwrap(), to, body)
}

impl Fake {
    async fn start() -> (Self, u16) {
        let f = Fake::default();
        let app = Router::new().fallback(answer).with_state(f.clone());
        let l = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let port = l.local_addr().unwrap().port();
        tokio::spawn(async move { axum::serve(l, app).await.unwrap() });
        (f, port)
    }
    fn says(&self, status: u16, body: impl ToString) {
        *self.answer.lock().unwrap() = (status, body.to_string());
    }
    fn calls(&self) -> usize {
        self.calls.lock().unwrap().len()
    }
}

/// An agency connected with one provider, and what the gate told the kernel.
struct Ports {
    provider: &'static str,
    key: &'static str,
    held: Mutex<Vec<AiCall>>,
    settled: Mutex<Vec<AiUse>>,
    reports: Mutex<Vec<String>>,
}

impl Connections for Ports {
    async fn connection(&self, _: &RequestCtx, kind: &str) -> PortResult<Option<Connection>> {
        let model = SettingValue::Text("model-1".into());
        Ok(Some(Connection {
            kind: kind.into(),
            provider: self.provider.into(),
            state: ConnectionState::On,
            version: 1,
            settings: BTreeMap::from([(MODEL.to_string(), model)]),
        }))
    }
    async fn connections(&self, _: &RequestCtx) -> PortResult<Vec<Connection>> {
        Ok(vec![])
    }
    async fn report(&self, _: &RequestCtx, _: &str, _: i64, o: Outcome) -> PortResult<()> {
        let said = match o {
            Outcome::Failed(r) => r.code,
            o => format!("{o:?}"),
        };
        self.reports.lock().unwrap().push(said);
        Ok(())
    }
}

impl Secrets for Ports {
    async fn secret_for(&self, _: &RequestCtx, name: &str) -> PortResult<Option<SecretValue>> {
        Ok(Some(SecretValue::new(format!("{name}{}", self.key))))
    }
}

impl Settings for Ports {
    async fn setting_for(
        &self,
        _: &RequestCtx,
        _: ConfigKey,
        _: &targets::Targets,
    ) -> PortResult<J> {
        Ok(1000.into())
    }
    async fn setting_at(&self, ctx: &RequestCtx, key: ConfigKey, _: Uuid) -> PortResult<J> {
        self.setting(ctx, key).await
    }
}

impl AiUsage for Ports {
    async fn take(&self, _: &RequestCtx, call: &AiCall) -> PortResult<Uuid> {
        self.held.lock().unwrap().push(call.clone());
        Ok(Uuid::nil())
    }
    async fn settle(&self, _: &RequestCtx, _: Uuid, used: AiUse) -> PortResult<()> {
        self.settled.lock().unwrap().push(used);
        Ok(())
    }
}

struct W {
    ports: Arc<Ports>,
    gate: Gate<Arc<Ports>>,
    anthropic: Fake,
    groq: Fake,
}

/// Both providers on offer; the agency chose `provider`.
async fn world(provider: &'static str, key: &'static str) -> W {
    let (a, a_port) = Fake::start().await;
    let (g, g_port) = Fake::start().await;
    let ports = Arc::new(Ports {
        provider,
        key,
        held: Default::default(),
        settled: Default::default(),
        reports: Default::default(),
    });
    let services: Vec<Box<dyn Service>> = vec![
        Box::new(Anthropic::on_loopback(a_port).unwrap()),
        Box::new(Groq::on_loopback(g_port).unwrap()),
    ];
    W {
        gate: Gate::new(ports.clone(), services),
        ports,
        anthropic: a,
        groq: g,
    }
}

fn message(speaker: Speaker, text: &str) -> AiMessage {
    AiMessage {
        speaker,
        text: text.into(),
    }
}

impl W {
    fn chosen(&self) -> &Fake {
        match self.ports.provider {
            anthropic::ID => &self.anthropic,
            _ => &self.groq,
        }
    }

    async fn ask(&self, instructions: &str) -> PortResult<AiAnswer> {
        let ctx = RequestCtx::user(TenantId(Uuid::from_u128(77)), ActorId(Uuid::from_u128(88)));
        let request = AiRequest {
            feature: "help_chat".into(),
            instructions: instructions.into(),
            messages: vec![
                message(Speaker::Person, "Hello"),
                message(Speaker::Assistant, "Yes?"),
                message(Speaker::Person, "How \"do\" I\nmove it?"),
            ],
        };
        self.gate.ask(&ctx, &request).await
    }
}

fn from_anthropic(text: &str, stop: &str) -> J {
    json!({
        "content": [{ "type": "thinking", "thinking": "" }, { "type": "text", "text": text }],
        "stop_reason": stop,
        "usage": { "input_tokens": 20, "cache_creation_input_tokens": 3,
                   "cache_read_input_tokens": null, "output_tokens": 9 },
    })
}

fn from_groq(text: &str, stop: &str) -> J {
    json!({
        "choices": [{ "message": { "role": "assistant", "content": text }, "finish_reason": stop }],
        "usage": { "prompt_tokens": 23, "completion_tokens": 9, "total_tokens": 32 },
    })
}

type Answered = fn(&str, &str) -> J;
/// Each provider, how it answers, and how it says "done" and "cut".
const PROVIDERS: [(&str, Answered, &str, &str); 2] = [
    (anthropic::ID, from_anthropic, "end_turn", "max_tokens"),
    (groq::ID, from_groq, "stop", "length"),
];
const USED: AiUse = AiUse {
    tokens_in: 23,
    tokens_out: 9,
};

#[tokio::test]
async fn the_key_and_the_question_go_to_the_chosen_provider_only() {
    for (id, ..) in PROVIDERS {
        let w = world(id, "-secret").await;
        w.anthropic.says(200, from_anthropic("Hi", "end_turn"));
        w.groq.says(200, from_groq("Hi", "stop"));
        w.ask("Help.").await.unwrap();
        let got = [w.anthropic.calls(), w.groq.calls()];
        let want = if id == anthropic::ID { [1, 0] } else { [0, 1] };
        assert_eq!(got, want, "A QUESTION FOR {id} WENT TO ANOTHER COMPANY");
        let held = w.ports.held.lock().unwrap();
        assert_eq!(
            (held[0].service.as_str(), held[0].model.as_str()),
            (id, "model-1")
        );
    }
}

/// The question's messages, as both providers take them.
fn said() -> J {
    json!([
        { "role": "user", "content": "Hello" },
        { "role": "assistant", "content": "Yes?" },
        { "role": "user", "content": "How \"do\" I\nmove it?" },
    ])
}

#[tokio::test]
async fn what_anthropic_is_asked_and_nothing_about_who_asks() {
    let w = world(anthropic::ID, "-secret").await;
    w.anthropic.says(200, from_anthropic("Hi", "end_turn"));
    w.ask("Help.").await.unwrap();
    w.ask("").await.unwrap();
    let calls = w.anthropic.calls.lock().unwrap();
    assert_eq!(calls[0].path, "/v1/messages");
    assert_eq!(calls[0].headers["x-api-key"], "ai.anthropic_key-secret");
    assert_eq!(calls[0].headers["anthropic-version"], "2026-10-21");
    let mut want = json!({
        "model": "model-1",
        "max_tokens": 1000,
        "system": "Help.",
        "messages": said(),
        "output_config": { "effort": "low" },
    });
    assert_eq!(calls[0].body, want, "ANTHROPIC WAS SENT SOMETHING ELSE");
    want.as_object_mut().unwrap().remove("system");
    assert_eq!(calls[1].body, want, "empty instructions are left out");
}

#[tokio::test]
async fn what_groq_is_asked_and_nothing_about_who_asks() {
    let w = world(groq::ID, "-secret").await;
    w.groq.says(200, from_groq("Hi", "stop"));
    w.ask("Help.").await.unwrap();
    w.ask("").await.unwrap();
    let calls = w.groq.calls.lock().unwrap();
    assert_eq!(calls[0].path, "/openai/v1/chat/completions");
    assert_eq!(
        calls[0].headers["authorization"],
        "Bearer ai.groq_key-secret"
    );
    let mut all = said().as_array().unwrap().clone();
    let want = |messages: &[J]| json!({ "model": "model-1", "max_completion_tokens": 1000, "messages": messages });
    assert_eq!(calls[1].body, want(&all), "empty instructions are left out");
    all.insert(0, json!({ "role": "system", "content": "Help." }));
    assert_eq!(calls[0].body, want(&all), "GROQ WAS SENT SOMETHING ELSE");
}

#[tokio::test]
async fn an_answer_is_given_whole_or_marked_as_cut_and_its_tokens_counted() {
    for (id, answered, done, cut) in PROVIDERS {
        let w = world(id, "").await;
        for (stop, complete) in [(done, true), (cut, false), ("something_new", false)] {
            w.chosen().says(200, answered("Open the \"page\".", stop));
            let want = AiAnswer {
                text: "Open the \"page\".".into(),
                complete,
            };
            assert_eq!(w.ask("Help.").await, Ok(want), "{id} {stop}");
        }
        let settled = w.ports.settled.lock().unwrap();
        assert_eq!(*settled, [USED; 3], "{id}: TOKENS WERE NOT COUNTED");
    }
}

#[tokio::test]
async fn a_text_that_is_no_answer_is_not_shown_and_its_tokens_count() {
    let none = Err(PortError::refused("ai.question_refused"));
    for (id, answered, done, cut) in PROVIDERS {
        let w = world(id, "").await;
        let mut bodies = vec![answered("", cut), answered(" \n", done)];
        match id {
            anthropic::ID => bodies.push(from_anthropic("I will expl", "refusal")),
            _ => bodies.push(from_groq("<think>They want", "length")),
        }
        for body in &bodies {
            w.chosen().says(200, body);
            assert_eq!(
                w.ask("Help.").await,
                none,
                "NOT AN ANSWER, BUT SHOWN: {body}"
            );
        }
        let settled = w.ports.settled.lock().unwrap();
        assert_eq!(
            *settled,
            vec![USED; bodies.len()],
            "{id}: A DECLINED CALL WAS NOT COUNTED"
        );
        assert!(
            w.ports.reports.lock().unwrap().is_empty(),
            "the connection works"
        );
    }
    let w = world(groq::ID, "").await;
    w.groq.says(
        200,
        from_groq("\n<think>They want 2</think>\n\nTwo.", "stop"),
    );
    let shown = w.ask("Help.").await.unwrap().text;
    assert_eq!(shown, "Two.", "A MODEL'S THINKING WAS SHOWN");
}

/// One case per answer: what the person gets, what counts, what the agency's connection says.
#[tokio::test]
async fn each_refusal() {
    const NOTHING: &[AiUse] = &[AiUse {
        tokens_in: 0,
        tokens_out: 0,
    }];
    // It may have worked on the question: all that was held counts.
    const ALL: &[AiUse] = &[];
    let (key, lost) = (Some("connection.key_refused"), Some("connection.no_answer"));
    for (id, answered, done, _) in PROVIDERS {
        let mut no_use = answered("Hi", done);
        no_use.as_object_mut().unwrap().remove("usage");
        for (status, body, person, counts, says) in [
            (400, J::Null, "ai.question_refused", NOTHING, None),
            (404, J::Null, "ai.question_refused", NOTHING, None),
            (413, J::Null, "ai.question_refused", NOTHING, None),
            (401, J::Null, "ai.unavailable", NOTHING, key),
            (402, J::Null, "ai.unavailable", NOTHING, key),
            (403, J::Null, "ai.unavailable", NOTHING, key),
            (429, J::Null, "ai.unavailable", NOTHING, None),
            (498, J::Null, "ai.unavailable", NOTHING, None),
            (529, J::Null, "ai.unavailable", NOTHING, None),
            (500, J::Null, "ai.unavailable", ALL, lost),
            (504, J::Null, "ai.unavailable", ALL, lost),
            // Not followed: the key stays with the provider.
            (307, J::Null, "ai.unavailable", ALL, lost),
            (200, J::Null, "ai.unavailable", ALL, lost),
            (200, no_use, "ai.unavailable", ALL, lost),
        ] {
            let w = world(id, "").await;
            w.chosen().says(status, &body);
            let r = w.ask("Help.").await.unwrap_err();
            assert_eq!(w.chosen().calls(), 1, "{id}: ASKED AGAIN AFTER {status}");
            assert_eq!(r.reason().code, person, "{id} {status}");
            let settled = w.ports.settled.lock().unwrap();
            assert_eq!(*settled, counts, "{id}: WRONG COUNT AFTER {status} {body}");
            let reports = w.ports.reports.lock().unwrap();
            let said: Vec<&str> = reports.iter().map(String::as_str).collect();
            assert_eq!(said, Vec::from_iter(says), "{id} {status}");
        }
    }
}

#[tokio::test]
async fn a_key_that_would_end_its_header_is_no_key() {
    for (id, ..) in PROVIDERS {
        let w = world(id, "\r\nx: y").await;
        let r = w.ask("Help.").await.unwrap_err();
        assert_eq!(r.reason().code, "ai.unavailable");
        assert_eq!(w.chosen().calls(), 0);
        assert_eq!(*w.ports.reports.lock().unwrap(), ["connection.key_refused"]);
    }
}
