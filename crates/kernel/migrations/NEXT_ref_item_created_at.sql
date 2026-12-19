-- When a reference item was created (G-PCB-2, ref_item.yaml): set by the database on insert. Existing items read the
-- time of this migration (no earlier time is known). Own-schema placements: 9999 adds the column with its default.
ALTER TABLE ref_items ADD COLUMN IF NOT EXISTS created_at timestamptz NOT NULL DEFAULT now();
