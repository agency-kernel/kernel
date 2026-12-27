-- The situations a reference item is offered to (packs/tutoring/blueprints/ref_item.yaml): the levels and the
-- establishments a person may name follow theirs. Null: anyone. Nullable (expand only), no backfill. Own-schema
-- placements: 9999 adds it.
ALTER TABLE ref_items ADD COLUMN IF NOT EXISTS situation_ids jsonb;
