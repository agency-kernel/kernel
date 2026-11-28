//! Dev JWT auth. HS256 with a key generated at start-up (or by the test); the token's `tenant` claim is the
//! tenant, `sub` the actor. An identity provider (ADR 006) replaces this; the edge contract stays: a verified
//! token gives tenant and actor, never a request parameter.
use jsonwebtoken::{Algorithm, DecodingKey, EncodingKey, Header, Validation};
use kernel_api::{ActorId, PortError, Reason, RequestCtx, SYSTEM_ACTOR, TenantId, Uuid};
use rand::RngCore;
use serde::{Deserialize, Serialize};

const ISSUER: &str = "agency-platform-dev";

#[derive(Debug, Serialize, Deserialize)]
pub struct Claims {
    pub sub: Uuid,
    pub tenant: Uuid,
    pub iss: String,
    pub exp: i64,
}

pub struct DevAuth {
    enc: EncodingKey,
    dec: DecodingKey,
}

impl DevAuth {
    /// A fresh random key: tokens from earlier runs are worthless.
    pub fn generate() -> Self {
        let mut key = [0u8; 32];
        rand::thread_rng().fill_bytes(&mut key);
        Self {
            enc: EncodingKey::from_secret(&key),
            dec: DecodingKey::from_secret(&key),
        }
    }

    pub fn issue(
        &self,
        tenant: TenantId,
        actor: ActorId,
        ttl_seconds: i64,
    ) -> Result<String, PortError> {
        let c = Claims {
            sub: actor.0,
            tenant: tenant.0,
            iss: ISSUER.into(),
            exp: chrono::Utc::now().timestamp() + ttl_seconds,
        };
        jsonwebtoken::encode(&Header::new(Algorithm::HS256), &c, &self.enc)
            .map_err(|e| PortError::Internal(e.to_string()))
    }

    /// Verifies `Authorization: Bearer <jwt>` and builds the request context. `acting_for` is the subject when
    /// the user acts on someone's behalf.
    pub fn verify(
        &self,
        header: Option<&str>,
        acting_for: Option<&str>,
    ) -> Result<RequestCtx, PortError> {
        let unauthorised = |code: &str| PortError::Invalid(Reason::new(code));
        let token = header
            .and_then(|h| h.strip_prefix("Bearer "))
            .ok_or_else(|| unauthorised("auth.missing_token"))?;
        let mut v = Validation::new(Algorithm::HS256);
        v.set_issuer(&[ISSUER]);
        v.set_required_spec_claims(&["exp", "iss", "sub"]);
        let c = jsonwebtoken::decode::<Claims>(token, &self.dec, &v)
            .map_err(|_| unauthorised("auth.invalid_token"))?
            .claims;
        let actor = ActorId(c.sub);
        // The system principal is never a user.
        if actor == SYSTEM_ACTOR {
            return Err(unauthorised("auth.invalid_token"));
        }
        let subject = match acting_for {
            Some(s) => ActorId(Uuid::parse_str(s).map_err(|_| unauthorised("auth.bad_subject"))?),
            None => actor,
        };
        Ok(RequestCtx::on_behalf(TenantId(c.tenant), actor, subject))
    }
}
