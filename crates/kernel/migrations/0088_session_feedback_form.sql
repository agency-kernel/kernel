-- The form a pupil's feedback is written on (packs/tutoring/blueprints/session_feedback.yaml). Expand only: a nullable
-- column, empty on every row there is (the full form). 9999 gives own-schema placements the column and the check.
ALTER TABLE session_feedback ADD COLUMN IF NOT EXISTS form text;
ALTER TABLE session_feedback DROP CONSTRAINT IF EXISTS session_feedback_form_check;
ALTER TABLE session_feedback ADD CONSTRAINT session_feedback_form_check CHECK (form IN ('full', 'short'));
