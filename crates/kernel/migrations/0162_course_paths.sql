-- The course paths of an agency's programmes: a kind of reference item, with the colour pages draw it with, the one a
-- programme names (its label and colour copied, H8) and a programme's rank per delivery mode. Nullable (expand only), no
-- backfill; the kind check widens. Own-schema placements: 9999 adds the columns and brings the checks in line with public.
ALTER TABLE ref_items DROP CONSTRAINT IF EXISTS ref_items_kind_check;
ALTER TABLE ref_items ADD CONSTRAINT ref_items_kind_check CHECK (kind IN ('subject', 'level', 'specialty', 'activity_type', 'activity', 'sport', 'theme', 'event_type', 'situation', 'employer', 'sector', 'establishment', 'curriculum', 'exit_reason', 'course_path'));
ALTER TABLE ref_items ADD COLUMN IF NOT EXISTS colour text CHECK (colour IN ('blue', 'teal', 'green', 'yellow', 'orange', 'red', 'pink', 'purple', 'grey'));
ALTER TABLE programmes ADD COLUMN IF NOT EXISTS course_path_id uuid;
ALTER TABLE programmes ADD COLUMN IF NOT EXISTS rank_in_person int8 CHECK (rank_in_person BETWEEN 1 AND 1000);
ALTER TABLE programmes ADD COLUMN IF NOT EXISTS rank_remote int8 CHECK (rank_remote BETWEEN 1 AND 1000);
ALTER TABLE programmes ADD COLUMN IF NOT EXISTS course_path_label text;
ALTER TABLE programmes ADD COLUMN IF NOT EXISTS course_path_colour text;
