-- Where a list item is, a school's department for example, so a picker offers those of one place (k-school-core; ADR 035).
-- Expand only, nullable, no backfill. Own-schema placements: 9999 adds the column.
ALTER TABLE ref_items ADD COLUMN IF NOT EXISTS area text;
