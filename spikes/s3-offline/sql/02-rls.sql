-- Fail-closed tenant context from S1 (ADR 003): the tenant id only counts if it was set in THIS transaction.
-- Protects the API write path. It does NOT protect replication: powersync_role has BYPASSRLS.
CREATE FUNCTION current_tenant() RETURNS uuid LANGUAGE sql STABLE AS $$
  SELECT CASE WHEN current_setting('app.tenant_at', true) = extract(epoch FROM now())::text
              THEN nullif(current_setting('app.tenant_id', true), '')::uuid END
$$;

DO $$ DECLARE t text; BEGIN
  FOREACH t IN ARRAY ARRAY['sites','occurrences','participations','parties','user_roles','sync_scopes',
                           'api_idempotency','api_write_log'] LOOP
    EXECUTE format('ALTER TABLE %I ENABLE ROW LEVEL SECURITY', t);
    EXECUTE format('ALTER TABLE %I FORCE ROW LEVEL SECURITY', t);
    EXECUTE format('CREATE POLICY tenant_isolation ON %I USING (tenant_id = current_tenant()) WITH CHECK (tenant_id = current_tenant())', t);
    EXECUTE format('GRANT SELECT, INSERT, UPDATE, DELETE ON %I TO app', t);
  END LOOP;
END $$;
GRANT SELECT ON tenants TO app;
GRANT USAGE ON SEQUENCE api_write_log_seq_seq TO app;
