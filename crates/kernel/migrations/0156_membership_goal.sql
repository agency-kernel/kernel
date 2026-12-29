-- The goal of a person for a school year (packs/tutoring/blueprints/membership.yaml). Expand only: one nullable column.
ALTER TABLE memberships ADD COLUMN IF NOT EXISTS annual_goal int8 CHECK (annual_goal BETWEEN 0 AND 1000000);
