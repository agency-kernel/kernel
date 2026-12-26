-- Staff may delete a report section (packs/tutoring/blueprints/report_section.yaml, command `discard`): one more state.
-- Every row keeps the state it has, so no row is refused. Own-schema placements: 9999 brings their CHECKs in line with
-- public.
ALTER TABLE report_sections DROP CONSTRAINT IF EXISTS report_sections_status_values;
ALTER TABLE report_sections ADD CONSTRAINT report_sections_status_values
  CHECK (status IN ('draft', 'submitted', 'validated', 'deleted'));
