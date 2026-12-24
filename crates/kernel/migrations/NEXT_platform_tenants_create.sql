-- The platform operator adds a tenant (crates/kernel/src/platform/create.rs, CREATE_SQL).
-- A platform admin adds a tenant (ADR 029 item 2): a name and an environment only. Where a tenant lives stays the
-- database owner's, so a new one is always in the shared tables.
GRANT INSERT (id, name, environment) ON tenants TO kernel_app;
