-- The document of a background check (row k-background-check, packs/tutoring/blueprints/background_check.yaml): its
-- metadata and the time of its upload; the bytes are in `files` (ADR 031). Expand only, nullable, no backfill: a check
-- already there has no file. Own-schema placements: 9999 adds the columns.
ALTER TABLE background_checks ADD COLUMN IF NOT EXISTS document_file jsonb;
ALTER TABLE background_checks ADD COLUMN IF NOT EXISTS document_file_at timestamptz;
