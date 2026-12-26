-- The kinds a report section copies from its session are the session's own (packs/tutoring/blueprints/report_section.yaml):
-- the form a hand-in requires is chosen by them. Every row holds a session's kind or none, so no row is refused.
-- Own-schema placements: 9999 brings their CHECKs in line with public.
ALTER TABLE report_sections DROP CONSTRAINT IF EXISTS report_sections_occurrence_kind_check;
ALTER TABLE report_sections ADD CONSTRAINT report_sections_occurrence_kind_check
  CHECK (occurrence_kind IN ('tutorial', 'meeting', 'field_event', 'joint'));
