-- How a session felt and what it changed, in the agency's own words, beside the choices (session_feedback.feeling_id,
-- impact_id; ADR 035): copies the kernel keeps. Expand only, nullable, no backfill: a feedback that already holds a
-- choice gets them on its next write. Own-schema placements: 9999 adds the columns.
ALTER TABLE session_feedback ADD COLUMN IF NOT EXISTS feeling_label text;
ALTER TABLE session_feedback ADD COLUMN IF NOT EXISTS impact_label text;
