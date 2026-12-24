-- Raised hands in a session's call (row k-call-controls: packs/tutoring/blueprints/occurrence_board.yaml `hands`), kept
-- on the session's board record so a person joining late sees them. Expand only: a json list, empty by default. Runs
-- after NEXT_occurrence_boards (name order); own-schema placements get the column from the placement upgrade.
ALTER TABLE occurrence_boards ADD COLUMN IF NOT EXISTS hands jsonb NOT NULL DEFAULT '[]';
