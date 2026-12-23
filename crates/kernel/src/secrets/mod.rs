//! Tenant secrets (ADR 034): sealed in the kernel table `tenant_secrets`, write only through the settings door,
//! opened only for the adapter that sends with one.
mod seal;
mod store;

pub use kernel_api::secrets::SecretValue;
pub use seal::Keyring;
pub use store::SecretState;
