//! Signed messages from outside providers (k-inbound-signed): a message once its signature holds, and what module code
//! does with it. The check itself is `adapter-inbound`'s: no secret is named here (ADR 034 decision 5).
use std::future::Future;

use chrono::{DateTime, Utc};

use crate::{PortResult, Records, RequestCtx, Settings};

/// A message whose signature holds.
#[derive(Debug, Clone, PartialEq)]
pub struct InboundMessage {
    /// The provider's own id of the message: the same id is the same message, handled once.
    pub id: String,
    /// What it reports, in the platform's words (for example `participant.joined`), never the provider's.
    pub kind: String,
    /// When the provider signed it, from what the signature covers.
    pub signed_at: DateTime<Utc>,
    pub data: serde_json::Value,
}

/// Module code that acts on a genuine message. The kernel opens the transaction as the tenant's system webhook
/// principal, records the message id in it, and calls [`InboundHandler::run`] with a unit of work bound to it: the
/// writes commit together with the record of the message, or not at all, so a message is handled once. Settings are read
/// through that unit too, as in a timer job.
pub trait InboundHandler: Send + Sync {
    /// Does this handler act on messages of `kind`?
    fn handles(&self, kind: &str) -> bool;
    fn run<U: Records + Settings>(
        &self,
        unit: &U,
        ctx: &RequestCtx,
        message: &InboundMessage,
    ) -> impl Future<Output = PortResult<()>> + Send;
}

/// What became of a genuine message.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Received {
    Handled,
    /// Its id was handled before: nothing was done.
    Repeated,
    /// Nothing here acts on its kind: nothing was done, and its id was not kept.
    Ignored,
}

impl Received {
    pub fn as_str(self) -> &'static str {
        match self {
            Received::Handled => "handled",
            Received::Repeated => "repeated",
            Received::Ignored => "ignored",
        }
    }
}
