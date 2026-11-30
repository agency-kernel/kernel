-- The report form as config (demo lane A2): a report section's subject, eight ratings from 1 to 5, the activities done
-- (a multi-select: a json list of declared options), four free texts and the coordinator's observation. Nullable
-- columns (expand only); each rule is the CHECK the generator writes for it (an int range, a multi-select within its
-- options; "each once" is the kernel's). Idempotent (IF NOT EXISTS). Own-schema placements get the columns and
-- constraints from 9999.
ALTER TABLE report_sections ADD COLUMN IF NOT EXISTS subject text;
ALTER TABLE report_sections ADD COLUMN IF NOT EXISTS rating_overall int8 CHECK (rating_overall BETWEEN 1 AND 5);
ALTER TABLE report_sections ADD COLUMN IF NOT EXISTS rating_attention int8 CHECK (rating_attention BETWEEN 1 AND 5);
ALTER TABLE report_sections ADD COLUMN IF NOT EXISTS rating_engagement int8 CHECK (rating_engagement BETWEEN 1 AND 5);
ALTER TABLE report_sections ADD COLUMN IF NOT EXISTS rating_participation int8 CHECK (rating_participation BETWEEN 1 AND 5);
ALTER TABLE report_sections ADD COLUMN IF NOT EXISTS rating_understanding int8 CHECK (rating_understanding BETWEEN 1 AND 5);
ALTER TABLE report_sections ADD COLUMN IF NOT EXISTS rating_focus int8 CHECK (rating_focus BETWEEN 1 AND 5);
ALTER TABLE report_sections ADD COLUMN IF NOT EXISTS rating_motivation int8 CHECK (rating_motivation BETWEEN 1 AND 5);
ALTER TABLE report_sections ADD COLUMN IF NOT EXISTS rating_autonomy int8 CHECK (rating_autonomy BETWEEN 1 AND 5);
ALTER TABLE report_sections ADD COLUMN IF NOT EXISTS activities jsonb
  CHECK (jsonb_typeof(activities) = 'array' AND activities <@ '["reading", "exercises", "discussion", "revision", "test_prep", "lesson"]'::jsonb);
ALTER TABLE report_sections ADD COLUMN IF NOT EXISTS cross_curricular text;
ALTER TABLE report_sections ADD COLUMN IF NOT EXISTS advice_to_pupil text;
ALTER TABLE report_sections ADD COLUMN IF NOT EXISTS message_to_pupil text;
ALTER TABLE report_sections ADD COLUMN IF NOT EXISTS message_to_parent text;
ALTER TABLE report_sections ADD COLUMN IF NOT EXISTS coordinator_observation text;
