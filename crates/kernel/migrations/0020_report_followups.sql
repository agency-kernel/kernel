-- Report follow-ups (KD3b, D13 part 2: G58, G61). The in-person form on a report section (three subjects, how the
-- session felt, a comment), its session's kind (copied at open) and the stored copy of its session's title (a label).
-- Expand only: nullable columns; each rule is the CHECK the generator writes for it. Report sections are a plain
-- table: 9999 gives own-schema placements the columns.
ALTER TABLE report_sections ADD COLUMN IF NOT EXISTS subject_1_id uuid;
ALTER TABLE report_sections ADD COLUMN IF NOT EXISTS subject_2_id uuid;
ALTER TABLE report_sections ADD COLUMN IF NOT EXISTS subject_3_id uuid;
ALTER TABLE report_sections ADD COLUMN IF NOT EXISTS feeling text CHECK (feeling IN ('very_good', 'good', 'mixed', 'difficult'));
ALTER TABLE report_sections ADD COLUMN IF NOT EXISTS comment text;
ALTER TABLE report_sections ADD COLUMN IF NOT EXISTS occurrence_kind text;
ALTER TABLE report_sections ADD COLUMN IF NOT EXISTS occurrence_title text;
-- Sections opened before this migration keep no kind or title copy until a repair command fills them: GT12, a
-- migration changes schema only (data repairs are audited commands).
