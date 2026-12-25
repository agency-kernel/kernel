-- A reason chosen from the agency's own option lists (G-PCC-OPTION-FIELDS; ADR 035): why a session or a participant
-- was absent and how a pair ended, beside the closed fields, which keep what they hold. Expand only, nullable, no
-- backfill. Each `_label` and `_code` is the kernel's copy of the chosen value's. `option_values.list_code` exists
-- already and keeps its values: only who writes it changed. Occurrences and participations are partitioned in public,
-- so this migration adds their columns to every placement itself; 9999 adds the pairs'.
ALTER TABLE engagements ADD COLUMN IF NOT EXISTS end_reason_id uuid;
ALTER TABLE engagements ADD COLUMN IF NOT EXISTS end_reason_label text;
ALTER TABLE engagements ADD COLUMN IF NOT EXISTS end_reason_code text;
DO $$ DECLARE s text; t text; BEGIN
  FOR s IN SELECT 'public' UNION SELECT DISTINCT schema_name FROM tenants
           WHERE schema_name IS NOT NULL AND to_regnamespace(schema_name) IS NOT NULL LOOP
    FOREACH t IN ARRAY ARRAY['occurrences', 'participations'] LOOP
      IF to_regclass(format('%I.%I', s, t)) IS NOT NULL THEN
        EXECUTE format('ALTER TABLE %I.%I
          ADD COLUMN IF NOT EXISTS absence_reason_id uuid,
          ADD COLUMN IF NOT EXISTS absence_reason_label text,
          ADD COLUMN IF NOT EXISTS absence_reason_code text', s, t);
      END IF;
    END LOOP;
  END LOOP;
END $$;
