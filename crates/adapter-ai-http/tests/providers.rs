//! Each provider behind the gate, each against a fake of its own on this machine: who is asked, what is asked,
//! and what each answer becomes. Nothing here reaches a provider.
use std::collections::BTreeMap;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use adapter_ai::{Gate, Service};
use adapter_ai_http::{Anthropic, Gemini, Groq, MODEL, OpenAi, anthropic, gemini, groq, openai};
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
use tokio::time::timeout;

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
    model: Mutex<&'static str>,
    held: Mutex<Vec<AiCall>>,
    settled: Mutex<Vec<AiUse>>,
    reports: Mutex<Vec<String>>,
}

impl Connections for Ports {
    async fn connection(&self, _: &RequestCtx, kind: &str) -> PortResult<Option<Connection>> {
        let model = SettingValue::Text(self.model.lock().unwrap().to_string());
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
    /// One for each provider, by its id.
    fakes: BTreeMap<&'static str, Fake>,
}

/// Every provider on offer; the agency chose `provider`.
async fn world(provider: &'static str, key: &'static str) -> W {
    let mut fakes = BTreeMap::new();
    let mut services: Vec<Box<dyn Service>> = vec![];
    for (id, ..) in PROVIDERS {
        let (f, port) = Fake::start().await;
        services.push(match id {
            anthropic::ID => Box::new(Anthropic::on_loopback(port).unwrap()),
            groq::ID => Box::new(Groq::on_loopback(port).unwrap()),
            openai::ID => Box::new(OpenAi::on_loopback(port).unwrap()),
            _ => Box::new(Gemini::on_loopback(port).unwrap()),
        });
        fakes.insert(id, f);
    }
    let ports = Arc::new(Ports {
        provider,
        key,
        model: Mutex::new("model-1"),
        held: Default::default(),
        settled: Default::default(),
        reports: Default::default(),
    });
    W {
        gate: Gate::new(ports.clone(), services),
        ports,
        fakes,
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
        &self.fakes[self.ports.provider]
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

fn from_gemini(text: &str, stop: &str) -> J {
    let thought = json!({ "text": "They want", "thought": true });
    json!({
        "candidates": [{ "content": { "role": "model", "parts": [thought, { "text": text }] },
                         "finishReason": stop }],
        "usageMetadata": { "promptTokenCount": 23, "candidatesTokenCount": 4,
                           "thoughtsTokenCount": 5, "totalTokenCount": 32 },
    })
}

/// Groq and OpenAI.
fn from_chat(text: &str, stop: &str) -> J {
    json!({
        "choices": [{ "message": { "role": "assistant", "content": text }, "finish_reason": stop }],
        "usage": { "prompt_tokens": 23, "completion_tokens": 9, "total_tokens": 32 },
    })
}

type Answered = fn(&str, &str) -> J;
/// Each provider, how it answers, and how it says "done" and "cut".
const PROVIDERS: [(&str, Answered, &str, &str); 4] = [
    (anthropic::ID, from_anthropic, "end_turn", "max_tokens"),
    (groq::ID, from_chat, "stop", "length"),
    (openai::ID, from_chat, "stop", "length"),
    (gemini::ID, from_gemini, "STOP", "MAX_TOKENS"),
];
const USED: AiUse = AiUse {
    tokens_in: 23,
    tokens_out: 9,
};

#[tokio::test]
async fn the_key_and_the_question_go_to_the_chosen_provider_only() {
    for (id, ..) in PROVIDERS {
        let w = world(id, "-secret").await;
        for (other, answered, done, _) in PROVIDERS {
            w.fakes[other].says(200, answered("Hi", done));
        }
        w.ask("Help.").await.unwrap();
        for (other, f) in &w.fakes {
            let want = usize::from(*other == id);
            assert_eq!(
                f.calls(),
                want,
                "A QUESTION FOR {id} WENT TO ANOTHER COMPANY"
            );
        }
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
    w.chosen().says(200, from_anthropic("Hi", "end_turn"));
    w.ask("Help.").await.unwrap();
    w.ask("").await.unwrap();
    let calls = w.chosen().calls.lock().unwrap();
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
    w.chosen().says(200, from_chat("Hi", "stop"));
    w.ask("Help.").await.unwrap();
    w.ask("").await.unwrap();
    let calls = w.chosen().calls.lock().unwrap();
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
async fn what_openai_is_asked_and_that_it_keeps_nothing() {
    let w = world(openai::ID, "-secret").await;
    w.chosen().says(200, from_chat("Hi", "stop"));
    w.ask("").await.unwrap();
    let calls = w.chosen().calls.lock().unwrap();
    assert_eq!(calls[0].path, "/v1/chat/completions");
    let key = &calls[0].headers["authorization"];
    assert_eq!(key, "Bearer ai.openai_key-secret");
    let want = json!({
        "model": "model-1",
        "max_completion_tokens": 1000,
        "messages": said(),
        "store": false,
    });
    assert_eq!(calls[0].body, want, "OPENAI WAS SENT SOMETHING ELSE");
}

#[tokio::test]
async fn what_gemini_is_asked_and_only_of_a_plain_model_name() {
    let w = world(gemini::ID, "-secret").await;
    w.chosen().says(200, from_gemini("Hi", "STOP"));
    w.ask("Help.").await.unwrap();
    w.ask("").await.unwrap();
    {
        let calls = w.chosen().calls.lock().unwrap();
        assert_eq!(calls[0].path, "/v1beta/models/model-1:generateContent");
        assert_eq!(calls[0].headers["x-goog-api-key"], "ai.gemini_key-secret");
        let mut want = json!({
            "systemInstruction": { "parts": [{ "text": "Help." }] },
            "contents": [
                { "role": "user", "parts": [{ "text": "Hello" }] },
                { "role": "model", "parts": [{ "text": "Yes?" }] },
                { "role": "user", "parts": [{ "text": "How \"do\" I\nmove it?" }] },
            ],
            "generationConfig": { "maxOutputTokens": 1000 },
        });
        assert_eq!(calls[0].body, want, "GEMINI WAS SENT SOMETHING ELSE");
        want.as_object_mut().unwrap().remove("systemInstruction");
        assert_eq!(calls[1].body, want, "empty instructions are left out");
    }
    for model in ["", "..", "../files", "a/b", "a%2fb", "m:other?x=", "m n"] {
        *w.ports.model.lock().unwrap() = model;
        let r = w.ask("Help.").await;
        assert_eq!(
            w.chosen().calls(),
            2,
            "A MODEL NAME CHANGED THE ADDRESS: {model:?}"
        );
        assert_eq!(r.unwrap_err().reason().code, "ai.question_refused");
    }
    *w.ports.model.lock().unwrap() = "gemini-1.5_x";
    w.ask("Help.").await.unwrap();
}

#[tokio::test]
async fn an_answer_is_given_whole_or_marked_as_cut_and_its_tokens_counted() {
    for (id, answered, done, cut) in PROVIDERS {
        let w = world(id, "").await;
        let mut ends = vec![(done, true), (cut, false)];
        // Gemini names each kind of refusal, so an end nobody knows is one there.
        if id != gemini::ID {
            ends.push(("something_new", false));
        }
        let asked = ends.len();
        for (stop, complete) in ends {
            w.chosen().says(200, answered("Open the \"page\".", stop));
            let want = AiAnswer {
                text: "Open the \"page\".".into(),
                complete,
            };
            assert_eq!(w.ask("Help.").await, Ok(want), "{id} {stop}");
        }
        let settled = w.ports.settled.lock().unwrap();
        assert_eq!(*settled, vec![USED; asked], "{id}: TOKENS WERE NOT COUNTED");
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
            // The question itself was declined: there is no candidate, and nothing was written.
            gemini::ID => {
                bodies.push(from_gemini("I will expl", "SAFETY"));
                let used = json!({ "promptTokenCount": 23, "thoughtsTokenCount": 9 });
                let blocked = json!({ "blockReason": "SAFETY" });
                bodies.push(json!({ "promptFeedback": blocked, "usageMetadata": used }));
            }
            _ => {
                bodies.push(from_chat("<think>They want", "length"));
                bodies.push(from_chat("I will expl", "content_filter"));
            }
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
    for text in [
        "\n<think>They want 2</think>\n\nTwo.",
        "<think>They</think>\n<think>want 2</think>Two.",
        // Some models do not open it.
        "They want 2</think>Two.",
        "Sure.<think>They want 2</think>Two.",
        "Two.<think>They want",
    ] {
        w.chosen().says(200, from_chat(text, "stop"));
        let shown = w.ask("Help.").await.unwrap().text;
        assert_eq!(shown, "Two.", "A MODEL'S THINKING WAS SHOWN: {text}");
    }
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
        let fields = no_use.as_object_mut().unwrap();
        fields.retain(|name, _| !name.starts_with("usage"));
        let too_long = answered(&"x".repeat(5_000_000), done);
        let reason = json!([{ "reason": null }, { "reason": "API_KEY_INVALID" }]);
        let other = json!({ "error": { "details": [{ "reason": "SOMETHING" }] } });
        let no_money = json!({ "error": { "code": "insufficient_quota" } });
        let too_fast = json!({ "error": { "code": "rate_limit_exceeded" } });
        let no_key = json!({ "error": { "code": 400, "message": "...", "details": reason } });
        for (status, body, person, counts, says) in [
            (400, J::Null, "ai.question_refused", NOTHING, None),
            (400, no_key, "ai.unavailable", NOTHING, key),
            (400, other, "ai.question_refused", NOTHING, None),
            (429, no_money, "ai.unavailable", NOTHING, key),
            (429, too_fast, "ai.unavailable", NOTHING, None),
            (404, J::Null, "ai.question_refused", NOTHING, None),
            (413, J::Null, "ai.question_refused", NOTHING, None),
            (401, J::Null, "ai.unavailable", NOTHING, key),
            (402, J::Null, "ai.unavailable", NOTHING, key),
            (403, J::Null, "ai.unavailable", NOTHING, key),
            (408, J::Null, "ai.unavailable", ALL, lost),
            (425, J::Null, "ai.unavailable", NOTHING, None),
            (429, J::Null, "ai.unavailable", NOTHING, None),
            (498, J::Null, "ai.unavailable", NOTHING, None),
            (529, J::Null, "ai.unavailable", NOTHING, None),
            (500, J::Null, "ai.unavailable", ALL, lost),
            (504, J::Null, "ai.unavailable", ALL, lost),
            // Not followed: the key stays with the provider.
            (307, J::Null, "ai.unavailable", ALL, lost),
            (200, J::Null, "ai.unavailable", ALL, lost),
            (200, no_use, "ai.unavailable", ALL, lost),
            // Longer than anyone reads.
            (200, too_long, "ai.unavailable", ALL, lost),
        ] {
            let w = world(id, "").await;
            w.chosen().says(status, &body);
            let r = w.ask("Help.").await.unwrap_err();
            assert_eq!(w.chosen().calls(), 1, "{id}: ASKED AGAIN AFTER {status}");
            assert_eq!(
                r.reason().code,
                person,
                "{id}: WRONG MEANING OF {status} {body}"
            );
            let settled = w.ports.settled.lock().unwrap();
            assert_eq!(*settled, counts, "{id}: WRONG COUNT AFTER {status} {body}");
            let reports = w.ports.reports.lock().unwrap();
            let said: Vec<&str> = reports.iter().map(String::as_str).collect();
            assert_eq!(
                said,
                Vec::from_iter(says),
                "{id}: THE CONNECTION SAYS SOMETHING ELSE AFTER {status}"
            );
        }
    }
}

/// The question got there, and the connection was cut: the work may have been done, so all that was held counts.
#[tokio::test]
async fn a_question_cut_on_its_way_counts_in_full() {
    use tokio::io::AsyncReadExt;
    let l = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = l.local_addr().unwrap().port();
    let reader = tokio::spawn(async move {
        let (mut c, _) = l.accept().await.unwrap();
        let mut got = vec![];
        while !String::from_utf8_lossy(&got).contains("move it?") {
            assert_ne!(c.read_buf(&mut got).await.unwrap(), 0);
        }
    });
    let mut w = world(groq::ID, "").await;
    let there = Box::new(Groq::on_loopback(port).unwrap());
    w.gate = Gate::new(w.ports.clone(), vec![there]);
    let r = w.ask("Help.").await.unwrap_err();
    reader.await.unwrap();
    assert_eq!(r.reason().code, "ai.unavailable");
    assert!(
        w.ports.settled.lock().unwrap().is_empty(),
        "WORK THAT MAY HAVE BEEN DONE WAS NOT COUNTED"
    );
    assert_eq!(*w.ports.reports.lock().unwrap(), ["connection.no_answer"]);
}

/// Gemini leaves a count of nothing out. A text whose tokens it does not say is a lost answer.
#[tokio::test]
async fn an_answer_that_says_not_what_it_used_is_lost() {
    let w = world(gemini::ID, "").await;
    for usage in [
        json!({}),
        json!({ "totalTokenCount": 32 }),
        json!({ "promptTokenCount": 23 }),
        json!({ "candidatesTokenCount": 9 }),
    ] {
        let mut body = from_gemini("Hi", "STOP");
        body["usageMetadata"] = usage.clone();
        w.chosen().says(200, body);
        assert!(w.ask("Help.").await.is_err(), "TOKENS MADE UP FROM {usage}");
        assert!(w.ports.settled.lock().unwrap().is_empty(), "{usage}");
    }
    // Cut before its first word: nothing to show, and what it says it used counts.
    let used = json!({ "promptTokenCount": 23, "thoughtsTokenCount": 9 });
    let cut = json!({ "candidates": [{ "finishReason": "MAX_TOKENS" }], "usageMetadata": used });
    w.chosen().says(200, cut);
    let r = w.ask("Help.").await.unwrap_err();
    assert_eq!(r.reason().code, "ai.question_refused");
    assert_eq!(*w.ports.settled.lock().unwrap(), [USED]);
}

/// A provider that is not there did no work: the agency's tokens come back, and the person is told in seconds.
#[tokio::test]
async fn a_question_that_never_left_costs_nothing() {
    let socket = tokio::net::TcpSocket::new_v4().unwrap();
    socket.bind("127.0.0.1:0".parse().unwrap()).unwrap();
    let hung = socket.listen(1).unwrap();
    let at = hung.local_addr().unwrap();
    // Its queue is full: the next one gets no answer at all.
    let short = Duration::from_millis(200);
    let mut queue = vec![];
    while let Ok(c) = timeout(short, tokio::net::TcpStream::connect(at)).await {
        queue.push(c.unwrap());
    }
    // Held, never listening: a freed port can be given to the next fake server, which then answers.
    let closed = tokio::net::TcpSocket::new_v4().unwrap();
    closed.bind("127.0.0.1:0".parse().unwrap()).unwrap();
    let nobody = closed.local_addr().unwrap().port();
    for port in [nobody, at.port()] {
        let mut w = world(groq::ID, "").await;
        let there = Box::new(Groq::on_loopback(port).unwrap());
        w.gate = Gate::new(w.ports.clone(), vec![there]);
        let r = timeout(Duration::from_secs(15), w.ask("Help.")).await;
        let r = r.expect("A PERSON WAITS FOR A PROVIDER THAT IS NOT THERE");
        assert_eq!(r.unwrap_err().reason().code, "ai.unavailable");
        assert_eq!(
            *w.ports.settled.lock().unwrap(),
            [AiUse::default()],
            "A QUESTION THAT NEVER LEFT WAS COUNTED"
        );
        assert_eq!(*w.ports.reports.lock().unwrap(), ["connection.no_answer"]);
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
