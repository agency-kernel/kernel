-- Occurrence labels (KD3, G8): on a report section, the stored copy of its session's start (a read-model label
-- copying one field of its target, rewritten when the session moves). Expand only: a nullable column. Report sections
-- are a plain table: 9999 gives own-schema placements the column.
ALTER TABLE report_sections ADD COLUMN IF NOT EXISTS occurrence_starts_at timestamptz;
-- Sections opened before this migration keep no copy until a repair command fills them: GT12, a migration changes
-- schema only (data repairs are audited commands).
