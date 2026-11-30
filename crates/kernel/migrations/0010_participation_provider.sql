-- The session's provider on each participation (packs/tutoring/blueprints/participation.yaml, demo lane A1, a1-4 and
-- G18): the access attribute by which a provider reads and records the attendance of the sessions they deliver.
-- Expand only: a nullable column (a row with none gives its provider no access). Schema only (GT12): rows written
-- before keep none until a repair command fills them. The public table is partitioned, so 9999 (plain tables only)
-- does not reach the placements' copies: this migration adds the column there itself.
ALTER TABLE participations ADD COLUMN IF NOT EXISTS provider_id uuid;
DO $$ DECLARE s text; BEGIN
  FOR s IN SELECT DISTINCT schema_name FROM tenants
           WHERE schema_name IS NOT NULL AND to_regnamespace(schema_name) IS NOT NULL LOOP
    IF to_regclass(format('%I.participations', s)) IS NOT NULL THEN
      EXECUTE format('ALTER TABLE %I.participations ADD COLUMN IF NOT EXISTS provider_id uuid', s);
    END IF;
  END LOOP;
END $$;

