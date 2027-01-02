//! The kernel: the one door to tenant data (ADR 003) and the access decision point (ADR 004).
//!
//! Modules see only `kernel_api` ports; `Kernel` implements them. For every call it routes the tenant to its
//! placement, opens a [`db::tx::TenantTx`] (tenant and stamp set transaction-locally), resolves the principal (from
//! a host directory or from the tenant's `memberships`), asks Cedar (the tenant's published policies or the pack's)
//! for a residual condition, and runs a statement from the tenant-bound builder. Lifecycle transitions, commands and
//! their causes come from the blueprints and are checked here, in the same transaction, and every write leaves a
//! trail row with actor, subject and cause. The database layer (`db`) is private to this crate and no database type
//! appears in its public API.
pub mod access;
pub mod access_explain;
mod agency_fields;
mod agency_rules;
pub mod agency_rules_check;
mod ai;
mod app_role;
pub mod assisted;
pub mod automations;
mod brand;
mod browse;
mod bulk;
mod cascade;
pub mod catalog;
mod checks;
mod clears;
mod coded;
mod command;
mod config;
pub mod config_explain;
mod config_groups;
mod config_member;
pub mod config_versions;
mod conflicts;
pub mod connections;
mod contact_codes;
mod contacts;
mod copies;
mod creators;
pub mod crm;
mod db;
mod diagnostics;
mod doers;
mod erase;
mod error;
mod files;
pub mod filter;
pub mod filter_catalogue;
pub mod filter_values;
mod folded;
mod follows;
pub mod form_rules;
pub mod guardrails;
mod history;
mod host;
mod identity;
mod inbound;
mod inbox;
mod integrity;
mod languages;
mod lease;
mod leaving;
mod lifecycle;
mod limits;
mod masks;
pub mod messaging;
mod metrics;
pub mod migrate;
mod modules;
mod org_scope;
pub mod pack_upgrade;
mod placed;
pub mod placement;
pub mod platform;
mod policies;
pub mod policy_overlay;
pub mod policy_overlay_store;
mod popups;
mod popups_tenant;
mod principal;
mod push_devices;
mod query;
mod reach;
mod readers;
mod records;
mod refs;
mod replay;
pub mod schema;
pub mod secrets;
mod self_edit;
mod session;
mod settings;
mod shorten;
pub mod sign_ins;
mod sources;
mod sources_fill;
mod sync;
mod targets;
mod tenant_fields;
pub mod tenant_fields_meta;
#[cfg(any(test, feature = "testkit"))]
pub mod testkit;
mod theme;
pub mod training;
mod tree;
mod trim;
mod turns;
pub mod ui_overlays;
mod user_prefs;
pub mod value_usage;
mod views;
mod write_checks;

use std::collections::HashMap;
use std::sync::{Arc, RwLock};

use kernel_api::TenantId;

pub use access::{AccessEngine, PrincipalInfo, Residual};
pub use automations::{Automations, JobOutcome, JobUnit, RunReport};
pub use brand::Picture;
pub use browse::{Browse, Page, record_json};
pub use bulk::CREATE as BULK_CREATE;
pub use bulk::UPDATE as BULK_UPDATE;
pub use catalog::Catalog;
pub use diagnostics::{DiagnosticsFilter, DiagnosticsPage};
pub use erase::{EraseAct, EraseStatus, OwnErase, OwnRequest};
pub use error::KernelError;
pub use history::{
    Asked as HistoryAsked, FieldChange, Histories, History, HistoryEntry, RecordEntry,
};
pub use host::{Directory, FixedClock, KernelConfig, StaticDirectory, SystemClock};
pub use identity::InvitationShown;
pub use identity::IssuedCode;
pub use identity::PersonInvite;
pub use identity::SignupStatus;
pub use inbox::{InboxItem, InboxPage};
pub use kernel_api::Clock;
pub use languages::AppLanguages;
pub use lease::Stop;
pub use messaging::{DispatchReport, Dispatcher, FailedMessage, FailedPage};
pub use metrics::{Figure, ListedMetric, Measure, Measured};
pub use migrate::MigrateReport;
pub use popups::{PopupAsk, PopupMark, PopupView, PopupsNow};
pub use popups_tenant::TenantPopupDocs;
pub use principal::Signer;
pub use replay::Once;
pub use settings::{SETTINGS_ENTITY, SettingItem, SettingSource, SettingsChange, SettingsDoc};
pub use sources::input_source;
pub use views::{SavedView, ViewChange};

// Crate-internal names other modules reach as `crate::...` (the split keeps their paths).
pub(crate) use config::{ADMIN_ROLES, ConfigSource};
pub(crate) use error::DbResult;
pub(crate) use lifecycle::cause_name;
pub(crate) use limits::Limits;
#[cfg(test)]
pub(crate) use limits::related_max;
pub use principal::MEMBERSHIPS;
pub(crate) use records::text_of;
pub(crate) use session::Session;

use crate::db::tx::TenantTx;

pub struct Kernel {
    router: placement::Router,
    catalog: Catalog,
    access: Arc<AccessEngine>,
    /// `None`: principals come from the tenant's `memberships` and policies from `access_policies`.
    directory: Option<Arc<dyn Directory>>,
    clock: Arc<dyn Clock>,
    /// The process wall clock. `clock - wall` is the tenant's test-clock shift (zero in production), added to the
    /// database clock for job due times ([`Kernel::due_now`]).
    wall: Arc<dyn Clock>,
    config: Option<ConfigSource>,
    limits: Limits,
    /// The filters being timed now (ADR 039 decision 9).
    probes: turns::Turns,
    /// The values of filters being read now (decision 7).
    value_reads: turns::Turns,
    tenant_policies: RwLock<HashMap<TenantId, (i64, Arc<AccessEngine>)>>,
    /// The deployment's secret keys (ADR 034); `None`: no tenant secret is stored or opened.
    secrets: Option<Arc<secrets::Keyring>>,
    /// The providers the deployment's adapters declare (ADR 037); empty: nothing can be connected.
    providers: Arc<Vec<connections::ProviderDecl>>,
    /// The packs the server loaded and their candidates (`with_packs`); empty: the operators see none.
    packs: Arc<platform::packs::PackSet>,
    /// The tests of those providers; one without a test cannot be tested, so never turns `on`.
    testers: Vec<Arc<dyn connections::ConnectionTester>>,
    /// The modules' command checks (ADR 047), installed once by the host (`install_checks`); none installed: a
    /// command that declares one is refused.
    checks: std::sync::OnceLock<Arc<dyn checks::DynCheck>>,
    /// The modules' write checks (`with_write_check`); a module that declares one and has none refuses the write.
    write_checks: std::sync::RwLock<Vec<Arc<dyn kernel_api::write_check::WriteCheck>>>,
}

#[cfg(test)]
mod tests;
