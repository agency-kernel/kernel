//! Stable refusal codes (ADR 024): every containment returns one of these, never free text alone.

use std::fmt;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Reason {
    // Runtime containment
    FuelExhausted,
    DeadlineExceeded,
    MemoryLimit,
    ScopeDenied,
    OutputTooLarge,
    OutputInvalid,
    TooManyEvents,
    Panicked,
    Trapped,
    ReturnedError,
    // Install / load
    HostBudgetExceeded,
    ImportDenied,
    ManifestInvalid,
    ComponentInvalid,
    VersionExists,
    PublisherMismatch,
    VersionNotLoaded,
    InUse,
    // Call routing
    NotInstalled,
    Disabled,
    Killed,
    HookNotDeclared,
    TenantMismatch,
}

impl Reason {
    pub fn code(self) -> &'static str {
        use Reason::*;
        match self {
            FuelExhausted => "plugin.fuel_exhausted",
            DeadlineExceeded => "plugin.deadline_exceeded",
            MemoryLimit => "plugin.memory_limit",
            ScopeDenied => "plugin.scope_denied",
            OutputTooLarge => "plugin.output_too_large",
            OutputInvalid => "plugin.output_invalid",
            TooManyEvents => "plugin.too_many_events",
            Panicked => "plugin.panicked",
            Trapped => "plugin.trapped",
            ReturnedError => "plugin.returned_error",
            HostBudgetExceeded => "plugin.host_budget_exceeded",
            ImportDenied => "plugin.import_denied",
            ManifestInvalid => "plugin.manifest_invalid",
            ComponentInvalid => "plugin.component_invalid",
            VersionExists => "plugin.version_exists",
            PublisherMismatch => "plugin.publisher_mismatch",
            VersionNotLoaded => "plugin.version_not_loaded",
            InUse => "plugin.in_use",
            NotInstalled => "plugin.not_installed",
            Disabled => "plugin.disabled",
            Killed => "plugin.killed",
            HookNotDeclared => "plugin.hook_not_declared",
            TenantMismatch => "plugin.tenant_mismatch",
        }
    }
}

impl fmt::Display for Reason {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.code())
    }
}

/// Maximum bytes of a refusal detail. Details can carry plugin-controlled text, so they are always clipped.
pub const DETAIL_MAX: usize = 256;

/// Clip to `max` bytes on a char boundary and replace control characters, so plugin text is safe to log and show.
pub fn clip(s: &str, max: usize) -> String {
    let mut out = String::with_capacity(s.len().min(max) + 3);
    for ch in s.chars() {
        let ch = if ch.is_control() { '?' } else { ch };
        if out.len() + ch.len_utf8() > max {
            out.push_str("...");
            break;
        }
        out.push(ch);
    }
    out
}

/// A contained failure: reason code, typed-ish detail (the parameter), fuel used before it stopped.
#[derive(Clone, Debug)]
pub struct Refusal {
    pub reason: Reason,
    pub detail: String,
    pub fuel_used: u64,
}

impl Refusal {
    /// The detail is always clipped to `DETAIL_MAX` bytes and stripped of control characters.
    pub fn new(reason: Reason, detail: impl AsRef<str>) -> Self {
        Refusal { reason, detail: clip(detail.as_ref(), DETAIL_MAX), fuel_used: 0 }
    }

    pub fn with_fuel(mut self, fuel_used: u64) -> Self {
        self.fuel_used = fuel_used;
        self
    }
}

impl fmt::Display for Refusal {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{} {{{}}}", self.reason.code(), self.detail)
    }
}

impl std::error::Error for Refusal {}
