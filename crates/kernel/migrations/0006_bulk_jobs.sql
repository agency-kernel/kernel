-- Bulk commands (planning step 6, crates/kernel/src/bulk): a job of kind `bulk` runs one declared command over the
-- items it carries, as the caller who sent it. Like a timer job it pins no automation version (0); only automation
-- jobs (`run`, `fanout`) carry one. Own-schema copies get the constraints from the placement upgrade.
ALTER TABLE jobs DROP CONSTRAINT IF EXISTS jobs_kind_check;
ALTER TABLE jobs ADD CONSTRAINT jobs_kind_check CHECK (kind IN ('run', 'fanout', 'timer', 'bulk'));
ALTER TABLE jobs DROP CONSTRAINT IF EXISTS jobs_version_check;
ALTER TABLE jobs ADD CONSTRAINT jobs_version_check
  CHECK ((kind IN ('run', 'fanout')) = (version > 0) AND version >= 0);
