//! OpenAI's chat completions.
use adapter_ai::{Question, Reply, Service, ServiceSettings};
use kernel_api::ConfigKey;
use kernel_api::connections::ProviderDecl;
use serde_json::json;

use crate::{Api, chat};

pub const ID: &str = "openai";
pub const KEY: ConfigKey = ConfigKey("ai.openai_key");
const HOST: &str = "api.openai.com";

pub const DECLARATION: ProviderDecl = crate::declaration(ID, &[KEY.0], &[HOST]);

pub struct OpenAi(pub(crate) Api);

impl OpenAi {
    pub fn new() -> Result<Self, String> {
        Api::at(HOST).map(Self)
    }

    /// A fake OpenAI on this machine, for tests.
    pub fn on_loopback(port: u16) -> Result<Self, String> {
        Api::on_loopback(port).map(Self)
    }
}

impl Service for OpenAi {
    fn declaration(&self) -> ProviderDecl {
        DECLARATION
    }

    fn model(&self, settings: &ServiceSettings) -> String {
        crate::model(settings)
    }

    fn answer<'a>(&'a self, question: Question<'a>) -> Reply<'a> {
        // Said each time, whatever the account's own setting: the conversation is not kept there to be looked up.
        let more = Some(("store", json!(false)));
        Box::pin(chat::ask(&self.0, "/v1/chat/completions", question, more))
    }
}
