//! What the host provides to build a kernel (config, directory, clocks) and the kernel's constructors.
use std::collections::{BTreeMap, HashMap};
use std::sync::{Arc, RwLock};
use std::time::Duration;

use kernel_api::{ActorId, Clock, TenantId};
use manifest::{Manifest, Scope};

use crate::access::{AccessEngine, PrincipalInfo};
use crate::catalog::Catalog;
use crate::{
    ConfigSource, Kernel, KernelError, Limits, automations, db, messaging, modules, placement,
};

/// Who a principal is, for the policies. **Stub source:** a host-provided map; the real one reads role assignments
/// and relationships (tenant data) through the kernel.
///
/// A directory that builds `PrincipalInfo` itself must fill `units` (the org units of the caller's memberships per
/// role) as the kernel's membership read does: left empty, `Role::"x".units.contains(..)` is false for every role,
/// so every self view (`access.self_view`, action `view_self`) fails closed and a person reads no profile of their own.
pub trait Directory: Send + Sync {
    fn principal(&self, tenant: TenantId, actor: ActorId) -> Option<PrincipalInfo>;
}

#[derive(Default)]
pub struct StaticDirectory {
    map: RwLock<HashMap<(TenantId, ActorId), PrincipalInfo>>,
}

impl StaticDirectory {
    pub fn insert(&self, tenant: TenantId, actor: ActorId, p: PrincipalInfo) {
        if let Ok(mut m) = self.map.write() {
            m.insert((tenant, actor), p);
        }
    }
}

impl Directory for StaticDirectory {
    fn principal(&self, tenant: TenantId, actor: ActorId) -> Option<PrincipalInfo> {
        self.map.read().ok()?.get(&(tenant, actor)).cloned()
    }
}

/// Wall clock (production).
pub struct SystemClock;

impl Clock for SystemClock {
    fn now(&self, _: TenantId) -> chrono::DateTime<chrono::Utc> {
        chrono::Utc::now()
    }
}

/// One fixed instant (epoch seconds) for every tenant.
pub struct FixedClock(pub i64);

impl Clock for FixedClock {
    fn now(&self, _: TenantId) -> chrono::DateTime<chrono::Utc> {
        chrono::DateTime::from_timestamp(self.0, 0).unwrap_or_default()
    }
}

pub struct KernelConfig {
    /// Shared database (control plane and shared tenant tables), as the app role.
    pub shared_url: String,
    /// Own databases by key (`tenants.database_key`).
    pub databases: BTreeMap<String, String>,
    pub pool_size: usize,
    pub placement_ttl: Duration,
}

impl Kernel {
    pub fn new(
        cfg: KernelConfig,
        catalog: Catalog,
        access: AccessEngine,
        directory: Arc<dyn Directory>,
        clock: Arc<dyn Clock>,
    ) -> Result<Self, KernelError> {
        let mut pools = BTreeMap::new();
        pools.insert(
            placement::SHARED.to_string(),
            db::pool(&cfg.shared_url, cfg.pool_size)?,
        );
        for (k, url) in &cfg.databases {
            pools.insert(k.clone(), db::pool(url, cfg.pool_size)?);
        }
        let router = placement::Router::new(pools, cfg.placement_ttl)?;
        Ok(Self {
            router,
            catalog,
            access: Arc::new(access),
            directory: Some(directory),
            clock,
            wall: Arc::new(SystemClock),
            config: None,
            limits: Limits::declared(),
            probes: crate::turns::Turns::new(1, 2),
            // A page has several filters. With the probes, below the pool of a server (8).
            value_reads: crate::turns::Turns::new(2, 4),
            tenant_policies: RwLock::new(HashMap::new()),
            secrets: None,
            providers: Arc::new(vec![]),
            packs: Default::default(),
            testers: vec![],
            checks: std::sync::OnceLock::new(),
            write_checks: Default::default(),
        })
    }

    /// Declared config and the pack overlay of `m` (enables `Settings`).
    pub fn with_manifest(mut self, m: &Manifest) -> Self {
        self.limits = Limits::from_config(&m.registry, &m.pack_config);
        self.config = Some(ConfigSource {
            registry: m.registry.clone(),
            platform: Default::default(),
            pack: m.pack_config.clone(),
            targeted: m.targeted_config.clone(),
            targets: m.targets.clone(),
            messaging: messaging::Declarations::from_manifest(m),
            modules: modules::Modules::from_manifest(m),
            calendar: m
                .blueprints
                .iter()
                .find_map(|b| Some((b.table.clone(), b.calendar.clone()?))),
            automations: automations::Declarations::from_manifest(m),
            risks: m
                .registry_ui
                .iter()
                .flat_map(|ui| ui.keys.iter().map(|(k, u)| (k.clone(), u.risk)))
                .collect(),
            connection_kinds: m.connection_kinds.clone(),
            confirm_texts: crate::connections::setting_texts(m, "connection.confirm."),
            setting_texts: crate::connections::setting_texts(m, "connection.setting."),
            trial_texts: crate::connections::setting_texts(m, "connection.trial."),
            metrics: m
                .metrics
                .iter()
                .filter_map(|d| Some((m.blueprint(&d.entity)?.table.clone(), d.clone())))
                .collect(),
            listed: m
                .blueprints
                .iter()
                .filter(|b| b.generic_api)
                .map(|b| (b.entity.clone(), b.table.clone()))
                .collect(),
            ai_features: m.ai_features.clone(),
            theme: m.theme.clone(),
            crm: m.crm.clone(),
            training: m.training.clone(),
            addable: crate::ui_overlays::Addable::of(m, &self.catalog),
            agency_rules: crate::agency_rules::Source::of(m),
        });
        // As a limit that is no number: a pack the kernel cannot run stops the host.
        self.check_popups(m)
            .unwrap_or_else(|e| panic!("popups.yaml: {e}"));
        self
    }

