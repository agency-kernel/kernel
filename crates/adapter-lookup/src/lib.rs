//! Adapters behind the `Lookup` capability port (ADR 010, ADR 035 decision 9): suggestions for a text typed in a form.
//!
//! **Simulator** ([`SimulatedLookup`]): invented addresses and towns, in memory. It is the only one a deployment can
//! turn on: which outside service to use is the owner's decision, not taken yet. **HTTP** ([`http`]): the client a real
//! service will use, with every guard in place and an empty list of allowed hosts, so it can call nobody.
//!
//! The text typed may be personal data: nothing here logs it, and no error carries it.
mod cache;
pub mod http;
pub mod net;
mod sim;

pub use cache::Cache;
pub use sim::SimulatedLookup;
