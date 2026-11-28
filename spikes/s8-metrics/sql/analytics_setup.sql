-- Analytics side (ADR 025 §4, §5), run once per database by its owner. On a read replica the same objects arrive
-- by replication; nothing here writes tenant data.
--
-- analytics_owner: owns the views, SELECT only on tenant tables, cannot log in, NO BYPASSRLS. Row security on
-- every tenant table keeps it to the tenant the *BI session* is mapped to (analytics_protect), so the view's own
-- tenant filter is the first wall and the tables' policies the second.
-- BI login roles: USAGE on `analytics` and SELECT on its views only. They never see the tenant schemas,
-- `analytics_private` or the mapping. Each is mapped to one tenant (and optionally org units) in
-- analytics.bi_access; an unmapped role matches no tenant (fail closed).
DO $$ BEGIN
  CREATE ROLE analytics_owner NOLOGIN NOSUPERUSER NOBYPASSRLS;
EXCEPTION WHEN duplicate_object OR unique_violation THEN NULL; END $$;

CREATE SCHEMA IF NOT EXISTS analytics_private AUTHORIZATION analytics_owner;
CREATE SCHEMA IF NOT EXISTS analytics AUTHORIZATION analytics_owner;
REVOKE ALL ON SCHEMA analytics_private FROM PUBLIC;
REVOKE ALL ON SCHEMA analytics FROM PUBLIC;
REVOKE ALL ON SCHEMA public FROM PUBLIC;
GRANT USAGE ON SCHEMA public TO kernel_app;
-- The placement map (not a tenant table): which schema each tenant lives in.
GRANT USAGE ON SCHEMA public TO analytics_owner;
GRANT SELECT ON public.tenants TO analytics_owner;

CREATE TABLE IF NOT EXISTS analytics.bi_access (
  role_name name PRIMARY KEY,
  tenant_id uuid NOT NULL,
  -- NULL: the whole tenant. Otherwise the org units whose closure the role may see.
  org_units uuid[]
);
ALTER TABLE analytics.bi_access OWNER TO analytics_owner;

-- Second wall, per placement schema, run by the table owner: on every kernel-protected table (the ones with the
-- tenant_isolation policy), SELECT for the owner plus two policies for it. `bi_read` (permissive) admits the
-- BI session's mapped tenant; `bi_wall` (restrictive) requires it, so a session that forges the kernel's
-- tenant settings (tenant_isolation is permissive for every role) still reads only its mapped tenant.
CREATE OR REPLACE FUNCTION analytics_protect(s text) RETURNS void LANGUAGE plpgsql AS $$
DECLARE
  r record;
  mapped constant text := '(SELECT a.tenant_id FROM analytics.bi_access a WHERE a.role_name = session_user)';
BEGIN
  IF s !~ '^[a-z_][a-z0-9_]{0,62}$' THEN RAISE EXCEPTION 'bad schema name %', s; END IF;
  EXECUTE format('GRANT USAGE ON SCHEMA %I TO analytics_owner', s);
  FOR r IN SELECT p.tablename FROM pg_policies p WHERE p.schemaname = s AND p.policyname = 'tenant_isolation' LOOP
    EXECUTE format('GRANT SELECT ON %I.%I TO analytics_owner', s, r.tablename);
    EXECUTE format('DROP POLICY IF EXISTS bi_read ON %I.%I', s, r.tablename);
    EXECUTE format('DROP POLICY IF EXISTS bi_wall ON %I.%I', s, r.tablename);
    EXECUTE format('CREATE POLICY bi_read ON %I.%I FOR SELECT TO analytics_owner USING (tenant_id = %s)', s, r.tablename, mapped);
    EXECUTE format('CREATE POLICY bi_wall ON %I.%I AS RESTRICTIVE FOR SELECT TO analytics_owner USING (tenant_id = %s)', s, r.tablename, mapped);
  END LOOP;
END $$;
REVOKE ALL ON FUNCTION analytics_protect(text) FROM PUBLIC;
