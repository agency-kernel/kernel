-- Runs last, after every kernel migration, on each deploy: brings every own-schema placement up to the public
-- tenant tables (missing tables and indexes, CHECK constraints), so a tenant moved to its own schema before a
-- migration gets what the migration added. New migrations take numbers below this one.
DO $$
DECLARE s text;
BEGIN
  FOR s IN SELECT DISTINCT schema_name FROM tenants
           WHERE schema_name IS NOT NULL AND to_regnamespace(schema_name) IS NOT NULL LOOP
    PERFORM kernel_create_tenant_schema(s);
  END LOOP;
END $$;
