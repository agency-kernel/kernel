-- From when the pupil reads a report on the short form (packs/tutoring/blueprints/report_section.yaml). Expand only: a
-- nullable column, empty on every row there is: nothing opens to anyone. 9999 gives own-schema placements the column.
ALTER TABLE report_sections ADD COLUMN IF NOT EXISTS pupil_reads_from text;
ALTER TABLE report_sections DROP CONSTRAINT IF EXISTS report_sections_pupil_reads_from_check;
ALTER TABLE report_sections ADD CONSTRAINT report_sections_pupil_reads_from_check CHECK (pupil_reads_from IN ('never', 'submitted', 'validated'));
