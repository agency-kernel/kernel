-- When staff last asked the author of a report section for it (packs/tutoring/blueprints/report_section.yaml, command
-- `remind`). Expand only: one nullable column, empty on every row there is. 9999 gives own-schema placements the column.
ALTER TABLE report_sections ADD COLUMN IF NOT EXISTS reminded_at timestamptz;
