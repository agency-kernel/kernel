-- A programme's day of creation, so a list may start with the newest (packs/tutoring/blueprints/programme.yaml).
-- Expand only. A programme already there takes the moment its id was made (the kernel's ids are UUIDv7: the first 48 bits
-- are milliseconds); one whose id tells none (a seed's) takes the moment of this migration. All of them at one moment
-- would list the oldest first under "newest first", the id breaking the tie.
ALTER TABLE programmes ADD COLUMN IF NOT EXISTS created_at timestamptz NOT NULL DEFAULT now();
DO $$
DECLARE s text; t record;
BEGIN
  FOR s IN SELECT 'public' UNION
           SELECT DISTINCT schema_name FROM public.tenants
           WHERE schema_name IS NOT NULL AND to_regnamespace(schema_name) IS NOT NULL LOOP
    CONTINUE WHEN to_regclass(format('%I.programmes', s)) IS NULL;
    EXECUTE format('ALTER TABLE %I.programmes ADD COLUMN IF NOT EXISTS created_at timestamptz NOT NULL DEFAULT now()', s);
    FOR t IN SELECT id FROM public.tenants LOOP
      PERFORM set_config('app.tenant_id', t.id::text, true),
              set_config('app.tenant_at', extract(epoch FROM now())::text, true);
      EXECUTE format('UPDATE %1$I.programmes p SET created_at = x.made
                      FROM (SELECT id, to_timestamp((''x'' || left(replace(id::text, ''-'', ''''), 12))::bit(48)::bigint / 1000.0) AS made
                            FROM %1$I.programmes WHERE tenant_id = $1 AND substr(id::text, 15, 1) = ''7'') x
                      WHERE p.tenant_id = $1 AND p.id = x.id AND x.made >= ''2024-01-01Z'' AND x.made < p.created_at', s) USING t.id;
    END LOOP;
  END LOOP;
  PERFORM set_config('app.tenant_id', '', true), set_config('app.tenant_at', '', true);
END $$;
