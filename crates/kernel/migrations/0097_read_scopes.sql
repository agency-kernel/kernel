-- What a membership may name beside its units (packs/tutoring/blueprints/membership.yaml): the programmes and the
-- departments its holder follows. None until one is granted. Own-schema placements: 9999 adds the columns.
ALTER TABLE memberships ADD COLUMN IF NOT EXISTS groups jsonb NOT NULL DEFAULT '[]'::jsonb;
ALTER TABLE memberships ADD COLUMN IF NOT EXISTS areas jsonb NOT NULL DEFAULT '[]'::jsonb;
