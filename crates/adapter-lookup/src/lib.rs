//! Adapters behind the `Lookup` capability port (ADR 010, ADR 035 decision 9): suggestions for a text typed in a form.
//!
//! **Simulator** ([`SimulatedLookup`]): invented addresses and towns, in memory. It is the only one a deployment can
//! turn on: which outside service to use is the owner's decision, not taken yet.
//!
//! The text typed may be personal data: nothing here logs it, and no error carries it.
mod cache;
mod sim;

pub use cache::Cache;
pub use sim::SimulatedLookup;
