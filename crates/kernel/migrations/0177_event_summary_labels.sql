-- The activity of an event on its summary (packs/tutoring/blueprints/event_summary.yaml), kept in step with it, and its
-- label. Expand only: two nullable columns, no row filled here. A summary opened before reads none until its event's
-- activity changes.
ALTER TABLE event_summaries ADD COLUMN IF NOT EXISTS activity_id uuid;
ALTER TABLE event_summaries ADD COLUMN IF NOT EXISTS activity_label text;
