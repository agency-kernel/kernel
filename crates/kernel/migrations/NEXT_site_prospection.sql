-- Prospection by steps (k-school-core, packs/tutoring/blueprints/site_profile.yaml): a new profile starts at `none`; when
-- the talks and the partnership first began, and the days between. Expand only; a stored profile keeps its step, with no
-- dates. Own-schema placements: 9999 adds the columns; the changed default is applied to each placement's table here.
ALTER TABLE site_profiles ALTER COLUMN prospection_status SET DEFAULT 'none';
ALTER TABLE site_profiles ADD COLUMN IF NOT EXISTS prospection_started_at timestamptz;
ALTER TABLE site_profiles ADD COLUMN IF NOT EXISTS partner_at timestamptz;
ALTER TABLE site_profiles ADD COLUMN IF NOT EXISTS opening_delay_days bigint;
DO $$ DECLARE s text; BEGIN
  FOR s IN SELECT DISTINCT schema_name FROM tenants
           WHERE schema_name IS NOT NULL AND to_regnamespace(schema_name) IS NOT NULL LOOP
    IF to_regclass(format('%I.site_profiles', s)) IS NOT NULL THEN
      EXECUTE format('ALTER TABLE %I.site_profiles ALTER COLUMN prospection_status SET DEFAULT %L', s, 'none');
    END IF;
  END LOOP;
END $$;
