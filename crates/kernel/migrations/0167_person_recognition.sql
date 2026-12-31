-- Whether a tutor wants their volunteering recognised by where they study or work (packs/tutoring/blueprints/
-- individual.yaml). Expand only: a nullable column, no backfill. Own-schema placements: 9999 adds the column.
ALTER TABLE individuals ADD COLUMN IF NOT EXISTS recognition text CHECK (recognition IN ('yes', 'no', 'interested', 'unknown'));
