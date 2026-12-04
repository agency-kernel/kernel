-- Report hand-in by delivery mode (G67). A report section's session mode, copied when the section is opened: it
-- chooses the form the hand-in requires. Expand only: a nullable column with the CHECK the generator writes for it.
-- Report sections are a plain table: 9999 gives own-schema placements the column. Sections opened before this
-- migration hold no mode and keep the remote form until a repair command fills it (GT12: a migration changes schema
-- only).
ALTER TABLE report_sections ADD COLUMN IF NOT EXISTS occurrence_mode text CHECK (occurrence_mode IN ('in_person', 'remote'));
