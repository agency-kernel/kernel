-- The session of a report's score row (packs/tutoring/blueprints/report_score.yaml), copied from its section when the
-- row is opened: a session cancelled after its report opened freezes the scores with the rest. Expand only: one
-- nullable column. Rows opened before it hold none; their session was over, so it can no longer be cancelled.
-- 9999 gives own-schema placements the column.
ALTER TABLE report_scores ADD COLUMN IF NOT EXISTS occurrence_id uuid;
-- The session's state as a section reads it: a read-model label, the stored copy the kernel rewrites when the session's
-- state changes. A section opened before it holds none until then.
ALTER TABLE report_sections ADD COLUMN IF NOT EXISTS occurrence_status text;
