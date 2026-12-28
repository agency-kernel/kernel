-- How long a background check holds (row k-background-check, packs/tutoring/blueprints/background_check.yaml): whether a
-- validation is in force, when the next check is due and when its person is reminded; and the state of one whose
-- period is over. Expand only; a check already there is in force for nobody until staff validate it again. Own-schema
-- placements: 9999 adds the columns and takes the CHECK.
ALTER TABLE background_checks ADD COLUMN IF NOT EXISTS in_force boolean NOT NULL DEFAULT false;
ALTER TABLE background_checks ADD COLUMN IF NOT EXISTS next_check_at timestamptz;
ALTER TABLE background_checks ADD COLUMN IF NOT EXISTS remind_at timestamptz;
ALTER TABLE background_checks DROP CONSTRAINT IF EXISTS background_checks_status_values;
ALTER TABLE background_checks ADD CONSTRAINT background_checks_status_values CHECK (status IN ('to_check', 'validated', 'turned_down', 'run_out'));
