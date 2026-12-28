-- When a session's report was asked for (packs/tutoring/blueprints/occurrence.yaml, `report_asked_at`): the reminders
-- count from it. Expand only: one nullable column, empty on sessions settled before it, whose sections keep the
-- deadline's reminder. `occurrences` is partitioned in public, so 9999 does not carry it: this migration adds it to every
-- placement itself.
ALTER TABLE occurrences ADD COLUMN IF NOT EXISTS report_asked_at timestamptz;
DO $$ DECLARE s text; BEGIN
  FOR s IN SELECT DISTINCT schema_name FROM tenants
           WHERE schema_name IS NOT NULL AND to_regnamespace(schema_name) IS NOT NULL LOOP
    IF to_regclass(format('%I.occurrences', s)) IS NOT NULL THEN
      EXECUTE format('ALTER TABLE %I.occurrences ADD COLUMN IF NOT EXISTS report_asked_at timestamptz', s);
    END IF;
  END LOOP;
END $$;
