-- A session's report out of sight while nobody can say it took place (packs/tutoring/blueprints/occurrence.yaml,
-- `report_state`), and the copies its section and its scores read, with the section's own state on a score. Expand only:
-- nullable columns, empty on every row there is, and no data repair here (GT12): a score follows its section from the
-- next time either changes state, and one opened before it held its session (0078) never knows it is withheld. `occurrences` is partitioned in public,
-- so 9999 does not carry it: this migration adds its column and CHECK to every placement itself.
ALTER TABLE occurrences ADD COLUMN IF NOT EXISTS report_state text;
ALTER TABLE occurrences DROP CONSTRAINT IF EXISTS occurrences_report_state_check;
ALTER TABLE occurrences ADD CONSTRAINT occurrences_report_state_check CHECK (report_state IN ('withheld'));
DO $$ DECLARE s text; BEGIN
  FOR s IN SELECT DISTINCT schema_name FROM tenants
           WHERE schema_name IS NOT NULL AND to_regnamespace(schema_name) IS NOT NULL LOOP
    IF to_regclass(format('%I.occurrences', s)) IS NOT NULL THEN
      EXECUTE format('ALTER TABLE %I.occurrences ADD COLUMN IF NOT EXISTS report_state text', s);
      EXECUTE format('ALTER TABLE %I.occurrences DROP CONSTRAINT IF EXISTS occurrences_report_state_check', s);
      EXECUTE format('ALTER TABLE %I.occurrences ADD CONSTRAINT occurrences_report_state_check CHECK (report_state IN (''withheld''))', s);
    END IF;
  END LOOP;
END $$;
ALTER TABLE report_sections ADD COLUMN IF NOT EXISTS session_report text;
ALTER TABLE report_scores ADD COLUMN IF NOT EXISTS session_report text;
ALTER TABLE report_scores ADD COLUMN IF NOT EXISTS section_status text;
