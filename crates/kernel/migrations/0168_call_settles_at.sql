-- When a remote session whose call closed early settles (packs/tutoring/blueprints/occurrence.yaml, `call_settles_at`,
-- k-video-webhooks): set by the video server's signed "room finished" after its start, cleared when the room starts
-- again. Expand only: one nullable column, empty on every row there is. `occurrences` is partitioned in public, so 9999
-- does not carry it: this migration adds it to every placement itself.
ALTER TABLE occurrences ADD COLUMN IF NOT EXISTS call_settles_at timestamptz;
DO $$ DECLARE s text; BEGIN
  FOR s IN SELECT DISTINCT schema_name FROM tenants
           WHERE schema_name IS NOT NULL AND to_regnamespace(schema_name) IS NOT NULL LOOP
    IF to_regclass(format('%I.occurrences', s)) IS NOT NULL THEN
      EXECUTE format('ALTER TABLE %I.occurrences ADD COLUMN IF NOT EXISTS call_settles_at timestamptz', s);
    END IF;
  END LOOP;
END $$;
