-- The form a report section is written on and the two answers only the short one has
-- (packs/tutoring/blueprints/report_section.yaml). Expand only: nullable columns, empty on every row there is (the full
-- form). 9999 gives own-schema placements the columns and the checks.
ALTER TABLE report_sections ADD COLUMN IF NOT EXISTS form text;
ALTER TABLE report_sections DROP CONSTRAINT IF EXISTS report_sections_form_check;
ALTER TABLE report_sections ADD CONSTRAINT report_sections_form_check CHECK (form IN ('full', 'short'));
ALTER TABLE report_sections ADD COLUMN IF NOT EXISTS activities_other text;
ALTER TABLE report_sections ADD COLUMN IF NOT EXISTS confidential_note text;
