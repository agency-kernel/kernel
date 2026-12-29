//! The simulated email provider ([`crate::simulated`]).
use std::sync::LazyLock;

use kernel_api::ConfigKey;
use kernel_api::connections::ProviderDecl;

use super::{Email, Logo, SENDER};
use crate::simulated::{self, Simulated};

pub const ID: &str = "email-simulator";
pub const KEY: ConfigKey = ConfigKey("email.simulator_key");

pub const DECLARATION: ProviderDecl = ProviderDecl {
    kind: super::KIND,
    id: ID,
    settings: &SENDER,
    secrets: &[KEY.0],
    hosts: &[],
    templates: None,
};

/// A message as the mailbox got it.
#[derive(Clone, PartialEq, Eq)]
pub struct Got {
    /// Name, then address.
    pub from: (String, String),
    pub to: String,
    pub reply_to: Option<String>,
    pub subject: String,
    pub text: String,
    pub html: String,
    pub template: Option<String>,
    pub logo: Option<Logo>,
}

impl Simulated for Email {
    const DECLARATION: ProviderDecl = DECLARATION;
    type Got = Got;
    fn key(&self) -> &str {
        &self.key
    }
    fn got(&self) -> Got {
        Got {
            from: (self.from_name.clone(), self.from.expose().to_string()),
            to: self.to.expose().to_string(),
            reply_to: self.reply_to.as_ref().map(|a| a.expose().to_string()),
            subject: self.subject.clone(),
            text: self.text.clone(),
            html: self.html.clone(),
            template: self.template.clone(),
            logo: self.logo.clone(),
        }
    }
}

pub type Simulator = simulated::Simulator<Email>;

/// The one of this process: a dispatcher is made for each round, and the lines outlive it.
pub fn shared() -> Simulator {
    static ONE: LazyLock<Simulator> = LazyLock::new(Simulator::default);
    ONE.clone()
}
