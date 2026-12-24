//! What one provider's adapter implements: its signature scheme and its message format.
use kernel_api::inbound::InboundMessage;
use kernel_api::secrets::SecretValue;

/// A request as received: nothing in it is trusted yet.
pub struct InboundRequest<'a> {
    /// Every header, in order, names in lower case. A value that is not text is left out.
    pub headers: &'a [(String, String)],
    /// The exact bytes the provider signed.
    pub body: &'a [u8],
}

impl InboundRequest<'_> {
    /// The value of a header sent exactly once: a repeated one is ambiguous (which was signed?), so it reads as absent.
    pub fn header(&self, name: &str) -> Option<&str> {
        let mut all = self.headers.iter().filter(|(n, _)| n == name);
        match (all.next(), all.next()) {
            (Some((_, v)), None) => Some(v),
            _ => None,
        }
    }
}

/// Why a request is not a genuine message. For the log only: every one of them gets the same answer.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NotGenuine {
    /// No signature, or one that is not in the provider's format.
    Unsigned,
    /// A signature that does not hold for this body and this tenant's secret.
    BadSignature,
}

/// Why a verifier refuses a request.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Refused {
    NotGenuine(NotGenuine),
    /// Genuine, but not a message this adapter can read.
    Malformed,
}

/// One provider's signature scheme and message format, in that provider's adapter crate.
pub trait InboundVerifier: Send + Sync {
    /// The provider's name in the entry route and in the tenant's list of providers.
    fn provider(&self) -> &'static str;
    /// The declared secret key (`secret: true`, tenant scope) its signatures are checked with.
    fn secret_name(&self) -> &'static str;
    /// Checks the signature over the raw bytes, in constant time, before it reads anything in the body.
    fn verify(
        &self,
        secret: &SecretValue,
        request: &InboundRequest<'_>,
    ) -> Result<InboundMessage, Refused>;
}
