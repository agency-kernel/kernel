-- A value of an agency's option list says that it needs a detail when it is the reason a pair ends or a session is
-- cancelled (k-reason-detail; ADR 035). Expand only: no value asks for one until the agency says so, and the kernel's
-- copies (`_needs_detail`) are null on the reasons already given, which no rule reads again. Occurrences are partitioned
-- in public, so this migration adds their column to every placement itself; 9999 adds the others.
ALTER TABLE option_values ADD COLUMN IF NOT EXISTS needs_detail boolean NOT NULL DEFAULT false;
ALTER TABLE engagements ADD COLUMN IF NOT EXISTS end_explained boolean;
ALTER TABLE engagements ADD COLUMN IF NOT EXISTS end_reason_needs_detail boolean;
DO $$ DECLARE s text; BEGIN
  FOR s IN SELECT 'public' UNION SELECT DISTINCT schema_name FROM tenants
           WHERE schema_name IS NOT NULL AND to_regnamespace(schema_name) IS NOT NULL LOOP
    IF to_regclass(format('%I.occurrences', s)) IS NOT NULL THEN
      EXECUTE format('ALTER TABLE %I.occurrences ADD COLUMN IF NOT EXISTS cancel_reason_needs_detail boolean', s);
    END IF;
  END LOOP;
END $$;
