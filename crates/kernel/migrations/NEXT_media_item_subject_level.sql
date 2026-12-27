-- A media item's subject and school level (packs/tutoring/blueprints/media_item.yaml). Expand only: two nullable
-- columns, empty on every row there is.
ALTER TABLE media_items ADD COLUMN IF NOT EXISTS subject_id uuid;
ALTER TABLE media_items ADD COLUMN IF NOT EXISTS level_id uuid;
