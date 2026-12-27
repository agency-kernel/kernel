-- Who wrote a staff assessment before it was handed over (packs/tutoring/blueprints/volunteer_assessment.yaml): a list of
-- user ids, empty on every existing row. 9999 brings the column to each own-schema placement.
ALTER TABLE volunteer_assessments ADD COLUMN IF NOT EXISTS former_writers jsonb;
