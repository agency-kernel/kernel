-- Collective meetings (k-collective-plan). A meeting or an event may be planned with no pupil named, and so may a series of
-- meetings, which says what its sessions are; record rules still require a pupil on any other. Expand only, no backfill:
-- every existing row has a pupil, and every series so far is of tutorials.
ALTER TABLE occurrences ALTER COLUMN beneficiary_id DROP NOT NULL;
ALTER TABLE series ALTER COLUMN beneficiary_id DROP NOT NULL;
ALTER TABLE series
  ADD COLUMN IF NOT EXISTS kind text NOT NULL DEFAULT 'tutorial' CHECK (kind IN ('tutorial', 'meeting')),
  ADD COLUMN IF NOT EXISTS meeting_type text CHECK (meeting_type IN ('information', 'welcome', 'collective')),
  ADD COLUMN IF NOT EXISTS audience text CHECK (audience IN ('tutors', 'guardians')),
  ADD COLUMN IF NOT EXISTS max_participants int8 CHECK (max_participants BETWEEN 1 AND 100),
  ADD COLUMN IF NOT EXISTS theme_id uuid;
DO $$ DECLARE s text; BEGIN
  FOR s IN SELECT DISTINCT schema_name FROM tenants
           WHERE schema_name IS NOT NULL AND to_regnamespace(schema_name) IS NOT NULL LOOP
    IF to_regclass(format('%I.occurrences', s)) IS NOT NULL THEN
      EXECUTE format('ALTER TABLE %I.occurrences ALTER COLUMN beneficiary_id DROP NOT NULL', s);
    END IF;
    IF to_regclass(format('%I.series', s)) IS NOT NULL THEN
      EXECUTE format('ALTER TABLE %I.series ALTER COLUMN beneficiary_id DROP NOT NULL', s);
      EXECUTE format('ALTER TABLE %I.series
        ADD COLUMN IF NOT EXISTS kind text NOT NULL DEFAULT ''tutorial'',
        ADD COLUMN IF NOT EXISTS meeting_type text,
        ADD COLUMN IF NOT EXISTS audience text,
        ADD COLUMN IF NOT EXISTS max_participants int8,
        ADD COLUMN IF NOT EXISTS theme_id uuid', s);
    END IF;
  END LOOP;
END $$;
