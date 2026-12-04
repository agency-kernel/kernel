-- Lists of references on the people directory (G79): the subjects and levels a person teaches or follows, each a
-- json list of reference item ids (packs/tutoring/blueprints/individual.yaml, `ref: ref_item` with `multiple`; the
-- kernel checks every id against the writer's view and the item's kind on each write). Expand only: nullable
-- columns, no rule in the database (the ids are checked by the kernel). 9999 gives own-schema placements the columns.
ALTER TABLE individuals ADD COLUMN IF NOT EXISTS subject_ids jsonb;
ALTER TABLE individuals ADD COLUMN IF NOT EXISTS level_ids jsonb;
