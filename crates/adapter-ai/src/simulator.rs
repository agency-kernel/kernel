//! A provider that calls nothing: for demonstrations and tests. It answers a fixed text and counts tokens in a
//! simple, declared way (four bytes of question each, one per word of the answer).
use kernel_api::assistant::{AiAnswer, AiUse};
use kernel_api::connections::{Connection, ConnectionTester, Outcome, ProviderDecl, Tested, Trial};
use kernel_api::secrets::OpenedSecrets;
use kernel_api::{ConfigKey, Reason};

use crate::service::{Question, Reply, Service, ServiceSettings};

pub const ID: &str = "ai-simulator";
pub const KEY: ConfigKey = ConfigKey("ai.simulator_key");
const MODEL: &str = "simulated";
const ANSWER: &str = "This is a simulated answer. Nothing was sent.";
const BYTES_PER_TOKEN: usize = 4;

/// The key whose test fails, to show a refused one.
pub const REFUSED_KEY: &str = "refused";

pub const DECLARATION: ProviderDecl = ProviderDecl {
    kind: crate::KIND,
    id: ID,
    settings: &[],
    secrets: &[KEY.0],
    hosts: &[],
    templates: None,
};

#[derive(Debug, Default, Clone, Copy)]
pub struct Simulator;

impl Service for Simulator {
    fn declaration(&self) -> ProviderDecl {
        DECLARATION
    }

    fn model(&self, _: &ServiceSettings) -> String {
        MODEL.into()
    }

    fn answer<'a>(&'a self, q: Question<'a>) -> Reply<'a> {
        let words: Vec<&str> = ANSWER.split(' ').collect();
        let kept = usize::try_from(q.answer_max_tokens)
            .unwrap_or(0)
            .min(words.len());
        let texts = q.request.messages.iter().map(|m| m.text.len());
        let bytes = texts.sum::<usize>() + q.request.instructions.len();
        let count = |n: usize| i64::try_from(n).unwrap_or(i64::MAX);
        let used = AiUse {
            tokens_in: count(bytes.div_ceil(BYTES_PER_TOKEN)),
            tokens_out: count(kept),
        };
        let answer = AiAnswer {
            text: words[..kept].join(" "),
            complete: kept == words.len(),
        };
        Box::pin(async move { Ok((answer, used)) })
    }
}

impl ConnectionTester for Simulator {
    fn provider(&self) -> &'static str {
        ID
    }

    fn test<'a>(
        &'a self,
        _: &'a Connection,
        secrets: &'a OpenedSecrets,
        _: Option<&'a Trial>,
    ) -> Tested<'a> {
        let key = secrets.get(KEY.0).map(|k| k.expose());
        let outcome = match key {
            Some(k) if k != REFUSED_KEY => Outcome::Succeeded,
            _ => Outcome::Failed(Reason::new("connection.key_refused")),
        };
        Box::pin(async { outcome })
    }
}
