-- Runs last, after every kernel migration, on each deploy: brings every own-schema placement up to the public
-- tenant tables, so a tenant moved to its own schema before a migration gets what the migration added. First the
-- columns a migration added to a public table the placement already has; then kernel_create_tenant_schema (missing
-- tables and indexes, CHECK constraints as in public), whose indexes and CHECKs may use those columns. Any other
-- change to an existing table (a type, a default, a policy, a grant) the migration applies to every placement itself
-- (docs/deploy.md "Schema changes"; the probe placement of kernel tests::migration_schema fails otherwise). New
-- migrations take numbers below this one. Calls are schema-qualified: the owner's search_path ("$user" first) must
-- never pick a function or table of another schema.
DO $$
DECLARE s text; c record;
BEGIN
  FOR s IN SELECT DISTINCT schema_name FROM public.tenants
           WHERE schema_name IS NOT NULL AND to_regnamespace(schema_name) IS NOT NULL LOOP
    -- Expand only: a new column is nullable or has a default, so adding it to a placement with rows works.
    FOR c IN SELECT t.relname AS tbl, a.attname AS col, format_type(a.atttypid, a.atttypmod) AS typ,
                    pg_get_expr(d.adbin, d.adrelid) AS dflt, a.attnotnull AS notnull
             FROM pg_class t
             JOIN pg_attribute a ON a.attrelid = t.oid AND a.attnum > 0 AND NOT a.attisdropped
             LEFT JOIN pg_attrdef d ON d.adrelid = t.oid AND d.adnum = a.attnum
             WHERE t.relnamespace = 'public'::regnamespace AND t.relkind = 'r'
               AND to_regclass(format('%I.%I', s, t.relname)) IS NOT NULL
               AND NOT EXISTS (SELECT 1 FROM pg_attribute b
                               WHERE b.attrelid = to_regclass(format('%I.%I', s, t.relname))
                                 AND b.attname = a.attname AND NOT b.attisdropped)
             ORDER BY t.relname, a.attnum LOOP
      EXECUTE format('ALTER TABLE %I.%I ADD COLUMN %I %s%s%s', s, c.tbl, c.col, c.typ,
                     coalesce(' DEFAULT ' || c.dflt, ''), CASE WHEN c.notnull THEN ' NOT NULL' ELSE '' END);
    END LOOP;
    PERFORM public.kernel_create_tenant_schema(s);
  END LOOP;
END $$;
