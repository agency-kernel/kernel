//! The simulated SMS provider ([`crate::simulated`]).
use std::sync::LazyLock;

use kernel_api::ConfigKey;
use kernel_api::connections::ProviderDecl;

use super::Sms;
use crate::simulated::{self, Simulated};

pub const ID: &str = "sms-simulator";
pub const KEY: ConfigKey = ConfigKey("sms.simulator_key");

pub const DECLARATION: ProviderDecl = ProviderDecl {
    kind: super::KIND,
    id: ID,
    settings: &[],
    secrets: &[KEY.0],
    hosts: &[],
    templates: None,
};

/// A message as the phone got it.
#[derive(Clone, PartialEq, Eq)]
pub struct Got {
    pub to: String,
    pub text: String,
}

impl Simulated for Sms {
    const DECLARATION: ProviderDecl = DECLARATION;
    type Got = Got;
    fn key(&self) -> &str {
        &self.key
    }
    fn got(&self) -> Got {
        Got {
            to: self.to.expose().to_string(),
            text: self.text.clone(),
        }
    }
}

pub type Simulator = simulated::Simulator<Sms>;

/// The one of this process: a dispatcher is made for each round, and the lines outlive it.
pub fn shared() -> Simulator {
    static ONE: LazyLock<Simulator> = LazyLock::new(Simulator::default);
    ONE.clone()
}
