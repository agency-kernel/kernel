//! Architecture guardrails that run as tests in CI (ADR 003 and 014). The lint is public so tools and other test
//! suites can run it on any SQL they see.
pub mod lint;

/// Every fixed SQL text the kernel sends (everything else comes from the builder), for the lint test.
pub fn kernel_static_sql() -> Vec<&'static str> {
    let mut v = vec![
        crate::db::tx::SET_CONTEXT,
        crate::db::tx::SET_CONTEXT_OPERATOR,
        crate::placement::LOAD_PLACEMENTS,
        crate::app_role::APP_ROLE_PROPERTIES,
    ];
    v.extend(crate::assisted::static_sql());
    v.extend(crate::erase::static_sql());
    v.extend(crate::messaging::static_sql());
    v.extend(crate::connections::static_sql());
    v.extend(crate::automations::static_sql());
    v.extend(crate::org_scope::static_sql());
    v.extend(crate::config_groups::static_sql());
    v.extend(crate::reach::static_sql());
    v.extend(crate::identity::static_sql());
    v.extend(crate::push_devices::static_sql());
    v.extend(crate::platform::static_sql());
    v.extend(crate::popups_tenant::static_sql());
    v.extend(crate::refs::static_sql());
    v.extend(crate::diagnostics::static_sql());
    v.extend(crate::history::static_sql());
    v.extend(crate::sign_ins::static_sql());
    v.extend(crate::tree::static_sql());
    v.extend(crate::ai::static_sql());
    v.extend(crate::crm::static_sql());
    v.extend(crate::training::static_sql());
    v.extend(crate::copies::static_sql());
    v.extend(crate::policies::static_sql());
    v
}
