-- k-exit-reason-labels: who a reference item is for (`person_kinds`), and the name of a person's exit reason read back
-- (`exit_reason_label`, a stored label the kernel writes). People who already have a reason get its name here.
ALTER TABLE ref_items ADD COLUMN IF NOT EXISTS person_kinds jsonb;
ALTER TABLE ref_items DROP CONSTRAINT IF EXISTS ref_items_person_kinds_check;
ALTER TABLE ref_items ADD CONSTRAINT ref_items_person_kinds_check CHECK (jsonb_typeof(person_kinds) = 'array' AND person_kinds <@ '["tutor", "learner", "guardian", "staff"]'::jsonb);
ALTER TABLE individuals ADD COLUMN IF NOT EXISTS exit_reason_label text;
DO $$
DECLARE s text; t record;
BEGIN
  FOR s IN SELECT 'public' UNION
           SELECT DISTINCT schema_name FROM public.tenants
           WHERE schema_name IS NOT NULL AND to_regnamespace(schema_name) IS NOT NULL LOOP
    CONTINUE WHEN to_regclass(format('%I.individuals', s)) IS NULL OR to_regclass(format('%I.ref_items', s)) IS NULL;
    EXECUTE format('ALTER TABLE %I.individuals ADD COLUMN IF NOT EXISTS exit_reason_label text', s);
    FOR t IN SELECT id FROM public.tenants LOOP
      PERFORM set_config('app.tenant_id', t.id::text, true),
              set_config('app.tenant_at', extract(epoch FROM now())::text, true);
      EXECUTE format('UPDATE %1$I.individuals i SET exit_reason_label = r.label FROM %1$I.ref_items r
                      WHERE i.tenant_id = $1 AND r.tenant_id = i.tenant_id AND r.id = i.exit_reason_id
                        AND i.exit_reason_label IS NULL', s) USING t.id;
    END LOOP;
  END LOOP;
  PERFORM set_config('app.tenant_id', '', true), set_config('app.tenant_at', '', true);
END $$;
