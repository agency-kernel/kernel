use std::collections::BTreeSet;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Mutex;

use kernel_api::messaging::{
    ChannelMode, Channels, Environment, Message, Receipt, SendFuture, TextFormat,
};
use kernel_api::{ActorId, RequestCtx, TenantId, Uuid};

use super::conformance::{check, sample};
use super::*;

/// Every adapter of every crate, each run through the conformance suite below. A new `impl Channels for` must be
/// added here (fitness test `every_adapter_runs_the_conformance_suite`).
/// `Gate` (sms) runs it in `sms/tests.rs`.
const CHECKED: [&str; 5] = [
    "CaptureChannels",
    "NoChannels",
    "ProviderStub",
    "Gate",
    "PushSimulator",
];
/// Test doubles in this file that break the contract on purpose (to show the suite fails).
const BROKEN_ON_PURPOSE: [&str; 3] = ["ForgetfulLive", "ShiftyMode", "RawHtml"];

#[tokio::test]
async fn every_adapter_conforms() {
    assert_eq!(check(&CaptureChannels::new()).await, Vec::<String>::new());
    assert_eq!(check(&NoChannels).await, Vec::<String>::new());
    assert_eq!(
        check(&ProviderStub::new(ChannelMode::Sandbox)).await,
        Vec::<String>::new()
    );
    assert_eq!(
        check(&ProviderStub::new(ChannelMode::Live)).await,
        Vec::<String>::new()
    );
    assert_eq!(
        check(&push::PushSimulator::new()).await,
        Vec::<String>::new()
    );
}

/// A token the phone gave up is refused with `push.device_gone`, for good; other tokens still go, once per key.
#[tokio::test]
async fn the_simulator_refuses_a_token_the_phone_gave_up() {
    let p = push::PushSimulator::new();
    let ctx = RequestCtx::user(TenantId(Uuid::new_v4()), ActorId(Uuid::new_v4()));
    let mut m = sample(Environment::Production, "k-1");
    m.channel = "push".into();
    m.address = Some("tok-gone".into());
    p.forget("tok-gone");
    for _ in 0..2 {
        let code = p.send(&ctx, &m).await.err().map(|e| e.reason().code);
        assert_eq!(
            code.as_deref(),
            Some(push::DEVICE_GONE),
            "PUSH: A GONE TOKEN WAS SENT"
        );
    }
    m.address = Some("tok-live".into());
    p.send(&ctx, &m).await.unwrap();
    p.send(&ctx, &m).await.unwrap();
    assert_eq!(p.sent().len(), 1);
    m.address = None;
    m.idempotency_key = "k-2".into();
    assert!(p.send(&ctx, &m).await.is_err(), "a push without a token");
}

/// A live adapter that forgets the environment and its idempotency keys.
struct ForgetfulLive(Mutex<u32>);

impl Channels for ForgetfulLive {
    fn mode(&self) -> ChannelMode {
        ChannelMode::Live
    }
    fn format(&self) -> TextFormat {
        TextFormat::Plain
    }
    fn send<'a>(&'a self, _: &'a RequestCtx, _: &'a Message) -> SendFuture<'a> {
        Box::pin(async move {
            let mut n = self.0.lock().unwrap();
            *n += 1;
            Ok(Receipt {
                provider_ref: format!("r{n}"),
            })
        })
    }
}

/// An adapter whose declared mode changes.
struct ShiftyMode(Mutex<bool>);

impl Channels for ShiftyMode {
    fn mode(&self) -> ChannelMode {
        let mut b = self.0.lock().unwrap();
        *b = !*b;
        if *b {
            ChannelMode::Capture
        } else {
            ChannelMode::Live
        }
    }
    fn format(&self) -> TextFormat {
        TextFormat::Plain
    }
    fn send<'a>(&'a self, ctx: &'a RequestCtx, m: &'a Message) -> SendFuture<'a> {
        CAPTURE.send(ctx, m)
    }
}

/// An HTML email adapter that pastes user values into its text as they are.
struct RawHtml;

impl Channels for RawHtml {
    fn mode(&self) -> ChannelMode {
        ChannelMode::Capture
    }
    fn format(&self) -> TextFormat {
        TextFormat::Html
    }
    fn render(&self, text: &str, params: &kernel_api::Json) -> String {
        text.replace("{name}", params["name"].as_str().unwrap_or_default())
    }
    fn send<'a>(&'a self, ctx: &'a RequestCtx, m: &'a Message) -> SendFuture<'a> {
        CAPTURE.send(ctx, m)
    }
}

static CAPTURE: std::sync::LazyLock<CaptureChannels> =
    std::sync::LazyLock::new(CaptureChannels::new);

/// The suite can fail: a live adapter without the environment wall or idempotency, and an unstable mode.
#[tokio::test]
async fn conformance_fails_on_broken_adapters() {
    let v = check(&ForgetfulLive(Mutex::new(0))).await;
    let has = |needle: &str| v.iter().any(|x| x.contains(needle));
    assert!(has("without idempotency key"), "{v:?}");
    assert!(has("must refuse a test tenant"), "{v:?}");
    assert!(has("must refuse a staging tenant"), "{v:?}");
    assert!(has("same idempotency key gave two receipts"), "{v:?}");
    let v = check(&RawHtml).await;
    assert!(
        v.iter().any(|x| x.contains("must escape user values")),
        "{v:?}"
    );
    assert!(v.iter().any(|x| x.contains("control characters")), "{v:?}");
    let v = check(&ShiftyMode(Mutex::new(false))).await;
    assert!(v.iter().any(|x| x.contains("mode changes")), "{v:?}");
}

