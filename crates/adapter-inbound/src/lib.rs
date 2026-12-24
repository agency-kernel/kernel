//! The one entry for signed messages from outside providers (k-inbound-signed). A request reaches module code only
//! after [`Entry::open`]: the provider is known and switched on for that tenant (`inbound.providers`, none by
//! default), the tenant has set its secret, the signature over the raw bytes holds for that secret, and it was signed
//! inside the tenant's time window. Everything else, a failure before the signature holds included, is one refusal
//! ([`Denied::NotGenuine`], [`Denied::Unchecked`]): the caller never learns which tenants exist or what they connected.
//! A provider is one [`InboundVerifier`] in its own adapter crate.
pub mod simulator;
mod verifier;

use kernel_api::inbound::InboundMessage;
use kernel_api::secrets::Secrets;
use kernel_api::{
    ConfigKey, DateTime, PortError, PortResult, Reason, RequestCtx, Settings, Utc, settings,
};

pub use verifier::{InboundRequest, InboundVerifier, NotGenuine, Refused};

const PROVIDERS: ConfigKey = ConfigKey("inbound.providers");
const WINDOW_SECONDS: ConfigKey = ConfigKey("inbound.window_seconds");
const BODY_MAX_BYTES: ConfigKey = ConfigKey("inbound.body_max_bytes");

/// Why nothing may act on a request.
#[derive(Debug, Clone, PartialEq)]
pub enum Denied {
    /// Not a genuine, fresh message of a connected provider. The reason is for the log only.
    NotGenuine(&'static str),
    /// The signature could not be checked: the tenant does not exist, its secret does not open, the store is down.
    /// The cause is for the log only: the caller has proved nothing, so it gets the same answer as the above.
    Unchecked(PortError),
    /// A genuine message the tenant refuses (too large, malformed), or a failure of the platform after the check.
    Failed(PortError),
}

/// The providers this deployment can hear.
pub struct Entry {
    verifiers: Vec<Box<dyn InboundVerifier>>,
}

impl Entry {
    pub fn new(verifiers: Vec<Box<dyn InboundVerifier>>) -> Self {
        Self { verifiers }
    }

    /// The message in `request`, once every check has passed. `ctx` is the system webhook principal of the tenant the
    /// route names: naming a tenant only chooses whose secret is tried.
    pub async fn open<P: Secrets + Settings>(
        &self,
        ports: &P,
        ctx: &RequestCtx,
        now: DateTime<Utc>,
        provider: &str,
        request: &InboundRequest<'_>,
    ) -> Result<InboundMessage, Denied> {
        let on = ports
            .setting(ctx, PROVIDERS)
            .await
            .map_err(Denied::Unchecked)?;
        let on = connected(on, provider);
        let verifier = self.verifiers.iter().find(|v| v.provider() == provider);
        let Some(verifier) = verifier.filter(|_| on) else {
            return Err(Denied::NotGenuine("source not connected"));
        };
        let secret = ports.secret_for(ctx, verifier.secret_name()).await;
        let Some(secret) = secret.map_err(Denied::Unchecked)? else {
            return Err(Denied::NotGenuine("no secret set"));
        };
        let message = verifier.verify(&secret, request).map_err(|r| match r {
            Refused::NotGenuine(NotGenuine::Unsigned) => Denied::NotGenuine("no signature"),
            Refused::NotGenuine(NotGenuine::BadSignature) => Denied::NotGenuine("bad signature"),
            Refused::Malformed => Denied::Failed(PortError::invalid("inbound.malformed")),
        })?;
        // From here on the caller has proved who they are, and an error may say what it is.
        let window = settings::int(ports, ctx, WINDOW_SECONDS)
            .await
            .map_err(Denied::Failed)?;
        if (now - message.signed_at).num_seconds().abs() > window {
            return Err(Denied::NotGenuine("outside the time window"));
        }
        // The tenant's own, lower limit: told only to a caller who proved who they are.
        let max = settings::int(ports, ctx, BODY_MAX_BYTES)
            .await
            .map_err(Denied::Failed)?;
        check_size(request.body.len(), max).map_err(Denied::Failed)?;
        Ok(message)
    }
}

/// The one refusal of everything that is not a genuine, fresh message for a connected provider of that tenant.
pub fn refused() -> PortError {
    PortError::refused("inbound.refused")
}

/// Refuses a body over `max` bytes.
pub fn check_size(len: usize, max: i64) -> PortResult<()> {
    if i64::try_from(len).unwrap_or(i64::MAX) > max {
        return Err(PortError::Refused(
            Reason::new("inbound.too_large").with("max", max),
        ));
    }
    Ok(())
}

fn connected(list: serde_json::Value, provider: &str) -> bool {
    list.as_array()
        .is_some_and(|a| a.iter().any(|p| p.as_str() == Some(provider)))
}
