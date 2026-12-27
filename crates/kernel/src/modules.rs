//! Modules switched on per tenant (gap 4). Which modules are on is the `module_set` config value
//! `modules.enabled` (tenant value, else the pack's, else the platform's): no deploy changes it. Publishing a new
//! set resolves the dependency graph first and refuses it with a reason code. A record of an entity whose module
//! is off for the tenant is out of reach: every read and write of it is refused with `route.not_found` (404, as for a route that does not exist),
//! in the one door, so no route or module can skip the check. Its rows stay where they are.
use std::collections::{BTreeMap, BTreeSet};

use kernel_api::{ConfigKey, PortResult, Reason, RequestCtx, TenantId};
use manifest::{Manifest, Module, ModuleRefusal};

use crate::catalog::Table;
use crate::db::tx::TenantTx;
use crate::{Kernel, KernelError};

/// The modules switched on.
pub const MODULES_ENABLED: ConfigKey = ConfigKey("modules.enabled");

/// The pack's modules and which module owns each table.
#[derive(Debug, Clone, Default)]
pub(crate) struct Modules {
    pub declared: Vec<Module>,
    pub of_table: BTreeMap<String, String>,
    /// Each module command check (ADR 047) and the declared principal it reads as.
    pub check_principals: BTreeMap<String, String>,
    /// Table → the modules that check its writes (`provides.write_checks`).
    pub checked_by: BTreeMap<String, Vec<String>>,
}

impl Modules {
    pub(crate) fn from_manifest(m: &Manifest) -> Self {
        let mut of_table = BTreeMap::new();
        let mut checked_by: BTreeMap<String, Vec<String>> = BTreeMap::new();
        for md in &m.modules {
            for e in &md.provides.entities {
                if let Some(b) = m.blueprint(e) {
                    of_table.insert(b.table.clone(), md.id.clone());
                }
            }
            for e in &md.provides.write_checks {
                if let Some(b) = m.blueprint(e) {
                    checked_by
                        .entry(b.table.clone())
                        .or_default()
                        .push(md.id.clone());
                }
            }
        }
        let check_principals = m
            .modules
            .iter()
            .flat_map(|md| &md.provides.checks)
            .map(|c| (c.name.clone(), c.principal.clone()))
            .collect();
        Self {
            declared: m.modules.clone(),
            of_table,
            check_principals,
            checked_by,
        }
    }
}

/// A refusal of the resolver as a reason code with its parameters.
pub(crate) fn refusal(r: ModuleRefusal) -> Reason {
    match r {
        ModuleRefusal::Unknown { module } => Reason::new("module.unknown").with("module", module),
        ModuleRefusal::MissingDependency { module, needs } => {
            Reason::new("module.missing_dependency")
                .with("module", module)
                .with("needs", needs)
        }
        ModuleRefusal::VersionConflict {
            module,
            needs,
            range,
            found,
        } => Reason::new("module.version_conflict")
            .with("module", module)
            .with("needs", needs)
            .with("range", range)
            .with("found", found),
        ModuleRefusal::Cycle { cycle } => {
            Reason::new("module.cycle").with("cycle", cycle.join(" > "))
        }
    }
}

fn ids(v: &serde_json::Value) -> Vec<String> {
    v.as_array()
        .into_iter()
        .flatten()
        .filter_map(|x| x.as_str().map(String::from))
        .collect()
}

impl Kernel {
    /// Refuses a module set that does not resolve against the pack's modules and the kernel's capabilities.
    pub(crate) fn check_module_set(&self, value: &serde_json::Value) -> Result<(), KernelError> {
        let declared = self
            .config
            .as_ref()
            .map(|c| c.modules.declared.as_slice())
            .unwrap_or_default();
        manifest::modules::resolve(declared, &ids(value), &kernel_api::CAPABILITIES)
            .map(|_| ())
            .map_err(|r| KernelError::Invalid(refusal(r)))
    }

    /// The modules on for `tenant`, read in the caller's transaction. The stored set is resolved again on every
    /// read: a set this build does not accept (written by an older build, or a module or capability that changed)
    /// fails closed with `module.set_invalid`, naming the resolver's refusal, until it is published again.
    pub(crate) async fn enabled_in(
        &self,
        tx: &TenantTx,
        tenant: TenantId,
    ) -> Result<BTreeSet<String>, KernelError> {
        let mut v = self.base_setting(MODULES_ENABLED.0)?;
        if let Some((_, tv)) = self.tenant_value(tx, tenant, MODULES_ENABLED.0).await? {
            v = tv;
        }
        if let Err(KernelError::Invalid(r)) = self.check_module_set(&v) {
            return Err(KernelError::Refused(
                Reason::new("module.set_invalid").with("refusal", r.code),
            ));
        }
        Ok(ids(&v).into_iter().collect())
    }

    /// Is the module that provides `t` on for `tenant`? Tables no module provides (platform contracts) always are.
    pub(crate) async fn module_on(
        &self,
        tx: &TenantTx,
        tenant: TenantId,
        t: &Table,
    ) -> Result<bool, KernelError> {
        let Some(module) = self
            .config
            .as_ref()
            .and_then(|c| c.modules.of_table.get(t.name))
        else {
            return Ok(true);
        };
        Ok(self.enabled_in(tx, tenant).await?.contains(module))
    }

    /// Refuses `t` when the module that provides it is off for `tenant`.
    pub(crate) async fn module_gate(
        &self,
        tx: &TenantTx,
        tenant: TenantId,
        t: &Table,
    ) -> Result<(), KernelError> {
        if self.module_on(tx, tenant, t).await? {
            Ok(())
        } else {
            // The same answer as a route that does not exist: an off module is not there, and its name is not
            // given away.
            Err(KernelError::Refused(Reason::new("route.not_found")))
        }
    }

    /// The modules on for the caller's tenant (edges hide the routes of the others).
    pub async fn enabled_modules(&self, ctx: &RequestCtx) -> PortResult<BTreeSet<String>> {
        let tx = self.begin(ctx.tenant, false).await?;
        let r = self.enabled_in(&tx, ctx.tenant).await;
        let _ = tx.commit().await;
        Ok(r?)
    }
}
