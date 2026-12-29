-- A person's own picture (packs/tutoring/blueprints/individual.yaml `picture`, k-person-picture): the file's
-- description, as every file field (ADR 031). Nullable (expand only), no backfill. Own-schema placements: 9999 adds it.
ALTER TABLE individuals ADD COLUMN IF NOT EXISTS picture jsonb;
