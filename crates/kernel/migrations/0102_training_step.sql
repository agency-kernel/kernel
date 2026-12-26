-- The day the training platform said a person completed (packs/tutoring/blueprints/individual.yaml, ADR 044). Nullable
-- (expand only), no backfill. Own-schema placements: 9999 adds the column.
ALTER TABLE individuals ADD COLUMN IF NOT EXISTS trained_on date;
