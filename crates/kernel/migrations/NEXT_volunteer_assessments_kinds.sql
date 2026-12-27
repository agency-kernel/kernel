-- The kinds of volunteer assessment staff write (row k-assessment-kinds,
-- packs/tutoring/blueprints/volunteer_assessment.yaml): who writes one, the birth date and the overall assessment a named
-- one asks, and no person, site or commitment where the kind needs none (record rules still require them on the
-- others). Expand only: every existing row is a moment of a commitment and keeps its values. Own-schema placements: the
-- NOT NULL drops are applied to each placement's table here; 9999 brings the columns and the CHECK in line with public.
ALTER TABLE volunteer_assessments ADD COLUMN IF NOT EXISTS written_by uuid;
ALTER TABLE volunteer_assessments ADD COLUMN IF NOT EXISTS birth_date date;
ALTER TABLE volunteer_assessments ADD COLUMN IF NOT EXISTS overall text;
ALTER TABLE volunteer_assessments DROP CONSTRAINT IF EXISTS volunteer_assessments_kind_check;
ALTER TABLE volunteer_assessments ADD CONSTRAINT volunteer_assessments_kind_check
  CHECK (kind IN ('start', 'middle', 'end', 'general', 'named', 'school_board', 'other'));
ALTER TABLE volunteer_assessments ALTER COLUMN person_id DROP NOT NULL, ALTER COLUMN site_id DROP NOT NULL,
  ALTER COLUMN commitment_starts_on DROP NOT NULL, ALTER COLUMN commitment_ends_on DROP NOT NULL;
DO $$ DECLARE s text; BEGIN
  FOR s IN SELECT DISTINCT schema_name FROM tenants
           WHERE schema_name IS NOT NULL AND to_regclass(format('%I.volunteer_assessments', schema_name)) IS NOT NULL LOOP
    EXECUTE format('ALTER TABLE %I.volunteer_assessments ALTER COLUMN person_id DROP NOT NULL, ALTER COLUMN site_id DROP NOT NULL,
      ALTER COLUMN commitment_starts_on DROP NOT NULL, ALTER COLUMN commitment_ends_on DROP NOT NULL', s);
  END LOOP;
END $$;
