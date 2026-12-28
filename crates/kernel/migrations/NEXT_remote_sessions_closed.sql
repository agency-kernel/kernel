-- A remote session keeps its outcome shown (k-remote-session-stage: packs/tutoring/blueprints/occurrence.yaml, `marks`).
-- Those marked closed under the earlier rule lose the mark here: nothing else derives a settled session again. `stage`
-- is generated from it. No column changes.
DO $$
DECLARE s text; t record;
BEGIN
  FOR s IN SELECT 'public' UNION
           SELECT DISTINCT schema_name FROM public.tenants
           WHERE schema_name IS NOT NULL AND to_regnamespace(schema_name) IS NOT NULL LOOP
    CONTINUE WHEN to_regclass(format('%I.occurrences', s)) IS NULL;
    FOR t IN SELECT id FROM public.tenants LOOP
      PERFORM set_config('app.tenant_id', t.id::text, true),
              set_config('app.tenant_at', extract(epoch FROM now())::text, true);
      EXECUTE format('UPDATE %I.occurrences SET phase = NULL
                      WHERE tenant_id = $1 AND delivery_mode = ''remote'' AND phase = ''closed''', s) USING t.id;
    END LOOP;
  END LOOP;
  PERFORM set_config('app.tenant_id', '', true), set_config('app.tenant_at', '', true);
END $$;
