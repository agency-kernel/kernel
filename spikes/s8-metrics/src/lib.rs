//! Spike S8: a metrics catalogue. Each KPI is declared once (`catalogue/metrics/*.yaml`); one compiler emits the
//! app's tile query and the analytics views; an independent oracle and the parity tests keep them equal.
pub mod catalogue;
pub mod db;
pub mod fingerprint;
pub mod ir;
pub mod model;
pub mod oracle;
pub mod seed;
pub mod sql;
