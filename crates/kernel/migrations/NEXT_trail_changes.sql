-- The old and the new value of the fields a blueprint keeps, with the change that moved them (`history`, ADR 018):
-- `{field: [old, new]}`, null when none did. The placements in a schema of their own get it from the last migration.
ALTER TABLE trail ADD COLUMN IF NOT EXISTS changes jsonb;
