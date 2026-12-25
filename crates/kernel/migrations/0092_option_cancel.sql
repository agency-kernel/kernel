-- Why a session was cancelled, and a pupil's answers about one, chosen from the agency's own option lists
-- (G-PCC-OPTION-FIELDS; ADR 035). Expand only, nullable, no backfill. Occurrences are partitioned in public, so this
-- migration adds their columns to every placement itself; 9999 adds the feedback's.
ALTER TABLE session_feedback ADD COLUMN IF NOT EXISTS feeling_id uuid;
ALTER TABLE session_feedback ADD COLUMN IF NOT EXISTS impact_id uuid;
ALTER TABLE session_feedback ADD COLUMN IF NOT EXISTS most_useful_ids jsonb;
ALTER TABLE session_feedback ADD COLUMN IF NOT EXISTS most_useful_other text;
DO $$ DECLARE s text; BEGIN
  FOR s IN SELECT 'public' UNION SELECT DISTINCT schema_name FROM tenants
           WHERE schema_name IS NOT NULL AND to_regnamespace(schema_name) IS NOT NULL LOOP
    IF to_regclass(format('%I.occurrences', s)) IS NOT NULL THEN
      EXECUTE format('ALTER TABLE %I.occurrences
        ADD COLUMN IF NOT EXISTS cancel_reason_id uuid,
        ADD COLUMN IF NOT EXISTS cancel_explained boolean,
        ADD COLUMN IF NOT EXISTS cancel_reason_label text,
        ADD COLUMN IF NOT EXISTS cancel_reason_code text', s);
    END IF;
  END LOOP;
END $$;
