-- Who is missing from a remote session, and when a session was cancelled for a reason of its people (k-absence-alerts:
-- packs/tutoring/blueprints/occurrence.yaml). Expand only: nullable columns, empty on sessions before it. `occurrences`
-- is partitioned in public, so this migration adds them to every placement itself.
ALTER TABLE occurrences
  ADD COLUMN IF NOT EXISTS provider_alert text CHECK (provider_alert IN ('missing')),
  ADD COLUMN IF NOT EXISTS pupil_alert text CHECK (pupil_alert IN ('missing')),
  ADD COLUMN IF NOT EXISTS cancel_counted_at timestamptz;
DO $$ DECLARE s text; BEGIN
  FOR s IN SELECT DISTINCT schema_name FROM tenants
           WHERE schema_name IS NOT NULL AND to_regnamespace(schema_name) IS NOT NULL LOOP
    IF to_regclass(format('%I.occurrences', s)) IS NOT NULL THEN
      EXECUTE format($add$ALTER TABLE %I.occurrences
  ADD COLUMN IF NOT EXISTS provider_alert text CHECK (provider_alert IN ('missing')),
  ADD COLUMN IF NOT EXISTS pupil_alert text CHECK (pupil_alert IN ('missing')),
  ADD COLUMN IF NOT EXISTS cancel_counted_at timestamptz$add$, s);
    END IF;
  END LOOP;
END $$;
