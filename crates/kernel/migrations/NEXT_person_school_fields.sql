-- A pupil's school level, profile flags, kind of support and programme (G88, individual.yaml). Nullable (expand
-- only), no backfill. Own-schema placements: 9999 adds the columns and their checks.
ALTER TABLE individuals ADD COLUMN IF NOT EXISTS level_id uuid;
ALTER TABLE individuals ADD COLUMN IF NOT EXISTS profile_flags jsonb CHECK (jsonb_typeof(profile_flags) = 'array' AND profile_flags <@ '["minor", "special_needs"]'::jsonb);
ALTER TABLE individuals ADD COLUMN IF NOT EXISTS support_kind text CHECK (support_kind IN ('individual', 'collective'));
ALTER TABLE individuals ADD COLUMN IF NOT EXISTS programme_id uuid;
