-- Who booked a place on a meeting, and whether they gave it back themselves (k-meeting-booking). Expand only; the table is partitioned in public, so this migration
-- adds the column to every placement itself.
ALTER TABLE participations ADD COLUMN IF NOT EXISTS booked_by uuid,
  ADD COLUMN IF NOT EXISTS given_back boolean NOT NULL DEFAULT false;
DO $$ DECLARE s text; BEGIN
  FOR s IN SELECT DISTINCT schema_name FROM tenants
           WHERE schema_name IS NOT NULL AND to_regnamespace(schema_name) IS NOT NULL LOOP
    IF to_regclass(format('%I.participations', s)) IS NOT NULL THEN
      EXECUTE format('ALTER TABLE %I.participations ADD COLUMN IF NOT EXISTS booked_by uuid,
        ADD COLUMN IF NOT EXISTS given_back boolean NOT NULL DEFAULT false', s);
    END IF;
  END LOOP;
END $$;
