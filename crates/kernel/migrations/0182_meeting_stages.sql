-- Where in the agency's work the people a meeting is meant for are (k-collective-targets), on a session and on
-- its series. Expand only, no backfill: null is for anyone. Both tables are partitioned in public, so this migration adds the column to every placement itself.
ALTER TABLE occurrences ADD COLUMN IF NOT EXISTS target_stages jsonb CHECK (jsonb_typeof(target_stages) = 'array' AND target_stages <@ '["in_progress", "waiting_pupil", "waiting_certification", "waiting_tutor"]'::jsonb);
ALTER TABLE series ADD COLUMN IF NOT EXISTS target_stages jsonb CHECK (jsonb_typeof(target_stages) = 'array' AND target_stages <@ '["in_progress", "waiting_pupil", "waiting_certification", "waiting_tutor"]'::jsonb);
DO $$ DECLARE s text; t text; BEGIN
  FOR s IN SELECT DISTINCT schema_name FROM tenants
           WHERE schema_name IS NOT NULL AND to_regnamespace(schema_name) IS NOT NULL LOOP
    FOREACH t IN ARRAY ARRAY['occurrences', 'series'] LOOP
      IF to_regclass(format('%I.%I', s, t)) IS NOT NULL THEN
        EXECUTE format('ALTER TABLE %I.%I ADD COLUMN IF NOT EXISTS target_stages jsonb CHECK (jsonb_typeof(target_stages) = ''array'' AND target_stages <@ ''["in_progress", "waiting_pupil", "waiting_certification", "waiting_tutor"]''::jsonb)', s, t);
      END IF;
    END LOOP;
  END LOOP;
END $$;
