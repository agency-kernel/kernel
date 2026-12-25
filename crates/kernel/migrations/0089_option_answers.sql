-- What was worked on, how a session felt and how the relationship with a school goes, chosen from the agency's own
-- option lists (G-PCC-OPTION-FIELDS; ADR 035), beside the closed fields, which keep what they hold. Expand only,
-- nullable, no backfill. Own-schema placements: 9999 adds the columns.
ALTER TABLE report_sections ADD COLUMN IF NOT EXISTS activity_ids jsonb;
ALTER TABLE report_sections ADD COLUMN IF NOT EXISTS feeling_id uuid;
ALTER TABLE site_profiles ADD COLUMN IF NOT EXISTS relationship_id uuid;
ALTER TABLE site_profiles ADD COLUMN IF NOT EXISTS relationship_label text;
ALTER TABLE site_profiles ADD COLUMN IF NOT EXISTS relationship_code text;
