-- A subject's kinds (k-match-compatibility, subjects: packs/tutoring/blueprints/ref_item.yaml): the matching rule
-- reads them. A new nullable column; expand only, no backfill (no subject has kinds yet: unknown). Own-schema
-- placements: 9999 adds the column, and the schema function copies its CHECK from public.
ALTER TABLE ref_items ADD COLUMN IF NOT EXISTS kinds jsonb CHECK (jsonb_typeof(kinds) = 'array' AND kinds <@ '["scientific", "literary"]'::jsonb);
