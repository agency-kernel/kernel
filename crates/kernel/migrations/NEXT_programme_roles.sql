-- The roles a programme is limited to (packs/tutoring/blueprints/programme.yaml). Nullable (expand only), no backfill: a
-- programme without a list is seen by every member, as before. Own-schema placements get the column when 9999 runs.
ALTER TABLE programmes ADD COLUMN IF NOT EXISTS roles jsonb;
ALTER TABLE programmes DROP CONSTRAINT IF EXISTS programmes_roles_check;
ALTER TABLE programmes ADD CONSTRAINT programmes_roles_check CHECK (jsonb_typeof(roles) = 'array' AND roles <@ '["learner", "parent", "tutor", "referent", "remote_coordinator", "coordinator"]'::jsonb);
