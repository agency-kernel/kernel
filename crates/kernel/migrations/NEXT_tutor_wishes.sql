-- How many pupils a tutor would like, and in which programmes (packs/tutoring/blueprints/individual.yaml). Nullable
-- (expand only), no backfill. Own-schema placements: 9999 adds the columns.
ALTER TABLE individuals ADD COLUMN IF NOT EXISTS pupils_wanted int8 CHECK (pupils_wanted BETWEEN 1 AND 100);
ALTER TABLE individuals ADD COLUMN IF NOT EXISTS programme_ids jsonb;
