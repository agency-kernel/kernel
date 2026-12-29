-- The type of school a level belongs to (packs/tutoring/blueprints/ref_item.yaml). Expand only: one nullable column, no
-- backfill: the agency says it, no word of a level is read.
ALTER TABLE ref_items ADD COLUMN IF NOT EXISTS school_type text CHECK (school_type IN ('primary', 'lower_secondary', 'upper_secondary', 'vocational', 'other'));
