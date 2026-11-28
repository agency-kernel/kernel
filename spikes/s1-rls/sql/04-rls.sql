-- Fail-closed tenant context: the tenant id only counts if it was set in THIS transaction
-- (app.tenant_at must equal this transaction's start time). A session-level leftover on a pooled
-- connection never matches, so it returns nothing instead of another tenant's rows.
-- Both quals have no column other than tenant_id, so the time check is a one-time filter.
CREATE FUNCTION current_tenant() RETURNS uuid LANGUAGE sql STABLE AS $$
  SELECT CASE WHEN current_setting('app.tenant_at', true) = extract(epoch FROM now())::text
              THEN nullif(current_setting('app.tenant_id', true), '')::uuid END
$$;

DO $$ DECLARE t text; BEGIN
  FOREACH t IN ARRAY ARRAY['occurrences','participations'] LOOP
    EXECUTE format('ALTER TABLE %I ENABLE ROW LEVEL SECURITY', t);
    EXECUTE format('ALTER TABLE %I FORCE ROW LEVEL SECURITY', t);
    EXECUTE format('CREATE POLICY tenant_isolation ON %I USING (tenant_id = current_tenant()) WITH CHECK (tenant_id = current_tenant())', t);
    EXECUTE format('GRANT SELECT, INSERT, UPDATE, DELETE ON %I TO app', t);
  END LOOP;
END $$;
GRANT SELECT ON tenants TO app;

-- Naive variant kept only for the hazard test: trusts any value of app.tenant_id, wherever it was set.
CREATE TABLE hazard_naive (tenant_id uuid NOT NULL, note text);
ALTER TABLE hazard_naive ENABLE ROW LEVEL SECURITY;
ALTER TABLE hazard_naive FORCE ROW LEVEL SECURITY;
CREATE POLICY tenant_isolation ON hazard_naive
  USING (tenant_id = nullif(current_setting('app.tenant_id', true), '')::uuid);
GRANT SELECT ON hazard_naive TO app;
INSERT INTO hazard_naive SELECT md5('t' || no)::uuid, 'row of tenant ' || no FROM generate_series(1, 2) no;
