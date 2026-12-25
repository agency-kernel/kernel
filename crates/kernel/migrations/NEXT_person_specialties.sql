-- A learner's specialties (packs/tutoring/blueprints/individual.yaml): a list of reference items. Nullable (expand
-- only), no backfill. Own-schema placements: 9999 adds the column.
ALTER TABLE individuals ADD COLUMN IF NOT EXISTS specialty_ids jsonb;
