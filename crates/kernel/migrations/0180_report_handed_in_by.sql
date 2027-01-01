-- Who handed a report section in for its author (packs/tutoring/blueprints/report_section.yaml, `hand_in_for`): they
-- may not validate it, as its author may not. Expand only: one nullable column, empty where the author handed it in.
-- 9999 gives own-schema placements the column.
ALTER TABLE report_sections ADD COLUMN IF NOT EXISTS handed_in_by uuid;
