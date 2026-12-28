-- Whose place someone holds on a meeting (k-collective-booking). Expand only, no backfill: where it is null, the booker
-- holds the place. The table is partitioned in public, so this migration adds the column to every placement itself.
ALTER TABLE participations ADD COLUMN IF NOT EXISTS place_of uuid;
DO $$ DECLARE s text; BEGIN
  FOR s IN SELECT DISTINCT schema_name FROM tenants
           WHERE schema_name IS NOT NULL AND to_regnamespace(schema_name) IS NOT NULL LOOP
    IF to_regclass(format('%I.participations', s)) IS NOT NULL THEN
      EXECUTE format('ALTER TABLE %I.participations ADD COLUMN IF NOT EXISTS place_of uuid', s);
    END IF;
  END LOOP;
END $$;
