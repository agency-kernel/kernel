-- Drop-in sessions (f-permanences, packs/tutoring/blueprints/occurrence.yaml): a kind of session, and when one of its
-- animators closed it. Expand only: a new allowed value and a nullable column, empty on every row there is. A report
-- section copies its session's kind, so it takes the new value too. `occurrences` is partitioned in public, so 9999 does
-- not carry it: this migration changes every placement itself; 9999 brings the sections' CHECK in line.
ALTER TABLE occurrences ADD COLUMN IF NOT EXISTS closed_at timestamptz;
ALTER TABLE occurrences DROP CONSTRAINT IF EXISTS occurrences_kind_check;
ALTER TABLE occurrences ADD CONSTRAINT occurrences_kind_check
  CHECK (kind IN ('tutorial', 'meeting', 'field_event', 'joint', 'drop_in'));
DO $$ DECLARE s text; BEGIN
  FOR s IN SELECT DISTINCT schema_name FROM tenants
           WHERE schema_name IS NOT NULL AND to_regnamespace(schema_name) IS NOT NULL LOOP
    IF to_regclass(format('%I.occurrences', s)) IS NOT NULL THEN
      EXECUTE format('ALTER TABLE %I.occurrences ADD COLUMN IF NOT EXISTS closed_at timestamptz', s);
      EXECUTE format('ALTER TABLE %I.occurrences DROP CONSTRAINT IF EXISTS occurrences_kind_check', s);
      EXECUTE format('ALTER TABLE %I.occurrences ADD CONSTRAINT occurrences_kind_check CHECK (kind IN (''tutorial'', ''meeting'', ''field_event'', ''joint'', ''drop_in''))', s);
    END IF;
  END LOOP;
END $$;
ALTER TABLE report_sections DROP CONSTRAINT IF EXISTS report_sections_occurrence_kind_check;
ALTER TABLE report_sections ADD CONSTRAINT report_sections_occurrence_kind_check
  CHECK (occurrence_kind IN ('tutorial', 'meeting', 'field_event', 'joint', 'drop_in'));
