//! Kernel tests. The database tests need `KERNEL_TEST_DB` (an admin URL to a throwaway Postgres 17); each test
//! creates and drops its own database. Without it they are skipped locally and fail in CI (`KERNEL_REQUIRE_DB=1`).
mod access_shapes;
mod app_role;
mod automations;
mod catalogue;
mod cedar_property;
mod commands;
mod filters;
mod fixtures;
mod generated;
mod harness;
mod integrity;
mod isolation;
mod lint_kernel_sql;
mod messaging;
mod migrate;
mod module_e2e;
mod module_wall;
mod org_scope;
mod placement_routing;
mod pool_leak;
mod refusals;
mod residual_render;
mod row_flags;
mod skewed_plan;
mod targets;
mod variants;
