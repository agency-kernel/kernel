-- The pair of a report's session (packs/tutoring/blueprints/report.yaml, KD3: D14): copied from the session at create,
-- so a pair counts its reports. Expand only: a nullable column; 9999 gives own-schema placements the column (a plain
-- table). Reports written before keep none (not counted for a pair) until a repair command fills them (GT12).
ALTER TABLE reports ADD COLUMN IF NOT EXISTS engagement_id uuid;
