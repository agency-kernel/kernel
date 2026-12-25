-- Taking someone off a session (k-session-roster-edit): a participation is active or removed, and a score row knows when
-- its pupil was taken off. Expand only: every row so far is active. Both tables are partitioned in public, so this
-- migration adds the columns to every placement itself.
ALTER TABLE participations ADD COLUMN IF NOT EXISTS status text NOT NULL DEFAULT 'active';
ALTER TABLE participations ADD COLUMN IF NOT EXISTS removed_at timestamptz;
ALTER TABLE participations DROP CONSTRAINT IF EXISTS participations_status_values;
ALTER TABLE participations ADD CONSTRAINT participations_status_values CHECK (status IN ('active', 'removed'));
ALTER TABLE report_scores ADD COLUMN IF NOT EXISTS removed_at timestamptz;
DO $$ DECLARE s text; BEGIN
  FOR s IN SELECT DISTINCT schema_name FROM tenants
           WHERE schema_name IS NOT NULL AND to_regnamespace(schema_name) IS NOT NULL LOOP
    IF to_regclass(format('%I.participations', s)) IS NOT NULL THEN
      EXECUTE format('ALTER TABLE %I.participations
        ADD COLUMN IF NOT EXISTS status text NOT NULL DEFAULT ''active'',
        ADD COLUMN IF NOT EXISTS removed_at timestamptz', s);
    END IF;
    IF to_regclass(format('%I.report_scores', s)) IS NOT NULL THEN
      EXECUTE format('ALTER TABLE %I.report_scores ADD COLUMN IF NOT EXISTS removed_at timestamptz', s);
    END IF;
  END LOOP;
END $$;