    /// The providers the deployment's adapters declare (ADR 037), checked against the pack: refused when one names
    /// an undeclared kind, is declared twice, reads a secret that is not a tenant secret key, or names a secret
    /// key as a setting. Call after `with_manifest`.
    pub fn with_providers(
        mut self,
        ps: Vec<crate::connections::ProviderDecl>,
    ) -> Result<Self, KernelError> {
        let cfg = self
            .config
            .as_ref()
            .ok_or_else(|| KernelError::Config("providers need the manifest first".into()))?;
        crate::connections::check_providers(
            &cfg.connection_kinds,
            &cfg.registry,
            &cfg.confirm_texts,
            &cfg.setting_texts,
            &ps,
        )
        .map_err(|r| KernelError::Config(format!("{}: {:?}", r.code, r.params)))?;
        self.providers = Arc::new(ps);
        Ok(self)
    }

    /// The tests of the providers (ADR 037 decision 3), each given by its adapter. Call after `with_providers`:
    /// refused when one tests a provider the deployment does not declare, or is given twice.
    pub fn with_testers(
        mut self,
        testers: Vec<Arc<dyn crate::connections::ConnectionTester>>,
    ) -> Result<Self, KernelError> {
        let mut seen = std::collections::BTreeSet::new();
        for t in &testers {
            let id = t.provider();
            if !self.providers.iter().any(|p| p.id == id) || !seen.insert(id) {
                return Err(KernelError::Config(format!(
                    "the test of {id}: not declared, or given twice"
                )));
            }
        }
        self.testers = testers;
        Ok(self)
    }

    /// The modules' command checks (ADR 047): the code a blueprint command's `checks` name runs. Installed once:
    /// a later call changes nothing and answers false, so no caller can swap the checks of a running kernel.
    pub fn install_checks<C: kernel_api::CommandCheck + 'static>(&self, checks: C) -> bool {
        self.checks.set(Arc::new(checks)).is_ok()
    }

    /// Every check the pack's commands declare that no module code runs (empty: the host may start).
    pub fn unhandled_checks(&self) -> Vec<String> {
        let declared = self
            .config
            .iter()
            .flat_map(|c| c.modules.check_principals.keys());
        let handled = |n: &&String| self.checks.get().is_some_and(|c| c.handles(n));
        declared.filter(|n| !handled(n)).cloned().collect()
    }

    /// The deployment's secret keys (ADR 034): tenant secrets are stored and opened only with them.
    pub fn with_secrets(mut self, keys: crate::secrets::Keyring) -> Self {
        self.secrets = Some(Arc::new(keys));
        self
    }

    /// Test support: the process wall clock (a skewed instance's clock, for example).
    #[cfg(any(test, feature = "testkit"))]
    pub fn with_wall_clock(mut self, wall: Arc<dyn Clock>) -> Self {
        self.wall = wall;
        self
    }

    /// A platform-level value of a declared key (the host's configuration). The key must allow the platform scope
    /// and the value its type. Pack and tenant values still override it where the key allows them.
    pub fn with_platform_setting(
        mut self,
        key: &str,
        value: serde_json::Value,
    ) -> Result<Self, KernelError> {
        let d = self.decl(key)?.1.clone();
        if !d.scopes.contains(&Scope::Platform) || !d.accepts(&value) {
            return Err(KernelError::Config(format!(
                "platform value of {key}: not allowed or wrong type"
            )));
        }
        if d.ty == manifest::KeyType::FlowSet {
            self.check_flow_set(key, &value)
                .map_err(|e| KernelError::Config(format!("platform value of {key}: {e}")))?;
        }
        if let Some(c) = self.config.as_mut() {
            c.platform.insert(&d, value);
        }
        Ok(self)
    }

    pub fn catalog(&self) -> &Catalog {
        &self.catalog
    }

    pub fn clock(&self) -> Arc<dyn Clock> {
        self.clock.clone()
    }

    /// Reloads placements now (after a move, for example) instead of waiting for the TTL.
    pub async fn refresh_placements(&self) -> Result<(), KernelError> {
        self.router.refresh().await
    }

    /// Is this a test tenant (ADR 023)? Unknown tenants are an error.
    /// Read fresh from the control plane, never from the placement cache: a tenant switched to production stops
    /// being a test tenant at once.
    pub async fn is_test_tenant(&self, tenant: TenantId) -> Result<bool, KernelError> {
        self.router.refresh().await?;
        Ok(self.router.route(tenant).await?.1.test)
    }

    /// The tenant's environment (test, staging, production), read fresh from the control plane like
    /// [`Kernel::is_test_tenant`]: it decides which channel modes the tenant may reach.
    pub async fn environment(
        &self,
        tenant: TenantId,
    ) -> Result<kernel_api::messaging::Environment, KernelError> {
        self.router.refresh().await?;
        Ok(self.router.route(tenant).await?.1.environment)
    }

    /// Every tenant the control plane lists (for per-tenant background work such as dispatching).
    pub async fn tenant_ids(&self) -> Result<Vec<TenantId>, KernelError> {
        // Each round of background work starts from the platform's newest values: a flow paused there stops now.
        self.refresh_platform_values(Duration::ZERO).await?;
        self.router.refresh().await?;
        self.router.tenants()
    }
}
