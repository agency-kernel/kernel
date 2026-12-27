//! Groq's chat completions.
use adapter_ai::{Question, Reply, Service, ServiceSettings};
use kernel_api::ConfigKey;
use kernel_api::connections::ProviderDecl;

use crate::{Api, chat};

pub const ID: &str = "groq";
pub const KEY: ConfigKey = ConfigKey("ai.groq_key");
const HOST: &str = "api.groq.com";

pub const DECLARATION: ProviderDecl = crate::declaration(ID, &[KEY.0], &[HOST]);

pub struct Groq(pub(crate) Api);

impl Groq {
    pub fn new() -> Result<Self, String> {
        Api::at(HOST).map(Self)
    }

    /// A fake Groq on this machine, for tests.
    pub fn on_loopback(port: u16) -> Result<Self, String> {
        Api::on_loopback(port).map(Self)
    }
}

impl Service for Groq {
    fn declaration(&self) -> ProviderDecl {
        DECLARATION
    }

    fn model(&self, settings: &ServiceSettings) -> String {
        crate::model(settings)
    }

    fn answer<'a>(&'a self, question: Question<'a>) -> Reply<'a> {
        Box::pin(chat::ask(
            &self.0,
            "/openai/v1/chat/completions",
            question,
            None,
        ))
    }
}
