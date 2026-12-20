-- Occurrence labels on session feedback (G49, packs/tutoring/blueprints/session_feedback.yaml): the stored copies of
-- its session's title and start (read-model labels, rewritten when the session is renamed or moved), so a pupil's
-- list of feedback names its sessions. Expand only: two nullable columns. Session feedback is a plain table: 9999
-- gives own-schema placements the columns.
ALTER TABLE session_feedback ADD COLUMN IF NOT EXISTS occurrence_title text;
ALTER TABLE session_feedback ADD COLUMN IF NOT EXISTS occurrence_starts_at timestamptz;
-- Feedback written before this migration keeps no copy until a repair command fills it: GT12, a migration changes
-- schema only (data repairs are audited commands).