#[tokio::test]
async fn capture_is_per_tenant_and_once_per_key() {
    let c = CaptureChannels::new();
    let a = RequestCtx::user(TenantId(Uuid::new_v4()), ActorId(Uuid::new_v4()));
    let b = RequestCtx::user(TenantId(Uuid::new_v4()), ActorId(Uuid::new_v4()));
    let m = sample(Environment::Test, "k1");
    c.send(&a, &m).await.unwrap();
    c.send(&a, &m).await.unwrap();
    assert_eq!(c.captured(a.tenant), vec![m.clone()]);
    assert!(c.captured(b.tenant).is_empty());
    c.send(&b, &m).await.unwrap();
    assert_eq!(c.captured(b.tenant).len(), 1, "keys are per tenant");
    assert!(NoChannels.send(&a, &m).await.is_err());
}

#[tokio::test]
async fn provider_stub_keeps_one_effect_per_key_and_injects_failures() {
    let p = ProviderStub::new(ChannelMode::Sandbox);
    let ctx = RequestCtx::user(TenantId(Uuid::new_v4()), ActorId(Uuid::new_v4()));
    let m = sample(Environment::Staging, "k1");
    p.fail_next(1);
    assert!(matches!(
        p.send(&ctx, &m).await,
        Err(kernel_api::PortError::Unavailable(_))
    ));
    p.send(&ctx, &m).await.unwrap();
    p.send(&ctx, &m).await.unwrap();
    assert_eq!(p.calls().len(), 3);
    assert_eq!(p.delivered().len(), 1);
    p.refuse_all();
    assert!(matches!(
        p.send(&ctx, &sample(Environment::Staging, "k2")).await,
        Err(kernel_api::PortError::Refused(_))
    ));
}

fn crates_dir() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .unwrap()
        .to_path_buf()
}

fn rs_files(dir: &Path, out: &mut Vec<PathBuf>) {
    let Ok(rd) = fs::read_dir(dir) else { return };
    for e in rd.flatten() {
        let p = e.path();
        if p.is_dir() {
            rs_files(&p, out);
        } else if p.extension().is_some_and(|x| x == "rs") {
            out.push(p);
        }
    }
}

/// Type names after `impl Channels for` / `impl ... Channels for` in a source text (not the `Arc` forwarding impl).
fn adapters_in(src: &str) -> BTreeSet<String> {
    let mut out = BTreeSet::new();
    for line in src.lines() {
        let l = line.trim_start();
        if !l.starts_with("impl") || l.starts_with("//") {
            continue;
        }
        if let Some(i) = l.find("Channels for ") {
            let name: String = l[i + "Channels for ".len()..]
                .chars()
                .take_while(|c| c.is_alphanumeric() || *c == '_' || *c == ':')
                .collect();
            let name = name.rsplit("::").next().unwrap_or_default().to_string();
            if !name.is_empty() && name != "Arc" {
                out.insert(name);
            }
        }
    }
    out
}

/// Fitness: an adapter cannot ship without the conformance run (ADR 023 "every adapter passes the sandbox
/// conformance test").
#[test]
fn every_adapter_runs_the_conformance_suite() {
    let mut files = vec![];
    for e in fs::read_dir(crates_dir()).unwrap().flatten() {
        rs_files(&e.path().join("src"), &mut files);
        rs_files(&e.path().join("tests"), &mut files);
    }
    let mut found = BTreeSet::new();
    for f in &files {
        found.extend(adapters_in(&fs::read_to_string(f).unwrap()));
    }
    let known: BTreeSet<String> = CHECKED
        .iter()
        .chain(BROKEN_ON_PURPOSE.iter())
        .map(|s| s.to_string())
        .collect();
    let missing: Vec<_> = found.difference(&known).collect();
    assert!(
        missing.is_empty(),
        "adapters without a conformance run: {missing:?} (add them to CHECKED and to every_adapter_conforms)"
    );
    for c in CHECKED {
        assert!(found.contains(c), "{c} is listed but no longer exists");
    }
}

/// The fitness scan can fail: an adapter in another crate's source is found.
#[test]
fn conformance_fitness_finds_new_adapters() {
    let broken = "pub struct SmsGateway;\nimpl Channels for SmsGateway {\n}\nimpl<T: Channels + ?Sized> Channels for std::sync::Arc<T> {}";
    assert_eq!(
        adapters_in(broken),
        BTreeSet::from(["SmsGateway".to_string()])
    );
}

/// A timeout after the request: the send's result is unknown, and lookup tells whether it arrived.
#[tokio::test]
async fn provider_stub_times_out_with_an_unknown_result() {
    let p = ProviderStub::new(ChannelMode::Live);
    let ctx = RequestCtx::system(TenantId(Uuid::new_v4()), kernel_api::Cause::Flow);
    p.time_out_next(&[true, false]);
    for key in ["arrived", "lost"] {
        match p.send(&ctx, &sample(Environment::Production, key)).await {
            Err(kernel_api::PortError::Unavailable(r)) => {
                assert_eq!(r.code, kernel_api::messaging::RESULT_UNKNOWN)
            }
            other => panic!("{other:?}"),
        }
    }
    assert!(p.lookup(&ctx, "arrived").await.unwrap().is_some());
    assert_eq!(p.lookup(&ctx, "lost").await.unwrap(), None);
    assert_eq!(p.calls().len(), 2);
}
