-- Kernel schema v1. Applied by the database owner; the application connects as `kernel_app`
-- (NOSUPERUSER NOBYPASSRLS), so forced RLS applies to every query it runs.

-- Control plane: where each tenant lives (ADR 003, placement). Not a tenant table.
CREATE TABLE IF NOT EXISTS tenants (
  id uuid PRIMARY KEY,
  name text NOT NULL,
  placement text NOT NULL DEFAULT 'shared' CHECK (placement IN ('shared', 'own_schema', 'own_database', 'moving')),
  schema_name text CHECK (schema_name ~ '^[a-z_][a-z0-9_]{0,62}$'),
  database_key text CHECK (database_key ~ '^[a-z_][a-z0-9_]{0,62}$'),
  -- Test tenants get the test API (controlled clock, scenarios, channel capture); production tenants refuse it.
  environment text NOT NULL DEFAULT 'production' CHECK (environment IN ('production', 'test'))
);

-- Fail-closed tenant context: the tenant id only counts if it was set in THIS transaction (app.tenant_at must
-- equal this transaction's start time). A session-level leftover on a pooled connection matches no rows.
CREATE OR REPLACE FUNCTION current_tenant() RETURNS uuid LANGUAGE sql STABLE AS $$
  SELECT CASE WHEN current_setting('app.tenant_at', true) = extract(epoch FROM now())::text
              THEN nullif(current_setting('app.tenant_id', true), '')::uuid END
$$;

-- Every tenant table: RLS enabled and forced, the fail-closed policy, grants to the app role.
CREATE OR REPLACE FUNCTION kernel_protect(tbl regclass) RETURNS void LANGUAGE plpgsql AS $$
BEGIN
  EXECUTE format('ALTER TABLE %s ENABLE ROW LEVEL SECURITY', tbl);
  EXECUTE format('ALTER TABLE %s FORCE ROW LEVEL SECURITY', tbl);
  EXECUTE format('DROP POLICY IF EXISTS tenant_isolation ON %s', tbl);
  EXECUTE format('CREATE POLICY tenant_isolation ON %s USING (tenant_id = current_tenant()) WITH CHECK (tenant_id = current_tenant())', tbl);
  EXECUTE format('GRANT SELECT, INSERT, UPDATE, DELETE ON %s TO kernel_app', tbl);
END $$;
GRANT SELECT ON tenants TO kernel_app;

-- Tenant tables, their protection and kernel_create_tenant_schema are generated from the catalog:
-- 0002_tenant_tables.sql (kernel::schema).

-- Tenant context, set by the database (ADR 003 rules 2-4, spike S1c). The first statement of every kernel
-- transaction. It
--   1. sets the tenant and the fail-closed stamp transaction-locally;
--   2. for writes, takes the tenant's advisory lock SHARED without waiting. A placement move holds it EXCLUSIVE,
--      so a write during a move is refused at once (SQLSTATE AP503) instead of landing in the old place;
--   3. reads the tenant's live placement after the lock and sets search_path to its schema only (no fallback to
--      public: a table missing from the tenant schema is an error, never another tenant's shared rows).
-- The application's placement cache only picks the database pool. Each database holds the placement rows of
-- the tenants it serves. Everything is schema-qualified: no SET clause, it would undo the search_path set here.
CREATE OR REPLACE FUNCTION tenant_ctx(t uuid, write boolean) RETURNS text
LANGUAGE plpgsql VOLATILE SECURITY INVOKER AS $$
DECLARE p record;
BEGIN
  PERFORM pg_catalog.set_config('app.tenant_id', t::text, true),
          pg_catalog.set_config('app.tenant_at', extract(epoch FROM pg_catalog.now())::text, true);
  IF write AND NOT pg_catalog.pg_try_advisory_xact_lock_shared(pg_catalog.hashtextextended(t::text, 0)) THEN
    RAISE EXCEPTION 'tenant % is being moved, retry', t USING ERRCODE = 'AP503';
  END IF;
  SELECT placement, schema_name INTO p FROM public.tenants WHERE id = t;
  IF NOT FOUND THEN
    RAISE EXCEPTION 'unknown tenant' USING ERRCODE = 'AP404';
  END IF;
  IF write AND p.placement = 'moving' THEN
    RAISE EXCEPTION 'tenant % is being moved, retry', t USING ERRCODE = 'AP503';
  END IF;
  PERFORM pg_catalog.set_config('search_path', coalesce(pg_catalog.quote_ident(p.schema_name), 'public'), true);
  RETURN p.placement;
END $$;
REVOKE ALL ON FUNCTION tenant_ctx(uuid, boolean) FROM PUBLIC;
GRANT EXECUTE ON FUNCTION tenant_ctx(uuid, boolean) TO kernel_app;
