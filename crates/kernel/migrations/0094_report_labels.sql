-- How a session felt, in the agency's own word and with its code, beside the choice (report_sections.feeling_id;
-- ADR 035): copies the kernel keeps. Expand only, nullable, no backfill: a section that already holds a choice gets
-- them on its next write. Own-schema placements: 9999 adds the columns.
ALTER TABLE report_sections ADD COLUMN IF NOT EXISTS feeling_label text;
ALTER TABLE report_sections ADD COLUMN IF NOT EXISTS feeling_code text;
