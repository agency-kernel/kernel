-- The right staff give one tutor to add pupils they meet at a session (packs/tutoring/blueprints/individual.yaml,
-- k-tutor-creates-pupil). Expand only: off on every row there is, so no tutor holds it until staff say so.
-- Own-schema placements: 9999 adds the column.
ALTER TABLE individuals ADD COLUMN IF NOT EXISTS adds_pupils boolean NOT NULL DEFAULT false;
