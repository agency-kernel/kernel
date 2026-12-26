-- The certificate of a training done elsewhere (packs/tutoring/blueprints/individual.yaml, ADR 044): the file's
-- description, as every file field (ADR 031). Nullable (expand only), no backfill. Own-schema placements: 9999 adds it.
ALTER TABLE individuals ADD COLUMN IF NOT EXISTS training_certificate jsonb;
