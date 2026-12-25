-- When a person proved a contact of their record with a code (packs/tutoring/blueprints/individual.yaml): nobody has yet,
-- so every contact stored before stays unproved. Own-schema placements: 9999 adds the columns.
ALTER TABLE individuals ADD COLUMN IF NOT EXISTS email_proven_at timestamptz;
ALTER TABLE individuals ADD COLUMN IF NOT EXISTS phone_proven_at timestamptz;
