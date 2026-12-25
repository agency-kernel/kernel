-- The contacts a person lets the family of their pairs read (packs/tutoring/blueprints/individual.yaml): nothing is
-- shared until they say so, those already stored included. Own-schema placements: 9999 adds the columns.
ALTER TABLE individuals ADD COLUMN IF NOT EXISTS share_phone boolean NOT NULL DEFAULT false;
ALTER TABLE individuals ADD COLUMN IF NOT EXISTS share_email boolean NOT NULL DEFAULT false;
