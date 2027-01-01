-- Whether staff validated the whole report of a session held in person (packs/tutoring/blueprints/occurrence.yaml, `marks`):
-- who came is settled then, which a signature alone does not do. Expand only. The sessions validated before are marked
-- here, because nothing derives a settled session again.
ALTER TABLE occurrences ADD COLUMN IF NOT EXISTS report_review text CHECK (report_review IN ('validated'));
DO $$
DECLARE s text; t record;
BEGIN
  FOR s IN SELECT 'public' UNION
           SELECT DISTINCT schema_name FROM public.tenants
           WHERE schema_name IS NOT NULL AND to_regnamespace(schema_name) IS NOT NULL LOOP
    CONTINUE WHEN to_regclass(format('%I.occurrences', s)) IS NULL;
    EXECUTE format('ALTER TABLE %I.occurrences ADD COLUMN IF NOT EXISTS report_review text
                    CHECK (report_review IN (''validated''))', s);
    CONTINUE WHEN to_regclass(format('%I.report_sections', s)) IS NULL;
    FOR t IN SELECT id FROM public.tenants LOOP
      PERFORM set_config('app.tenant_id', t.id::text, true),
              set_config('app.tenant_at', extract(epoch FROM now())::text, true);
      EXECUTE format('UPDATE %1$I.occurrences o SET report_review = ''validated''
                      WHERE o.tenant_id = $1 AND o.delivery_mode = ''in_person'' AND o.phase = ''closed''
                        AND o.report_review IS NULL
                        AND EXISTS (SELECT 1 FROM %1$I.report_sections r WHERE r.tenant_id = $1
                                    AND r.occurrence_id = o.id AND r.status = ''validated'')', s) USING t.id;
    END LOOP;
  END LOOP;
  PERFORM set_config('app.tenant_id', '', true), set_config('app.tenant_at', '', true);
END $$;
